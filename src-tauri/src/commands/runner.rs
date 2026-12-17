//! Tauri commands that adapt shared Frpc services to the existing UI response format.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_helper::auto_collect_command;

use crate::models::{ApiResponse, FrpcExitEvent, FrpcLogEvent, FrpcStatus};
use crate::services::runner::{EXIT_EVENT, FrpcRunner, LOG_EVENT, RunnerEvents};
use crate::services::storage::StoragePaths;
use frpcpilot_core::services::session::{self, FrpcSessionError};

struct TauriRunnerEvents(AppHandle);

impl RunnerEvents for TauriRunnerEvents {
    fn log(&self, event: FrpcLogEvent) {
        let _ = self.0.emit(LOG_EVENT, event);
    }

    fn exit(&self, event: FrpcExitEvent) {
        let _ = self.0.emit(EXIT_EVENT, event);
    }
}

fn config_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let directory = app.state::<StoragePaths>().run();
    std::fs::create_dir_all(&directory).map_err(|error| format!("创建配置目录失败：{error}"))?;
    Ok(directory.join("frpc.toml"))
}

fn session_error(error: FrpcSessionError) -> ApiResponse<FrpcStatus> {
    match error {
        FrpcSessionError::DownloadNotFound => {
            ApiResponse::error(404, "所选 Frpc 版本不存在，请刷新后重试")
        }
        FrpcSessionError::ClientMissing => {
            ApiResponse::error(400, "所选版本缺少 frpc 可执行文件，请重新下载或导入")
        }
        FrpcSessionError::BinaryMissing(path) => {
            ApiResponse::error(400, &format!("frpc 可执行文件不存在：{path}"))
        }
        FrpcSessionError::ServerMissing => {
            ApiResponse::error(400, "尚未启用任何服务器，请先在服务器页面启用一个服务器")
        }
        FrpcSessionError::TunnelsMissing => {
            ApiResponse::error(400, "尚未启用任何隧道，请先在隧道列表页面启用至少一个隧道")
        }
        FrpcSessionError::Database(error) => ApiResponse::error(500, &error.to_string()),
    }
}

/// 获取 Frpc 当前运行状态
#[tauri::command]
#[auto_collect_command]
pub async fn get_frpc_status(
    runner: State<'_, FrpcRunner>,
) -> Result<ApiResponse<FrpcStatus>, String> {
    Ok(ApiResponse::success(runner.status()))
}

/// 一键启动 Frpc
#[tauri::command]
#[auto_collect_command]
pub async fn start_frpc(
    app: AppHandle,
    pool: State<'_, SqlitePool>,
    runner: State<'_, FrpcRunner>,
    download_id: i64,
) -> Result<ApiResponse<FrpcStatus>, String> {
    if runner.is_running() {
        return Ok(ApiResponse::error(409, "Frpc 已在运行中，请先停止后再启动"));
    }

    let session = match session::prepare(&pool, download_id).await {
        Ok(session) => session,
        Err(error) => return Ok(session_error(error)),
    };

    let config_path = match config_file_path(&app) {
        Ok(path) => path,
        Err(error) => return Ok(ApiResponse::error(500, &error)),
    };
    if let Err(error) = std::fs::write(&config_path, session.config) {
        return Ok(ApiResponse::error(
            500,
            &format!("写入 frpc.toml 失败：{error}"),
        ));
    }

    let config_path_string = config_path.to_string_lossy().to_string();
    let paths = app.state::<StoragePaths>();
    let log_path = paths
        .logs()
        .join(format!("frpc-{}.log", Local::now().format("%Y-%m-%d")));

    match runner.spawn(
        Arc::new(TauriRunnerEvents(app.clone())),
        &session.binary_path,
        &config_path_string,
        &session.version,
        &log_path,
    ) {
        Ok(status) => Ok(ApiResponse::success(status)),
        Err(error) => Ok(ApiResponse::error(500, &error)),
    }
}

/// 停止 Frpc
#[tauri::command]
#[auto_collect_command]
pub async fn stop_frpc(
    app: AppHandle,
    runner: State<'_, FrpcRunner>,
) -> Result<ApiResponse<FrpcStatus>, String> {
    match runner.stop(&TauriRunnerEvents(app)) {
        Ok(status) => Ok(ApiResponse::success(status)),
        Err(error) => Ok(ApiResponse::error(500, &error)),
    }
}
