use std::collections::VecDeque;

use frpcpilot_core::models::FrpcLogEvent;
use frpcpilot_core::runner::LOG_LIMIT;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::DashboardView;
use crate::{page_controls::panel, theme, tunnels::log_message};

pub(super) struct LogPanel {
    list: ListState,
    entries: VecDeque<FrpcLogEvent>,
}

impl LogPanel {
    pub(super) fn new() -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(240.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            list,
            entries: VecDeque::new(),
        }
    }

    pub(super) fn append(&mut self, entries: Vec<FrpcLogEvent>) {
        if entries.is_empty() {
            return;
        }
        let overflow = (self.entries.len() + entries.len()).saturating_sub(LOG_LIMIT);
        if overflow > 0 {
            self.entries.drain(..overflow);
            self.list.splice(0..overflow, 0);
        }
        let at = self.entries.len();
        self.list.splice(at..at, entries.len());
        self.entries.extend(entries);
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.list.reset(0);
        self.list.set_follow_mode(FollowMode::Tail);
    }

    pub(super) fn render(
        &self,
        status: Tag,
        version: Option<String>,
        cx: &mut Context<DashboardView>,
    ) -> Div {
        let muted = cx.theme().muted_foreground;
        let heading = h_flex()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.6))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(t!("dashboard.logs").to_string()),
                    )
                    .when_some(version, |row, version| {
                        row.child(Tag::info().child(version))
                    })
                    .child(status),
            )
            .child(
                Button::new("dashboard-clear-logs")
                    .small()
                    .ghost()
                    .label(t!("dashboard.clear").to_string())
                    .disabled(self.entries.is_empty())
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.clear_logs(cx))),
            );
        let body = if self.entries.is_empty() {
            v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .px_4()
                .text_sm()
                .text_color(muted)
                .child(t!("dashboard.logEmpty").to_string())
                .into_any_element()
        } else {
            let owner = cx.entity().downgrade();
            let log = list(self.list.clone(), move |index, _, cx| {
                owner
                    .upgrade()
                    .and_then(|view| {
                        view.read(cx)
                            .logs
                            .entries
                            .get(index)
                            .map(|entry| log_row(entry, index, cx))
                    })
                    .unwrap_or_else(|| div().into_any_element())
            })
            .size_full();
            div()
                .id("dashboard-log-list")
                .flex_1()
                .min_h_0()
                .w_full()
                .child(log)
                .vertical_scrollbar(&self.list)
                .into_any_element()
        };
        panel(cx)
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(heading)
            .child(body)
    }
}

fn log_row(entry: &FrpcLogEvent, index: usize, cx: &App) -> AnyElement {
    let tokens = theme::tokens(cx);
    let muted = cx.theme().muted_foreground;
    let color = match entry.level.as_str() {
        "ERROR" => tokens.danger.into(),
        "WARN" => tokens.warn.into(),
        "INFO" => cx.theme().primary,
        _ => muted,
    };
    let time = entry.time.as_deref().unwrap_or_default();
    let time = time.get(11..23).unwrap_or(time);
    h_flex()
        .w_full()
        .items_start()
        .gap_3()
        .pl_4()
        .pr_5()
        .py_1()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .bg(if index.is_multiple_of(2) {
            cx.theme().muted.opacity(0.25)
        } else {
            Hsla::transparent_black()
        })
        .child(
            div()
                .w(px(102.))
                .flex_shrink_0()
                .text_color(muted)
                .child(time.to_owned()),
        )
        .child(
            div()
                .w(px(44.))
                .flex_shrink_0()
                .text_color(color)
                .child(entry.level.clone()),
        )
        .child(div().flex_1().min_w_0().child(log_message(entry)))
        .into_any_element()
}
