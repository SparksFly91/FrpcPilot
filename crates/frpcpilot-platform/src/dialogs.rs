//! rfd 原生对话框与外部链接封装。

use std::path::PathBuf;

use rfd::{FileDialog, MessageButtons, MessageDialog, MessageLevel};

/// 弹出错误提示框（启动失败、数据初始化失败等场景）。
pub fn show_error(title: &str, description: &str) {
    MessageDialog::new()
        .set_level(MessageLevel::Error)
        .set_title(title)
        .set_description(description)
        .set_buttons(MessageButtons::Ok)
        .show();
}

/// 选择自定义背景图片（PNG / JPG / WebP）。
pub fn pick_background_image(title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .add_filter("PNG / JPEG / WebP", &["png", "jpg", "jpeg", "webp"])
        .set_title(title)
        .pick_file()
}

pub fn pick_frpc_config(title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_title(title)
        .add_filter("TOML", &["toml"])
        .pick_file()
}

pub fn save_frpc_config(title: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_title(title)
        .add_filter("TOML", &["toml"])
        .set_file_name("frpc.toml")
        .save_file()
}

/// 选择本地 frpc 可执行文件。
pub fn pick_frpc_executable() -> Option<PathBuf> {
    let dialog = FileDialog::new().set_title("选择 frpc 可执行文件");
    #[cfg(target_os = "windows")]
    let dialog = dialog
        .add_filter("可执行文件", &["exe"])
        .add_filter("所有文件", &["*"]);
    dialog.pick_file()
}

/// 用默认浏览器打开链接。
pub fn open_url(url: &str) -> Result<(), String> {
    open::that_detached(url).map_err(|e| e.to_string())
}

/// 唤起默认邮件客户端。
pub fn open_mailto(email: &str) -> Result<(), String> {
    open::that_detached(format!("mailto:{email}")).map_err(|e| e.to_string())
}
