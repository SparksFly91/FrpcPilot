//! 服务器管理业务逻辑（迁移自 v1 `commands/server.rs`）。
//!
//! 校验文案、SQL 语义、状态码与启用互斥规则与 v1 保持一致；
//! 函数返回 `ApiResponse`，由 UI 统一解包并提示。

use sqlx::SqlitePool;

use super::current_platform;
use crate::models::{ApiResponse, Server, ServerPayload, ServerTestResult};
use crate::probe::{ProbeClient, ServerProbe};

/// 允许的传输协议（对应 transport.protocol）
pub(crate) const PROTOCOLS: [&str; 4] = ["tcp", "kcp", "quic", "websocket"];

/// 校验提交数据，返回错误信息（None 表示通过）
fn validate(payload: &ServerPayload) -> Option<String> {
    if payload.name.trim().is_empty() {
        return Some("服务器名称不能为空".to_string());
    }
    if payload.addr.trim().is_empty() {
        return Some("服务器地址不能为空".to_string());
    }
    if payload.port < 1 || payload.port > 65535 {
        return Some("端口号必须在 1 - 65535 之间".to_string());
    }
    None
}

/// 归一化协议，非法值回退为 tcp
fn normalize_protocol(raw: &str) -> String {
    let value = raw.trim().to_ascii_lowercase();
    if PROTOCOLS.contains(&value.as_str()) {
        value
    } else {
        "tcp".to_string()
    }
}

/// 空字符串转 None，避免写入无意义的空串
fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

async fn fetch_all(pool: &SqlitePool) -> Result<Vec<Server>, sqlx::Error> {
    sqlx::query_as::<_, Server>(concat!(
        "SELECT ",
        "id, name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled, created_at, updated_at",
        " FROM servers ORDER BY pinned DESC, sort ASC, id ASC"
    ))
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|server| crate::server_token::decrypt(pool, server))
    .collect()
}

async fn fetch_by_id(pool: &SqlitePool, id: i64) -> Result<Server, sqlx::Error> {
    let server = sqlx::query_as::<_, Server>(concat!(
        "SELECT ",
        "id, name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled, created_at, updated_at",
        " FROM servers WHERE id = ?"
    ))
        .bind(id)
    .fetch_one(pool)
    .await?;
    crate::server_token::decrypt(pool, server)
}

/// 取消其它服务器的启用状态（启用互斥）
async fn disable_others<'e, E>(executor: E, id: i64) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query(
        "UPDATE servers SET enabled = 0, updated_at = datetime('now', 'localtime') WHERE enabled = 1 AND id <> ?",
    )
    .bind(id)
    .execute(executor)
    .await?;
    Ok(())
}

/// 获取服务器列表
pub async fn get_server_list(pool: &SqlitePool) -> ApiResponse<Vec<Server>> {
    match fetch_all(pool).await {
        Ok(list) => ApiResponse::success(list),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 新增服务器
pub async fn create_server(pool: &SqlitePool, payload: &ServerPayload) -> ApiResponse<Server> {
    if let Some(msg) = validate(payload) {
        return ApiResponse::error(400, &msg);
    }
    match insert_server(pool, payload).await {
        Ok(server) => ApiResponse::success(server),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

async fn insert_server(pool: &SqlitePool, payload: &ServerPayload) -> Result<Server, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let id = insert_server_row(pool, &mut tx, payload).await?;
    tx.commit().await?;
    fetch_by_id(pool, id).await
}

pub(crate) async fn insert_server_row(
    pool: &SqlitePool,
    connection: &mut sqlx::SqliteConnection,
    payload: &ServerPayload,
) -> Result<i64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO servers (name, addr, port, token, protocol, tls_enable, remark, sort, pinned, enabled) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(payload.name.trim())
    .bind(payload.addr.trim())
    .bind(payload.port)
    .bind(crate::server_token::encrypt(pool, clean(&payload.token))?)
    .bind(normalize_protocol(&payload.protocol))
    .bind(payload.tls_enable)
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .execute(&mut *connection)
    .await?;

    let id = result.last_insert_rowid();

    // 若新增时启用了该服务器，则关闭其它服务器的启用状态
    if payload.enabled {
        disable_others(connection, id).await?;
    }

    Ok(id)
}

/// 编辑服务器
pub async fn update_server(pool: &SqlitePool, payload: &ServerPayload) -> ApiResponse<Server> {
    let Some(id) = payload.id else {
        return ApiResponse::error(400, "缺少服务器 ID");
    };
    if let Some(msg) = validate(payload) {
        return ApiResponse::error(400, &msg);
    }
    match update_server_row(pool, id, payload).await {
        Ok(Some(server)) => ApiResponse::success(server),
        Ok(None) => ApiResponse::error(404, "服务器不存在"),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

async fn update_server_row(
    pool: &SqlitePool,
    id: i64,
    payload: &ServerPayload,
) -> Result<Option<Server>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let result = sqlx::query(
        "UPDATE servers SET name = ?, addr = ?, port = ?, token = ?, protocol = ?, tls_enable = ?, \
         remark = ?, sort = ?, pinned = ?, enabled = ?, updated_at = datetime('now', 'localtime') \
         WHERE id = ?",
    )
    .bind(payload.name.trim())
    .bind(payload.addr.trim())
    .bind(payload.port)
    .bind(crate::server_token::encrypt(pool, clean(&payload.token))?)
    .bind(normalize_protocol(&payload.protocol))
    .bind(payload.tls_enable)
    .bind(clean(&payload.remark))
    .bind(payload.sort)
    .bind(payload.pinned)
    .bind(payload.enabled)
    .bind(id)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(None);
    }

    // 若编辑时启用了该服务器，则关闭其它服务器的启用状态
    if payload.enabled {
        disable_others(&mut *tx, id).await?;
    }

    tx.commit().await?;
    Ok(Some(fetch_by_id(pool, id).await?))
}

/// 删除服务器
pub async fn delete_server(pool: &SqlitePool, id: i64) -> ApiResponse<()> {
    match sqlx::query("DELETE FROM servers WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
    {
        Ok(result) if result.rows_affected() == 0 => ApiResponse::error(404, "服务器不存在"),
        Ok(_) => ApiResponse::success_empty(),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 启用 / 禁用服务器（启用时自动关闭其它服务器）
pub async fn set_server_enabled(pool: &SqlitePool, id: i64, enabled: bool) -> ApiResponse<Server> {
    match toggle_enabled(pool, id, enabled).await {
        Ok(Some(server)) => ApiResponse::success(server),
        Ok(None) => ApiResponse::error(404, "服务器不存在"),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

async fn toggle_enabled(
    pool: &SqlitePool,
    id: i64,
    enabled: bool,
) -> Result<Option<Server>, sqlx::Error> {
    let mut tx = pool.begin().await?;

    let result = sqlx::query(
        "UPDATE servers SET enabled = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(enabled)
    .bind(id)
    .execute(&mut *tx)
    .await?;

    if result.rows_affected() == 0 {
        tx.rollback().await?;
        return Ok(None);
    }

    if enabled {
        disable_others(&mut *tx, id).await?;
    }

    tx.commit().await?;
    Ok(Some(fetch_by_id(pool, id).await?))
}

/// 置顶 / 取消置顶服务器
pub async fn set_server_pinned(pool: &SqlitePool, id: i64, pinned: bool) -> ApiResponse<Server> {
    match sqlx::query(
        "UPDATE servers SET pinned = ?, updated_at = datetime('now', 'localtime') WHERE id = ?",
    )
    .bind(pinned)
    .bind(id)
    .execute(pool)
    .await
    {
        Ok(result) if result.rows_affected() == 0 => ApiResponse::error(404, "服务器不存在"),
        Ok(_) => match fetch_by_id(pool, id).await {
            Ok(server) => ApiResponse::success(server),
            Err(error) => ApiResponse::error(500, &error.to_string()),
        },
        Err(error) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 使用独立 frpc 登录探测，不改变正式运行器或服务器启用状态。
pub async fn test_server(
    pool: &SqlitePool,
    probe: &ServerProbe,
    paths: crate::StoragePaths,
    id: i64,
    download_id: Option<i64>,
) -> ApiResponse<ServerTestResult> {
    let server = match fetch_by_id(pool, id).await {
        Ok(server) => server,
        Err(sqlx::Error::RowNotFound) => return ApiResponse::error(404, "服务器不存在"),
        Err(error) => return ApiResponse::error(500, &error.to_string()),
    };
    let (os, arch) = current_platform();
    let clients = match sqlx::query_as::<_, (String, Option<String>, String, String)>(
        "SELECT version, frpc_path, os, arch FROM frp_downloads \
         WHERE (? IS NULL OR id = ?) ORDER BY created_at DESC, id DESC",
    )
    .bind(download_id)
    .bind(download_id)
    .fetch_all(pool)
    .await
    {
        Ok(clients) => clients,
        Err(error) => return ApiResponse::error(500, &error.to_string()),
    };
    let client = clients
        .into_iter()
        .find_map(|(version, path, client_os, client_arch)| {
            let path = path.filter(|path| !path.trim().is_empty())?;
            let path = paths.resolve_path(&path)?;
            (client_os == os && client_arch == arch && path.is_file()).then(|| ProbeClient {
                version,
                path: path.to_string_lossy().into_owned(),
            })
        });
    match probe.test(server, client, paths.run()).await {
        Ok(result) => ApiResponse::success(result),
        Err(error) => ApiResponse::error(500, &error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_pool;
    use crate::models::{ProbeAuth, ProbeConnection, ProbeReason, ProbeTcp};
    use sqlx::SqlitePool;

    fn payload(name: &str, addr: &str, port: i32) -> ServerPayload {
        ServerPayload {
            id: None,
            name: name.into(),
            addr: addr.into(),
            port,
            token: None,
            protocol: "tcp".into(),
            tls_enable: false,
            remark: None,
            sort: 0,
            pinned: false,
            enabled: false,
        }
    }

    async fn test_pool() -> (SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let pool = init_pool(&dir.path().join("test.db")).await.unwrap();
        (pool, dir)
    }

    #[tokio::test]
    async fn validates_payload_and_normalizes_fields() {
        let (pool, _dir) = test_pool().await;

        let mut empty_name = payload("  ", "127.0.0.1", 7000);
        let resp = create_server(&pool, &empty_name).await;
        assert!(!resp.success);
        assert_eq!(resp.code, 400);
        assert_eq!(resp.msg, "服务器名称不能为空");

        empty_name.name = "srv".into();
        empty_name.addr = " ".into();
        let resp = create_server(&pool, &empty_name).await;
        assert_eq!(resp.code, 400);
        assert_eq!(resp.msg, "服务器地址不能为空");

        empty_name.addr = "127.0.0.1".into();
        empty_name.port = 0;
        let resp = create_server(&pool, &empty_name).await;
        assert_eq!(resp.code, 400);
        assert_eq!(resp.msg, "端口号必须在 1 - 65535 之间");

        empty_name.port = 65536;
        assert_eq!(create_server(&pool, &empty_name).await.code, 400);

        let mut ok = payload("  my server  ", "  frp.example.com  ", 7000);
        ok.token = Some(" secret ".into());
        ok.protocol = " QUIC ".into();
        ok.remark = Some(" note ".into());
        let resp = create_server(&pool, &ok).await;
        assert!(resp.success, "{}", resp.msg);
        let server = resp.data.unwrap();
        assert_eq!(server.name, "my server");
        assert_eq!(server.addr, "frp.example.com");
        assert_eq!(server.token.as_deref(), Some("secret"));
        assert_eq!(server.protocol, "quic");
        assert_eq!(server.remark.as_deref(), Some("note"));
        let stored: String = sqlx::query_scalar("SELECT token FROM servers WHERE id = ?")
            .bind(server.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(stored.starts_with("enc:v1:"));
        assert_ne!(stored, "secret");

        // 非法协议回退为 tcp；空字符串清洗为 None
        let mut fallback = payload("fallback", "host", 7000);
        fallback.protocol = "ftp".into();
        fallback.token = Some("   ".into());
        fallback.remark = Some("".into());
        let server = create_server(&pool, &fallback).await.data.unwrap();
        assert_eq!(server.protocol, "tcp");
        assert_eq!(server.token, None);
        assert_eq!(server.remark, None);
    }

    #[tokio::test]
    async fn lists_in_pinned_then_sort_then_id_order() {
        let (pool, _dir) = test_pool().await;
        for (name, pinned, sort) in [
            ("b", false, 2),
            ("a", false, 1),
            ("pinned-old", true, 5),
            ("pinned-new", true, 5),
        ] {
            let mut data = payload(name, "host", 7000);
            data.pinned = pinned;
            data.sort = sort;
            assert!(create_server(&pool, &data).await.success);
        }
        let list = get_server_list(&pool).await.data.unwrap();
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["pinned-old", "pinned-new", "a", "b"]);
    }

    #[tokio::test]
    async fn enabled_is_mutually_exclusive_on_create_update_and_toggle() {
        let (pool, _dir) = test_pool().await;
        let mut first = payload("first", "host", 7000);
        first.enabled = true;
        let first = create_server(&pool, &first).await.data.unwrap();
        assert!(first.enabled);

        let mut second = payload("second", "host", 7001);
        second.enabled = true;
        let second = create_server(&pool, &second).await.data.unwrap();
        assert!(second.enabled);

        let list = get_server_list(&pool).await.data.unwrap();
        assert!(!list.iter().find(|s| s.id == first.id).unwrap().enabled);
        assert!(list.iter().find(|s| s.id == second.id).unwrap().enabled);

        // 编辑启用 first 会关闭 second
        let mut edit = payload("first-edit", "host2", 7002);
        edit.id = Some(first.id);
        edit.enabled = true;
        let updated = update_server(&pool, &edit).await.data.unwrap();
        assert!(updated.enabled);
        let list = get_server_list(&pool).await.data.unwrap();
        assert!(list.iter().find(|s| s.id == first.id).unwrap().enabled);
        assert!(!list.iter().find(|s| s.id == second.id).unwrap().enabled);

        // 单独启用 second
        let toggled = set_server_enabled(&pool, second.id, true)
            .await
            .data
            .unwrap();
        assert!(toggled.enabled);
        let list = get_server_list(&pool).await.data.unwrap();
        assert!(!list.iter().find(|s| s.id == first.id).unwrap().enabled);
        assert!(list.iter().find(|s| s.id == second.id).unwrap().enabled);

        // 禁用不改变其它
        let disabled = set_server_enabled(&pool, first.id, false)
            .await
            .data
            .unwrap();
        assert!(!disabled.enabled);
        let list = get_server_list(&pool).await.data.unwrap();
        assert!(list.iter().find(|s| s.id == second.id).unwrap().enabled);
    }

    #[tokio::test]
    async fn pinned_update_and_missing_records() {
        let (pool, _dir) = test_pool().await;
        let id = create_server(&pool, &payload("srv", "host", 7000))
            .await
            .data
            .unwrap()
            .id;

        let pinned = set_server_pinned(&pool, id, true).await.data.unwrap();
        assert!(pinned.pinned);
        let unpinned = set_server_pinned(&pool, id, false).await.data.unwrap();
        assert!(!unpinned.pinned);

        let missing = update_server(
            &pool,
            &ServerPayload {
                id: Some(9999),
                ..payload("missing", "host", 7000)
            },
        )
        .await;
        assert_eq!(missing.code, 404);
        assert_eq!(missing.msg, "服务器不存在");

        let no_id = update_server(&pool, &payload("no-id", "host", 7000)).await;
        assert_eq!(no_id.code, 400);
        assert_eq!(no_id.msg, "缺少服务器 ID");

        assert_eq!(delete_server(&pool, 9999).await.code, 404);
        assert_eq!(set_server_enabled(&pool, 9999, true).await.code, 404);
        assert_eq!(set_server_pinned(&pool, 9999, true).await.code, 404);

        let ok = delete_server(&pool, id).await;
        assert!(ok.success);
        assert!(get_server_list(&pool).await.data.unwrap().is_empty());
    }

    #[tokio::test]
    async fn test_server_reports_missing_server_and_client_unavailable() {
        let (pool, dir) = test_pool().await;
        let probe = ServerProbe::default();
        let paths = crate::StoragePaths::from_root(dir.path());
        let resp = test_server(&pool, &probe, paths.clone(), 999, None).await;
        assert_eq!(resp.code, 404);
        assert_eq!(resp.msg, "服务器不存在");

        let mut data = payload("srv", "127.0.0.1", 7000);
        data.protocol = "quic".into();
        let id = create_server(&pool, &data).await.data.unwrap().id;
        let resp = test_server(&pool, &probe, paths, id, None).await;
        assert!(resp.success, "{}", resp.msg);
        let result = resp.data.unwrap();
        assert_eq!(result.server_id, id);
        assert_eq!(result.client_version, None);
        assert_eq!(result.tcp_probe, ProbeTcp::Skipped);
        assert_eq!(result.connection, ProbeConnection::Unknown);
        assert_eq!(result.auth, ProbeAuth::NotVerified);
        assert_eq!(result.reason, ProbeReason::ClientUnavailable);
        probe.shutdown();
    }
}
