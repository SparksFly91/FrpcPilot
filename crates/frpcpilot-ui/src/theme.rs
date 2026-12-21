//! 主题令牌与 GPUI Kit 主题同步。
//!
//! 颜色值对齐 v1 `main.css` 的 CSS 变量；玻璃拟态采用规划 §7.2 方案 A：
//! 半透明卡片 + 高光描边 + 阴影，系统级模糊由窗口背景承担。

use std::{path::Path, sync::Arc};

use frpcpilot_core::{background, prefs::keys};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode as ComponentThemeMode};
use gpui_kit::*;

use crate::{assets::BACKGROUNDS, services::Services};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BackgroundChoice {
    None,
    Builtin(usize),
    Custom,
}

impl BackgroundChoice {
    fn parse(value: &str) -> Self {
        match value {
            "custom" => Self::Custom,
            value => value
                .strip_prefix("bg-")
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .filter(|n| *n < BACKGROUNDS.len())
                .map(Self::Builtin)
                .unwrap_or(Self::None),
        }
    }

    pub(crate) fn preference(self) -> String {
        match self {
            Self::None => "none".into(),
            Self::Custom => "custom".into(),
            Self::Builtin(index) => format!("bg-{}", index + 1),
        }
    }
}

pub(crate) struct Appearance {
    pub(crate) background: BackgroundChoice,
    pub(crate) custom_image: Option<Arc<Image>>,
    pub(crate) card: u8,
    pub(crate) modal: u8,
    pub(crate) overlay: u8,
}

impl Global for Appearance {}

impl Appearance {
    pub(crate) fn load(cx: &mut App) {
        let services = cx.global::<Services>();
        let prefs = &services.preferences;
        let percentage = |key, default| {
            prefs
                .get(key)
                .and_then(|value| value.parse::<u8>().ok())
                .map(|value| value.min(100))
                .unwrap_or(default)
        };
        let custom_image = background::find_custom_background(&services.initialized.paths)
            .and_then(|path| custom_image(&path).ok());
        cx.set_global(Self {
            background: BackgroundChoice::parse(&prefs.get(keys::BACKGROUND).unwrap_or_default()),
            custom_image,
            card: percentage(keys::CARD_TRANSPARENCY, 55),
            modal: percentage(keys::MODAL_TRANSPARENCY, 38),
            overlay: percentage(keys::OVERLAY_TRANSPARENCY, 82),
        });
    }

    pub(crate) fn image(&self, choice: BackgroundChoice) -> Option<ImageSource> {
        match choice {
            BackgroundChoice::None => None,
            BackgroundChoice::Builtin(index) => BACKGROUNDS.get(index).map(|path| (*path).into()),
            BackgroundChoice::Custom => self.custom_image.clone().map(Into::into),
        }
    }
}

pub(crate) fn custom_image(path: &Path) -> Result<Arc<Image>, String> {
    let format = match path.extension().and_then(|ext| ext.to_str()) {
        Some("png") => ImageFormat::Png,
        Some("jpg" | "jpeg") => ImageFormat::Jpeg,
        Some("webp") => ImageFormat::Webp,
        _ => return Err("Unsupported background image format".into()),
    };
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    Ok(Arc::new(Image::from_bytes(format, bytes)))
}

pub(crate) fn overlay_color(cx: &App) -> Hsla {
    let transparent = cx.global::<Appearance>().overlay;
    let color = if cx.theme().mode.is_dark() {
        rgb(0x000000)
    } else {
        rgb(0xffffff)
    };
    Hsla::from(color).opacity(alpha(transparent))
}

fn alpha(transparency: u8) -> f32 {
    f32::from(100 - transparency.min(100)) / 100.
}

pub(crate) fn dialog_fill(cx: &App) -> Hsla {
    cx.theme()
        .background
        .opacity(alpha(cx.global::<Appearance>().modal))
}

/// 用户可选的主题模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
    System,
}

impl ThemeMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    pub fn from_preference(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            "system" => Self::System,
            _ => Self::default(),
        }
    }

    /// 解析为 GPUI Kit 的具体明暗模式（跟随系统时读取窗口外观）。
    pub fn resolve(self, cx: &App) -> ComponentThemeMode {
        match self {
            Self::Light => ComponentThemeMode::Light,
            Self::Dark => ComponentThemeMode::Dark,
            Self::System => match cx.window_appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => ComponentThemeMode::Dark,
                _ => ComponentThemeMode::Light,
            },
        }
    }
}

/// 玻璃拟态与语义色设计令牌。
#[derive(Debug, Clone, Copy)]
pub struct DesignTokens {
    /// 窗口底色
    pub bg: Rgba,
    /// 正文颜色
    pub text: Rgba,
    /// 主强调色
    pub accent: Rgba,
    /// 成功 / 运行中
    pub ok: Rgba,
    /// 警告
    pub warn: Rgba,
    /// 危险 / 错误
    pub danger: Rgba,
    /// 卡片透明度（0..1，用户可调）
    pub card_alpha: f32,
    /// 卡片悬停透明度
    pub card_alpha_hover: f32,
    /// 弹窗透明度（0..1，用户可调）
    pub modal_alpha: f32,
    /// 背景遮罩透明度（0..1，用户可调）
    pub overlay_alpha: f32,
    /// 卡片圆角
    pub radius: f32,
    /// 弹窗圆角
    pub radius_lg: f32,
}

impl DesignTokens {
    pub fn light() -> Self {
        Self {
            bg: rgba(0xe9edefff),
            text: rgba(0x0f172ee0),
            accent: rgb(0x6366f1),
            ok: rgb(0x10b981),
            warn: rgb(0xf59e0b),
            danger: rgb(0xf43f5e),
            card_alpha: 0.45,
            card_alpha_hover: 0.62,
            modal_alpha: 0.62,
            overlay_alpha: 0.18,
            radius: 12.0,
            radius_lg: 16.0,
        }
    }

    pub fn dark() -> Self {
        Self {
            bg: rgb(0x151c1d),
            text: rgba(0xe2e8f0eb),
            accent: rgb(0x0ea5e9),
            ok: rgb(0x10b981),
            warn: rgb(0xf59e0b),
            danger: rgb(0xf43f5e),
            card_alpha: 0.45,
            card_alpha_hover: 0.62,
            modal_alpha: 0.62,
            overlay_alpha: 0.18,
            radius: 12.0,
            radius_lg: 16.0,
        }
    }

    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    /// 背景色（Hsla）
    pub fn background(&self) -> Hsla {
        self.bg.into()
    }

    /// 正文色（Hsla）
    pub fn foreground(&self) -> Hsla {
        self.text.into()
    }

    /// 半透明卡片填充色
    pub fn card_fill(&self, hovered: bool) -> Hsla {
        let alpha = if hovered {
            self.card_alpha_hover
        } else {
            self.card_alpha
        };
        let mut color: Hsla = self.bg.into();
        color.a = alpha;
        color
    }
}

/// 应用主题到 GPUI Kit，并写入圆角等设计令牌。
pub fn apply(cx: &mut App, mode: ThemeMode) {
    let resolved = mode.resolve(cx);
    Theme::change(resolved, None, cx);
    Theme::update(cx, |theme| {
        theme.radius = px(12.);
        theme.radius_lg = px(16.);
        theme.notification.placement = Anchor::TopCenter;
    });
}

/// 当前主题的设计令牌。
pub fn tokens(cx: &App) -> DesignTokens {
    let mut tokens = DesignTokens::for_mode(Theme::global(cx).mode.is_dark());
    let appearance = cx.global::<Appearance>();
    tokens.card_alpha = alpha(appearance.card);
    tokens.card_alpha_hover = (tokens.card_alpha + 0.15).min(0.95).max(tokens.card_alpha);
    tokens.modal_alpha = alpha(appearance.modal);
    tokens.overlay_alpha = alpha(appearance.overlay);
    tokens
}
