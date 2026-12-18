use frpcpilot_core::models::SystemDetails;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;

use crate::{page_controls::panel, theme};

pub(super) fn stats(counts: Option<(i64, i64)>, usage: (u32, u32), cx: &App) -> Div {
    h_flex()
        .gap_3()
        .items_stretch()
        .child(count(
            t!("dashboard.serverCount").to_string(),
            counts.map(|(n, _)| n),
            cx,
        ))
        .child(count(
            t!("dashboard.tunnelCount").to_string(),
            counts.map(|(_, n)| n),
            cx,
        ))
        .child(resource(
            "cpu-usage",
            t!("system.cpu").to_string(),
            usage.0,
            cx,
        ))
        .child(resource(
            "memory-usage",
            t!("system.memory").to_string(),
            usage.1,
            cx,
        ))
}

fn count(label: String, value: Option<i64>, cx: &App) -> Div {
    panel(cx)
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .px_4()
        .py_3()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_xl()
                .font_semibold()
                .child(value.map(|n| n.to_string()).unwrap_or_else(|| "—".into())),
        )
}

fn resource(id: &'static str, label: String, usage: u32, cx: &App) -> Div {
    let usage = usage.min(100);
    let tokens = theme::tokens(cx);
    let color: Hsla = match usage {
        85..=100 => tokens.danger,
        65..=84 => tokens.warn,
        _ => tokens.ok,
    }
    .into();
    panel(cx)
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .px_4()
        .py_3()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(label.clone()),
        )
        .child(div().text_xl().font_semibold().child(format!("{usage}%")))
        .child(
            Progress::new(id)
                .w_full()
                .color(color)
                .value(usage as f32)
                .accessibility_label(label),
        )
}

pub(super) fn details(system: Option<&SystemDetails>, window: &Window, cx: &App) -> Div {
    let addresses = system
        .map(|system| system.ips.join(", "))
        .unwrap_or_default();
    let columns = if window.viewport_size().width >= px(1120.) {
        4
    } else {
        2
    };
    panel(cx)
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap_2()
        .px_4()
        .py_3()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .child(t!("dashboard.systemInfo").to_string()),
        )
        .child(
            div()
                .grid()
                .grid_cols(columns)
                .gap_3()
                .w_full()
                .child(detail(
                    "dashboard-hostname",
                    "dashboard.hostname",
                    system.map_or("", |s| &s.hostname),
                    cx,
                ))
                .child(detail(
                    "dashboard-os",
                    "dashboard.os",
                    system.map_or("", |s| &s.os),
                    cx,
                ))
                .child(detail(
                    "dashboard-arch",
                    "dashboard.arch",
                    system.map_or("", |s| &s.arch),
                    cx,
                ))
                .child(detail("dashboard-ip", "dashboard.ip", &addresses, cx)),
        )
}

fn detail(id: &'static str, key: &str, value: &str, cx: &App) -> Div {
    let display = if value.is_empty() { "—" } else { value }.to_owned();
    let full = display.clone();
    v_flex()
        .gap_1()
        .min_w_0()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(t!(key).to_string()),
        )
        .child(
            div()
                .id(id)
                .text_sm()
                .truncate()
                .child(display)
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)),
        )
}
