use std::{cell::Cell, rc::Rc};

use frpcpilot_core::models::{FrpcLogDetail, FrpcLogEvent, ProbeTcp, Tunnel, TunnelSummary};
use frpcpilot_core::runner::{
    Failure, MissingAddress, PendingChanges, Registration, RestartProgress, TunnelSnapshot,
    configured_address,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::TunnelsView;
use crate::page_controls::{notice, panel};
use crate::services::Services;

pub(super) fn registration_tag(registration: Option<Registration>) -> Tag {
    match registration {
        Some(Registration::Waiting) => Tag::warning(),
        Some(Registration::Registered) => Tag::success(),
        Some(Registration::Failed) => Tag::danger(),
        _ => Tag::secondary(),
    }
    .child(registration_label(registration))
}

fn registration_label(registration: Option<Registration>) -> String {
    match registration {
        Some(Registration::Waiting) => t!("tunnel.runtime.waiting"),
        Some(Registration::Registered) => t!("tunnel.runtime.registered"),
        Some(Registration::Failed) => t!("tunnel.runtime.failed"),
        Some(Registration::Unknown) => t!("tunnel.runtime.unknown"),
        None => t!("tunnel.runtime.inactive"),
    }
    .to_string()
}

pub(super) fn failure_description(failure: Failure) -> String {
    match failure {
        Failure::ServerConnection => t!("tunnel.runtime.checkServer"),
        Failure::Authentication => t!("tunnel.runtime.checkToken"),
        Failure::Session => t!("tunnel.runtime.checkSession"),
        Failure::PortConflict => t!("tunnel.runtime.checkConflict"),
        Failure::PortUnavailable => t!("tunnel.runtime.checkUnavailable"),
        Failure::PortDenied => t!("tunnel.runtime.checkAllowed"),
        Failure::HealthCheck => t!("tunnel.runtime.checkHealth"),
        Failure::Registration => t!("tunnel.runtime.checkLogs"),
    }
    .to_string()
}

fn missing_description(missing: MissingAddress) -> String {
    match missing {
        MissingAddress::Server => t!("tunnel.runtime.needServer"),
        MissingAddress::RemotePort => t!("tunnel.runtime.needRemotePort"),
        MissingAddress::Domain => t!("tunnel.runtime.needDomain"),
        MissingAddress::ConcreteDomain => t!("tunnel.runtime.needConcreteDomain"),
        MissingAddress::SubdomainHost => t!("tunnel.runtime.needSubdomainHost"),
        MissingAddress::WebPort => t!("tunnel.runtime.needWebPort"),
        MissingAddress::MuxPort => t!("tunnel.runtime.needMuxPort"),
        MissingAddress::Visitor => t!("tunnel.runtime.needVisitor"),
    }
    .to_string()
}

fn format_summary(summary: &TunnelSummary) -> String {
    // Only allowlisted error descriptions go on the clipboard. Log text and API
    // errors can contain arbitrary fields returned by an frps or its plugins.
    t!(
        "tunnel.runtime.summary",
        time = summary.started.as_str(),
        version = summary.version.as_str(),
        name = summary.name.as_str(),
        status = registration_label(summary.registration),
        error = summary
            .failure
            .map(failure_description)
            .unwrap_or_else(|| t!("tunnel.runtime.noConfirmedError").to_string()),
    )
    .to_string()
}

fn local_tcp_description(result: ProbeTcp) -> String {
    match result {
        ProbeTcp::Passed => t!("tunnel.runtime.localReachable"),
        ProbeTcp::Failed => t!("tunnel.runtime.localUnreachable"),
        ProbeTcp::Skipped => t!("tunnel.runtime.localSkipped"),
    }
    .to_string()
}

pub(crate) fn log_message(entry: &FrpcLogEvent) -> String {
    match &entry.detail {
        Some(FrpcLogDetail::Connection {
            endpoint,
            protocol,
            tls_enabled,
            version,
        }) => {
            let tls = if *tls_enabled {
                t!("dashboard.logTlsOn")
            } else {
                t!("dashboard.logTlsOff")
            };
            t!(
                "dashboard.logConnection",
                endpoint = endpoint.as_str(),
                protocol = protocol.as_str(),
                tls = tls.as_ref(),
                version = version.as_str()
            )
            .to_string()
        }
        Some(FrpcLogDetail::Diagnosis {
            summary,
            local_endpoint,
            local_tcp,
            addresses,
            connect_targets,
        }) => {
            let mut message = format!(
                "{} · {}",
                t!("dashboard.logDiagnosis"),
                format_summary(summary)
                    .lines()
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
            if let Some(local) = local_endpoint {
                message.push_str(&format!(" · {} {local}", t!("tunnel.local")));
            }
            message.push_str(" · ");
            message.push_str(&local_tcp_description(*local_tcp));
            if !addresses.is_empty() {
                message.push_str(&format!(
                    " · {} {}",
                    t!("tunnel.remote"),
                    addresses.join(", ")
                ));
            }
            if !connect_targets.is_empty() {
                message.push_str(" · ");
                message.push_str(&t!(
                    "tunnel.runtime.muxTargets",
                    names = connect_targets.join(", ")
                ));
            }
            message
        }
        None => entry.message.clone(),
    }
}

fn address_row(label: String, value: String, cx: &App) -> Div {
    h_flex()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(div().min_w_0().truncate().child(value))
}

impl TunnelsView {
    pub(super) fn apply_banner(
        &self,
        pending: &PendingChanges,
        progress: Option<&RestartProgress>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let applying = self.restarting || matches!(progress, Some(RestartProgress::Applying));
        let failure = match progress {
            Some(RestartProgress::StartFailed(message)) => Some(message.clone()),
            Some(RestartProgress::Exited {
                code,
                failure,
                detail,
            }) => Some(
                failure
                    .map(failure_description)
                    .or_else(|| detail.clone())
                    .unwrap_or_else(|| {
                        code.map_or_else(
                            || t!("tunnel.runtime.exit").to_string(),
                            |code| t!("tunnel.runtime.exitCode", code = code).to_string(),
                        )
                    }),
            ),
            Some(RestartProgress::Timeout) => Some(t!("tunnel.runtime.applyTimeout").to_string()),
            _ => None,
        };
        panel(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .justify_between()
                    .child(div().text_sm().font_semibold().child(if applying {
                        t!("tunnel.runtime.applying").to_string()
                    } else if failure.is_some() {
                        t!("tunnel.runtime.applyFailed").to_string()
                    } else {
                        t!("tunnel.runtime.pending").to_string()
                    }))
                    .child(
                        Button::new("tunnel-restart")
                            .primary()
                            .small()
                            .label(t!("tunnel.runtime.restart").to_string())
                            .loading(applying)
                            .disabled(applying || busy)
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.restart(cx))),
                    ),
            )
            .when_some(failure, |banner, failure| {
                banner.child(div().text_sm().text_color(cx.theme().danger).child(failure))
            })
            .when(!pending.deleted.is_empty(), |banner| {
                banner.child(div().text_sm().child(
                    t!("tunnel.runtime.removed", names = pending.deleted.join(", ")).to_string(),
                ))
            })
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        if self.restarting || self.writing || self.loading {
            return;
        }
        self.restarting = true;
        cx.notify();
        let services = cx.global::<Services>();
        let runner = services.runner.clone();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        let task = services
            .runtime
            .spawn(async move { runner.restart(&pool, &paths).await });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |view, cx| {
                view.restarting = false;
                if let Err(message) = result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| error.to_string()))
                {
                    notice(view.window, cx, message, NotificationType::Error);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn access_address(
        &self,
        item: &Tunnel,
        snapshot: &TunnelSnapshot,
        registration: Option<Registration>,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = item.id;
        let runtime = snapshot
            .running
            .as_ref()
            .and_then(|run| run.statuses.get(&id));
        let saved = configured_address(self.server_addr.as_deref(), item);
        let applied = runtime
            .filter(|status| !status.addresses.is_empty())
            .map(|status| Ok(status.addresses.clone()))
            .or_else(|| {
                snapshot
                    .running
                    .as_ref()
                    .and_then(|run| run.config.address(id))
            });
        let registered = registration == Some(Registration::Registered);
        let current = applied.as_ref().unwrap_or(&saved);
        let label = if registered {
            t!("tunnel.remote")
        } else if applied.is_some() {
            t!("tunnel.runtime.loadedAddress")
        } else {
            t!("tunnel.runtime.savedAddress")
        };
        let current_row = match current {
            Ok(addresses) => {
                let targets = runtime
                    .filter(|status| !status.connect_targets.is_empty())
                    .map(|status| {
                        t!(
                            "tunnel.runtime.muxTargets",
                            names = status.connect_targets.join(", ")
                        )
                        .to_string()
                    });
                v_flex()
                    .gap_1()
                    .min_w_0()
                    .child(address_row(label.to_string(), addresses.join(", "), cx))
                    .when_some(targets, |column, targets| {
                        column.child(div().child(targets))
                    })
            }
            Err(missing) => {
                let configured_domains =
                    [item.custom_domains.as_deref(), item.subdomain.as_deref()]
                        .into_iter()
                        .flatten()
                        .filter(|value| !value.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                v_flex()
                    .gap_1()
                    .when(!configured_domains.is_empty(), |column| {
                        column.child(address_row(
                            t!("tunnel.runtime.savedAddress").to_string(),
                            configured_domains,
                            cx,
                        ))
                    })
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(missing_description(*missing)),
                    )
            }
        };
        v_flex()
            .gap_1()
            .child(current_row)
            .when(pending && current != &saved, |column| {
                let text = match &saved {
                    Ok(addresses) => addresses.join(", "),
                    Err(missing) => missing_description(*missing),
                };
                column.child(address_row(
                    t!("tunnel.runtime.savedAddress").to_string(),
                    text,
                    cx,
                ))
            })
    }

    pub(super) fn related_logs_button(
        &self,
        id: i64,
        can_diagnose: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(("tunnel-logs", id as u64))
            .small()
            .outline()
            .icon(IconName::FileText)
            .label(t!("tunnel.runtime.relatedLogs").to_string())
            .disabled(!can_diagnose)
            .on_click(
                cx.listener(move |view, _: &ClickEvent, window, cx| view.show_logs(id, window, cx)),
            )
    }

    fn show_logs(&self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(diagnostic) = cx.global::<Services>().runner.tunnel_diagnostic(id) else {
            return;
        };
        let copied = Rc::new(Cell::new(false));
        window.open_dialog(cx, move |dialog, _, cx| {
            let summary = format_summary(&diagnostic.summary);
            let muted = cx.theme().muted_foreground;
            let copied = copied.clone();
            dialog
                .title(format!(
                    "{} · {}",
                    t!("tunnel.runtime.relatedLogs"),
                    diagnostic.summary.name
                ))
                .w(px(680.))
                .bg(cx.theme().background)
                .child(
                    v_flex()
                        .gap_2()
                        .when_some(diagnostic.error.clone(), |body, error| {
                            body.child(div().text_sm().text_color(cx.theme().danger).child(error))
                        })
                        .child(
                            v_flex()
                                .id("tunnel-related-log-list")
                                .gap_1()
                                .max_h(px(360.))
                                .overflow_y_scrollbar()
                                .when(diagnostic.logs.is_empty(), |body| {
                                    body.child(
                                        div()
                                            .text_sm()
                                            .text_color(muted)
                                            .child(t!("dashboard.logEmpty").to_string()),
                                    )
                                })
                                .children(diagnostic.logs.iter().map(|event| {
                                    v_flex()
                                        .gap_1()
                                        .py_1()
                                        .text_xs()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .child(div().text_color(muted).child(format!(
                                            "{}  {}",
                                            event.time.as_deref().unwrap_or_default(),
                                            event.level,
                                        )))
                                        .child(div().child(log_message(event)))
                                })),
                        ),
                )
                .footer(
                    h_flex()
                        .justify_end()
                        .gap_3()
                        .when(copied.get(), |footer| {
                            footer.child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child(t!("tunnel.runtime.copied").to_string()),
                            )
                        })
                        .child(
                            Button::new("tunnel-dialog-copy-summary")
                                .small()
                                .label(t!("tunnel.runtime.copySummary").to_string())
                                .on_click(move |_, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        summary.clone(),
                                    ));
                                    copied.set(true);
                                    window.refresh();
                                }),
                        ),
                )
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Failure, Registration, failure_description, format_summary};
    use frpcpilot_core::models::{FrpcLogEvent, TunnelSummary};
    use frpcpilot_core::runner::TunnelDiagnostic;

    #[test]
    fn clipboard_diagnosis_uses_classified_errors_and_excludes_raw_credentials() {
        let diagnostic = TunnelDiagnostic {
            summary: TunnelSummary {
                started: "2026-12-18 12:30:01.234".into(),
                version: "v0.61.1".into(),
                name: "example-tunnel".into(),
                registration: Some(Registration::Failed),
                failure: Some(Failure::PortConflict),
            },
            error: Some("port already used password=untrusted-password".into()),
            logs: vec![FrpcLogEvent {
                time: None,
                level: "ERROR".into(),
                source: "stdout".into(),
                message: "token=untrusted-token secretKey=untrusted-key".into(),
                detail: None,
            }],
        };
        let summary = format_summary(&diagnostic.summary);
        assert!(summary.contains("2026-12-18 12:30:01.234"));
        assert!(summary.contains("v0.61.1"));
        assert!(summary.contains("example-tunnel"));
        assert!(summary.contains(&failure_description(Failure::PortConflict)));
        assert!(!summary.contains("untrusted-"));
    }
}
