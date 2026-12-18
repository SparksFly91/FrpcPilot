use std::future::Future;

use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

use crate::error::{CoreError, Result};

/// 核心异步运行时：数据库、HTTP、下载、探活等阻塞/异步任务统一跑在专用线程池上，
/// 不阻塞 GPUI 的渲染线程。
pub struct AppRuntime {
    runtime: Runtime,
}

impl AppRuntime {
    /// 创建专用 tokio 运行时。默认 2 个工作线程（DB / 下载），可按需调整。
    pub fn new(worker_threads: usize) -> Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(worker_threads.max(1))
            .thread_name("frpcpilot-core")
            .enable_all()
            .build()
            .map_err(|e| CoreError::Message(format!("创建异步运行时失败：{e}")))?;
        Ok(Self { runtime })
    }

    /// 在运行时上启动后台任务。
    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.runtime.spawn(future)
    }

    /// 在调用线程阻塞等待一个 future（只用于启动阶段的初始化）。
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.runtime.block_on(future)
    }

    /// 供需要直接访问 tokio handle 的模块使用。
    pub fn handle(&self) -> tokio::runtime::Handle {
        self.runtime.handle().clone()
    }
}

impl std::fmt::Debug for AppRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppRuntime").finish_non_exhaustive()
    }
}
