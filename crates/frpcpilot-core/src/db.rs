//! SQLite 连接与 schema 初始化。
//!
//! v2 沿用 v1 的数据库 schema 与文件位置（`data/frpcpilot.db`），
//! 便于用户手动拷贝 `data/` 目录即可迁移数据。

use std::path::Path;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};

/// 与 v1 完全一致的建表语句（逐字保留）。
pub const SCHEMA: &[&str] = &[
    r#"
    CREATE TABLE IF NOT EXISTS servers (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        name        TEXT    NOT NULL,
        addr        TEXT    NOT NULL,
        port        INTEGER NOT NULL DEFAULT 7000,
        token       TEXT,
        protocol    TEXT    NOT NULL DEFAULT 'tcp',
        tls_enable  INTEGER NOT NULL DEFAULT 0,
        remark      TEXT,
        sort        INTEGER NOT NULL DEFAULT 0,
        pinned      INTEGER NOT NULL DEFAULT 0,
        enabled     INTEGER NOT NULL DEFAULT 0,
        created_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
        updated_at  TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
    )
    "#,
    r#"
    CREATE TABLE IF NOT EXISTS tunnels (
        id                       INTEGER PRIMARY KEY AUTOINCREMENT,
        name                     TEXT    NOT NULL,
        proxy_type               TEXT    NOT NULL DEFAULT 'tcp',
        local_ip                 TEXT    NOT NULL DEFAULT '127.0.0.1',
        local_port               INTEGER NOT NULL,
        remote_port              INTEGER,
        custom_domains           TEXT,
        subdomain                TEXT,
        locations                TEXT,
        secret_key               TEXT,
        use_encryption           INTEGER NOT NULL DEFAULT 0,
        use_compression          INTEGER NOT NULL DEFAULT 0,
        bandwidth_limit          TEXT,
        proxy_protocol_version   TEXT,
        health_check_type        TEXT,
        health_check_timeout     INTEGER,
        health_check_max_failed  INTEGER,
        health_check_interval    INTEGER,
        health_check_path        TEXT,
        load_balancer_group      TEXT,
        load_balancer_group_key  TEXT,
        remark                   TEXT,
        sort                     INTEGER NOT NULL DEFAULT 0,
        pinned                   INTEGER NOT NULL DEFAULT 0,
        enabled                  INTEGER NOT NULL DEFAULT 0,
        created_at               TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
        updated_at               TEXT    NOT NULL DEFAULT (datetime('now', 'localtime'))
    )
    "#,
    r#"
    CREATE TABLE IF NOT EXISTS frp_downloads (
        id           INTEGER PRIMARY KEY AUTOINCREMENT,
        version      TEXT    NOT NULL,
        os           TEXT    NOT NULL,
        arch         TEXT    NOT NULL,
        platform     TEXT    NOT NULL,
        file_name    TEXT    NOT NULL,
        archive_path TEXT,
        frpc_path    TEXT,
        frps_path    TEXT,
        file_size    INTEGER NOT NULL DEFAULT 0,
        source       TEXT    NOT NULL DEFAULT 'download',
        created_at   TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
        updated_at   TEXT    NOT NULL DEFAULT (datetime('now', 'localtime')),
        UNIQUE(version, platform)
    )
    "#,
];

/// 创建连接池并执行 schema 初始化。
pub async fn init_pool(db_path: &Path) -> Result<SqlitePool, sqlx::Error> {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .pragma("secure_delete", "ON");
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .min_connections(1)
        .connect_with(options)
        .await?;

    apply_schema(&pool).await?;
    crate::server_token::migrate(&pool).await?;
    Ok(pool)
}

/// 幂等执行全部建表语句。
pub async fn apply_schema(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    for &statement in SCHEMA {
        sqlx::query(statement).execute(pool).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn creates_all_tables_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("frpcpilot.db");
        let pool = init_pool(&db_path).await.unwrap();
        // 再次初始化不会报错
        apply_schema(&pool).await.unwrap();

        let tables: Vec<String> =
            sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            tables,
            vec![
                "frp_downloads",
                "frpcpilot_migrations",
                "servers",
                "tunnels"
            ]
        );
        pool.close().await;
    }

    #[tokio::test]
    async fn migrates_plaintext_token_and_reopens_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.db");
        let old = SqlitePool::connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true)
                .pragma("secure_delete", "OFF"),
        )
        .await
        .unwrap();
        apply_schema(&old).await.unwrap();
        let legacy_token = "legacy-token-plaintext-fixture";
        let deleted_token = "deleted-token-plaintext-fixture";
        sqlx::query("INSERT INTO servers (name, addr, token) VALUES ('test', 'localhost', ?), ('deleted', 'localhost', ?)")
            .bind(legacy_token)
            .bind(deleted_token)
            .execute(&old)
            .await
            .unwrap();
        sqlx::query("DELETE FROM servers WHERE name = 'deleted'")
            .execute(&old)
            .await
            .unwrap();
        old.close().await;

        let pool = init_pool(&path).await.unwrap();
        let stored: String = sqlx::query_scalar("SELECT token FROM servers")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(stored.starts_with("enc:v1:"));
        assert!(!stored.contains(legacy_token));
        pool.close().await;
        let bytes = std::fs::read(&path).unwrap();
        for token in [legacy_token, deleted_token] {
            assert!(
                !bytes
                    .windows(token.len())
                    .any(|part| part == token.as_bytes())
            );
        }

        let pool = init_pool(&path).await.unwrap();
        let server = sqlx::query_as("SELECT * FROM servers")
            .fetch_one(&pool)
            .await
            .unwrap();
        let server = crate::server_token::decrypt(&pool, server).unwrap();
        assert_eq!(server.token.as_deref(), Some(legacy_token));
    }
}
