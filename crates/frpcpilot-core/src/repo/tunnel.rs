use std::net::IpAddr;

use sqlx::SqlitePool;

use crate::models::{Tunnel, TunnelPayload};

pub const PROXY_TYPES: [&str; 8] = [
    "tcp", "udp", "http", "https", "stcp", "xtcp", "sudp", "tcpmux",
];

pub fn uses_remote_port(kind: &str) -> bool {
    matches!(kind, "tcp" | "udp")
}

pub fn uses_domains(kind: &str) -> bool {
    matches!(kind, "http" | "https" | "tcpmux")
}

pub fn uses_secret(kind: &str) -> bool {
    matches!(kind, "stcp" | "xtcp" | "sudp")
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("{0}")]
    Validation(&'static str),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Tunnel>, sqlx::Error> {
    sqlx::query_as("SELECT * FROM tunnels ORDER BY pinned DESC, sort ASC, id ASC")
        .fetch_all(pool)
        .await
}

pub async fn save(pool: &SqlitePool, payload: &TunnelPayload) -> Result<Tunnel, SaveError> {
    save_on(pool, payload).await
}

pub(crate) async fn save_on<'e>(
    executor: impl sqlx::Executor<'e, Database = sqlx::Sqlite>,
    payload: &TunnelPayload,
) -> Result<Tunnel, SaveError> {
    let name = payload.name.trim();
    let kind = payload.proxy_type.trim();
    let local_ip = payload.local_ip.trim();
    let port_range = 1..=65535;
    if name.is_empty() {
        return Err(SaveError::Validation("tunnel.form.nameRequired"));
    }
    if !PROXY_TYPES.contains(&kind) {
        return Err(SaveError::Validation("tunnel.form.typeRequired"));
    }
    if local_ip.is_empty() {
        return Err(SaveError::Validation("tunnel.form.localIpRequired"));
    }
    if local_ip.parse::<IpAddr>().is_err() && !local_ip.eq_ignore_ascii_case("localhost") {
        return Err(SaveError::Validation("tunnel.form.localIpInvalid"));
    }
    if !port_range.contains(&payload.local_port) {
        return Err(SaveError::Validation("tunnel.form.portRange"));
    }
    let remote_port = if uses_remote_port(kind) {
        let port = payload
            .remote_port
            .ok_or(SaveError::Validation("tunnel.form.remotePortRequired"))?;
        if !port_range.contains(&port) {
            return Err(SaveError::Validation("tunnel.form.portRange"));
        }
        Some(port)
    } else {
        None
    };
    let health = non_empty(&payload.health_check_type);
    if health.is_some_and(|value| !matches!(value, "tcp" | "http")) {
        return Err(SaveError::Validation("tunnel.healthCheckType"));
    }
    let proxy_protocol = non_empty(&payload.proxy_protocol_version);
    if proxy_protocol.is_some_and(|value| !matches!(value, "v1" | "v2")) {
        return Err(SaveError::Validation("tunnel.proxyProtocolVersion"));
    }
    let group = non_empty(&payload.load_balancer_group);
    let active_health = health.is_some();
    let sql = if payload.id.is_some() {
        "UPDATE tunnels SET name=?1, proxy_type=?2, local_ip=?3, local_port=?4, remote_port=?5,
         custom_domains=?6, subdomain=?7, locations=?8, secret_key=?9, use_encryption=?10,
         use_compression=?11, bandwidth_limit=?12, proxy_protocol_version=?13, health_check_type=?14,
         health_check_timeout=?15, health_check_max_failed=?16, health_check_interval=?17,
         health_check_path=?18, load_balancer_group=?19, load_balancer_group_key=?20, remark=?21,
         sort=?22, pinned=?23, enabled=?24, updated_at=datetime('now', 'localtime') WHERE id=?25 RETURNING *"
    } else {
        "INSERT INTO tunnels (name, proxy_type, local_ip, local_port, remote_port, custom_domains,
         subdomain, locations, secret_key, use_encryption, use_compression, bandwidth_limit,
         proxy_protocol_version, health_check_type, health_check_timeout, health_check_max_failed,
         health_check_interval, health_check_path, load_balancer_group, load_balancer_group_key,
         remark, sort, pinned, enabled) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,
         ?15,?16,?17,?18,?19,?20,?21,?22,?23,?24) RETURNING *"
    };
    let mut query = sqlx::query_as(sql)
        .bind(name)
        .bind(kind)
        .bind(local_ip)
        .bind(payload.local_port)
        .bind(remote_port)
        .bind(non_empty(&payload.custom_domains).filter(|_| uses_domains(kind)))
        .bind(non_empty(&payload.subdomain).filter(|_| uses_domains(kind)))
        .bind(non_empty(&payload.locations).filter(|_| kind == "http"))
        .bind(non_empty(&payload.secret_key).filter(|_| uses_secret(kind)))
        .bind(payload.use_encryption)
        .bind(payload.use_compression)
        .bind(non_empty(&payload.bandwidth_limit))
        .bind(proxy_protocol)
        .bind(health)
        .bind(payload.health_check_timeout.filter(|_| active_health))
        .bind(payload.health_check_max_failed.filter(|_| active_health))
        .bind(payload.health_check_interval.filter(|_| active_health))
        .bind(non_empty(&payload.health_check_path).filter(|_| health == Some("http")))
        .bind(group)
        .bind(non_empty(&payload.load_balancer_group_key).filter(|_| group.is_some()))
        .bind(non_empty(&payload.remark))
        .bind(payload.sort)
        .bind(payload.pinned)
        .bind(payload.enabled);
    if let Some(id) = payload.id {
        query = query.bind(id);
    }
    Ok(query.fetch_one(executor).await?)
}

pub async fn delete(pool: &SqlitePool, id: i64) -> Result<(), sqlx::Error> {
    sqlx::query_scalar::<_, i64>("DELETE FROM tunnels WHERE id = ? RETURNING id")
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(())
}

pub async fn set_enabled(pool: &SqlitePool, id: i64, enabled: bool) -> Result<Tunnel, sqlx::Error> {
    sqlx::query_as("UPDATE tunnels SET enabled = ?, updated_at = datetime('now', 'localtime') WHERE id = ? RETURNING *")
        .bind(enabled)
        .bind(id)
        .fetch_one(pool)
        .await
}

pub async fn set_pinned(pool: &SqlitePool, id: i64, pinned: bool) -> Result<Tunnel, sqlx::Error> {
    sqlx::query_as("UPDATE tunnels SET pinned = ?, updated_at = datetime('now', 'localtime') WHERE id = ? RETURNING *")
        .bind(pinned)
        .bind(id)
        .fetch_one(pool)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn saves_type_specific_fields_and_keeps_enables_independent() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::init_pool(&dir.path().join("test.db"))
            .await
            .unwrap();
        let mut payload = TunnelPayload {
            id: None,
            name: "Example web".into(),
            proxy_type: "http".into(),
            local_ip: "::1".into(),
            local_port: 8080,
            remote_port: Some(6000),
            custom_domains: Some(" example.test ".into()),
            subdomain: Some("demo".into()),
            locations: Some("/status, /docs".into()),
            secret_key: Some("hidden".into()),
            use_encryption: true,
            use_compression: true,
            bandwidth_limit: Some("1MB".into()),
            proxy_protocol_version: Some("v2".into()),
            health_check_type: Some("http".into()),
            health_check_timeout: Some(3),
            health_check_max_failed: Some(2),
            health_check_interval: Some(10),
            health_check_path: Some("/status".into()),
            load_balancer_group: Some("demo".into()),
            load_balancer_group_key: Some("group-key".into()),
            remark: Some("note".into()),
            sort: 10,
            pinned: false,
            enabled: true,
        };
        let web = save(&pool, &payload).await.unwrap();
        assert_eq!(web.custom_domains.as_deref(), Some("example.test"));
        assert_eq!(web.health_check_path.as_deref(), Some("/status"));
        assert_eq!(web.load_balancer_group_key.as_deref(), Some("group-key"));
        assert_eq!(web.secret_key, None);
        assert_eq!(web.remote_port, None);

        payload.name = "TCP example".into();
        payload.proxy_type = "tcp".into();
        payload.remote_port = None;
        assert!(matches!(
            save(&pool, &payload).await,
            Err(SaveError::Validation("tunnel.form.remotePortRequired"))
        ));
        payload.remote_port = Some(65536);
        assert!(matches!(
            save(&pool, &payload).await,
            Err(SaveError::Validation("tunnel.form.portRange"))
        ));
        payload.remote_port = Some(6000);
        payload.health_check_type = Some("tcp".into());
        let tcp = save(&pool, &payload).await.unwrap();
        assert!(tcp.enabled && web.enabled);
        assert_eq!(tcp.custom_domains, None);
        assert_eq!(tcp.health_check_path, None);
        assert_eq!(tcp.health_check_timeout, Some(3));
        set_pinned(&pool, tcp.id, true).await.unwrap();
        set_enabled(&pool, web.id, false).await.unwrap();
        let list = list(&pool).await.unwrap();
        assert_eq!(
            list.iter()
                .map(|item| (item.id, item.enabled))
                .collect::<Vec<_>>(),
            [(tcp.id, true), (web.id, false)]
        );

        payload.id = Some(web.id);
        payload.proxy_type = "stcp".into();
        let edited = save(&pool, &payload).await.unwrap();
        assert_eq!(edited.id, web.id);
        assert_eq!(edited.remote_port, None);
        assert_eq!(edited.secret_key.as_deref(), Some("hidden"));
        delete(&pool, web.id).await.unwrap();
        assert!(matches!(
            delete(&pool, web.id).await,
            Err(sqlx::Error::RowNotFound)
        ));
    }
}
