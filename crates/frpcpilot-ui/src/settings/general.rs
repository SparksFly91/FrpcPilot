use frpcpilot_core::prefs::keys;
use frpcpilot_platform::autostart;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::select::Select;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::{SettingsView, description, persist, section};
use crate::page_controls::notify;
use crate::window_close::{self, Behavior, Choice};

impl SettingsView {
    pub(super) fn load_autostart(
        &mut self,
        requested: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.autostart_busy || !autostart::is_supported() {
            return;
        }
        self.autostart_busy = true;
        self.autostart_error = None;
        cx.notify();
        let operation = cx.background_spawn(async move {
            let write = requested.map(autostart::set_enabled).transpose();
            let current = autostart::is_enabled();
            (write, current)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (write, current) = operation.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.autostart_busy = false;
                    let error = match current {
                        Ok(state) => {
                            view.autostart = Some(state);
                            write.err()
                        }
                        Err(error) => {
                            view.autostart = None;
                            Some(error)
                        }
                    };
                    if let Some(error) = error {
                        view.autostart_error = Some(error.clone());
                        if requested.is_some() {
                            notify(window, cx, error, NotificationType::Error);
                        }
                    } else if let Some(value) = requested {
                        let key = if value {
                            "settings.general.autostartEnabled"
                        } else {
                            "settings.general.autostartDisabled"
                        };
                        notify(window, cx, t!(key).to_string(), NotificationType::Success);
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    pub(super) fn general(&self, cx: &mut Context<Self>) -> Div {
        let (behavior, choice) = window_close::preferences(cx);
        let tray = window_close::available(cx);
        let mut behaviors = h_flex().gap_2().flex_wrap();
        for option in Behavior::ALL {
            behaviors = behaviors.child(
                v_flex()
                    .flex_1()
                    .min_w(px(165.))
                    .gap_1()
                    .child(
                        Button::new(option.key())
                            .w_full()
                            .label(t!(option.key()).to_string())
                            .when(behavior == option, |button| button.primary())
                            .on_click(move |_, window, cx| {
                                if persist(window, cx, keys::CLOSE_BEHAVIOR, option.value().into())
                                {
                                    cx.refresh_windows();
                                }
                            }),
                    )
                    .child(description(option.description(), cx)),
            );
        }
        let mut choices = h_flex().gap_2().flex_wrap();
        for option in Choice::ALL {
            choices = choices.child(
                v_flex()
                    .flex_1()
                    .min_w(px(165.))
                    .gap_1()
                    .child(
                        Button::new(option.key())
                            .w_full()
                            .label(t!(option.key()).to_string())
                            .when(
                                choice == option && (tray || option != Choice::Tray),
                                |button| button.primary(),
                            )
                            .disabled(option == Choice::Tray && !tray)
                            .on_click(move |_, window, cx| {
                                if persist(window, cx, keys::CLOSE_CHOICE, option.value().into()) {
                                    cx.refresh_windows();
                                }
                            }),
                    )
                    .child(description(
                        if option == Choice::Tray && !tray {
                            "closeDialog.trayUnavailable"
                        } else {
                            option.description()
                        },
                        cx,
                    )),
            );
        }
        v_flex()
            .gap_3()
            .w_full()
            .child(
                section("settings.general.language", cx)
                    .child(
                        Select::new(&self.language)
                            .w(px(180.))
                            .accessibility_label(t!("settings.general.language").to_string()),
                    )
                    .child(description("settings.general.languageTip", cx)),
            )
            .child(
                section("settings.general.autostart", cx)
                    .child(
                        h_flex()
                            .gap_3()
                            .justify_between()
                            .child(description(
                                if autostart::is_supported() {
                                    "settings.general.autostartTip"
                                } else {
                                    "settings.general.autostartRequiresRelease"
                                },
                                cx,
                            ))
                            .child(
                                Switch::new("settings-autostart")
                                    .checked(self.autostart.unwrap_or(false))
                                    .disabled(self.autostart_busy || self.autostart.is_none())
                                    .accessibility_label(
                                        t!("settings.general.autostart").to_string(),
                                    )
                                    .on_change(cx.listener(|view, value: &bool, window, cx| {
                                        view.load_autostart(Some(*value), window, cx)
                                    })),
                            ),
                    )
                    .when_some(self.autostart_error.clone(), |section, error| {
                        section.child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .text_color(cx.theme().danger)
                                        .child(error),
                                )
                                .child(
                                    Button::new("settings-autostart-retry")
                                        .label(t!("frp.refresh").to_string())
                                        .on_click(cx.listener(
                                            |view, _: &ClickEvent, window, cx| {
                                                view.load_autostart(None, window, cx)
                                            },
                                        )),
                                ),
                        )
                    }),
            )
            .child(
                section("settings.general.closeBehavior", cx)
                    .child(behaviors)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t!("settings.general.closeAction").to_string()),
                    )
                    .child(choices),
            )
            .child(
                section("onboarding.title", cx).child(
                    h_flex()
                        .gap_3()
                        .justify_between()
                        .child(description("onboarding.replayDescription", cx))
                        .child(
                            Button::new("settings-replay")
                                .flex_shrink_0()
                                .label(t!("onboarding.replay").to_string())
                                .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                    let _ = view
                                        .owner
                                        .update(cx, |root, cx| root.replay_onboarding(window, cx));
                                })),
                        ),
                ),
            )
    }
}
