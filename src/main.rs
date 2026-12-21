//! FrpcPilot v2 入口：组装核心层基础设施并启动 GPUI。

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

use std::sync::Arc;

use frpcpilot_core::system::SystemStats;
use frpcpilot_core::{AppRuntime, HttpClient, Preferences, ServerProbe, StoragePaths, db, storage};
use frpcpilot_platform::{autostart, single_instance};
use gpui_kit::AppContext;

fn main() -> ExitCode {
    init_logging();

    let paths = match StoragePaths::discover() {
        Ok(paths) => paths,
        Err(error) => {
            single_instance::show_storage_error(std::path::Path::new("."), &error);
            return ExitCode::FAILURE;
        }
    };

    // 启动前把临时目录指向安装目录，避免更新器/解压/子进程写入系统临时目录。
    if std::fs::create_dir_all(paths.tmp()).is_ok() {
        for key in ["TEMP", "TMP", "TMPDIR"] {
            // 入口在创建任何线程之前执行，此处设置环境变量是安全的。
            unsafe { std::env::set_var(key, paths.tmp()) };
        }
    }

    // 单实例文件锁 + 数据目录 + SQLite 连接池（专用 tokio 运行时，不阻塞 UI 线程）。
    let runtime = match AppRuntime::new(2) {
        Ok(runtime) => runtime,
        Err(error) => {
            single_instance::show_storage_error(&paths.root, &error.to_string());
            return ExitCode::FAILURE;
        }
    };
    let initialized = match runtime.block_on(storage::initialize(&paths)) {
        Ok(initialized) => initialized,
        Err(error) => {
            single_instance::show_storage_error(&paths.root, &error);
            return ExitCode::FAILURE;
        }
    };

    let preferences = match Preferences::load(&initialized.paths) {
        Ok(preferences) => preferences,
        Err(error) => {
            tracing::warn!("读取偏好设置失败，使用默认值：{error}");
            Preferences::empty(&initialized.paths)
        }
    };
    let http = match HttpClient::new() {
        Ok(client) => client,
        Err(error) => {
            tracing::warn!("初始化 HTTP 客户端失败：{error}");
            std::process::exit(1);
        }
    };

    // 启动时刷新已启用的开机自启项（重装/移动后可执行文件路径变化）。
    autostart::refresh_on_startup();

    // CPU / 内存后台采样（每秒一次）。
    let system_stats = SystemStats::default();
    system_stats.start();

    // 启动阶段做一次数据库连通性自检，确保 schema 初始化成功。
    if let Err(error) = runtime.block_on(db::apply_schema(&initialized.pool)) {
        tracing::warn!("数据库 schema 自检失败：{error}");
    }

    let locale = preferences
        .get(frpcpilot_core::prefs::keys::LANGUAGE)
        .unwrap_or_else(|| "zh-CN".to_string());
    let theme_mode = preferences
        .get(frpcpilot_core::prefs::keys::THEME)
        .map(|value| parse_theme_mode(&value))
        .unwrap_or_default();

    // 资源统一挂到 GPUI 全局，随应用生命周期存活到退出。
    gpui_kit::application()
        .with_assets(frpcpilot_ui::assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_global(frpcpilot_ui::Services {
                version: env!("CARGO_PKG_VERSION"),
                runtime,
                initialized,
                preferences,
                http,
                system_stats,
                probe: Arc::new(ServerProbe::default()),
                runner: frpcpilot_core::runner::FrpcRunner::default(),
            });
            cx.on_app_quit(|cx| {
                let services = cx.global::<frpcpilot_ui::Services>();
                let probe = services.probe.clone();
                let runner = services.runner.clone();
                let shutdown = services
                    .runtime
                    .spawn(async move { runner.shutdown().await });
                cx.background_spawn(async move {
                    probe.shutdown();
                    let _ = shutdown.await;
                })
            })
            .detach();
            frpcpilot_ui::init(cx, &locale, theme_mode);
            frpcpilot_ui::open_main_window(cx);
        });

    ExitCode::SUCCESS
}

fn parse_theme_mode(value: &str) -> frpcpilot_ui::theme::ThemeMode {
    frpcpilot_ui::theme::ThemeMode::from_preference(value)
}

fn init_logging() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}
