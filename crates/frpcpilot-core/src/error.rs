use std::path::PathBuf;

/// 核心层统一错误类型。
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("IO 错误：{0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 错误：{0}")]
    Json(#[from] serde_json::Error),

    #[error("数据库错误：{0}")]
    Database(#[from] sqlx::Error),

    #[error("HTTP 错误：{0}")]
    Http(#[from] reqwest::Error),

    #[error("路径不可用：{0}")]
    InvalidPath(PathBuf),

    #[error("数据校验失败：{0}")]
    Validation(String),

    #[error("{0}")]
    Message(String),
}

pub type Result<T> = std::result::Result<T, CoreError>;
