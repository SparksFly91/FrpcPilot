use sqlx::SqlitePool;

use crate::models::{Tunnel, TunnelPayload};
use crate::services::error::OperationError;

const SELECT_ALL: &str = "SELECT id, name, proxy_type, local_ip, local_port, remote_port, custom_domains, subdomain, locations, secret_key, use_encryption, use_compression, bandwidth_limit, proxy_protocol_version, health_check_type, health_check_timeout, health_check_max_failed, health_check_interval, health_check_path, load_balancer_group, load_balancer_group_key, remark, sort, pinned, enabled, created_at, updated_at FROM tunnels ORDER BY pinned DESC, sort ASC, id ASC";
const SELECT_BY_ID: &str = "SELECT id, name, proxy_type, local_ip, local_port, remote_port, custom_domains, subdomain, locations, secret_key, use_encryption, use_compression, bandwidth_limit, proxy_protocol_version, health_check_type, health_check_timeout, health_check_max_failed, health_check_interval, health_check_path, load_balancer_group, load_balancer_group_key, remark, sort, pinned, enabled, created_at, updated_at FROM tunnels WHERE id = ?";
const PROXY_TYPES: [&str; 8] = [
    "tcp", "udp", "http", "https", "stcp", "xtcp", "sudp", "tcpmux",
];
const PROXY_PROTOCOL_VERSIONS: [&str; 2] = ["v1", "v2"];
const HEALTH_CHECK_TYPES: [&str; 2] = ["tcp", "http"];

pub async fn list(pool: &SqlitePool) -> Result<Vec<Tunnel>, sqlx::Error> {
    sqlx::query_as::<_, Tunnel>(SELECT_ALL)
        .fetch_all(pool)
        .await
}

pub async fn find(pool: &SqlitePool, id: i64) -> Result<Option<Tunnel>, sqlx::Error> {
    sqlx::query_as::<_, Tunnel>(SELECT_BY_ID)
        .bind(id)
        .fetch_optional(pool)
        .await
}

pub async fn create(pool: &SqlitePool, payload: &TunnelPayload) -> Result<Tunnel, OperationError> {
    validate(payload)?;

    let result = sqlx::query(
        "INSERT INTO tunnels (name, proxy_type, local_ip, local_port, remote_port, custom_domains, \
         subdomain, locations, secret_key, use_encryption, use_compression, bandwidth_limit, \
         proxy_protocol_version, health_check_type, health_check_timeout, health_check_max_failed, \
         health_check_interval, health_check_path, load_balancer_group, load_balancer_group_key, \
         remark, sort, pinned, enabled) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(payload.name.trim())
    .bind(normalize_proxy_type(&payload.proxy_type))
    .bind(payload.local_ip.trim())
    .bind(payload.local_port)
    .bind(payload.remote_port)
    .bind(clean(&payload.custom_domains))
    .bind(clean(&payload.subdomain))
    .bind(clean(&payload.locations))
    .bind(clean(&payload.secret_key))
    .bind(payload.use_encryption)
    .bind(payload.use_compression)
    .bind(clean(&payload.bandwidth_limit))
    .bind(normalize_choice(
        &payload.proxy_protocol_version,
        &PROXY_PROTOCOL_VERSIONS,
    ))
    .bind(normalize_choice(
        &payload.health_check_type,
        &HEALTH_CHECK_TYPES,
    ))
    .bind(positive(payload.health_check_timeout))
    .bind(positive(payload.health_check_max_failed))
    .bind(positive(payload.health_check_interval))
    .bind(clean(&payload.health_check_path))
    .bind(clean(&payload.load_balancer_group))
    .bind(clean(&payload.load_balancer_group_key))
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .execute(pool)
    .await?;

    find(pool, result.last_insert_rowid())
        .await?
        .ok_or(OperationError::NotFound)
}

pub async fn update(pool: &SqlitePool, payload: &TunnelPayload) -> Result<Tunnel, OperationError> {
    let id = payload
        .id
        .ok_or_else(|| OperationError::InvalidInput("缺少隧道 ID".into()))?;
    validate(payload)?;

    let result = sqlx::query(
        "UPDATE tunnels SET name = ?, proxy_type = ?, local_ip = ?, local_port = ?, remote_port = ?, \
         custom_domains = ?, subdomain = ?, locations = ?, secret_key = ?, use_encryption = ?, \
         use_compression = ?, bandwidth_limit = ?, proxy_protocol_version = ?, health_check_type = ?, \
         health_check_timeout = ?, health_check_max_failed = ?, health_check_interval = ?, \
         health_check_path = ?, load_balancer_group = ?, load_balancer_group_key = ?, remark = ?, \
         sort = ?, pinned = ?, enabled = ?, updated_at = datetime('now', 'localtime') \
         WHERE id = ?",
    )
    .bind(payload.name.trim())
    .bind(normalize_proxy_type(&payload.proxy_type))
    .bind(payload.local_ip.trim())
    .bind(payload.local_port)
    .bind(payload.remote_port)
    .bind(clean(&payload.custom_domains))
    .bind(clean(&payload.subdomain))
    .bind(clean(&payload.locations))
    .bind(clean(&payload.secret_key))
    .bind(payload.use_encryption)
    .bind(payload.use_compression)
    .bind(clean(&payload.bandwidth_limit))
    .bind(normalize_choice(
        &payload.proxy_protocol_version,
        &PROXY_PROTOCOL_VERSIONS,
    ))
    .bind(normalize_choice(
        &payload.health_check_type,
        &HEALTH_CHECK_TYPES,
    ))
    .bind(positive(payload.health_check_timeout))
    .bind(positive(payload.health_check_max_failed))
    .bind(positive(payload.health_check_interval))
    .bind(clean(&payload.health_check_path))
    .bind(clean(&payload.load_balancer_group))
    .bind(clean(&payload.load_balancer_group_key))
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .bind(id)
    .execute(pool)
    .await?;

    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), OperationError> {
    let result = sqlx::query("DELETE FROM tunnels WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    Ok(())
}

pub async fn set_enabled(
    pool: &SqlitePool,
    id: i64,
    enabled: bool,
) -> Result<Tunnel, OperationError> {
    let result = sqlx::query(
        "UPDATE tunnels SET enabled = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(enabled)
    .bind(id)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

pub async fn set_pinned(
    pool: &SqlitePool,
    id: i64,
    pinned: bool,
) -> Result<Tunnel, OperationError> {
    let result = sqlx::query(
        "UPDATE tunnels SET pinned = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(pinned)
    .bind(id)
    .execute(pool)
    .await?;
    if result.rows_affected() == 0 {
        return Err(OperationError::NotFound);
    }
    find(pool, id).await?.ok_or(OperationError::NotFound)
}

fn validate(payload: &TunnelPayload) -> Result<(), OperationError> {
    if payload.name.trim().is_empty() {
        return Err(OperationError::InvalidInput("隧道名称不能为空".into()));
    }
    if payload.local_ip.trim().is_empty() {
        return Err(OperationError::InvalidInput("本地 IP 不能为空".into()));
    }
    if !(1..=65535).contains(&payload.local_port) {
        return Err(OperationError::InvalidInput(
            "本地端口必须在 1 - 65535 之间".into(),
        ));
    }
    if payload
        .remote_port
        .is_some_and(|port| !(1..=65535).contains(&port))
    {
        return Err(OperationError::InvalidInput(
            "远程端口必须在 1 - 65535 之间".into(),
        ));
    }
    Ok(())
}

fn normalize_proxy_type(raw: &str) -> String {
    let value = raw.trim().to_ascii_lowercase();
    if PROXY_TYPES.contains(&value.as_str()) {
        value
    } else {
        "tcp".into()
    }
}

fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn normalize_choice(value: &Option<String>, allowed: &[&str]) -> Option<String> {
    clean(value)
        .map(|value| value.to_ascii_lowercase())
        .filter(|value| allowed.contains(&value.as_str()))
}

fn positive(value: Option<i32>) -> Option<i32> {
    value.filter(|value| *value > 0)
}
