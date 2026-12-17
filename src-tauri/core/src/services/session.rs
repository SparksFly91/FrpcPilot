use std::path::Path;

use sqlx::SqlitePool;

use crate::models::{FrpDownload, Server, Tunnel};
use crate::services::config::generate_frpc_config;

pub struct FrpcSession {
    pub binary_path: String,
    pub version: String,
    pub config: String,
}

pub enum FrpcSessionError {
    DownloadNotFound,
    ClientMissing,
    BinaryMissing(String),
    ServerMissing,
    TunnelsMissing,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for FrpcSessionError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

pub async fn prepare(pool: &SqlitePool, download_id: i64) -> Result<FrpcSession, FrpcSessionError> {
    let download = sqlx::query_as::<_, FrpDownload>(
        "SELECT id, version, os, arch, platform, file_name, archive_path, frpc_path, frps_path, file_size, source, created_at, updated_at \
         FROM frp_downloads WHERE id = ?",
    )
    .bind(download_id)
    .fetch_optional(pool)
    .await?
    .ok_or(FrpcSessionError::DownloadNotFound)?;

    let binary_path = download
        .frpc_path
        .filter(|path| !path.trim().is_empty())
        .ok_or(FrpcSessionError::ClientMissing)?;
    if !Path::new(&binary_path).is_file() {
        return Err(FrpcSessionError::BinaryMissing(binary_path));
    }

    let server = sqlx::query_as::<_, Server>(
        "SELECT id, name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled, created_at, updated_at \
         FROM servers WHERE enabled = 1 ORDER BY pinned DESC, sort ASC, id ASC LIMIT 1",
    )
    .fetch_optional(pool)
    .await?
    .ok_or(FrpcSessionError::ServerMissing)?;

    let tunnels = sqlx::query_as::<_, Tunnel>(
        "SELECT id, name, proxy_type, local_ip, local_port, remote_port, custom_domains, subdomain, locations, secret_key, use_encryption, use_compression, bandwidth_limit, proxy_protocol_version, health_check_type, health_check_timeout, health_check_max_failed, health_check_interval, health_check_path, load_balancer_group, load_balancer_group_key, remark, sort, pinned, enabled, created_at, updated_at \
         FROM tunnels WHERE enabled = 1 ORDER BY pinned DESC, sort ASC, id ASC",
    )
    .fetch_all(pool)
    .await?;
    if tunnels.is_empty() {
        return Err(FrpcSessionError::TunnelsMissing);
    }

    Ok(FrpcSession {
        binary_path,
        version: download.version,
        config: generate_frpc_config(&server, &tunnels),
    })
}
