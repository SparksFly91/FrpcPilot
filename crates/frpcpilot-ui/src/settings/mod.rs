mod about;
mod appearance;
mod general;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::prefs::keys;

pub(crate) use about::{UpdateCheck, open_repository};

use crate::app::AppRoot;
use crate::i18n;
use crate::page_controls::{Choice, ChoiceState, choices, notify, panel};
use crate::services::Services;
use crate::theme::{self, Appearance, ThemeMode};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Appearance,
    About,
}

impl Tab {
    const ALL: [Self; 3] = [Self::General, Self::Appearance, Self::About];

    fn key(self) -> &'static str {
        match self {
            Self::General => "settings.menu.general",
            Self::Appearance => "settings.menu.appearance",
            Self::About => "settings.menu.about",
        }
    }
}

#[derive(Clone, Copy)]
enum Transparency {
    Card,
    Modal,
    Overlay,
}

impl Transparency {
    fn key(self) -> &'static str {
        match self {
            Self::Card => keys::CARD_TRANSPARENCY,
            Self::Modal => keys::MODAL_TRANSPARENCY,
            Self::Overlay => keys::OVERLAY_TRANSPARENCY,
        }
    }

    fn default_value(self) -> u8 {
        match self {
            Self::Card => 55,
            Self::Modal => 38,
            Self::Overlay => 82,
        }
    }

    fn preview(self, appearance: &mut Appearance, value: u8) {
        match self {
            Self::Card => appearance.card = value,
            Self::Modal => appearance.modal = value,
            Self::Overlay => appearance.overlay = value,
        }
    }
}

pub(crate) struct SettingsView {
    owner: WeakEntity<AppRoot>,
    tab: Tab,
    language: Entity<ChoiceState>,
    card: Entity<SliderState>,
    modal: Entity<SliderState>,
    overlay: Entity<SliderState>,
    _subscriptions: Vec<Subscription>,
    autostart: Option<bool>,
    autostart_busy: bool,
    autostart_error: Option<String>,
    importing: bool,
    updates: Entity<UpdateCheck>,
}

impl SettingsView {
    pub(crate) fn new(
        owner: WeakEntity<AppRoot>,
        updates: Entity<UpdateCheck>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = cx.new(|cx| {
            choices(
                i18n::locale_options()
                    .into_iter()
                    .map(|(code, label)| Choice(code, label.into()))
                    .collect(),
                &i18n::current_locale(),
                window,
                cx,
            )
        });
        let appearance = cx.global::<Appearance>();
        let (card, modal, overlay) = (appearance.card, appearance.modal, appearance.overlay);
        let mut slider = |value| {
            cx.new(|_| {
                SliderState::new()
                    .min(0.)
                    .max(100.)
                    .step(1.)
                    .default_value(f32::from(value))
            })
        };
        let (card, modal, overlay) = (slider(card), slider(modal), slider(overlay));
        let mut subscriptions = vec![cx.subscribe_in(
            &language,
            window,
            |view, _, event: &SelectEvent<_>, window, cx| {
                if let SelectEvent::Confirm(Some(locale)) = *event {
                    let owner = view.owner.clone();
                    window.defer(cx, move |window, cx| {
                        let _ =
                            owner.update(cx, |owner, cx| owner.select_language(locale, window, cx));
                    });
                }
            },
        )];
        subscriptions.push(cx.observe(&updates, |_, _, cx| cx.notify()));
        for (field, state) in [
            (Transparency::Card, &card),
            (Transparency::Modal, &modal),
            (Transparency::Overlay, &overlay),
        ] {
            subscriptions.push(cx.subscribe_in(
                state,
                window,
                move |_, slider, event: &SliderEvent, window, cx| {
                    let (value, commit) = match event {
                        SliderEvent::Change(SliderValue::Single(value)) => (*value, false),
                        SliderEvent::Release(SliderValue::Single(value)) => (*value, true),
                        _ => return,
                    };
                    let mut value = value.round().clamp(0., 100.) as u8;
                    if commit && !persist(window, cx, field.key(), value.to_string()) {
                        value = cx
                            .global::<Services>()
                            .preferences
                            .get(field.key())
                            .and_then(|v| v.parse::<u8>().ok())
                            .map(|v| v.min(100))
                            .unwrap_or_else(|| field.default_value());
                        slider.update(cx, |state, cx| {
                            state.set_value(f32::from(value), window, cx)
                        });
                    }
                    cx.update_global::<Appearance, _>(|appearance, _| {
                        field.preview(appearance, value)
                    });
                    cx.refresh_windows();
                    cx.notify();
                },
            ));
        }
        Self {
            owner,
            tab: Tab::General,
            language,
            card,
            modal,
            overlay,
            _subscriptions: subscriptions,
            autostart: None,
            autostart_busy: false,
            autostart_error: None,
            importing: false,
            updates,
        }
    }

    pub(crate) fn entered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tab {
            Tab::General => self.load_autostart(None, window, cx),
            Tab::About => self
                .updates
                .update(cx, |update, cx| update.check_once(window, cx)),
            _ => {}
        }
    }

    pub(crate) fn sync_language(&self, locale: &'static str, window: &mut Window, cx: &mut App) {
        self.language.update(cx, |state, cx| {
            state.set_selected_value(&locale, window, cx);
        });
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut tabs = panel(cx)
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(138.))
            .h_full()
            .p_2()
            .gap_1();
        for tab in Tab::ALL {
            let selected = self.tab == tab;
            let label = t!(tab.key()).to_string();
            tabs = tabs.child(
                Button::new(tab.key())
                    .w_full()
                    .accessibility_label(label.clone())
                    .child(div().w_full().text_left().truncate().child(label))
                    .when(selected, |button| button.primary())
                    .when(!selected, |button| button.ghost())
                    .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.tab = tab;
                        view.entered(window, cx);
                        cx.notify();
                    })),
            );
        }
        let body = match self.tab {
            Tab::General => self.general(cx),
            Tab::Appearance => self.appearance(cx),
            Tab::About => self.about(cx),
        };
        h_flex()
            .size_full()
            .items_start()
            .gap_3()
            .child(tabs)
            .child(
                div()
                    .id(SharedString::from(format!(
                        "settings-scroll-{}",
                        self.tab.key()
                    )))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().gap_3().pr_1().pb_2().child(body)),
            )
    }
}

pub(crate) fn persist(window: &mut Window, cx: &mut App, key: &'static str, value: String) -> bool {
    if let Err(error) = cx.global::<Services>().preferences.set(key, value) {
        notify(window, cx, error.to_string(), NotificationType::Error);
        return false;
    }
    true
}

pub(crate) fn select_theme(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    if persist(window, cx, keys::THEME, mode.as_str().into()) {
        theme::apply(cx, mode);
    }
}

fn section(title: &str, cx: &App) -> Div {
    panel(cx)
        .flex()
        .flex_col()
        .min_w_0()
        .px_4()
        .py_3()
        .gap_3()
        .child(div().text_sm().font_semibold().child(t!(title).to_string()))
}

fn description(key: &str, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(t!(key).to_string())
}
