use frpcpilot_core::prefs::keys;
use gpui_kit::assets::IconName;
use gpui_kit::base::{Transition, transition};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::{AppRoot, NavPage};
use crate::{page_controls::panel, settings::persist, theme};

const COLLAPSED_WIDTH: Pixels = px(72.);
const EXPANDED_WIDTH: Pixels = px(224.);

impl AppRoot {
    pub(super) fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let border = cx.theme().border.opacity(0.6);
        let policy = {
            let motion = cx.theme().motion_tokens();
            Transition::new(motion.duration_normal).easing(motion.easing_move.clone())
        };
        let (target_width, toggle_icon, toggle_label) = if self.sidebar_collapsed {
            (COLLAPSED_WIDTH, IconName::PanelLeftOpen, t!("sidebar.expand"))
        } else {
            (EXPANDED_WIDTH, IconName::PanelLeftClose, t!("sidebar.collapse"))
        };
        let width = transition("sidebar-width", target_width, policy, window, cx);
        // Keep icons and labels in step with the animated width instead of
        // snapping them between their expanded and collapsed positions.
        let reveal = ((width - COLLAPSED_WIDTH) / (EXPANDED_WIDTH - COLLAPSED_WIDTH))
            .clamp(0., 1.);
        let compact = reveal < 0.5;
        let toggle = self
            .sidebar_button(
                "sidebar-toggle",
                toggle_label.to_string(),
                toggle_icon,
                reveal,
            )
            .aria_expanded(!self.sidebar_collapsed)
            .on_click(cx.listener(|app, _: &ClickEvent, window, cx| {
                let collapsed = !app.sidebar_collapsed;
                if persist(window, cx, keys::SIDEBAR_COLLAPSED, collapsed.to_string()) {
                    app.sidebar_collapsed = collapsed;
                    cx.notify();
                }
            }));

        panel(cx)
            .rounded(px(theme::tokens(cx).radius_lg))
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(width)
            .h_full()
            .p_2()
            .child(
                v_flex()
                    .id("sidebar-pages")
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .children(NavPage::MAIN.map(|page| self.sidebar_page(page, reveal, cx))),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(border)
                    .pt_3()
                    .child(div().px_1().child(self.activity.render(
                        "sidebar-activity",
                        compact,
                        cx,
                    )))
                    .child(
                        v_flex()
                            .mt_3()
                            .pt_2()
                            .gap_1()
                            .border_t_1()
                            .border_color(border)
                            .child(self.sidebar_page(NavPage::Settings, reveal, cx))
                            .child(toggle),
                    ),
            )
    }

    fn sidebar_page(&self, page: NavPage, reveal: f32, cx: &mut Context<Self>) -> Button {
        let accent: Hsla = theme::tokens(cx).accent.into();
        self.sidebar_button(page.element_id(), page.label(), page.icon(), reveal)
            .when(page == self.active, |button| {
                button.bg(accent.opacity(0.12)).text_color(accent)
            })
            .on_click(cx.listener(move |app, _: &ClickEvent, window, cx| {
                app.navigate(page, window, cx);
            }))
    }

    fn sidebar_button(
        &self,
        id: &'static str,
        label: String,
        icon: IconName,
        reveal: f32,
    ) -> Button {
        // At rest the 16 px icon is inset 20 px in the 72 px rail, which
        // centers it. During the transition its inset eases back to 12 px.
        let icon_inset = px(20. - 8. * reveal);
        Button::new(id)
            .ghost()
            .w_full()
            .h(px(40.))
            .px_0()
            .pl(icon_inset)
            .pr_3()
            .accessibility_label(label.clone())
            .when(self.sidebar_collapsed, |button| {
                button.tooltip(label.clone())
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(Icon::new(icon).size(px(16.)).flex_shrink_0())
                    .child(div().min_w_0().truncate().opacity(reveal).child(label)),
            )
    }
}
