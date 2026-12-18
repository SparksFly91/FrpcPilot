//! 单实例提示：实际的互斥锁由 `frpcpilot_core::storage::initialize` 的文件锁保证。

/// 数据目录或安装目录不可用时弹出与 v1 一致的错误提示。
pub fn show_storage_error(root: &std::path::Path, error: &str) {
    crate::dialogs::show_error(
        "FrpcPilot 数据初始化失败",
        &format!(
            "无法初始化安装目录中的数据：{}\n\n{error}\n\n请确认安装目录可写、磁盘空间充足，并退出使用同一数据目录的其他实例。",
            root.display()
        ),
    );
}
