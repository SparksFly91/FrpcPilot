use sqlx::SqlitePool;
use tauri::State;
use tauri_helper::auto_collect_command;

use crate::models::{ApiResponse, Server, ServerPayload, ServerTestResult};
use crate::services::server_probe::ServerProbe;
use crate::services::storage::StoragePaths;
use frpcpilot_core::services::{error::OperationError, servers};

fn response<T>(result: Result<T, OperationError>, missing_message: &str) -> ApiResponse<T> {
    match result {
        Ok(value) => ApiResponse::success(value),
        Err(OperationError::InvalidInput(message)) => ApiResponse::error(400, &message),
        Err(OperationError::NotFound) => ApiResponse::error(404, missing_message),
        Err(OperationError::Database(error)) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 获取服务器列表
#[tauri::command]
#[auto_collect_command]
pub async fn get_server_list(
    state: State<'_, SqlitePool>,
) -> Result<ApiResponse<Vec<Server>>, String> {
    Ok(match servers::list(&state).await {
        Ok(list) => ApiResponse::success(list),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    })
}

/// 使用独立 frpc 登录探测，不改变正式运行器或服务器启用状态。
#[tauri::command]
#[auto_collect_command]
pub async fn test_server(
    state: State<'_, SqlitePool>,
    paths: State<'_, StoragePaths>,
    probe: State<'_, ServerProbe>,
    id: i64,
    download_id: Option<i64>,
) -> Result<ApiResponse<ServerTestResult>, String> {
    let server = match servers::find(&state, id).await {
        Ok(Some(server)) => server,
        Ok(None) => return Ok(ApiResponse::error(404, "服务器不存在")),
        Err(error) => return Err(error.to_string()),
    };

    let client = frpcpilot_core::services::frp::probe_client(&state, download_id).await?;
    let result = probe.test(server, client, paths.run()).await?;
    Ok(ApiResponse::success(result))
}

/// 新增服务器
#[tauri::command]
#[auto_collect_command]
pub async fn create_server(
    state: State<'_, SqlitePool>,
    payload: ServerPayload,
) -> Result<ApiResponse<Server>, String> {
    Ok(response(
        servers::create(&state, &payload).await,
        "服务器不存在",
    ))
}

/// 编辑服务器
#[tauri::command]
#[auto_collect_command]
pub async fn update_server(
    state: State<'_, SqlitePool>,
    payload: ServerPayload,
) -> Result<ApiResponse<Server>, String> {
    Ok(response(
        servers::update(&state, &payload).await,
        "服务器不存在",
    ))
}

/// 删除服务器
#[tauri::command]
#[auto_collect_command]
pub async fn delete_server(
    state: State<'_, SqlitePool>,
    id: i64,
) -> Result<ApiResponse<()>, String> {
    Ok(match servers::delete(&state, id).await {
        Ok(()) => ApiResponse::success_empty(),
        Err(error) => response(Err(error), "服务器不存在"),
    })
}

/// 启用 / 禁用服务器（启用时自动关闭其它服务器）
#[tauri::command]
#[auto_collect_command]
pub async fn set_server_enabled(
    state: State<'_, SqlitePool>,
    id: i64,
    enabled: bool,
) -> Result<ApiResponse<Server>, String> {
    Ok(response(
        servers::set_enabled(&state, id, enabled).await,
        "服务器不存在",
    ))
}

/// 置顶 / 取消置顶服务器
#[tauri::command]
#[auto_collect_command]
pub async fn set_server_pinned(
    state: State<'_, SqlitePool>,
    id: i64,
    pinned: bool,
) -> Result<ApiResponse<Server>, String> {
    Ok(response(
        servers::set_pinned(&state, id, pinned).await,
        "服务器不存在",
    ))
}
