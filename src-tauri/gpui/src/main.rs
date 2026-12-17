mod backend;
mod desktop;
mod forms;
mod preferences;
mod settings;
mod updates;

use std::time::Duration;
use std::{collections::VecDeque, path::Path, sync::Arc};

use backend::{Backend, Command, Snapshot};
use forms::{FieldKind, Form, Kind};
use frpcpilot_core::models::{
    FrpDownload, FrpDownloadPayload, FrpDownloadProgress, FrpRelease, FrpcLogEvent,
};
use gpui_kit::{
    base::Disableable,
    component::{ActiveTheme, StyledExt, Theme, ThemeMode, button::*, input::Input},
    prelude::*,
    *,
};
use preferences::{
    BACKGROUND, CARD, CLOSE_BEHAVIOR, CLOSE_CHOICE, LANGUAGE, MODAL, ONBOARDING, OVERLAY, THEME,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Dashboard,
    Servers,
    Tunnels,
    Downloads,
    Settings,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Dashboard => "menu.dashboard",
            Self::Servers => "menu.servers",
            Self::Tunnels => "menu.tunnels",
            Self::Downloads => "menu.download",
            Self::Settings => "menu.setting",
        }
    }
}

struct FrpcPilotWindow {
    backend: Backend,
    tray: Option<desktop::Tray>,
    tray_state: Option<(String, bool, bool)>,
    background: Option<Arc<Image>>,
    closing: bool,
    importing_background: bool,
    guide_step: Option<usize>,
    snapshot: Snapshot,
    page: Page,
    form: Option<Form>,
    selected: Option<i64>,
    pending: bool,
    saving: bool,
    error: Option<String>,
    message: Option<String>,
    releases: Option<Vec<FrpRelease>>,
    all_platforms: bool,
    progress: Option<FrpDownloadProgress>,
    system_appearance: WindowAppearance,
    logs: VecDeque<FrpcLogEvent>,
    running: bool,
    confirmation: Option<(Kind, i64)>,
}

impl FrpcPilotWindow {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async |entity, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if entity.update(cx, |this, cx| this.poll(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            backend: Backend::new(),
            tray: match desktop::Tray::new() {
                Ok(tray) => Some(tray),
                Err(error) => {
                    eprintln!("Could not initialize the system tray: {error}");
                    None
                }
            },
            tray_state: None,
            background: None,
            closing: false,
            importing_background: false,
            guide_step: None,
            snapshot: Snapshot::default(),
            page: Page::Dashboard,
            form: None,
            selected: None,
            pending: true,
            saving: false,
            error: None,
            message: None,
            releases: None,
            all_platforms: false,
            progress: None,
            system_appearance: WindowAppearance::Light,
            logs: VecDeque::new(),
            running: false,
            confirmation: None,
        }
    }

    fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.system_appearance = window.appearance();
        self.apply_theme(cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            this.system_appearance = window.appearance();
            this.apply_theme(cx);
        })
        .detach();
        let entity = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            entity
                .update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return false;
        }
        if self.snapshot.preferences.get(CLOSE_BEHAVIOR) == "remember" {
            if self.snapshot.preferences.get(CLOSE_CHOICE) == "tray" && self.tray.is_some() {
                if cfg!(target_os = "linux") {
                    window.minimize_window();
                    return false;
                }
                self.form = None;
                self.confirmation = None;
                return true;
            }
            cx.defer(|cx| cx.quit());
            return false;
        }
        self.closing = true;
        let tray_available = self.tray.is_some();
        let mut buttons = Vec::new();
        if tray_available {
            buttons.push(PromptButton::new(self.t("closeDialog.tray")));
        }
        buttons.extend([
            PromptButton::new(self.t("closeDialog.exit")),
            PromptButton::cancel(self.t("common.cancel")),
        ]);
        let answer = window.prompt(
            PromptLevel::Info,
            self.t("closeDialog.title"),
            None,
            &buttons,
            cx,
        );
        let handle = window.window_handle();
        cx.spawn(async move |entity, cx| {
            let answer = answer.await;
            let _ = entity.update(cx, |this, cx| {
                this.closing = false;
                match answer {
                    Ok(0) if tray_available => {
                        let _ = handle.update(cx, |_, window, _| {
                            if cfg!(target_os = "linux") {
                                window.minimize_window();
                            } else {
                                this.form = None;
                                this.confirmation = None;
                                window.remove_window();
                            }
                        });
                    }
                    Ok(index) if index == usize::from(tray_available) => cx.quit(),
                    _ => {}
                }
            });
        })
        .detach();
        false
    }

    fn t(&self, key: &'static str) -> &'static str {
        preferences::tr(self.snapshot.preferences.get(LANGUAGE), key)
    }

    fn poll_tray(&mut self, cx: &mut Context<Self>) {
        if self.tray.is_none() {
            return;
        }
        for action in desktop::Tray::actions() {
            match action {
                desktop::TrayAction::Show => cx.defer(show_window),
                desktop::TrayAction::Start if !self.running => {
                    if let Some(id) = self.selected {
                        self.send(Command::Start(id), cx);
                    }
                }
                desktop::TrayAction::Stop if self.running => self.send(Command::Stop, cx),
                desktop::TrayAction::Quit => {
                    cx.quit();
                    return;
                }
                _ => {}
            }
        }
        let state = (
            self.snapshot.preferences.get(LANGUAGE).to_owned(),
            self.selected.is_some() && !self.running && !self.pending,
            self.running && !self.pending,
        );
        if self.tray_state.as_ref() != Some(&state) {
            if let Some(tray) = &self.tray {
                let labels = ["tray.show", "tray.start", "tray.stop", "tray.quit"]
                    .map(|key| self.t(key).to_owned());
                tray.update(labels, state.1, state.2);
            }
            self.tray_state = Some(state);
        }
    }

    fn reload_background(&mut self) {
        let key = self.snapshot.preferences.get(BACKGROUND);
        self.background = preferences::BACKGROUNDS
            .iter()
            .find(|(name, _, _)| *name == key)
            .map(|(_, _, bytes)| Arc::new(Image::from_bytes(ImageFormat::Webp, bytes.to_vec())));
        if key == "custom" && !self.snapshot.data_path.is_empty() {
            let path = Path::new(&self.snapshot.data_path).join("data/background.png");
            self.background = std::fs::read(path)
                .ok()
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Ok(reply) = self.backend.replies.try_recv() {
            self.pending = false;
            match reply.result {
                Ok(message) => {
                    self.message = message;
                    self.error = None;
                    if self.saving {
                        self.form = None;
                    }
                }
                Err(error) => self.error = Some(error),
            }
            self.saving = false;
            self.progress = None;
            if let Some(releases) = reply.releases {
                self.releases = Some(releases);
            }
            match reply.snapshot {
                Ok(snapshot) => {
                    let load_background = self.importing_background
                        || self.snapshot.preferences.get(BACKGROUND)
                            != snapshot.preferences.get(BACKGROUND);
                    if self.snapshot.data_path.is_empty()
                        && snapshot.preferences.get(ONBOARDING) != "true"
                    {
                        self.guide_step = Some(0);
                    }
                    let locale = snapshot.preferences.get(LANGUAGE);
                    if self.snapshot.data_path.is_empty()
                        || self.snapshot.preferences.get(LANGUAGE) != locale
                    {
                        let component_locale = if locale == "zh-CN" || locale == "zh-TW" {
                            "zh-CN"
                        } else {
                            "en"
                        };
                        gpui_kit::component::set_locale(component_locale);
                    }
                    self.snapshot = snapshot;
                    if load_background {
                        self.reload_background();
                    }
                    self.apply_theme(cx);
                    if !self
                        .snapshot
                        .downloads
                        .iter()
                        .any(|item| Some(item.id) == self.selected && locally_usable(item))
                    {
                        self.selected = self
                            .snapshot
                            .downloads
                            .iter()
                            .find(|item| locally_usable(item))
                            .map(|item| item.id);
                    }
                }
                Err(error) => self.error = Some(error),
            }
            self.importing_background = false;
            changed = true;
        }
        if let Some(progress) = self
            .backend
            .progress
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            if self.pending {
                self.progress = Some(progress);
                changed = true;
            }
        }
        if self.page == Page::Downloads
            && self.releases.is_none()
            && !self.pending
            && self.error.is_none()
        {
            self.send(Command::ListReleases, cx);
        }
        let running = self.backend.runner.is_running();
        if self.running != running {
            self.running = running;
            changed = true;
        }
        let logs = self.backend.logs.take();
        if !logs.is_empty() {
            self.logs.extend(logs);
            while self.logs.len() > 500 {
                self.logs.pop_front();
            }
            changed = true;
        }
        self.poll_tray(cx);
        if changed {
            cx.notify();
        }
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        match self.backend.commands.send(command) {
            Ok(()) => {
                self.pending = true;
                self.error = None;
                self.message = None;
            }
            Err(_) => {
                self.saving = false;
                self.error = Some("后台服务已停止，请重新启动应用".into());
            }
        }
        cx.notify();
    }

    fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        self.guide_step = None;
        self.page = page;
        self.form = None;
        self.confirmation = None;
        if page == Page::Downloads && self.releases.is_none() && !self.pending {
            self.send(Command::ListReleases, cx);
        }
        cx.notify();
    }

    fn dashboard(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.selected;
        let status = self.backend.runner.status();
        let counts = [
            (self.t("dashboard.serverCount"), self.snapshot.servers.len()),
            (self.t("dashboard.tunnelCount"), self.snapshot.tunnels.len()),
            (
                self.t("preview.enabledTunnels"),
                self.snapshot
                    .tunnels
                    .iter()
                    .filter(|item| item.enabled)
                    .count(),
            ),
        ];
        let mut summary = div().flex().gap_3();
        for (label, value) in counts {
            summary = summary.child(
                self.panel(cx)
                    .flex_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    )
                    .child(div().text_2xl().font_semibold().child(value.to_string())),
            );
        }
        let mut log_rows = div().flex().flex_col().gap_1();
        if self.logs.is_empty() {
            log_rows = log_rows.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.t("dashboard.logEmpty")),
            );
        }
        for line in self.logs.iter().rev() {
            let color = match line.level.as_str() {
                "ERROR" => rgb(0xdc4141).into(),
                "WARN" => rgb(0xc58916).into(),
                _ => cx.theme().foreground,
            };
            log_rows = log_rows.child(div().text_sm().text_color(color).child(format!(
                "{}  {:5}  {}",
                line.time.as_deref().unwrap_or("--:--:--"),
                line.level,
                line.message
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(summary)
            .child(
                self.panel(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().text_lg().font_semibold().child(if self.running {
                                        self.t("system.statusRunning")
                                    } else {
                                        self.t("system.statusStopped")
                                    }))
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(status.version.unwrap_or_else(|| {
                                                self.t("dashboard.frpcVersionEmpty").into()
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        Button::new("start")
                                            .primary()
                                            .label(self.t("dashboard.start"))
                                            .disabled(
                                                self.pending || self.running || selected.is_none(),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(id) = selected {
                                                    this.send(Command::Start(id), cx);
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new("stop")
                                            .label(self.t("dashboard.stop"))
                                            .disabled(self.pending || !self.running)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.send(Command::Stop, cx)
                                            })),
                                    ),
                            ),
                    )
                    .child(self.versions(cx)),
            )
            .child(
                self.panel(cx)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_semibold()
                                    .child(self.t("dashboard.logs")),
                            )
                            .child(
                                Button::new("clear-logs")
                                    .label(self.t("dashboard.clear"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.logs.clear();
                                        this.backend.logs.take();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("logs")
                            .h(px(300.))
                            .overflow_y_scroll()
                            .child(log_rows),
                    ),
            )
    }

    fn versions(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex().flex_col().gap_2();
        let (os, arch) = frpcpilot_core::services::frp::current_platform();
        for item in &self.snapshot.downloads {
            let id = item.id;
            let usable = item
                .frpc_path
                .as_deref()
                .is_some_and(|path| std::path::Path::new(path).is_file())
                && item.os == os
                && item.arch == arch;
            let button = Button::new(("version", id as usize))
                .label(if self.selected == Some(id) {
                    self.t("preview.selected")
                } else {
                    self.t("preview.select")
                })
                .disabled(!usable || self.running || self.pending)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = Some(id);
                    cx.notify();
                }));
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div().flex().flex_col().child(item.version.clone()).child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!(
                                    "{} · {}",
                                    item.platform,
                                    if usable {
                                        self.t("preview.available")
                                    } else {
                                        self.t("preview.clientMissing")
                                    }
                                )),
                        ),
                    )
                    .child(button),
            );
        }
        if self.snapshot.downloads.is_empty() {
            rows = rows.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.t("dashboard.frpcVersionEmpty")),
            );
        }
        rows
    }

    fn servers(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex().flex_col().gap_3().child(
            Button::new("new-server")
                .primary()
                .label(self.t("server.add"))
                .disabled(self.pending)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.form = Some(Form::server(None, window, cx));
                    cx.notify();
                })),
        );
        if self.snapshot.servers.is_empty() {
            rows = rows.child(self.panel(cx).child(self.t("server.empty")));
        }
        for server in &self.snapshot.servers {
            let (id, enabled, pinned) = (server.id, server.enabled, server.pinned);
            rows = rows.child(
                self.panel(cx).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_semibold().child(server.name.clone()))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "{}:{} · {}",
                                            server.addr, server.port, server.protocol
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Button::new(("enable-server", id as usize))
                                        .label(if enabled {
                                            self.t("server.enabled")
                                        } else {
                                            self.t("preview.enable")
                                        })
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send(Command::EnableServer(id, !enabled), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("pin-server", id as usize))
                                        .label(if pinned {
                                            self.t("preview.unpin")
                                        } else {
                                            self.t("server.pinned")
                                        })
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send(Command::PinServer(id, !pinned), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("test-server", id as usize))
                                        .label(self.t("server.test"))
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send(Command::TestServer(id, this.selected), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("edit-server", id as usize))
                                        .label(self.t("server.edit"))
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.form = this
                                                .snapshot
                                                .servers
                                                .iter()
                                                .find(|server| server.id == id)
                                                .map(|server| {
                                                    Form::server(Some(server), window, cx)
                                                });
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(("delete-server", id as usize))
                                        .label(self.t("server.delete"))
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.confirmation = Some((Kind::Server, id));
                                            cx.notify();
                                        })),
                                ),
                        ),
                ),
            );
        }
        rows
    }

    fn tunnels(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = div().flex().flex_col().gap_3().child(
            Button::new("new-tunnel")
                .primary()
                .label(self.t("tunnel.add"))
                .disabled(self.pending)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.form = Some(Form::tunnel(None, window, cx));
                    cx.notify();
                })),
        );
        if self.snapshot.tunnels.is_empty() {
            rows = rows.child(self.panel(cx).child(self.t("tunnel.empty")));
        }
        for tunnel in &self.snapshot.tunnels {
            let (id, enabled, pinned) = (tunnel.id, tunnel.enabled, tunnel.pinned);
            rows = rows.child(
                self.panel(cx).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().font_semibold().child(tunnel.name.clone()))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!(
                                            "{} · {}:{}",
                                            tunnel.proxy_type, tunnel.local_ip, tunnel.local_port
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Button::new(("enable-tunnel", id as usize))
                                        .label(if enabled {
                                            self.t("server.enabled")
                                        } else {
                                            self.t("preview.enable")
                                        })
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send(Command::EnableTunnel(id, !enabled), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("pin-tunnel", id as usize))
                                        .label(if pinned {
                                            self.t("preview.unpin")
                                        } else {
                                            self.t("server.pinned")
                                        })
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send(Command::PinTunnel(id, !pinned), cx)
                                        })),
                                )
                                .child(
                                    Button::new(("edit-tunnel", id as usize))
                                        .label(self.t("server.edit"))
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.form = this
                                                .snapshot
                                                .tunnels
                                                .iter()
                                                .find(|tunnel| tunnel.id == id)
                                                .map(|tunnel| {
                                                    Form::tunnel(Some(tunnel), window, cx)
                                                });
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new(("delete-tunnel", id as usize))
                                        .label(self.t("server.delete"))
                                        .disabled(self.pending)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.confirmation = Some((Kind::Tunnel, id));
                                            cx.notify();
                                        })),
                                ),
                        ),
                ),
            );
        }
        rows
    }

    fn downloads(&self, cx: &mut Context<Self>) -> Div {
        let local = self
            .panel(cx)
            .child(div().text_lg().font_semibold().child(self.t("frp.local")))
            .child(
                Button::new("import")
                    .primary()
                    .label(self.t("frp.import"))
                    .disabled(self.pending || self.running)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let chosen = cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: true,
                            prompt: Some(this.t("frp.import").to_owned().into()),
                        });
                        this.pending = true;
                        cx.notify();
                        cx.spawn(async move |entity, cx| {
                            let result = chosen.await;
                            let _ = entity.update(cx, |this, cx| {
                                this.pending = false;
                                match result {
                                    Ok(Ok(Some(paths))) => this.send(Command::Import(paths), cx),
                                    Ok(Ok(None)) => cx.notify(),
                                    Ok(Err(error)) => {
                                        this.error = Some(error.to_string());
                                        cx.notify();
                                    }
                                    Err(error) => {
                                        this.error = Some(error.to_string());
                                        cx.notify();
                                    }
                                }
                            });
                        })
                        .detach();
                    })),
            )
            .child(self.versions(cx));
        let mut remote = self.panel(cx).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .child(self.t("preview.onlineVersions")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("all-platforms")
                                .label(if self.all_platforms {
                                    self.t("frp.allPlatforms")
                                } else {
                                    self.t("preview.localPlatform")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.all_platforms = !this.all_platforms;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("reload-releases")
                                .label(self.t("frp.refresh"))
                                .disabled(self.pending)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.send(Command::ListReleases, cx)
                                })),
                        ),
                ),
        );
        if let Some(progress) = &self.progress {
            remote = remote.child(format!(
                "{} · {}% · {} / {} 字节",
                progress.version, progress.percent, progress.downloaded, progress.total
            ));
        }
        if let Some(releases) = &self.releases {
            for item in releases
                .iter()
                .filter(|item| !item.local_only && (self.all_platforms || item.is_current))
            {
                let downloaded =
                    self.snapshot.downloads.iter().any(|local| {
                        local.version == item.version && local.platform == item.platform
                    });
                let (version, os, arch, platform, file_name, url) = (
                    item.version.clone(),
                    item.os.clone(),
                    item.arch.clone(),
                    item.platform.clone(),
                    item.file_name.clone(),
                    item.download_url.clone(),
                );
                remote = remote.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div().flex().flex_col().child(item.version.clone()).child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!(
                                        "{} · {:.1} MB",
                                        item.platform,
                                        item.size as f64 / 1_048_576.0
                                    )),
                            ),
                        )
                        .child(
                            Button::new(format!("download-{}", item.file_name))
                                .label(if downloaded {
                                    self.t("frp.downloaded")
                                } else {
                                    self.t("frp.download")
                                })
                                .disabled(self.pending || self.running || downloaded)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.send(
                                        Command::Download(FrpDownloadPayload {
                                            version: version.clone(),
                                            os: os.clone(),
                                            arch: arch.clone(),
                                            platform: platform.clone(),
                                            file_name: file_name.clone(),
                                            download_url: url.clone(),
                                        }),
                                        cx,
                                    )
                                })),
                        ),
                );
            }
        } else {
            remote = remote.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.pending {
                        self.t("preview.loading")
                    } else {
                        self.t("frp.empty")
                    }),
            );
        }
        div().flex().flex_col().gap_4().child(local).child(remote)
    }

    fn apply_theme(&self, cx: &mut Context<Self>) {
        let mode = match self.snapshot.preferences.get(THEME) {
            "dark" => ThemeMode::Dark,
            "light" => ThemeMode::Light,
            _ => ThemeMode::from(self.system_appearance),
        };
        if cx.theme().mode != mode {
            Theme::change(mode, None, cx);
        }
    }

    fn render_form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let mut content = self.panel(cx).child(div().text_lg().font_semibold().child(
            match (form.kind, form.id) {
                (Kind::Server, None) => self.t("server.add"),
                (Kind::Server, Some(_)) => self.t("server.form.editTitle"),
                (Kind::Tunnel, None) => self.t("tunnel.add"),
                (Kind::Tunnel, Some(_)) => self.t("tunnel.form.editTitle"),
            },
        ));
        for field in &form.fields {
            let key = field.key;
            let control = match field.kind {
                FieldKind::Boolean => div().child(
                    Button::new(key)
                        .label(if field.value.as_bool().unwrap_or(false) {
                            self.t("preview.on")
                        } else {
                            self.t("preview.off")
                        })
                        .disabled(self.pending)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = this.form.as_mut() {
                                form.toggle(key);
                                cx.notify();
                            }
                        })),
                ),
                FieldKind::Choice(choices) => {
                    let mut buttons = div().flex().flex_wrap().gap_1();
                    for &choice in choices {
                        let button = Button::new(format!("{key}-{choice}"))
                            .label(if choice.is_empty() {
                                self.t("preview.none")
                            } else {
                                choice
                            })
                            .disabled(self.pending)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(form) = this.form.as_mut() {
                                    form.choose(key, choice);
                                    cx.notify();
                                }
                            }));
                        buttons = buttons.child(if field.value.as_str().unwrap_or("") == choice {
                            button.primary()
                        } else {
                            button
                        });
                    }
                    buttons
                }
                _ => div().child(
                    Input::new(field.input.as_ref().expect("text input")).disabled(self.pending),
                ),
            };
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_sm().child(self.t(field.label)))
                    .child(control),
            );
        }
        content.child(
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("save")
                        .primary()
                        .label(self.t("common.save"))
                        .disabled(self.pending)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = &this.form {
                                match form.command(cx, this.snapshot.preferences.get(LANGUAGE)) {
                                    Ok(command) => {
                                        this.saving = true;
                                        this.send(command, cx);
                                    }
                                    Err(error) => {
                                        this.error = Some(error);
                                        cx.notify();
                                    }
                                }
                            }
                        })),
                )
                .child(
                    Button::new("cancel")
                        .label(self.t("common.cancel"))
                        .disabled(self.pending)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        })),
                ),
        )
    }
}

fn locally_usable(item: &FrpDownload) -> bool {
    let (os, arch) = frpcpilot_core::services::frp::current_platform();
    item.os == os
        && item.arch == arch
        && item
            .frpc_path
            .as_deref()
            .is_some_and(|path| std::path::Path::new(path).is_file())
}

impl FrpcPilotWindow {
    fn panel(&self, cx: &App) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .bg(self.panel_color(CARD, cx))
            .p_4()
    }

    fn panel_color(&self, preference: &str, cx: &App) -> Hsla {
        if self.background.is_none() {
            return cx.theme().background;
        }
        cx.theme()
            .background
            .alpha(1.0 - f32::from(self.snapshot.preferences.percent(preference)) / 100.0)
    }
}

impl Render for FrpcPilotWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sidebar = div()
            .w(px(190.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(self.panel_color(CARD, cx))
            .child(div().text_xl().font_semibold().child("FrpcPilot"));
        for (index, page) in [
            Page::Dashboard,
            Page::Servers,
            Page::Tunnels,
            Page::Downloads,
            Page::Settings,
        ]
        .into_iter()
        .enumerate()
        {
            let button = Button::new(("nav", index))
                .label(self.t(page.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.navigate(page, cx)));
            sidebar = sidebar.child(if page == self.page {
                button.primary()
            } else {
                button
            });
        }
        sidebar = sidebar.child(div().flex_1()).child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(if self.running {
                    self.t("system.statusRunning")
                } else {
                    self.t("system.statusStopped")
                }),
        );
        let mut content = div().flex().flex_col().gap_4().p_5().child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_2xl()
                        .font_semibold()
                        .child(self.t(self.page.label())),
                )
                .child(
                    Button::new("refresh")
                        .label(if self.pending {
                            self.t("preview.processing")
                        } else {
                            self.t("frp.refresh")
                        })
                        .disabled(self.pending)
                        .on_click(cx.listener(|this, _, _, cx| this.send(Command::Refresh, cx))),
                ),
        );
        if let Some(message) = &self.message {
            content = content.child(self.panel(cx).child(message.clone()));
        }
        if let Some(error) = &self.error {
            content = content.child(
                self.panel(cx)
                    .text_color(rgb(0xdc4141))
                    .child(error.clone()),
            );
        }
        if let Some((kind, id)) = self.confirmation {
            content = content.child(
                self.panel(cx)
                    .bg(self.panel_color(MODAL, cx))
                    .child(self.t("preview.deleteConfirm"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("confirm-delete")
                                    .label(self.t("common.confirm"))
                                    .disabled(self.pending)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.confirmation = None;
                                        this.send(
                                            match kind {
                                                Kind::Server => Command::DeleteServer(id),
                                                Kind::Tunnel => Command::DeleteTunnel(id),
                                            },
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("cancel-delete")
                                    .label(self.t("common.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirmation = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        }
        content = content.child(if let Some(step) = self.guide_step {
            self.guide(step, cx)
        } else if let Some(form) = &self.form {
            self.render_form(form, cx)
        } else {
            match self.page {
                Page::Dashboard => self.dashboard(cx),
                Page::Servers => self.servers(cx),
                Page::Tunnels => self.tunnels(cx),
                Page::Downloads => self.downloads(cx),
                Page::Settings => self.settings(cx),
            }
        });
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .flex()
            .bg(cx.theme().muted)
            .text_color(cx.theme().foreground)
            .children(self.background.iter().map(|image| {
                img(image.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .when(self.background.is_some(), |root| {
                root.child(div().absolute().inset_0().bg(self.panel_color(OVERLAY, cx)))
            })
            .child(sidebar)
            .child(
                div()
                    .id("page")
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}

actions!(frpcpilot, [QuitPreview]);

struct Desktop {
    view: Entity<FrpcPilotWindow>,
    opening: bool,
}
impl Global for Desktop {}

fn show_window(cx: &mut App) {
    if let Some(handle) = cx.windows().first().copied() {
        let _ = handle.update(cx, |_, window, cx| {
            cx.activate(true);
            window.activate_window();
        });
        return;
    }
    if cx.global::<Desktop>().opening {
        return;
    }
    cx.global_mut::<Desktop>().opening = true;
    let view = cx.global::<Desktop>().view.clone();
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(desktop::APP_NAME.into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1100.), px(720.)),
            cx,
        ))),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        view.update(cx, |this, cx| this.attach_window(window, cx));
        view
    });
    cx.spawn(async move |cx| {
        let result = opened.await;
        if !cx.update(|cx| {
            if cx.has_global::<Desktop>() {
                cx.global_mut::<Desktop>().opening = false;
                true
            } else {
                false
            }
        }) {
            return;
        }
        match result {
            Ok((handle, _)) => {
                let mut cx = cx.clone();
                let _ = handle.update(&mut cx, |_, window, cx| {
                    cx.activate(true);
                    window.activate_window();
                });
            }
            Err(error) => {
                eprintln!("Could not open the main window: {error}");
                cx.update(|cx| {
                    if cx.global::<Desktop>().view.read(cx).tray.is_none() {
                        cx.quit();
                    }
                });
            }
        }
    })
    .detach();
}

fn main() {
    let application = gpui_kit::application().with_quit_mode(QuitMode::Explicit);
    application.on_reopen(|cx| {
        if cx.has_global::<Desktop>() {
            show_window(cx);
        }
    });
    application.run(|cx| {
        gpui_kit::init(cx);
        cx.on_action(|_: &QuitPreview, cx| cx.quit());
        if cfg!(target_os = "macos") {
            cx.bind_keys([KeyBinding::new("cmd-q", QuitPreview, None)]);
            cx.set_menus([Menu::new(desktop::APP_NAME)
                .items([MenuItem::action("Quit FrpcPilot", QuitPreview)])]);
        }
        let view = cx.new(FrpcPilotWindow::new);
        cx.set_global(Desktop {
            view,
            opening: false,
        });
        cx.on_app_quit(|cx| {
            let desktop = cx.remove_global::<Desktop>();
            desktop.view.update(cx, |this, _| {
                this.backend.shutdown();
                this.tray.take();
            });
            async {}
        })
        .detach();
        show_window(cx);
    });
}
