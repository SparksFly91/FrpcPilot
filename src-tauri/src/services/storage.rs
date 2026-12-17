pub use frpcpilot_core::services::storage::{StoragePaths, initialize, write_json};

use tauri::utils::config::{AppDirectoriesOverride, AppDirectoryOverrides};

pub fn directory_overrides(paths: &StoragePaths) -> AppDirectoriesOverride {
    AppDirectoriesOverride::Directories(AppDirectoryOverrides {
        config: Some(paths.data()),
        data: Some(paths.data()),
        local_data: Some(paths.webview()),
        cache: Some(paths.root.join("cache")),
        log: Some(paths.logs()),
    })
}
