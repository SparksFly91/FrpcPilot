use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tempfile::TempDir;

use crate::error::{CoreError, Result};
use crate::models::{FrpDownload, FrpRelease};
use crate::repo::current_platform;
use crate::{HttpClient, StoragePaths};

const RELEASES: &str = "https://api.github.com/repos/fatedier/frp/releases?per_page=30";
const RELEASE_FILES: &str = "https://github.com/fatedier/frp/releases/download";
const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_EXECUTABLE: u64 = 128 * 1024 * 1024;

pub const PLATFORMS: [&str; 9] = [
    "windows_amd64",
    "windows_arm64",
    "windows_386",
    "darwin_amd64",
    "darwin_arm64",
    "linux_amd64",
    "linux_arm64",
    "linux_386",
    "linux_arm",
];

#[derive(Clone)]
pub struct ReleaseAsset {
    release: FrpRelease,
    digest: Option<String>,
}

impl ReleaseAsset {
    pub fn info(&self) -> &FrpRelease {
        &self.release
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Progress {
    Downloading { downloaded: u64, total: u64 },
    Extracting,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    published_at: Option<String>,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    size: i64,
    download_count: i64,
    digest: Option<String>,
}

pub fn normalize_version(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let version = raw.strip_prefix('v').unwrap_or(raw);
    let release = version.split(['-', '+']).next()?;
    let mut numbers = release.split('.');
    let valid = (0..3).all(|_| {
        numbers
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    }) && numbers.next().is_none();
    (valid
        && version.len() <= 80
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+')))
    .then(|| format!("v{version}"))
}

fn release_asset(
    release: &GithubRelease,
    asset: &GithubAsset,
    current: &str,
) -> Option<ReleaseAsset> {
    let version = normalize_version(&release.tag_name)?;
    let stem = format!("frp_{}_", version.trim_start_matches('v'));
    let name = asset.name.strip_prefix(&stem)?;
    let (platform, is_zip) = if let Some(platform) = name.strip_suffix(".zip") {
        (platform, true)
    } else {
        (name.strip_suffix(".tar.gz")?, false)
    };
    let (os, arch) = platform.split_once('_')?;
    if (!PLATFORMS.contains(&platform) && platform != current) || (os == "windows") != is_zip {
        return None;
    }
    let download_url = format!("{RELEASE_FILES}/{}/{}", release.tag_name, asset.name);
    Some(ReleaseAsset {
        release: FrpRelease {
            version,
            os: os.into(),
            arch: arch.into(),
            platform: platform.into(),
            file_name: asset.name.clone(),
            size: asset.size,
            download_count: asset.download_count,
            published_at: release.published_at.clone().unwrap_or_default(),
            mirror_url: HttpClient::mirror_url(&download_url),
            download_url,
            downloaded: false,
            is_current: platform == current,
            local_only: false,
            local_id: None,
            frpc_path: None,
            frps_path: None,
        },
        digest: asset.digest.clone(),
    })
}

pub async fn fetch(http: &HttpClient) -> Result<Vec<ReleaseAsset>> {
    let releases: Vec<GithubRelease> = http.get_json_mirrored(RELEASES).await?;
    let (os, arch) = current_platform();
    let current = format!("{os}_{arch}");
    Ok(releases
        .iter()
        .flat_map(|release| {
            release
                .assets
                .iter()
                .filter_map(|asset| release_asset(release, asset, &current))
        })
        .collect())
}

pub async fn installed(pool: &SqlitePool, paths: &StoragePaths) -> Result<Vec<FrpDownload>> {
    let rows = sqlx::query_as("SELECT * FROM frp_downloads ORDER BY created_at DESC, id DESC")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| resolve_paths(paths, row))
        .collect())
}

fn resolve_paths(paths: &StoragePaths, mut row: FrpDownload) -> FrpDownload {
    for field in [
        &mut row.archive_path,
        &mut row.frpc_path,
        &mut row.frps_path,
    ] {
        *field = field
            .as_deref()
            .and_then(|value| paths.resolve_path(value))
            .map(|path| path.to_string_lossy().into_owned());
    }
    row
}

fn executables(os: &str) -> (&'static str, &'static str) {
    if os == "windows" {
        ("frpc.exe", "frps.exe")
    } else {
        ("frpc", "frps")
    }
}

async fn ensure_available(
    pool: &SqlitePool,
    version: &str,
    platform: &str,
    directory: &Path,
) -> Result<()> {
    let present: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM frp_downloads WHERE version IN (?, ?) AND platform = ?)",
    )
    .bind(version)
    .bind(version.trim_start_matches('v'))
    .bind(platform)
    .fetch_one(pool)
    .await?;
    if present || directory.exists() {
        return Err(CoreError::Message(format!(
            "{version} ({platform}) 已有安装记录或同名目录"
        )));
    }
    Ok(())
}

pub async fn download(
    pool: &SqlitePool,
    paths: &StoragePaths,
    http: &HttpClient,
    asset: ReleaseAsset,
    mut on_progress: impl FnMut(Progress) + Send,
) -> Result<FrpDownload> {
    let release = asset.release;
    let directory = paths
        .versions()
        .join(format!("{}-{}", release.version, release.platform));
    ensure_available(pool, &release.version, &release.platform, &directory).await?;
    let mut last_error = None;
    for url in [&release.mirror_url, &release.download_url] {
        let stage = tempfile::Builder::new()
            .prefix(".frp-download-")
            .tempdir_in(paths.versions())?;
        let archive = stage.path().join(&release.file_name);
        let known_size = u64::try_from(release.size).ok().filter(|size| *size > 0);
        let max_bytes = known_size.unwrap_or(MAX_ARCHIVE).min(MAX_ARCHIVE);
        let size = match http
            .download_to_file(&[url.clone()], &archive, max_bytes, |downloaded, total| {
                on_progress(Progress::Downloading {
                    downloaded,
                    total: known_size.unwrap_or(total),
                });
            })
            .await
        {
            Ok(size) => size,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        if known_size.is_some_and(|expected| expected != size) {
            last_error = Some(CoreError::Message("下载大小与 GitHub 发行包不一致".into()));
            continue;
        }
        on_progress(Progress::Extracting);
        let digest = asset.digest.clone();
        let os = release.os.clone();
        let unpacked = tokio::task::spawn_blocking(move || {
            verify_digest(&archive, digest.as_deref())?;
            extract(&archive, stage.path(), &os)?;
            Ok::<_, CoreError>(stage)
        })
        .await
        .map_err(|error| CoreError::Message(error.to_string()))?;
        let stage = match unpacked {
            Ok(stage) => stage,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        let info = InstallInfo {
            version: &release.version,
            os: &release.os,
            arch: &release.arch,
            platform: &release.platform,
            file_name: &release.file_name,
            source: "download",
            size: size as i64,
        };
        return publish(pool, paths, stage, &directory, info).await;
    }
    Err(last_error.unwrap_or_else(|| CoreError::Message("没有可用的下载地址".into())))
}

fn verify_digest(path: &Path, digest: Option<&str>) -> Result<()> {
    let Some(expected) = digest.and_then(|digest| digest.strip_prefix("sha256:")) else {
        return Ok(());
    };
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    if !format!("{:x}", hasher.finalize()).eq_ignore_ascii_case(expected) {
        return Err(CoreError::Message("发行包 SHA-256 校验失败".into()));
    }
    Ok(())
}

fn executable_name<'a>(path: &Path, names: (&'a str, &'a str)) -> Option<&'a str> {
    if !path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    [names.0, names.1]
        .into_iter()
        .find(|candidate| *candidate == name)
}

fn copy_executable(mut input: impl Read, destination: &Path, size: u64) -> Result<()> {
    if size == 0 || size > MAX_EXECUTABLE {
        return Err(CoreError::Message("Frp 可执行文件大小无效".into()));
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    if io::copy(&mut input.by_ref().take(size + 1), &mut output)? != size {
        return Err(CoreError::Message("Frp 可执行文件不完整".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        output.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    output.sync_all()?;
    Ok(())
}

fn extract(archive: &Path, target: &Path, os: &str) -> Result<()> {
    let names = executables(os);
    let file = File::open(archive)?;
    if archive.extension().is_some_and(|ext| ext == "zip") {
        let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
        for index in 0..zip.len() {
            let entry = zip.by_index(index).map_err(io::Error::other)?;
            if entry.is_file()
                && !entry.is_symlink()
                && let Some(name) = entry
                    .enclosed_name()
                    .and_then(|path| executable_name(&path, names))
            {
                let size = entry.size();
                copy_executable(entry, &target.join(name), size)?;
            }
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(file).take(MAX_ARCHIVE * 2));
        for entry in tar.entries()? {
            let entry = entry?;
            if entry.header().entry_type().is_file()
                && let Some(name) = executable_name(&entry.path()?, names)
            {
                let size = entry.size();
                copy_executable(entry, &target.join(name), size)?;
            }
        }
    }
    if !target.join(names.0).is_file() {
        return Err(CoreError::Message("发行包中未找到 frpc".into()));
    }
    Ok(())
}

pub async fn import(
    pool: &SqlitePool,
    paths: &StoragePaths,
    file: PathBuf,
    version: &str,
) -> Result<FrpDownload> {
    let version = normalize_version(version)
        .ok_or_else(|| CoreError::Validation("请输入有效的 Frp 版本，例如 v0.71.0".into()))?;
    let (os, arch) = current_platform();
    let platform = format!("{os}_{arch}");
    let directory = paths.versions().join(format!("{version}-{platform}"));
    ensure_available(pool, &version, &platform, &directory).await?;
    let name = executables(&os).0;
    let stage = tempfile::Builder::new()
        .prefix(".frp-import-")
        .tempdir_in(paths.versions())?;
    let (stage, size) = tokio::task::spawn_blocking(move || {
        let meta = fs::metadata(&file)?;
        if !meta.is_file() {
            return Err(CoreError::InvalidPath(file));
        }
        copy_executable(File::open(file)?, &stage.path().join(name), meta.len())?;
        Ok((stage, meta.len()))
    })
    .await
    .map_err(|error| CoreError::Message(error.to_string()))??;
    publish(
        pool,
        paths,
        stage,
        &directory,
        InstallInfo {
            version: &version,
            os: &os,
            arch: &arch,
            platform: &platform,
            file_name: name,
            source: "import",
            size: size as i64,
        },
    )
    .await
}

struct InstallInfo<'a> {
    version: &'a str,
    os: &'a str,
    arch: &'a str,
    platform: &'a str,
    file_name: &'a str,
    source: &'a str,
    size: i64,
}

async fn publish(
    pool: &SqlitePool,
    paths: &StoragePaths,
    stage: TempDir,
    directory: &Path,
    info: InstallInfo<'_>,
) -> Result<FrpDownload> {
    let (frpc, frps) = executables(info.os);
    let archive = (info.source == "download").then(|| directory.join(info.file_name));
    let server = stage
        .path()
        .join(frps)
        .is_file()
        .then(|| directory.join(frps));
    let archive = archive
        .as_deref()
        .map(|path| paths.relative_path(path))
        .transpose()?;
    let client = paths.relative_path(&directory.join(frpc))?;
    let server = server
        .as_deref()
        .map(|path| paths.relative_path(path))
        .transpose()?;
    fs::rename(stage.path(), directory)?;
    let result = sqlx::query_as(
        "INSERT INTO frp_downloads (version, os, arch, platform, file_name, archive_path, frpc_path, frps_path, file_size, source)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING *"
    ).bind(info.version).bind(info.os).bind(info.arch).bind(info.platform).bind(info.file_name)
        .bind(archive)
        .bind(client)
        .bind(server)
        .bind(info.size).bind(info.source).fetch_one(pool).await;
    if result.is_err() {
        for name in [frpc, frps, info.file_name] {
            let _ = fs::remove_file(directory.join(name));
        }
        let _ = fs::remove_dir(directory);
    }
    Ok(resolve_paths(paths, result?))
}

pub async fn delete(pool: &SqlitePool, paths: &StoragePaths, id: i64) -> Result<()> {
    let record = sqlx::query_as("SELECT * FROM frp_downloads WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let record = resolve_paths(paths, record);
    let trash = tempfile::Builder::new()
        .prefix(".frp-delete-")
        .tempdir_in(paths.versions())?;
    let mut moved = Vec::new();
    let result = async {
        for (index, file) in managed_files(paths, &record)?.into_iter().enumerate() {
            let backup = trash.path().join(index.to_string());
            fs::rename(&file, &backup)?;
            moved.push((file, backup));
        }
        sqlx::query_scalar::<_, i64>("DELETE FROM frp_downloads WHERE id = ? RETURNING id")
            .bind(id)
            .fetch_one(pool)
            .await?;
        Ok::<_, CoreError>(())
    }
    .await;
    if let Err(error) = result {
        for (path, backup) in moved.iter().rev() {
            if let Err(restore_error) = fs::rename(backup, path) {
                let backup_directory = trash.keep();
                return Err(CoreError::Message(format!(
                    "{error}；还原文件失败：{restore_error} ({})",
                    backup_directory.display()
                )));
            }
        }
        return Err(error);
    }
    for (file, _) in moved {
        if let Some(parent) = file.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    Ok(())
}

fn managed_files(paths: &StoragePaths, record: &FrpDownload) -> Result<HashSet<PathBuf>> {
    let mut directories = HashSet::new();
    let version = record.version.as_str();
    let platform = record.platform.as_str();
    if normalize_version(version).is_some()
        && platform
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        for root in [paths.versions(), paths.data().join("frp")] {
            if let Ok(root) = root.canonicalize() {
                directories.insert(root.join(format!("{version}-{platform}")));
            }
        }
    }
    let mut files = HashSet::new();
    for path in [&record.archive_path, &record.frpc_path, &record.frps_path]
        .into_iter()
        .flatten()
    {
        let path = Path::new(path);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() => {
                let actual = path.canonicalize()?;
                if actual
                    .parent()
                    .is_some_and(|parent| directories.contains(parent))
                {
                    files.insert(actual);
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn zip_fixture() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("frp/frpc.exe", b"test client".as_slice()),
            ("frp/frps.exe", b"test server"),
            ("frp/README.md", b"notes"),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn falls_back_after_checksum_failure_and_removes_registered_files() {
        let good = zip_fixture();
        let digest = format!("sha256:{:x}", Sha256::digest(&good));
        let bad = vec![0; good.len()];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let size = good.len() as i64;
        let host = tokio::spawn(async move {
            for bytes in [bad, good] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                socket
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                socket.write_all(&bytes).await.unwrap();
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let storage = crate::storage::initialize(&StoragePaths::from_root(dir.path()))
            .await
            .unwrap();
        let release = GithubRelease {
            tag_name: "v0.71.0".into(),
            published_at: None,
            assets: Vec::new(),
        };
        let metadata = GithubAsset {
            name: "frp_0.71.0_windows_amd64.zip".into(),
            size,
            download_count: 0,
            digest: Some(digest),
        };
        let mut asset = release_asset(&release, &metadata, "windows_amd64").unwrap();
        asset.release.mirror_url = format!("http://{address}/mirror.zip");
        asset.release.download_url = format!("http://{address}/official.zip");
        let row = download(
            &storage.pool,
            &storage.paths,
            &HttpClient::new().unwrap(),
            asset,
            |_| {},
        )
        .await
        .unwrap();
        host.await.unwrap();
        let executable = PathBuf::from(row.frpc_path.unwrap());
        assert_eq!(fs::read(&executable).unwrap(), b"test client");
        assert!(!executable.with_file_name("README.md").exists());
        assert_eq!(
            installed(&storage.pool, &storage.paths)
                .await
                .unwrap()
                .len(),
            1
        );
        delete(&storage.pool, &storage.paths, row.id).await.unwrap();
        assert!(!executable.exists());
        assert!(!Path::new(&row.archive_path.unwrap()).exists());
        assert!(
            installed(&storage.pool, &storage.paths)
                .await
                .unwrap()
                .is_empty()
        );
        storage.pool.close().await;
    }

    #[test]
    fn extracts_the_client_from_tar_gzip() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("frp.tar.gz");
        let encoder = flate2::write::GzEncoder::new(
            File::create(&archive).unwrap(),
            flate2::Compression::fast(),
        );
        let mut tar = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        let bytes = b"test client";
        header.set_size(bytes.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "release/frpc", bytes.as_slice())
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap();
        extract(&archive, dir.path(), "linux").unwrap();
        assert_eq!(fs::read(dir.path().join("frpc")).unwrap(), bytes);
    }

    #[tokio::test]
    async fn import_preserves_original_file_after_deleting_the_managed_copy() {
        let dir = tempfile::tempdir().unwrap();
        let storage = crate::storage::initialize(&StoragePaths::from_root(dir.path()))
            .await
            .unwrap();
        let original = dir.path().join("frpc-original");
        fs::write(&original, b"test client").unwrap();
        let record = import(&storage.pool, &storage.paths, original.clone(), "0.72.0")
            .await
            .unwrap();
        assert_eq!(record.version, "v0.72.0");
        assert_eq!(record.source, "import");
        assert!(record.archive_path.is_none());
        assert!(Path::new(record.frpc_path.as_deref().unwrap()).is_file());
        delete(&storage.pool, &storage.paths, record.id)
            .await
            .unwrap();
        assert_eq!(fs::read(&original).unwrap(), b"test client");
        assert!(!Path::new(record.frpc_path.as_deref().unwrap()).exists());
        storage.pool.close().await;
    }
}
