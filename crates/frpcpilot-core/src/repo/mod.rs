//! 数据库访问与业务逻辑层。
//!
//! 每个模块对应 v1 中的一组 Tauri command，去掉命令包装后返回相同语义的
//! `ApiResponse`，供 UI 与测试直接调用。

pub mod server;
pub mod tunnel;

pub async fn counts(pool: &sqlx::SqlitePool) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as("SELECT (SELECT COUNT(*) FROM servers), (SELECT COUNT(*) FROM tunnels)")
        .fetch_one(pool)
        .await
}

/// 当前运行平台（os + arch），并映射为 frp 发行包的命名。
pub fn current_platform() -> (String, String) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    }
    .to_string();
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        other => other,
    }
    .to_string();
    (os, arch)
}
