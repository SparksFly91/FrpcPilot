use frpcpilot_core::prefs::keys;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::{AppRoot, NavPage};
use crate::{page_controls::panel, settings::persist, theme};

impl AppRoot {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let border = cx.theme().border.opacity(0.6);
        let (width, toggle_icon, toggle_label) = if self.sidebar_collapsed {
            (72., IconName::PanelLeftOpen, t!("sidebar.expand"))
        } else {
            (224., IconName::PanelLeftClose, t!("sidebar.collapse"))
        };
        let toggle = self
            .sidebar_button("sidebar-toggle", toggle_label.to_string(), toggle_icon)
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
            .w(px(width))
            .h_full()
            .p_2()
            .child(
                v_flex()
                    .id("sidebar-pages")
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .children(NavPage::MAIN.map(|page| self.sidebar_page(page, cx))),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(border)
                    .pt_3()
                    .child(div().px_1().child(self.activity.render(
                        "sidebar-activity",
                        self.sidebar_collapsed,
                        cx,
                    )))
                    .child(
                        v_flex()
                            .mt_3()
                            .pt_2()
                            .gap_1()
                            .border_t_1()
                            .border_color(border)
                            .child(self.sidebar_page(NavPage::Settings, cx))
                            .child(toggle),
                    ),
            )
    }

    fn sidebar_page(&self, page: NavPage, cx: &mut Context<Self>) -> Button {
        let accent: Hsla = theme::tokens(cx).accent.into();
        self.sidebar_button(page.element_id(), page.label(), page.icon())
            .when(page == self.active, |button| {
                button.bg(accent.opacity(0.12)).text_color(accent)
            })
            .on_click(cx.listener(move |app, _: &ClickEvent, window, cx| {
                app.navigate(page, window, cx);
            }))
    }

    fn sidebar_button(&self, id: &'static str, label: String, icon: IconName) -> Button {
        Button::new(id)
            .ghost()
            .w_full()
            .h(px(40.))
            .px_3()
            .accessibility_label(label.clone())
            .when(self.sidebar_collapsed, |button| {
                button.tooltip(label.clone())
            })
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .when(self.sidebar_collapsed, |row| row.justify_center())
                    .child(Icon::new(icon).size(px(16.)).flex_shrink_0())
                    .when(!self.sidebar_collapsed, |row| {
                        row.child(div().min_w_0().truncate().child(label))
                    }),
            )
    }
}
