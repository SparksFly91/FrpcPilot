//! 应用静态资源：嵌入 AI 图标、背景图与 GPUI Kit 内置 Lucide 图标。

use std::borrow::Cow;

use gpui_kit::assets::{Assets as KitAssets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};
use rust_embed::RustEmbed;

/// 嵌入仓库根目录 `assets/` 下的应用自有静态资源。
#[derive(RustEmbed)]
#[folder = "../../assets/"]
pub struct AppAssets;

icon_assets!(
    FrpcPilotIcons,
    [
        Server,
        Waypoints,
        Download,
        Pencil,
        Trash,
        Activity,
        Languages,
        Lightbulb,
        CloudSync,
        Github,
        Monitor,
        PanelLeftClose,
        PanelLeftOpen
    ]
);

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(file) = <Self as RustEmbed>::get(path) {
            return Ok(Some(file.data));
        }
        if let Some(icon) = FrpcPilotIcons.load(path)? {
            return Ok(Some(icon));
        }
        // 回退到 GPUI Kit 内置图标；未找到返回 None 而不是错误。
        let kit = KitAssets::new("");
        Ok(<KitAssets as AssetSource>::load(&kit, path).ok().flatten())
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items: Vec<SharedString> = <Self as RustEmbed>::iter()
            .filter_map(|name| name.starts_with(path).then(|| name.into_owned().into()))
            .collect();
        let kit = KitAssets::new("");
        for item in FrpcPilotIcons
            .list(path)?
            .into_iter()
            .chain(kit.list(path)?)
        {
            if !items.contains(&item) {
                items.push(item);
            }
        }
        Ok(items)
    }
}

/// 可用背景图文件名（与 v1 `config/backgrounds.ts` 对齐）。
pub const BACKGROUNDS: [&str; 9] = [
    "backgrounds/bg-1.webp",
    "backgrounds/bg-2.webp",
    "backgrounds/bg-3.webp",
    "backgrounds/bg-4.webp",
    "backgrounds/bg-5.webp",
    "backgrounds/bg-6.webp",
    "backgrounds/bg-7.webp",
    "backgrounds/bg-8.webp",
    "backgrounds/bg-9.webp",
];

pub const APP_ICON: &str = "icons/app-icon.png";
pub const WECHAT_QR: &str = "backgrounds/wx.webp";
