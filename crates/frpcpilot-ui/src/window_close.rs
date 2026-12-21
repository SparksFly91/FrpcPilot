use std::collections::BTreeMap;
use std::time::Duration;

use frpcpilot_core::prefs::keys;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{page_controls::notify, services::Services};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Tray,
    Exit,
}

impl Choice {
    pub(crate) const ALL: [Self; 2] = [Self::Tray, Self::Exit];
    pub(crate) fn value(self) -> &'static str {
        match self {
            Self::Tray => "tray",
            Self::Exit => "exit",
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Tray => "closeDialog.tray",
            Self::Exit => "closeDialog.exit",
        }
    }
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Tray => "closeDialog.trayDesc",
            Self::Exit => "closeDialog.exitDesc",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Behavior {
    Ask,
    Remember,
}

impl Behavior {
    pub(crate) const ALL: [Self; 2] = [Self::Ask, Self::Remember];
    pub(crate) fn value(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Remember => "remember",
        }
    }
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Ask => "closeDialog.ask",
            Self::Remember => "closeDialog.remember",
        }
    }
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::Ask => "closeDialog.askDesc",
            Self::Remember => "closeDialog.rememberDesc",
        }
    }
}

pub(crate) fn preferences(cx: &App) -> (Behavior, Choice) {
    let prefs = &cx.global::<Services>().preferences;
    match prefs.get(keys::CLOSE_BEHAVIOR).as_deref() {
        Some("tray") => (Behavior::Remember, Choice::Tray),
        Some("quit" | "exit") => (Behavior::Remember, Choice::Exit),
        value => {
            let behavior = if value == Some("remember") {
                Behavior::Remember
            } else {
                Behavior::Ask
            };
            let choice = if matches!(
                prefs.get(keys::CLOSE_CHOICE).as_deref(),
                Some("exit" | "quit")
            ) {
                Choice::Exit
            } else {
                Choice::Tray
            };
            (behavior, choice)
        }
    }
}

struct NativeTray {
    icon: TrayIcon,
    show: MenuItem,
    quit: MenuItem,
}

impl NativeTray {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let rgba = image::load_from_memory(include_bytes!("../../../assets/icons/32x32.png"))?
            .into_rgba8();
        let (width, height) = rgba.dimensions();
        let icon = Icon::from_rgba(rgba.into_raw(), width, height)?;
        let menu = Menu::new();
        let show = MenuItem::new(t!("tray.show").as_ref(), true, None);
        let quit = MenuItem::new(t!("tray.quit").as_ref(), true, None);
        menu.append_items(&[&show, &quit])?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("FrpcPilot")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()?;
        Ok(Self { icon, show, quit })
    }
}

struct Lifecycle {
    tray: Option<NativeTray>,
    confirming: bool,
    installing_update: bool,
}
impl Global for Lifecycle {}

pub(crate) fn available(cx: &App) -> bool {
    cx.try_global::<Lifecycle>()
        .is_some_and(|lifecycle| lifecycle.tray.is_some())
}

pub(crate) fn set_installing_update(cx: &mut App, installing: bool) {
    let lifecycle = cx.global_mut::<Lifecycle>();
    lifecycle.installing_update = installing;
    if let Some(tray) = &lifecycle.tray {
        tray.quit.set_enabled(!installing);
    }
}

pub(crate) fn language_changed(cx: &App) {
    if let Some(tray) = cx
        .try_global::<Lifecycle>()
        .and_then(|state| state.tray.as_ref())
    {
        tray.show.set_text(t!("tray.show").as_ref());
        tray.quit.set_text(t!("tray.quit").as_ref());
    }
}

pub(crate) fn install(window: &mut Window, cx: &mut App) {
    let tray = match NativeTray::new() {
        Ok(tray) => Some(tray),
        Err(error) => {
            tracing::warn!("Cannot create the FrpcPilot tray icon: {error}");
            None
        }
    };
    let ids = tray.as_ref().map(|tray| {
        (
            tray.icon.id().clone(),
            tray.show.id().clone(),
            tray.quit.id().clone(),
        )
    });
    cx.set_global(Lifecycle {
        tray,
        confirming: false,
        installing_update: false,
    });
    window.on_window_should_close(cx, |window, cx| {
        request(window, cx);
        false
    });
    if let Some((icon, show, quit)) = ids {
        let executor = cx.background_executor().clone();
        window.spawn(cx, async move |cx| loop {
            executor.timer(Duration::from_millis(150)).await;
            let clicked = TrayIconEvent::receiver().try_iter().any(|event| matches!(event,
                TrayIconEvent::Click { id, button: MouseButton::Left, button_state: MouseButtonState::Up, .. } if id == icon));
            let events: Vec<_> = MenuEvent::receiver().try_iter().collect();
            if events.iter().any(|event| event.id == quit) {
                let quit_requested = cx.update(|_, cx| {
                    if cx.global::<Lifecycle>().installing_update {
                        return false;
                    }
                    cx.quit();
                    true
                });
                if !matches!(quit_requested, Ok(false)) {
                    break;
                }
            }
            if cx.update(|window, cx| {
                if clicked || events.iter().any(|event| event.id == show) { reveal(window, cx); }
            }).is_err() { break; }
        }).detach();
    }
}

fn reveal(window: &mut Window, cx: &mut App) {
    #[cfg(target_os = "windows")]
    show_native_window(window, windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW);
    cx.activate(true);
    window.activate_window();
}

#[cfg(target_os = "windows")]
fn show_native_window(window: &Window, command: i32) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(window) = handle.as_raw()
    {
        // GPUI owns this HWND and the callback runs on the UI thread.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(window.hwnd.get() as _, command)
        };
    }
}

fn apply(choice: Choice, window: &mut Window, cx: &mut App) {
    if choice == Choice::Tray && available(cx) {
        #[cfg(target_os = "windows")]
        show_native_window(window, windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);
        #[cfg(target_os = "macos")]
        cx.hide();
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        window.minimize_window();
    } else {
        cx.defer(|cx| cx.quit());
    }
}

pub(crate) fn request(window: &mut Window, cx: &mut App) {
    let lifecycle = cx.global::<Lifecycle>();
    if lifecycle.confirming || lifecycle.installing_update {
        return;
    }
    let (behavior, choice) = preferences(cx);
    let has_tray = available(cx);
    if behavior == Behavior::Remember && (choice == Choice::Exit || has_tray) {
        apply(choice, window, cx);
        return;
    }
    if behavior == Behavior::Remember && !has_tray {
        notify(
            window,
            cx,
            t!("closeDialog.trayUnavailable").to_string(),
            NotificationType::Warning,
        );
    }
    cx.update_global::<Lifecycle, _>(|state, _| state.confirming = true);
    let form = cx.new(|_| CloseForm {
        choice: if has_tray { choice } else { Choice::Exit },
        behavior: Behavior::Ask,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t!("closeDialog.title").to_string())
            .w(px(480.))
            .on_close(|_, _, cx| clear_confirmation(cx))
            .child(form.clone())
    });
}

fn clear_confirmation(cx: &mut App) {
    cx.update_global::<Lifecycle, _>(|state, _| state.confirming = false);
}

struct CloseForm {
    choice: Choice,
    behavior: Behavior,
}

impl Render for CloseForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut choices = h_flex().gap_2().flex_wrap();
        for choice in Choice::ALL {
            choices = choices.child(
                Button::new(choice.key())
                    .label(t!(choice.key()).to_string())
                    .when(choice == self.choice, |error| error.primary())
                    .disabled(choice == Choice::Tray && !available(cx))
                    .on_click(cx.listener(move |form, _: &ClickEvent, _, cx| {
                        form.choice = choice;
                        cx.notify();
                    })),
            );
        }
        let mut behavior = h_flex().gap_2().flex_wrap();
        for option in Behavior::ALL {
            behavior = behavior.child(
                Button::new(option.key())
                    .label(t!(option.key()).to_string())
                    .when(option == self.behavior, |button| button.primary())
                    .on_click(cx.listener(move |form, _: &ClickEvent, _, cx| {
                        form.behavior = option;
                        cx.notify();
                    })),
            );
        }
        v_flex()
            .gap_2()
            .child(choices)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(self.choice.description()).to_string()),
            )
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(t!("closeDialog.behavior").to_string()),
            )
            .child(behavior)
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(self.behavior.description()).to_string()),
            )
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("close-cancel")
                            .label(t!("common.cancel").to_string())
                            .on_click(|_, window, cx| {
                                clear_confirmation(cx);
                                window.close_dialog(cx);
                            }),
                    )
                    .child(
                        Button::new("close-confirm")
                            .primary()
                            .label(t!("common.confirm").to_string())
                            .on_click(cx.listener(|form, _: &ClickEvent, window, cx| {
                                let values = BTreeMap::from([
                                    (keys::CLOSE_BEHAVIOR.into(), form.behavior.value().into()),
                                    (keys::CLOSE_CHOICE.into(), form.choice.value().into()),
                                ]);
                                if let Err(error) =
                                    cx.global::<Services>().preferences.set_many(values)
                                {
                                    notify(window, cx, error.to_string(), NotificationType::Error);
                                    return;
                                }
                                clear_confirmation(cx);
                                window.close_dialog(cx);
                                cx.refresh_windows();
                                apply(form.choice, window, cx);
                            })),
                    ),
            )
    }
}
