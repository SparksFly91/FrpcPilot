use frpcpilot_core::prefs::keys;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogFooter, DialogId};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use crate::app::{AppRoot, NavPage};
use crate::{settings::persist, theme};

const STEPS: [(NavPage, &str, &str); 4] = [
    (
        NavPage::Servers,
        "onboarding.serversTitle",
        "onboarding.serversDescription",
    ),
    (
        NavPage::Tunnels,
        "onboarding.tunnelsTitle",
        "onboarding.tunnelsDescription",
    ),
    (
        NavPage::Downloads,
        "onboarding.downloadTitle",
        "onboarding.downloadDescription",
    ),
    (
        NavPage::Dashboard,
        "onboarding.dashboardTitle",
        "onboarding.dashboardDescription",
    ),
];

pub(crate) fn replay(owner: WeakEntity<AppRoot>, window: &mut Window, cx: &mut App) {
    let state = cx.new(|_| Tour {
        step: 0,
        owner,
        dialog: None,
    });
    let content = state.clone();
    let dialog = window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .title(t!("onboarding.title").to_string())
            .w(px(460.))
            .bg(theme::dialog_fill(cx))
            .overlay_closable(false)
            .on_close(|_, window, cx| {
                persist(window, cx, keys::ONBOARDING_DISMISSED, "true".into());
            })
            .child(content.clone())
    });
    state.update(cx, |tour, _| tour.dialog = Some(dialog));
}

struct Tour {
    step: usize,
    owner: WeakEntity<AppRoot>,
    dialog: Option<DialogId>,
}

impl Tour {
    fn step_to(&mut self, step: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.step = step;
        let _ = self
            .owner
            .update(cx, |root, cx| root.navigate(STEPS[step].0, window, cx));
        cx.notify();
    }
}

impl Render for Tour {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, title, message) = STEPS[self.step];
        let last = self.step + 1 == STEPS.len();
        v_flex()
            .gap_3()
            .child(div().font_semibold().child(t!(title).to_string()))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(message).to_string()),
            )
            .child(
                DialogFooter::new()
                    .when(self.step > 0, |footer| {
                        footer.child(
                            Button::new("tour-previous")
                                .label(t!("onboarding.previous").to_string())
                                .on_click(cx.listener(|tour, _: &ClickEvent, window, cx| {
                                    tour.step_to(tour.step - 1, window, cx);
                                })),
                        )
                    })
                    .child(
                        Button::new("tour-next")
                            .primary()
                            .label(
                                t!(if last {
                                    "onboarding.finish"
                                } else {
                                    "onboarding.next"
                                })
                                .to_string(),
                            )
                            .on_click(cx.listener(move |tour, _: &ClickEvent, window, cx| {
                                if last {
                                    persist(window, cx, keys::ONBOARDING_DISMISSED, "true".into());
                                    if let Some(id) = tour.dialog {
                                        window.close_dialog_by_id(id, cx);
                                    }
                                } else {
                                    tour.step_to(tour.step + 1, window, cx);
                                }
                            })),
                    ),
            )
    }
}
