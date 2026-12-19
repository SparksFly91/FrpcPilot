pub(crate) const APP_ID: &str = "com.frpcpilot.app";

#[cfg(target_os = "macos")]
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icons/icon.png");

#[cfg(target_os = "macos")]
pub(crate) fn set_dock_icon() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(ICON_PNG);
    if let Some(icon) = NSImage::initWithData(main_thread.alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        // AppKit is running on the main thread and retains the assigned image.
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
}

#[cfg(windows)]
pub(crate) fn set_window_icon(window: &gpui_kit::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, ICON_SMALL, LoadIconW, SendMessageW, WM_SETICON,
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    // Resource 101 is the shared icon from scripts/frpcpilot.rc. GPUI owns the HWND.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let icon = LoadIconW(module, 101 as *const u16);
        if !icon.is_null() {
            let hwnd = handle.hwnd.get() as _;
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon as isize);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    let icon = image::load_from_memory(include_bytes!("../../../assets/icons/128x128.png")).ok()?;
    Some(std::sync::Arc::new(icon.into_rgba8()))
}
