//! 应用级服务集合（GPUI Global），供各页面通过 `cx.global::<Services>()` 取用。

use std::sync::Arc;

use frpcpilot_core::runner::FrpcRunner;
use frpcpilot_core::system::SystemStats;
use frpcpilot_core::{AppRuntime, HttpClient, InitializedStorage, Preferences, ServerProbe};

/// 应用级共享服务。探活服务与运行时随应用生命周期存活。
pub struct Services {
    pub version: &'static str,
    pub runtime: AppRuntime,
    pub initialized: InitializedStorage,
    pub preferences: Preferences,
    pub http: HttpClient,
    pub system_stats: SystemStats,
    pub probe: Arc<ServerProbe>,
    pub runner: FrpcRunner,
}

impl gpui_kit::Global for Services {}
