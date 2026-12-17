use std::path::{Path, PathBuf};

use frpcpilot_core::services::frp::version_directory;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_helper::auto_collect_command;

use crate::models::{
    ApiResponse, FrpDownload, FrpDownloadPayload, FrpDownloadProgress, FrpRelease,
};
use crate::services::storage::StoragePaths;

/// 下载进度事件名
const PROGRESS_EVENT: &str = "frp-download-progress";

/// frp_downloads 表统一查询字段
macro_rules! frp_fields {
    () => {
        "id, version, os, arch, platform, file_name, archive_path, frpc_path, frps_path, file_size, source, created_at, updated_at"
    };
}

/// 安装目录下的 frp 版本存储根目录
fn versions_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.state::<StoragePaths>().versions())
}

/// 获取 Frp 版本列表（返回所有架构的发行包，并合并本机已下载 / 已导入记录）
///
/// 前端根据平台下拉列表在本地过滤，避免频繁请求 GitHub API 触发限流；
/// 默认仅展示当前运行平台由前端完成。
#[tauri::command]
#[auto_collect_command]
pub async fn get_frp_releases(
    state: State<'_, SqlitePool>,
) -> Result<ApiResponse<Vec<FrpRelease>>, String> {
    match frpcpilot_core::services::frp::releases(&state).await {
        Ok(list) => Ok(ApiResponse::success(list)),
        Err(error) => Ok(ApiResponse::error(500, &error)),
    }
}

/// 获取本机已下载 / 已导入的 Frp 版本列表（仪表盘选择 frpc 版本用）
#[tauri::command]
#[auto_collect_command]
pub async fn get_frp_downloads(
    state: State<'_, SqlitePool>,
) -> Result<ApiResponse<Vec<FrpDownload>>, String> {
    let list = sqlx::query_as::<_, FrpDownload>(concat!(
        "SELECT ",
        frp_fields!(),
        " FROM frp_downloads ORDER BY created_at DESC, id DESC"
    ))
    .fetch_all(&*state)
    .await;

    Ok(match list {
        Ok(list) => ApiResponse::success(list),
        Err(e) => ApiResponse::error(500, &e.to_string()),
    })
}

/// 下载并解压指定 Frp 发行包
#[tauri::command]
#[auto_collect_command]
pub async fn download_frp(
    app: AppHandle,
    state: State<'_, SqlitePool>,
    payload: FrpDownloadPayload,
) -> Result<ApiResponse<FrpDownload>, String> {
    let paths = app.state::<StoragePaths>();
    let progress = |event: FrpDownloadProgress| {
        let _ = app.emit(PROGRESS_EVENT, event);
    };
    match frpcpilot_core::services::frp::download(&paths, &progress, &state, &payload).await {
        Ok(row) => Ok(ApiResponse::success(row)),
        Err(e) => {
            progress(FrpDownloadProgress {
                key: payload.file_name,
                version: payload.version,
                platform: payload.platform,
                downloaded: 0,
                total: 0,
                percent: 0,
                status: "error".into(),
                message: Some(e.clone()),
            });
            Ok(ApiResponse::error(500, &e))
        }
    }
}

/// 删除已下载 / 已导入的版本（同时清理本地文件）
#[tauri::command]
#[auto_collect_command]
pub async fn delete_frp(
    app: AppHandle,
    state: State<'_, SqlitePool>,
    id: i64,
) -> Result<ApiResponse<()>, String> {
    let row = match sqlx::query_as::<_, FrpDownload>(concat!(
        "SELECT ",
        frp_fields!(),
        " FROM frp_downloads WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(&*state)
    .await
    {
        Ok(Some(row)) => row,
        Ok(None) => return Ok(ApiResponse::error(404, "记录不存在")),
        Err(e) => return Ok(ApiResponse::error(500, &e.to_string())),
    };

    if let Ok(base) = versions_dir(&app) {
        let ver_dir = base.join(version_directory(&row.version));
        let _ = tokio::fs::remove_dir_all(ver_dir.join(&row.platform)).await;
        if let Some(archive) = &row.archive_path {
            if Path::new(archive).starts_with(&base) {
                let _ = tokio::fs::remove_file(archive).await;
            }
        }
        // 版本目录已空则一并删除
        if let Ok(mut entries) = tokio::fs::read_dir(&ver_dir).await {
            if matches!(entries.next_entry().await, Ok(None)) {
                let _ = tokio::fs::remove_dir(&ver_dir).await;
            }
        }
    }
    match sqlx::query("DELETE FROM frp_downloads WHERE id = ?")
        .bind(id)
        .execute(&*state)
        .await
    {
        Ok(_) => Ok(ApiResponse::success_empty()),
        Err(e) => Ok(ApiResponse::error(500, &e.to_string())),
    }
}

/// 导入本地 frpc / frps，将副本保存到安装目录，原始文件保持不变。
#[tauri::command]
#[auto_collect_command]
pub async fn import_frp(
    app: AppHandle,
    state: State<'_, SqlitePool>,
) -> Result<ApiResponse<Vec<FrpDownload>>, String> {
    use tauri_plugin_dialog::DialogExt;

    let picked = app
        .dialog()
        .file()
        .set_title("选择本地已下载的 frpc / frps")
        .blocking_pick_files();
    let Some(files) = picked else {
        return Ok(ApiResponse::success(Vec::new()));
    };

    let files = match files
        .into_iter()
        .map(|file| file.into_path())
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(paths) => paths,
        Err(error) => return Ok(ApiResponse::error(500, &error.to_string())),
    };
    let paths = app.state::<StoragePaths>();
    match frpcpilot_core::services::frp::import(&state, &paths, files).await {
        Ok(result) => Ok(ApiResponse::success(result)),
        Err(error) => Ok(ApiResponse::error(500, &error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frpcpilot_core::services::frp::{current_platform, parse_asset, parse_version};

    #[test]
    fn parse_asset_handles_common_names() {
        assert_eq!(
            parse_asset("frp_0.71.0_windows_amd64.zip"),
            Some(("0.71.0".into(), "windows".into(), "amd64".into()))
        );
        assert_eq!(
            parse_asset("frp_0.71.0_linux_arm64.tar.gz"),
            Some(("0.71.0".into(), "linux".into(), "arm64".into()))
        );
        // arch 含下划线的情况
        assert_eq!(
            parse_asset("frp_0.71.0_linux_arm_hf.tar.gz"),
            Some(("0.71.0".into(), "linux".into(), "arm_hf".into()))
        );
        assert_eq!(parse_asset("frp_0.71.0_linux_mips_softfloat.tar.gz"), {
            Some(("0.71.0".into(), "linux".into(), "mips_softfloat".into()))
        });
        assert_eq!(parse_asset("readme.md"), None);
    }

    #[test]
    fn parse_version_extracts_semver() {
        assert_eq!(
            parse_version("frpc_0.71.0_windows_amd64.exe"),
            Some("v0.71.0".into())
        );
        assert_eq!(parse_version("frps-v0.60.0"), Some("v0.60.0".into()));
        assert_eq!(parse_version("frpc.exe"), None);
        assert_eq!(parse_version("frpc_0.71.exe"), None);
    }

    #[test]
    fn current_platform_is_known() {
        let (os, arch) = current_platform();
        assert!(!os.is_empty());
        assert!(!arch.is_empty());
        println!("current platform: {os}_{arch}");
    }
}
