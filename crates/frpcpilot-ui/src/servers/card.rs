//! 服务器卡片渲染（F-23 ～ F-28）。

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::models::{Server, ServerTestResult};

use super::result::{NoticeKind, result_status, test_result_notice};
use super::view::{ServerChange, ServersView};
use crate::theme;

/// 渲染单个服务器卡片。
pub(super) fn render_card(
    server: &Server,
    testing: bool,
    busy: bool,
    last_test: Option<&ServerTestResult>,
    cx: &mut Context<ServersView>,
) -> AnyElement {
    let tokens = theme::tokens(cx);
    let theme = cx.theme();
    let border_color = theme.border.opacity(0.6);
    let mono_font = theme.mono_font_family.clone();
    let danger = theme.danger;
    let muted = theme.muted_foreground;

    let server_id = server.id;
    let edit_server = server.clone();
    let delete_name = server.name.clone();
    let test_label = if testing {
        t!("server.testing").to_string()
    } else {
        t!("server.test").to_string()
    };

    let header = h_flex()
        .w_full()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_base()
                                .font_semibold()
                                .child(server.name.clone()),
                        )
                        .when(server.pinned, |this| {
                            this.child(
                                Tag::warning()
                                    .rounded_full()
                                    .child(t!("server.pinned").to_string()),
                            )
                        })
                        .when(server.enabled, |this| {
                            this.child(
                                Tag::success()
                                    .rounded_full()
                                    .child(t!("server.enabled").to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .truncate()
                        .font_family(mono_font)
                        .text_sm()
                        .text_color(muted)
                        .child(format!("{}:{}", server.addr, server.port)),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap_1()
                .child(
                    Button::new(("server-edit", server_id as u64))
                        .ghost()
                        .small()
                        .icon(IconName::Pencil)
                        .disabled(busy)
                        .accessibility_label(t!("server.edit").to_string())
                        .tooltip(t!("server.edit").to_string())
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.open_edit(&edit_server, window, cx);
                        })),
                )
                .child(
                    Button::new(("server-delete", server_id as u64))
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .disabled(busy)
                        .accessibility_label(t!("server.delete").to_string())
                        .text_color(danger)
                        .tooltip(t!("server.delete").to_string())
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.confirm_delete(server_id, delete_name.clone(), window, cx);
                        })),
                ),
        );

    let mut meta = h_flex().flex_wrap().items_center().gap_2().child(
        Tag::info()
            .rounded_full()
            .child(server.protocol.to_uppercase()),
    );
    if server.tls_enable {
        meta = meta.child(Tag::secondary().rounded_full().child("TLS"));
    }
    if server
        .token
        .as_deref()
        .is_some_and(|token| !token.is_empty())
    {
        meta = meta.child(Tag::secondary().rounded_full().child("Token"));
    }

    let remark = server
        .remark
        .as_deref()
        .filter(|remark| !remark.is_empty())
        .map(|remark| {
            div()
                .text_xs()
                .text_color(muted)
                .line_clamp(2)
                .child(remark.to_string())
        });

    let footer = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            Button::new(("server-test", server_id as u64))
                .small()
                .icon(IconName::Activity)
                .label(test_label)
                .loading(testing)
                .disabled(testing || busy)
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.test_server(server_id, cx);
                })),
        )
        .child(
            h_flex()
                .items_center()
                .gap_5()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Switch::new(("server-pin", server_id as u64))
                                .checked(server.pinned)
                                .disabled(busy)
                                .accessibility_label(t!("server.pinned").to_string())
                                .on_change(cx.listener(
                                    move |this, checked: &bool, _window, cx| {
                                        this.change_server(
                                            server_id,
                                            ServerChange::Pin(*checked),
                                            cx,
                                        );
                                    },
                                )),
                        )
                        .child(div().text_xs().child(t!("server.pinned").to_string())),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Switch::new(("server-enabled", server_id as u64))
                                .checked(server.enabled)
                                .disabled(busy)
                                .accessibility_label(t!("server.enabled").to_string())
                                .tooltip(t!("server.enabledTip").to_string())
                                .on_change(cx.listener(
                                    move |this, checked: &bool, _window, cx| {
                                        this.change_server(
                                            server_id,
                                            ServerChange::Enable(*checked),
                                            cx,
                                        );
                                    },
                                )),
                        )
                        .child(div().text_xs().child(t!("server.enabled").to_string())),
                ),
        );

    let last_test = last_test.map(|result| {
        let (kind, status) = result_status(result);
        let tag = match kind {
            NoticeKind::Success => Tag::success(),
            NoticeKind::Warning => Tag::warning(),
            NoticeKind::Error => Tag::danger(),
        };
        let details = test_result_notice(&server.name, result).message;
        v_flex()
            .id(("server-last-test", server_id as u64))
            .items_start()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("server.lastTest").to_string()),
            )
            .child(tag.rounded_full().child(status))
            .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
    });

    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .p_4()
        .rounded(px(tokens.radius))
        .bg(tokens.card_fill(false))
        .border_1()
        .border_color(border_color)
        .hover(move |style| style.bg(tokens.card_fill(true)))
        .child(header)
        .child(meta)
        .when_some(remark, |this, remark| this.child(remark))
        .when_some(last_test, |this, status| this.child(status))
        .child(div().w_full().h(px(1.)).bg(border_color))
        .child(footer)
        .into_any_element()
}
