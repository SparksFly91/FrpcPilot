use std::{collections::BTreeMap, sync::LazyLock};

use serde_json::Value;

pub const ONBOARDING: &str = "frpcpilot:onboarding-dismissed";
pub const THEME: &str = "frpcpilot:theme";
pub const LANGUAGE: &str = "frpcpilot:language";
pub const CLOSE_BEHAVIOR: &str = "frpcpilot:close-behavior";
pub const CLOSE_CHOICE: &str = "frpcpilot:close-choice";
pub const BACKGROUND: &str = "frpcpilot:background";
pub const CARD: &str = "frpcpilot:card-transparency";
pub const MODAL: &str = "frpcpilot:modal-transparency";
pub const OVERLAY: &str = "frpcpilot:background-overlay-transparency";

#[derive(Default)]
pub struct Preferences(pub BTreeMap<String, String>);

impl Preferences {
    pub fn get(&self, key: &str) -> &str {
        self.0.get(key).map(String::as_str).unwrap_or(match key {
            ONBOARDING => "false",
            THEME => "system",
            LANGUAGE => "zh-CN",
            CLOSE_BEHAVIOR => "ask",
            CLOSE_CHOICE => "tray",
            BACKGROUND => "none",
            CARD => "55",
            MODAL => "38",
            OVERLAY => "82",
            _ => "",
        })
    }

    pub fn percent(&self, key: &str) -> u8 {
        self.get(key)
            .parse::<u8>()
            .unwrap_or(match key {
                CARD => 55,
                MODAL => 38,
                OVERLAY => 82,
                _ => 0,
            })
            .min(100)
    }
}

pub const LANGUAGES: [(&str, &str); 7] = [
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en-US", "English"),
    ("ja-JP", "日本語"),
    ("de-DE", "Deutsch"),
    ("fr-FR", "Français"),
    ("es-ES", "Español"),
];

static CATALOGS: LazyLock<[Value; 7]> = LazyLock::new(|| {
    [
        include_str!("../../../src/i18n/locales/zh-CN.json"),
        include_str!("../../../src/i18n/locales/zh-TW.json"),
        include_str!("../../../src/i18n/locales/en-US.json"),
        include_str!("../../../src/i18n/locales/ja-JP.json"),
        include_str!("../../../src/i18n/locales/de-DE.json"),
        include_str!("../../../src/i18n/locales/fr-FR.json"),
        include_str!("../../../src/i18n/locales/es-ES.json"),
    ]
    .map(|source| serde_json::from_str(source).expect("valid bundled translation catalog"))
});

static PREVIEW_CATALOGS: LazyLock<[Value; 7]> = LazyLock::new(|| {
    [
        include_str!("../locales/zh-CN.json"),
        include_str!("../locales/zh-TW.json"),
        include_str!("../locales/en-US.json"),
        include_str!("../locales/ja-JP.json"),
        include_str!("../locales/de-DE.json"),
        include_str!("../locales/fr-FR.json"),
        include_str!("../locales/es-ES.json"),
    ]
    .map(|source| serde_json::from_str(source).expect("valid preview translation catalog"))
});

pub fn tr<'a>(locale: &str, key: &'a str) -> &'a str {
    fn lookup<'a>(catalog: &'a Value, key: &str) -> Option<&'a str> {
        key.split('.')
            .try_fold(catalog, |value, part| value.get(part))?
            .as_str()
    }
    let index = LANGUAGES
        .iter()
        .position(|(code, _)| *code == locale)
        .unwrap_or(0);
    if let Some(key) = key.strip_prefix("preview.") {
        return lookup(&PREVIEW_CATALOGS[index], key).unwrap_or(key);
    }
    lookup(&CATALOGS[index], key)
        .or_else(|| lookup(&CATALOGS[0], key))
        .unwrap_or(key)
}

pub const BACKGROUNDS: [(&str, &str, &[u8]); 9] = [
    (
        "bg-1",
        "settings.appearance.bg1",
        include_bytes!("../../../src/assets/images/bg-1.webp"),
    ),
    (
        "bg-2",
        "settings.appearance.bg2",
        include_bytes!("../../../src/assets/images/bg-2.webp"),
    ),
    (
        "bg-3",
        "settings.appearance.bg3",
        include_bytes!("../../../src/assets/images/bg-3.webp"),
    ),
    (
        "bg-4",
        "settings.appearance.bg4",
        include_bytes!("../../../src/assets/images/bg-4.webp"),
    ),
    (
        "bg-5",
        "settings.appearance.bg5",
        include_bytes!("../../../src/assets/images/bg-5.webp"),
    ),
    (
        "bg-6",
        "settings.appearance.bg6",
        include_bytes!("../../../src/assets/images/bg-6.webp"),
    ),
    (
        "bg-7",
        "settings.appearance.bg7",
        include_bytes!("../../../src/assets/images/bg-7.webp"),
    ),
    (
        "bg-8",
        "settings.appearance.bg8",
        include_bytes!("../../../src/assets/images/bg-8.webp"),
    ),
    (
        "bg-9",
        "settings.appearance.bg9",
        include_bytes!("../../../src/assets/images/bg-9.webp"),
    ),
];

pub fn import_background(source: &std::path::Path, target: &std::path::Path) -> Result<(), String> {
    use std::{fs::File, io::BufReader};
    const MAX_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
    let file = File::open(source).map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() > MAX_IMAGE_BYTES {
        return Err("Background image exceeds 24 MiB".into());
    }
    let mut reader = image::ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?;
    let directory = target.parent().ok_or("Invalid background directory")?;
    let mut temporary =
        tempfile::NamedTempFile::new_in(directory).map_err(|error| error.to_string())?;
    image
        .write_to(&mut temporary, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    temporary
        .persist(target)
        .map_err(|error| error.to_string())?;
    Ok(())
}
