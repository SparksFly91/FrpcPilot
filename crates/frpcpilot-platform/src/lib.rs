//! 系统集成层：文件对话框、开机自启、单实例提示、自动更新契约。
//!
//! 当前阶段只搭建基础设施与契约，tray（gpui-tray 接入）留到 P7。

pub mod autostart;
pub mod dialogs;
pub mod single_instance;
pub mod updater;
