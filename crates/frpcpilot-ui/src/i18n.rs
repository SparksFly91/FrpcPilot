//! i18n：7 种语言，locale 文件由 `scripts/i18n-json-to-yml.mjs` 生成。

use std::sync::Once;

/// 支持的语言标签（与 v1 保持一致）。
pub const LOCALES: [&str; 7] = [
    "zh-CN", "zh-TW", "en-US", "ja-JP", "de-DE", "fr-FR", "es-ES",
];

pub const DEFAULT_LOCALE: &str = "zh-CN";

static EXTEND_ONCE: Once = Once::new();

/// 规范化语言标签：不支持的值回退到默认语言。
pub fn normalize(tag: &str) -> &'static str {
    LOCALES
        .iter()
        .copied()
        .find(|locale| locale.eq_ignore_ascii_case(tag))
        .unwrap_or(DEFAULT_LOCALE)
}

/// 设置当前语言。GPUI Kit 组件文案与本应用文案共用同一 locale。
pub fn set_locale(tag: &str) {
    let locale = normalize(tag);
    EXTEND_ONCE.call_once(|| {
        rust_i18n::extend!(gpui_component);
    });
    rust_i18n::set_locale(locale);
    gpui_kit::component::set_locale(locale);
}

/// 当前语言标签。
pub fn current_locale() -> String {
    rust_i18n::locale().to_string()
}

/// 语言选项（标签 -> 本地化名称，使用各语言自称）。
pub fn locale_options() -> Vec<(&'static str, &'static str)> {
    vec![
        ("zh-CN", "简体中文"),
        ("zh-TW", "繁體中文"),
        ("en-US", "English"),
        ("ja-JP", "日本語"),
        ("de-DE", "Deutsch"),
        ("fr-FR", "Français"),
        ("es-ES", "Español"),
    ]
}
