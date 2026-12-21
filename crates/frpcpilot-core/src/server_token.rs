use std::io;
use std::path::Path;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sqlx::SqlitePool;

use crate::models::Server;

const PREFIX: &str = "enc:v1:";

pub(crate) fn encrypt(
    pool: &SqlitePool,
    token: Option<String>,
) -> Result<Option<String>, sqlx::Error> {
    token
        .map(|token| {
            let protected =
                platform::seal(pool.connect_options().get_filename(), token.as_bytes())?;
            Ok(format!("{PREFIX}{}", STANDARD.encode(protected)))
        })
        .transpose()
}

pub(crate) fn decrypt(pool: &SqlitePool, mut server: Server) -> Result<Server, sqlx::Error> {
    if let Some(value) = server.token.take() {
        let ciphertext = value
            .strip_prefix(PREFIX)
            .and_then(|value| STANDARD.decode(value).ok())
            .ok_or_else(invalid_token)?;
        let bytes = platform::open(pool.connect_options().get_filename(), &ciphertext)?;
        server.token = Some(String::from_utf8(bytes).map_err(|_| invalid_token())?);
    }
    Ok(server)
}

pub(crate) async fn migrate(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("CREATE TABLE IF NOT EXISTS frpcpilot_migrations (name TEXT PRIMARY KEY)")
        .execute(&mut *tx)
        .await?;
    let new =
        sqlx::query("INSERT OR IGNORE INTO frpcpilot_migrations (name) VALUES ('server-token-v1')")
            .execute(&mut *tx)
            .await?
            .rows_affected()
            > 0;
    if new {
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT id, token FROM servers WHERE token IS NOT NULL")
                .fetch_all(&mut *tx)
                .await?;
        for (id, token) in rows {
            let encrypted = encrypt(pool, Some(token))?;
            sqlx::query("UPDATE servers SET token = ? WHERE id = ?")
                .bind(encrypted)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    let scrubbed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM frpcpilot_migrations WHERE name = 'server-token-scrubbed-v1')",
    )
    .fetch_one(pool)
    .await?;
    if !scrubbed {
        // Rebuild the database to remove remnants of tokens deleted by older builds.
        sqlx::query("VACUUM").execute(pool).await?;
        let (busy, _, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(pool)
            .await?;
        if busy != 0 {
            return Err(
                io::Error::other("SQLite could not truncate the token migration journal").into(),
            );
        }
        sqlx::query(
            "INSERT OR IGNORE INTO frpcpilot_migrations (name) VALUES ('server-token-scrubbed-v1')",
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

fn invalid_token() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "服务器 Token 无法解密")
}

#[cfg(windows)]
mod platform {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    use super::*;

    pub(super) fn seal(_: &Path, bytes: &[u8]) -> io::Result<Vec<u8>> {
        transform(bytes, true)
    }

    pub(super) fn open(_: &Path, bytes: &[u8]) -> io::Result<Vec<u8>> {
        transform(bytes, false)
    }

    fn transform(bytes: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: bytes.len().try_into().map_err(|_| invalid_token())?,
            pbData: bytes.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };
        // DPAPI reads the input blob and allocates the output with LocalAlloc.
        unsafe {
            let ok = if encrypt {
                CryptProtectData(
                    &input,
                    null(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let data = if output.cbData == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
            };
            LocalFree(output.pbData.cast());
            Ok(data)
        }
    }
}

#[cfg(unix)]
mod platform {
    use std::fs::{self, File};
    use std::io::{Read as _, Write as _};
    use std::os::unix::fs::MetadataExt as _;

    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
    use ring::rand::{SecureRandom as _, SystemRandom};

    use super::*;

    fn key(db: &Path, create: bool) -> io::Result<LessSafeKey> {
        let path = db.with_file_name("server-token.key");
        if create && !fs::exists(&path)? {
            let mut bytes = [0; 32];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| invalid_token())?;
            let mut temp =
                tempfile::NamedTempFile::new_in(path.parent().ok_or_else(invalid_token)?)?;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            if let Err(error) = temp.persist_noclobber(&path)
                && error.error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(error.error);
            }
        }
        if !fs::symlink_metadata(&path)?.is_file() {
            return Err(invalid_token());
        }
        let mut file = File::open(path)?;
        let metadata = file.metadata()?;
        if metadata.mode() & 0o077 != 0 || metadata.len() != 32 {
            return Err(invalid_token());
        }
        let mut bytes = [0; 32];
        file.read_exact(&mut bytes)?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| invalid_token())?;
        Ok(LessSafeKey::new(key))
    }

    pub(super) fn seal(db: &Path, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let mut nonce = [0; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| invalid_token())?;
        let mut ciphertext = bytes.to_vec();
        key(db, true)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut ciphertext,
            )
            .map_err(|_| invalid_token())?;
        let mut result = nonce.to_vec();
        result.append(&mut ciphertext);
        Ok(result)
    }

    pub(super) fn open(db: &Path, bytes: &[u8]) -> io::Result<Vec<u8>> {
        let (nonce, ciphertext) = bytes
            .split_at_checked(NONCE_LEN)
            .ok_or_else(invalid_token)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| invalid_token())?;
        let mut ciphertext = ciphertext.to_vec();
        let decrypted = key(db, false)?
            .open_in_place(nonce, Aad::empty(), &mut ciphertext)
            .map_err(|_| invalid_token())?;
        Ok(decrypted.to_vec())
    }
}
