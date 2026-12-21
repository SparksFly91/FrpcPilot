mod logs;
mod stats;

use std::time::{Duration, Instant};

use frpcpilot_core::models::{FrpcStatus, SystemDetails};
use frpcpilot_core::runner::{self, StartError};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use self::logs::LogPanel;
pub(crate) use self::stats::Activity;
use self::stats::RunState;
use crate::page_controls::{notice, panel};
use crate::services::Services;

type Versions = SearchableVec<VersionChoice>;

#[derive(Clone, PartialEq, Eq)]
struct VersionChoice {
    id: i64,
    label: SharedString,
}

impl SearchableListItem for VersionChoice {
    type Value = i64;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Start,
    Stop,
}

pub(crate) struct DashboardView {
    visible: bool,
    details: Option<SystemDetails>,
    counts: Option<(i64, i64)>,
    usage: (u32, u32),
    catalog: Vec<VersionChoice>,
    versions: Entity<SelectState<Versions>>,
    _selection: Subscription,
    refreshing: bool,
    last_refresh: Instant,
    refresh_error: Option<String>,
    pending: Option<Pending>,
    status: Option<FrpcStatus>,
    exited_with_error: bool,
    log_cursor: u64,
    logs: LogPanel,
}

impl DashboardView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let versions = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        let selection = cx.subscribe(&versions, |_, _, _: &SelectEvent<Versions>, cx| cx.notify());
        let mut view = Self {
            visible: true,
            details: None,
            counts: None,
            usage: (0, 0),
            catalog: Vec::new(),
            versions,
            _selection: selection,
            refreshing: false,
            last_refresh: Instant::now(),
            refresh_error: None,
            pending: None,
            status: None,
            exited_with_error: false,
            log_cursor: 0,
            logs: LogPanel::new(),
        };
        view.refresh(window, cx);
        let details = cx.background_spawn(async { frpcpilot_core::system::details() });
        cx.spawn(async move |view, cx| {
            let details = details.await;
            let _ = view.update(cx, |view, cx| {
                view.details = Some(details);
                cx.notify();
            });
        })
        .detach();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            loop {
                background.timer(Duration::from_millis(100)).await;
                if !cx
                    .update(|window, cx| {
                        view.update(cx, |view, cx| {
                            view.poll(cx);
                            if view.visible && view.last_refresh.elapsed() >= Duration::from_secs(2)
                            {
                                view.refresh(window, cx);
                            }
                        })
                        .is_ok()
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        view
    }

    pub(crate) fn set_visible(
        &mut self,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.visible = visible;
        if visible {
            self.poll(cx);
            self.refresh(window, cx);
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refreshing {
            return;
        }
        self.refreshing = true;
        self.last_refresh = Instant::now();
        let services = cx.global::<Services>();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        let loader = services.runtime.spawn(async move {
            tokio::join!(
                frpcpilot_core::repo::counts(&pool),
                runner::installed_clients(&pool, &paths)
            )
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = loader.await;
            let _ = cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.refreshing = false;
                    let mut changed = false;
                    let mut errors = Vec::new();
                    match result {
                        Ok((counts, versions)) => {
                            match counts {
                                Ok(counts) => {
                                    changed |= view.counts != Some(counts);
                                    view.counts = Some(counts);
                                }
                                Err(error) => errors.push(error.to_string()),
                            }
                            match versions {
                                Ok(versions) => {
                                    let catalog = versions
                                        .into_iter()
                                        .map(|client| VersionChoice {
                                            id: client.id,
                                            label: client.version.into(),
                                        })
                                        .collect::<Vec<_>>();
                                    if catalog != view.catalog {
                                        view.versions.update(cx, |state, cx| {
                                            let selected = state
                                                .selected_value()
                                                .copied()
                                                .filter(|id| {
                                                    catalog.iter().any(|item| item.id == *id)
                                                })
                                                .or_else(|| catalog.first().map(|item| item.id));
                                            state.set_items(
                                                SearchableVec::new(catalog.clone()),
                                                window,
                                                cx,
                                            );
                                            if let Some(id) = selected {
                                                state.set_selected_value(&id, window, cx);
                                            }
                                        });
                                        view.catalog = catalog;
                                        changed = true;
                                    }
                                }
                                Err(error) => errors.push(error.to_string()),
                            }
                        }
                        Err(error) => errors.push(error.to_string()),
                    }
                    let error = (!errors.is_empty()).then(|| errors.join("\n"));
                    changed |= view.refresh_error != error;
                    view.refresh_error = error;
                    if changed {
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let services = cx.global::<Services>();
        let sample = services.system_stats.snapshot();
        // The sidebar needs process status even while the log panel is offscreen.
        let after = if self.visible {
            self.log_cursor
        } else {
            u64::MAX
        };
        let snapshot = services.runner.snapshot(after);
        let failed = snapshot
            .exit
            .is_some_and(|exit| exit.reason == "exited" && exit.code != Some(0));
        let changed = self.usage != sample
            || self.status != snapshot.status
            || self.exited_with_error != failed
            || !snapshot.logs.is_empty();
        self.usage = sample;
        self.status = snapshot.status;
        self.exited_with_error = failed;
        if self.visible {
            self.log_cursor = snapshot.next_cursor;
            self.logs.append(snapshot.logs);
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn activity(&self) -> Activity {
        let state = match (self.pending, self.status.is_some(), self.exited_with_error) {
            (Some(Pending::Start), _, _) => RunState::Starting,
            (Some(Pending::Stop), _, _) => RunState::Stopping,
            (_, true, _) => RunState::Running,
            (_, _, true) => RunState::Failed,
            _ => RunState::Stopped,
        };
        Activity {
            usage: self.usage,
            state,
        }
    }

    fn clear_logs(&mut self, cx: &mut Context<Self>) {
        self.log_cursor = cx.global::<Services>().runner.clear();
        self.logs.clear();
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status.is_some() || self.pending.is_some() {
            return;
        }
        let Some(id) = self.versions.read(cx).selected_value().copied() else {
            return;
        };
        self.pending = Some(Pending::Start);
        cx.notify();
        let handle = window.window_handle();
        let services = cx.global::<Services>();
        let runner = services.runner.clone();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        let task = services
            .runtime
            .spawn(async move { runner.start(&pool, &paths, id).await });
        cx.spawn(async move |view, cx| {
            let error = match task.await {
                Ok(Ok(())) => None,
                Ok(Err(StartError::ServerMissing)) => {
                    Some(t!("dashboard.enableServer").to_string())
                }
                Ok(Err(StartError::ClientUnavailable)) => {
                    Some(t!("dashboard.frpcVersionEmpty").to_string())
                }
                Ok(Err(error)) => Some(error.to_string()),
                Err(error) => Some(error.to_string()),
            };
            let _ = view.update(cx, |view, cx| {
                view.pending = None;
                if let Some(error) = error {
                    let message = t!("dashboard.logStartFailed", message = error).to_string();
                    cx.global::<Services>()
                        .runner
                        .report_start_error(message.clone());
                    notice(handle, cx, message, NotificationType::Error);
                }
                view.poll(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.status.is_none() || self.pending.is_some() {
            return;
        }
        self.pending = Some(Pending::Stop);
        cx.notify();
        let services = cx.global::<Services>();
        let runner = services.runner.clone();
        let task = services.runtime.spawn(async move { runner.stop().await });
        cx.spawn(async move |view, cx| {
            let _ = task.await;
            let _ = view.update(cx, |view, cx| {
                view.pending = None;
                view.poll(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn controls(&self, cx: &mut Context<Self>) -> Div {
        let running = self.status.is_some();
        let locked = running || self.pending.is_some();
        let version_label = t!("dashboard.frpcVersion").to_string();
        let empty =
            self.catalog.is_empty() && self.counts.is_some() && self.refresh_error.is_none();
        panel(cx)
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap_2()
            .px_4()
            .py_3()
            .child(
                h_flex()
                    .justify_between()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(version_label.clone()),
                            )
                            .child(
                                Select::new(&self.versions)
                                    .w(px(256.))
                                    .disabled(locked || self.catalog.is_empty())
                                    .placeholder(version_label.clone())
                                    .accessibility_label(version_label),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Button::new("dashboard-start")
                                    .primary()
                                    .label(t!("dashboard.start").to_string())
                                    .disabled(locked || self.catalog.is_empty())
                                    .loading(self.pending == Some(Pending::Start))
                                    .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                        view.start(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("dashboard-stop")
                                    .danger()
                                    .label(t!("dashboard.stop").to_string())
                                    .disabled(!running || self.pending.is_some())
                                    .loading(self.pending == Some(Pending::Stop))
                                    .on_click(
                                        cx.listener(|view, _: &ClickEvent, _, cx| view.stop(cx)),
                                    ),
                            ),
                    ),
            )
            .when(empty, |panel| {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("dashboard.frpcVersionEmpty").to_string()),
                )
            })
            .when_some(self.refresh_error.clone(), |panel, error| {
                panel.child(div().text_xs().text_color(cx.theme().danger).child(error))
            })
    }
}

impl Render for DashboardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let activity = self.activity();
        let running_version = self
            .status
            .as_ref()
            .and_then(|status| status.version.clone());
        v_flex()
            .size_full()
            .gap_3()
            .child(stats::summary(
                self.counts,
                self.details.as_ref(),
                activity,
                window,
                cx,
            ))
            .child(self.controls(cx))
            .child(self.logs.render(activity.state.tag(), running_version, cx))
    }
}
