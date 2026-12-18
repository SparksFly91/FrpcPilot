use frpcpilot_core::{background, prefs::keys};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::{SettingsView, description, persist, section};
use crate::assets::BACKGROUNDS;
use crate::page_controls::notify;
use crate::services::Services;
use crate::theme::{self, Appearance, BackgroundChoice, ThemeMode};

impl SettingsView {
    pub(super) fn appearance(&self, cx: &mut Context<Self>) -> Div {
        let mode = cx
            .global::<Services>()
            .preferences
            .get(keys::THEME)
            .map(|mode| ThemeMode::from_preference(&mode))
            .unwrap_or_default();
        let appearance = cx.global::<Appearance>();
        let (overlay, card, modal) = (appearance.overlay, appearance.card, appearance.modal);
        let preview = appearance
            .image(appearance.background)
            .or_else(|| appearance.image(BackgroundChoice::Builtin(0)));
        let custom = appearance.custom_image.is_some();
        let mut modes = h_flex().flex_wrap().gap_2();
        for (value, key) in [
            (ThemeMode::Light, "settings.appearance.light"),
            (ThemeMode::Dark, "settings.appearance.dark"),
            (ThemeMode::System, "settings.appearance.system"),
        ] {
            modes = modes.child(
                Button::new(key)
                    .label(t!(key).to_string())
                    .when(value == mode, |button| button.primary())
                    .on_click(move |_, window, cx| {
                        if persist(window, cx, keys::THEME, value.as_str().into()) {
                            theme::apply(cx, value);
                        }
                    }),
            );
        }
        let mut grid = div()
            .grid()
            .grid_cols(3)
            .gap_2()
            .w_full()
            .child(self.background_tile(BackgroundChoice::None, "settings.appearance.none", cx));
        for index in 0..BACKGROUNDS.len() {
            grid = grid.child(self.background_tile(
                BackgroundChoice::Builtin(index),
                &format!("settings.appearance.bg{}", index + 1),
                cx,
            ));
        }
        if custom {
            grid = grid.child(self.background_tile(
                BackgroundChoice::Custom,
                "settings.appearance.customBackground",
                cx,
            ));
        }
        v_flex()
            .gap_3()
            .w_full()
            .child(
                section("settings.appearance.themeMode", cx)
                    .child(modes)
                    .child(description("settings.appearance.themeModeTip", cx)),
            )
            .child(
                section("settings.appearance.background", cx)
                    .child(grid)
                    .child(
                        Button::new("settings-custom-background")
                            .label(
                                t!(if custom {
                                    "settings.appearance.changeCustomBackground"
                                } else {
                                    "settings.appearance.chooseCustomBackground"
                                })
                                .to_string(),
                            )
                            .loading(self.importing)
                            .disabled(self.importing)
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.choose_background(window, cx)
                            })),
                    ),
            )
            .child(
                section("settings.appearance.backgroundOverlay", cx)
                    .child(slider(
                        "settings.appearance.overlayTransparency",
                        &self.overlay,
                        overlay,
                    ))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(110.))
                            .rounded_lg()
                            .overflow_hidden()
                            .when_some(preview, |preview, source| {
                                preview.child(
                                    img(source)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .child(div().absolute().inset_0().bg(theme::overlay_color(cx)))
                            .child(
                                div()
                                    .relative()
                                    .m_3()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(cx.theme().background)
                                    .text_sm()
                                    .child(
                                        t!("settings.appearance.backgroundOverlayPreview")
                                            .to_string(),
                                    ),
                            ),
                    ),
            )
            .child(
                section("settings.appearance.glass", cx)
                    .child(slider(
                        "settings.appearance.cardTransparency",
                        &self.card,
                        card,
                    ))
                    .child(slider(
                        "settings.appearance.modalTransparency",
                        &self.modal,
                        modal,
                    ))
                    .child(description("settings.appearance.glassTip", cx)),
            )
    }

    fn background_tile(
        &self,
        choice: BackgroundChoice,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Button {
        let appearance = cx.global::<Appearance>();
        let selected = appearance.background == choice;
        let preview = appearance.image(choice);
        let title = t!(label).to_string();
        let id: SharedString = format!("settings-bg-{}", choice.preference()).into();
        Button::new(id)
            .ghost()
            .w_full()
            .h(px(95.))
            .p_1()
            .border_1()
            .border_color(if selected {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .accessibility_label(title.clone())
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(60.))
                            .rounded_md()
                            .overflow_hidden()
                            .bg(cx.theme().muted)
                            .when_some(preview, |tile, source| {
                                tile.child(img(source).size_full().object_fit(ObjectFit::Cover))
                            }),
                    )
                    .child(div().text_xs().truncate().child(title)),
            )
            .on_click(move |_, window, cx| select_background(choice, window, cx))
    }

    fn choose_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.importing {
            return;
        }
        self.importing = true;
        cx.notify();
        let paths = cx.global::<Services>().initialized.paths.clone();
        let title = t!("settings.appearance.chooseCustomBackground").to_string();
        let operation = cx.background_spawn(async move {
            let Some(source) = frpcpilot_platform::dialogs::pick_background_image(&title) else {
                return Ok(None);
            };
            let path = background::import_custom_background(&paths, &source)?;
            theme::custom_image(&path).map(Some)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = operation.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.importing = false;
                    match result {
                        Ok(Some(image)) => {
                            cx.update_global::<Appearance, _>(|appearance, _| {
                                appearance.custom_image = Some(image)
                            });
                            select_background(BackgroundChoice::Custom, window, cx);
                        }
                        Ok(None) => {}
                        Err(error) => notify(window, cx, error, NotificationType::Error),
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }
}

fn select_background(value: BackgroundChoice, window: &mut Window, cx: &mut App) {
    if persist(window, cx, keys::BACKGROUND, value.preference()) {
        cx.update_global::<Appearance, _>(|appearance, _| appearance.background = value);
        cx.refresh_windows();
    }
}

fn slider(key: &str, state: &Entity<SliderState>, value: u8) -> Div {
    let label = t!(key).to_string();
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .text_sm()
                .child(label.clone())
                .child(format!("{value}%")),
        )
        .child(Slider::new(state).w_full().accessibility_label(label))
}
