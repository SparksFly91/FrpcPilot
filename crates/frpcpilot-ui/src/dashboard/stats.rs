use frpcpilot_core::models::SystemDetails;
use gpui_kit::assets::IconName;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use crate::{page_controls::panel, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Activity {
    pub(super) usage: (u32, u32),
    pub(super) state: RunState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RunState {
    Starting,
    Stopping,
    Running,
    Failed,
    Stopped,
}

impl RunState {
    fn label(self) -> String {
        let key = match self {
            Self::Starting => "dashboard.starting",
            Self::Stopping => "dashboard.stopping",
            Self::Running => "system.statusRunning",
            Self::Failed => "system.statusError",
            Self::Stopped => "system.statusStopped",
        };
        t!(key).to_string()
    }

    pub(super) fn tag(self) -> Tag {
        match self {
            Self::Starting => Tag::info(),
            Self::Stopping => Tag::warning(),
            Self::Running => Tag::success(),
            Self::Failed => Tag::danger(),
            Self::Stopped => Tag::secondary(),
        }
        .child(self.label())
    }
}

impl Activity {
    pub(crate) fn render(self, id: &'static str, compact: bool, cx: &App) -> Stateful<Div> {
        let tokens = theme::tokens(cx);
        let status = self.state.label();
        let full_status = format!("{} · {status}", t!("system.status"));
        let dot: Hsla = match self.state {
            RunState::Starting => tokens.accent,
            RunState::Running => tokens.ok,
            RunState::Failed => tokens.danger,
            RunState::Stopped | RunState::Stopping => tokens.warn,
        }
        .into();

        v_flex()
            .id(id)
            .w_full()
            .gap(if compact { px(8.) } else { px(12.) })
            .child(resource(
                "cpu-usage",
                "system.cpu",
                "CPU",
                self.usage.0,
                compact,
                cx,
            ))
            .child(resource(
                "memory-usage",
                "system.memory",
                "MEM",
                self.usage.1,
                compact,
                cx,
            ))
            .child(
                h_flex()
                    .id("run-status")
                    .w_full()
                    .min_w_0()
                    .when(compact, |row| {
                        row.justify_center().gap_1().text_size(px(10.))
                    })
                    .when(!compact, |row| row.gap_2().text_xs())
                    .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(dot))
                    .when(!compact, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .text_color(cx.theme().muted_foreground)
                                .child(t!("system.status").to_string()),
                        )
                    })
                    .child(div().min_w_0().truncate().font_medium().child(status))
                    .tooltip(move |window, cx| Tooltip::new(full_status.clone()).build(window, cx)),
            )
    }
}

pub(super) fn summary(
    counts: Option<(i64, i64)>,
    system: Option<&SystemDetails>,
    activity: Activity,
    window: &Window,
    cx: &App,
) -> Div {
    let tokens = theme::tokens(cx);
    div()
        .grid()
        .grid_cols(3)
        .items_stretch()
        .gap_3()
        .w_full()
        .flex_shrink_0()
        .child(
            summary_card(cx)
                .flex_col()
                .justify_center()
                .gap_2()
                .child(count(
                    "dashboard.serverCount",
                    counts.map(|(servers, _)| servers),
                    IconName::Server,
                    tokens.accent.into(),
                    cx,
                ))
                .child(count(
                    "dashboard.tunnelCount",
                    counts.map(|(_, tunnels)| tunnels),
                    IconName::Waypoints,
                    cx.theme().info,
                    cx,
                )),
        )
        .child(details(system, window, cx))
        .child(
            summary_card(cx)
                .flex_col()
                .justify_center()
                .child(activity.render("dashboard-activity", false, cx)),
        )
}

fn summary_card(cx: &App) -> Div {
    panel(cx)
        .flex()
        .min_w_0()
        .min_h(px(160.))
        .rounded(px(theme::tokens(cx).radius_lg))
        .px_4()
        .py_3()
}

fn icon_tile(icon: IconName, color: Hsla, size: Pixels) -> Div {
    h_flex()
        .size(size)
        .flex_shrink_0()
        .justify_center()
        .rounded_lg()
        .bg(color.opacity(0.12))
        .child(Icon::new(icon).size(px(18.)).text_color(color))
}

fn count(key: &'static str, value: Option<i64>, icon: IconName, color: Hsla, cx: &App) -> Div {
    h_flex()
        .gap_3()
        .child(icon_tile(icon, color, px(36.)))
        .child(
            v_flex()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!(key).to_string()),
                )
                .child(
                    div()
                        .text_xl()
                        .font_semibold()
                        .child(value.map(|n| n.to_string()).unwrap_or_else(|| "—".into())),
                ),
        )
}

fn resource(
    id: &'static str,
    key: &'static str,
    abbreviation: &'static str,
    usage: u32,
    compact: bool,
    cx: &App,
) -> Div {
    let usage = usage.min(100);
    let tokens = theme::tokens(cx);
    let color: Hsla = match usage {
        85..=100 => tokens.danger,
        60..=84 => tokens.warn,
        _ => tokens.accent,
    }
    .into();
    let label = t!(key).to_string();
    let title = if compact {
        abbreviation.into()
    } else {
        label.clone()
    };

    v_flex()
        .w_full()
        .gap(if compact { px(2.) } else { px(5.) })
        .when(compact, |this| this.items_center())
        .child(
            h_flex()
                .w_full()
                .when(compact, |this| this.flex_col().gap_0())
                .when(!compact, |this| this.justify_between().gap_2())
                .child(
                    div()
                        .when(compact, |part| part.text_size(px(10.)))
                        .when(!compact, |part| part.text_xs())
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
                .child(div().text_xs().font_medium().child(format!("{usage}%"))),
        )
        .child(
            Progress::new(id)
                .with_size(px(if compact { 2. } else { 6. }))
                .when(compact, |bar| bar.w(px(38.)))
                .color(color)
                .value(usage as f32)
                .accessibility_label(label),
        )
}

fn details(system: Option<&SystemDetails>, window: &Window, cx: &App) -> Div {
    let ips = system
        .map(|system| system.ips.as_slice())
        .unwrap_or_default();
    let addresses = ips.join(", ");
    let ip_summary = match ips {
        [] => String::new(),
        [first] => first.clone(),
        [first, others @ ..] => format!("{first} +{}", others.len()),
    };
    summary_card(cx)
        .items_center()
        .gap_3()
        .when(window.viewport_size().width >= px(1024.), |this| {
            this.child(icon_tile(
                IconName::Monitor,
                theme::tokens(cx).ok.into(),
                px(40.),
            ))
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(detail(
                    "dashboard-hostname",
                    "dashboard.hostname",
                    system.map_or("", |s| &s.hostname),
                    None,
                    cx,
                ))
                .child(detail(
                    "dashboard-os",
                    "dashboard.os",
                    system.map_or("", |s| &s.os),
                    None,
                    cx,
                ))
                .child(detail(
                    "dashboard-arch",
                    "dashboard.arch",
                    system.map_or("", |s| &s.arch),
                    None,
                    cx,
                ))
                .child(detail(
                    "dashboard-ip",
                    "dashboard.ip",
                    &ip_summary,
                    Some(&addresses),
                    cx,
                )),
        )
}

fn detail(id: &'static str, key: &str, value: &str, tooltip: Option<&str>, cx: &App) -> Div {
    let display = if value.is_empty() { "—" } else { value }.to_owned();
    let full = tooltip
        .filter(|text| !text.is_empty())
        .unwrap_or(&display)
        .to_owned();
    h_flex()
        .gap_2()
        .justify_between()
        .min_w_0()
        .text_xs()
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(t!(key).to_string()),
        )
        .child(
            div()
                .id(id)
                .min_w_0()
                .truncate()
                .font_medium()
                .child(display)
                .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx)),
        )
}
