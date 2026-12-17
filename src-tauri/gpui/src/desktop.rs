use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "macos")]
use auto_launch::MacOSLaunchMode;
use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};
use frpcpilot_core::services::storage::StoragePaths;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

pub const APP_NAME: &str = "FrpcPilot GPUI Preview";
pub const APP_ID: &str = "com.frpcpilot.gpui-preview";

pub fn storage_paths() -> Result<StoragePaths, String> {
    if cfg!(debug_assertions) {
        let mut paths = StoragePaths::discover()?;
        paths.root.push("FrpcPilot-GPUI-preview");
        return Ok(paths);
    }
    Ok(StoragePaths {
        root: dirs::data_local_dir()
            .ok_or("Cannot find the user data directory")?
            .join(APP_NAME),
    })
}

pub fn autostart() -> Result<AutoLaunch, String> {
    if cfg!(debug_assertions) {
        return Err("Autostart requires a release build".into());
    }
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let path = if cfg!(target_os = "linux") {
        std::env::var_os("APPIMAGE").map_or(executable, PathBuf::from)
    } else {
        executable
    };
    let mut entry = AutoLaunchBuilder::new();
    #[cfg(target_os = "macos")]
    {
        if !path
            .ancestors()
            .any(|parent| parent.extension().is_some_and(|ext| ext == "app"))
        {
            return Err("Autostart requires an installed macOS app bundle".into());
        }
        entry.set_macos_launch_mode(MacOSLaunchMode::SMAppService);
    }
    entry
        .set_app_name(APP_ID)
        .set_app_path(path.to_str().ok_or("Unsupported executable path")?)
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|error| error.to_string())
}

#[derive(Clone, Copy)]
pub enum TrayAction {
    Show,
    Start,
    Stop,
    Quit,
}

impl TrayAction {
    fn id(self) -> &'static str {
        match self {
            Self::Show => "preview-show",
            Self::Start => "preview-start",
            Self::Stop => "preview-stop",
            Self::Quit => "preview-quit",
        }
    }
}

pub struct Tray {
    #[cfg(not(target_os = "linux"))]
    native: NativeTray,
    #[cfg(target_os = "linux")]
    updates: std::sync::mpsc::Sender<([String; 4], bool, bool)>,
}

impl Tray {
    pub fn new() -> Result<Self, String> {
        #[cfg(not(target_os = "linux"))]
        return Ok(Self {
            native: NativeTray::new()?,
        });

        #[cfg(target_os = "linux")]
        {
            let (ready, initialized) = std::sync::mpsc::sync_channel(1);
            let (updates, requests) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let tray = gtk::init()
                    .map_err(|error| error.to_string())
                    .and_then(|()| NativeTray::new());
                match tray {
                    Ok(tray) => {
                        if ready.send(Ok(())).is_err() {
                            return;
                        }
                        gtk::glib::timeout_add_local(Duration::from_millis(150), move || {
                            loop {
                                match requests.try_recv() {
                                    Ok((labels, start, stop)) => tray.update(labels, start, stop),
                                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                        gtk::main_quit();
                                        return gtk::glib::ControlFlow::Break;
                                    }
                                }
                            }
                            gtk::glib::ControlFlow::Continue
                        });
                        gtk::main();
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            });
            initialized
                .recv_timeout(Duration::from_secs(2))
                .map_err(|error| error.to_string())??;
            Ok(Self { updates })
        }
    }

    pub fn update(&self, labels: [String; 4], start: bool, stop: bool) {
        #[cfg(not(target_os = "linux"))]
        self.native.update(labels, start, stop);
        #[cfg(target_os = "linux")]
        let _ = self.updates.send((labels, start, stop));
    }

    pub fn actions() -> impl Iterator<Item = TrayAction> {
        MenuEvent::receiver()
            .try_iter()
            .filter_map(|event| ACTIONS.into_iter().find(|action| action.id() == event.id.0))
    }
}

const ACTIONS: [TrayAction; 4] = [
    TrayAction::Show,
    TrayAction::Start,
    TrayAction::Stop,
    TrayAction::Quit,
];

struct NativeTray {
    _icon: TrayIcon,
    items: [MenuItem; 4],
}

impl NativeTray {
    fn new() -> Result<Self, String> {
        let image = image::load_from_memory(include_bytes!("../../icons/32x32.png"))
            .map_err(|error| error.to_string())?
            .into_rgba8();
        let (width, height) = image.dimensions();
        let icon =
            Icon::from_rgba(image.into_raw(), width, height).map_err(|error| error.to_string())?;
        let menu = Menu::new();
        let items = ACTIONS.map(|action| MenuItem::with_id(action.id(), "", false, None));
        for item in &items {
            menu.append(item).map_err(|error| error.to_string())?;
        }
        let icon = TrayIconBuilder::new()
            .with_id(APP_ID)
            .with_tooltip(APP_NAME)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self { _icon: icon, items })
    }

    fn update(&self, labels: [String; 4], start: bool, stop: bool) {
        for ((item, label), enabled) in self.items.iter().zip(labels).zip([true, start, stop, true])
        {
            item.set_text(label);
            item.set_enabled(enabled);
        }
    }
}
