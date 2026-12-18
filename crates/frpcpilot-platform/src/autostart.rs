//! 开机自启：状态以系统真实状态为准，每次读取；启动时刷新已启用项的可执行文件路径。

use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};

const APP_NAME: &str = "FrpcPilot";

/// 与 v1 一致：调试构建不启用开机自启。
pub fn is_supported() -> bool {
    !cfg!(debug_assertions)
}

fn launcher() -> Result<AutoLaunch, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法获取可执行文件路径：{e}"))?;
    let mut path = exe.to_string_lossy().into_owned();
    // Windows 扩展长度路径前缀对自启注册表项不友好。
    if let Some(stripped) = path.strip_prefix(r"\\?\") {
        path = stripped.to_string();
    }
    let mut builder = AutoLaunchBuilder::new();
    builder.set_app_name(APP_NAME).set_app_path(&path);
    #[cfg(target_os = "windows")]
    {
        builder.set_windows_enable_mode(WindowsEnableMode::CurrentUser);
    }
    builder
        .build()
        .map_err(|e| format!("初始化开机自启失败：{e}"))
}

/// 读取系统真实的开机自启状态。
pub fn is_enabled() -> Result<bool, String> {
    if !is_supported() {
        return Ok(false);
    }
    launcher()?
        .is_enabled()
        .map_err(|e| format!("读取开机自启状态失败：{e}"))
}

/// 启用 / 禁用开机自启。
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if !is_supported() {
        return Err("当前环境不支持开机自启".into());
    }
    let launcher = launcher()?;
    if enabled {
        launcher
            .enable()
            .map_err(|e| format!("启用开机自启失败：{e}"))
    } else {
        launcher
            .disable()
            .map_err(|e| format!("关闭开机自启失败：{e}"))
    }
}

/// 启动时刷新：原本启用的项重新写入当前可执行文件路径；原本禁用的保持禁用。
pub fn refresh_on_startup() {
    if !is_supported() {
        return;
    }
    let result = launcher().and_then(|launcher| {
        let enabled = launcher
            .is_enabled()
            .map_err(|e| format!("读取开机自启状态失败：{e}"))?;
        if enabled {
            launcher
                .enable()
                .map_err(|e| format!("刷新开机自启路径失败：{e}"))
        } else {
            Ok(())
        }
    });
    if let Err(error) = result {
        tracing::warn!("{error}");
    }
}
