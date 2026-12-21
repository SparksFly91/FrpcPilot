//! FrpcPilot GPUI 界面层：主题令牌、资源、i18n 与页面实现。

rust_i18n::i18n!("../../locales", fallback = "en-US");

pub mod app;
mod app_icon;
pub mod assets;
mod dashboard;
mod downloads;
pub mod i18n;
mod onboarding;
mod page_controls;
pub mod servers;
pub mod services;
mod settings;
pub mod theme;
mod tunnels;
mod wallpaper;
mod window_close;

pub use services::Services;

use gpui_kit::*;

/// 初始化界面层（GPUI Kit 组件、i18n、主题）。
pub fn init(cx: &mut App, locale: &str, mode: theme::ThemeMode) {
    cx.set_app_identity(app_icon::APP_ID, "FrpcPilot");
    #[cfg(target_os = "macos")]
    app_icon::set_dock_icon();
    i18n::set_locale(locale);
    theme::Appearance::load(cx);
    theme::apply(cx, mode);
}

/// 使用 GPUI Kit 的 Root 打开主窗口。
pub fn open_main_window(cx: &mut App) {
    let mut options = gpui_kit::component::TitleBar::window_options();
    options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(
        None,
        size(px(1100.), px(720.)),
        cx,
    )));
    options.window_min_size = Some(size(px(900.), px(600.)));
    options.app_id = Some(app_icon::APP_ID.to_string());
    #[cfg(target_os = "linux")]
    {
        options.icon = app_icon::window_icon();
    }
    if let Some(titlebar) = options.titlebar.as_mut() {
        // 与 v1 保持一致：窗口标题固定为 FrpcPilot。
        titlebar.title = Some("FrpcPilot".into());
    }
    gpui_kit::open_window(options, cx, |window, cx| {
        #[cfg(windows)]
        app_icon::set_window_icon(window);
        cx.new(|cx| app::AppRoot::new(window, cx))
    })
    .detach_and_log_err(cx);
}
