//! FrpcPilot 核心层：纯 Rust 逻辑与基础设施，不依赖任何 UI 框架。

pub mod background;
pub mod config;
pub mod db;
pub mod error;
pub mod frp_release;
pub mod http;
pub mod models;
pub mod prefs;
pub mod probe;
pub mod repo;
pub mod runner;
pub mod runtime;
mod server_token;
pub mod storage;
pub mod system;

pub use error::{CoreError, Result};
pub use http::HttpClient;
pub use prefs::Preferences;
pub use probe::{ProbeClient, ServerProbe};
pub use runtime::AppRuntime;
pub use storage::{InitializedStorage, StorageLock, StoragePaths};
