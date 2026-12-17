use sqlx::SqlitePool;
use tauri::State;
use tauri_helper::auto_collect_command;

use crate::models::{ApiResponse, Tunnel, TunnelPayload};
use frpcpilot_core::services::{error::OperationError, tunnels};

fn response<T>(result: Result<T, OperationError>, missing_message: &str) -> ApiResponse<T> {
    match result {
        Ok(value) => ApiResponse::success(value),
        Err(OperationError::InvalidInput(message)) => ApiResponse::error(400, &message),
        Err(OperationError::NotFound) => ApiResponse::error(404, missing_message),
        Err(OperationError::Database(error)) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 获取隧道列表
#[tauri::command]
#[auto_collect_command]
pub async fn get_tunnel_list(
    state: State<'_, SqlitePool>,
) -> Result<ApiResponse<Vec<Tunnel>>, String> {
    Ok(match tunnels::list(&state).await {
        Ok(list) => ApiResponse::success(list),
        Err(error) => ApiResponse::error(500, &error.to_string()),
    })
}

/// 新增隧道
#[tauri::command]
#[auto_collect_command]
pub async fn create_tunnel(
    state: State<'_, SqlitePool>,
    payload: TunnelPayload,
) -> Result<ApiResponse<Tunnel>, String> {
    Ok(response(
        tunnels::create(&state, &payload).await,
        "隧道不存在",
    ))
}

/// 编辑隧道
#[tauri::command]
#[auto_collect_command]
pub async fn update_tunnel(
    state: State<'_, SqlitePool>,
    payload: TunnelPayload,
) -> Result<ApiResponse<Tunnel>, String> {
    Ok(response(
        tunnels::update(&state, &payload).await,
        "隧道不存在",
    ))
}

/// 删除隧道
#[tauri::command]
#[auto_collect_command]
pub async fn delete_tunnel(
    state: State<'_, SqlitePool>,
    id: i64,
) -> Result<ApiResponse<()>, String> {
    Ok(match tunnels::delete(&state, id).await {
        Ok(()) => ApiResponse::success_empty(),
        Err(error) => response(Err(error), "隧道不存在"),
    })
}

/// 启用 / 禁用隧道
#[tauri::command]
#[auto_collect_command]
pub async fn set_tunnel_enabled(
    state: State<'_, SqlitePool>,
    id: i64,
    enabled: bool,
) -> Result<ApiResponse<Tunnel>, String> {
    Ok(response(
        tunnels::set_enabled(&state, id, enabled).await,
        "隧道不存在",
    ))
}

/// 置顶 / 取消置顶隧道
#[tauri::command]
#[auto_collect_command]
pub async fn set_tunnel_pinned(
    state: State<'_, SqlitePool>,
    id: i64,
    pinned: bool,
) -> Result<ApiResponse<Tunnel>, String> {
    Ok(response(
        tunnels::set_pinned(&state, id, pinned).await,
        "隧道不存在",
    ))
}
