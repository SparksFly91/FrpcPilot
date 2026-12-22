//! 服务器管理页面（F-22 ～ F-28）。

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::empty::{Empty, EmptyHeader, EmptyMedia, EmptyTitle};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::config::{ConfigFileError, export_frpc_config, import_frpc_config};
use frpcpilot_core::models::{ApiResponse, Server, ServerTestResult};
use frpcpilot_core::repo::server::{
    delete_server, get_server_list, set_server_enabled, set_server_pinned, test_server,
};
use frpcpilot_core::repo::tunnel::SaveError;
use frpcpilot_platform::dialogs;

use super::card::render_card;
use super::form::{ServerForm, ServerFormEvent};
use super::result::{NoticeKind, test_error_notice, test_result_notice};
use crate::page_controls::grid_columns;
use crate::services::Services;
use crate::theme;

/// 弹出通知（用于检测结果与增删改操作提示）。
fn push_notice(
    cx: &mut App,
    window_handle: AnyWindowHandle,
    title: Option<String>,
    message: String,
    kind: NotificationType,
) {
    let _ = window_handle.update(cx, |_, window, cx| {
        let mut note = Notification::new().message(message).with_type(kind);
        if let Some(title) = title {
            note = note.title(title);
        }
        window.push_notification(note, cx);
    });
}

fn notification_type(kind: NoticeKind) -> NotificationType {
    match kind {
        NoticeKind::Success => NotificationType::Success,
        NoticeKind::Warning => NotificationType::Warning,
        NoticeKind::Error => NotificationType::Error,
    }
}

#[derive(Clone, Copy)]
pub(super) enum ServerChange {
    Delete,
    Enable(bool),
    Pin(bool),
}

#[derive(Clone, Copy)]
enum ConfigAction {
    Import,
    Export,
}

enum ConfigTransfer {
    Imported(usize),
    Exported,
}

pub(crate) struct ConfigImported;

fn config_error(error: ConfigFileError) -> String {
    match error {
        ConfigFileError::InvalidToml(line) => t!("server.config.invalidToml", line = line),
        ConfigFileError::InvalidField(field) => t!("server.config.invalidField", field = field),
        ConfigFileError::DuplicateProxy(name) => t!("server.config.duplicateProxy", name = name),
        ConfigFileError::NoEnabledServer => t!("server.config.noEnabledServer"),
        ConfigFileError::Tunnel(SaveError::Validation(key)) => t!(key),
        other => return other.to_string(),
    }
    .to_string()
}

fn same_probe_settings(a: &Server, b: &Server) -> bool {
    a.addr == b.addr
        && a.port == b.port
        && a.token == b.token
        && a.protocol == b.protocol
        && a.tls_enable == b.tls_enable
}

pub struct ServersView {
    servers: Vec<Server>,
    loading: bool,
    load_error: Option<String>,
    writing: bool,
    testing_ids: HashSet<i64>,
    test_results: HashMap<i64, ServerTestResult>,
    form: Entity<ServerForm>,
    window_handle: AnyWindowHandle,
    _form_subscription: Subscription,
}

impl EventEmitter<ConfigImported> for ServersView {}

impl ServersView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let window_handle = window.window_handle();
        let form = cx.new(|cx| ServerForm::new(window, cx));
        let form_subscription = cx.subscribe(&form, |this, _form, event: &ServerFormEvent, cx| {
            let ServerFormEvent::Saved(server) = event;
            this.apply_saved(server.clone(), true);
            cx.notify();
        });

        let mut view = Self {
            servers: Vec::new(),
            loading: false,
            load_error: None,
            writing: false,
            testing_ids: HashSet::new(),
            test_results: HashMap::new(),
            form,
            window_handle,
            _form_subscription: form_subscription,
        };
        view.refresh(cx);
        view
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.writing {
            return;
        }
        self.loading = true;
        self.load_error = None;
        cx.notify();

        let (pool, runtime) = {
            let services = cx.global::<Services>();
            (services.initialized.pool.clone(), services.runtime.handle())
        };
        let window_handle = self.window_handle;

        cx.spawn(async move |this, cx| {
            let response = runtime
                .spawn(async move { get_server_list(&pool).await })
                .await
                .unwrap_or_else(|error| ApiResponse::error(500, &error.to_string()));
            let outcome = if response.success {
                Ok(response.data.unwrap_or_default())
            } else {
                Err(response.msg)
            };

            let _ = cx.update(|cx| {
                let _ = this.update(cx, |this, cx| {
                    match outcome {
                        Ok(servers) => {
                            let previous: HashMap<_, _> = this
                                .servers
                                .iter()
                                .map(|server| (server.id, server))
                                .collect();
                            let unchanged: HashSet<_> = servers
                                .iter()
                                .filter(|server| {
                                    previous
                                        .get(&server.id)
                                        .is_some_and(|old| same_probe_settings(old, server))
                                })
                                .map(|server| server.id)
                                .collect();
                            this.test_results.retain(|id, _| unchanged.contains(id));
                            this.servers = servers;
                        }
                        Err(message) => {
                            this.load_error = Some(message.clone());
                            push_notice(cx, window_handle, None, message, NotificationType::Error);
                        }
                    }
                    this.loading = false;
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn apply_saved(&mut self, server: Server, enforces_single_enabled: bool) {
        if enforces_single_enabled && server.enabled {
            for item in &mut self.servers {
                item.enabled = false;
            }
        }
        if let Some(item) = self.servers.iter_mut().find(|item| item.id == server.id) {
            if !same_probe_settings(item, &server) {
                self.test_results.remove(&server.id);
            }
            *item = server;
        } else {
            self.servers.push(server);
        }
        self.servers
            .sort_by_key(|server| (!server.pinned, server.sort, server.id));
    }

    fn transfer_config(&mut self, action: ConfigAction, cx: &mut Context<Self>) {
        if self.loading || self.writing || self.form.read(cx).is_saving() {
            return;
        }
        let window_handle = self.window_handle;
        if matches!(action, ConfigAction::Export)
            && !self.servers.iter().any(|server| server.enabled)
        {
            push_notice(
                cx,
                window_handle,
                None,
                t!("server.config.noEnabledServer").to_string(),
                NotificationType::Warning,
            );
            return;
        }
        self.writing = true;
        cx.notify();
        let services = cx.global::<Services>();
        let pool = services.initialized.pool.clone();
        let runtime = services.runtime.handle();
        let title = match action {
            ConfigAction::Import => t!("server.config.import"),
            ConfigAction::Export => t!("server.config.export"),
        }
        .to_string();
        let pick = cx.background_spawn(async move {
            match action {
                ConfigAction::Import => dialogs::pick_frpc_config(&title),
                ConfigAction::Export => dialogs::save_frpc_config(&title),
            }
        });

        cx.spawn(async move |this, cx| {
            let result = match pick.await {
                Some(path) => runtime
                    .spawn(async move {
                        match action {
                            ConfigAction::Import => import_frpc_config(&pool, &path)
                                .await
                                .map(ConfigTransfer::Imported),
                            ConfigAction::Export => export_frpc_config(&pool, &path)
                                .await
                                .map(|()| ConfigTransfer::Exported),
                        }
                    })
                    .await
                    .unwrap_or_else(|error| Err(error.into()))
                    .map(Some),
                None => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                cx.notify();
                let (message, kind) = match result {
                    Ok(Some(ConfigTransfer::Imported(count))) => {
                        this.refresh(cx);
                        cx.emit(ConfigImported);
                        (
                            t!("server.config.importSuccess", count = count).to_string(),
                            NotificationType::Success,
                        )
                    }
                    Ok(Some(ConfigTransfer::Exported)) => (
                        t!("server.config.exportSuccess").to_string(),
                        NotificationType::Success,
                    ),
                    Ok(None) => return,
                    Err(error) => (config_error(error), NotificationType::Error),
                };
                push_notice(cx, window_handle, None, message, kind);
            });
        })
        .detach();
    }

    fn open_form(&mut self, server: Option<&Server>, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.writing || self.form.read(cx).is_saving() {
            return;
        }
        self.form
            .update(cx, |form, cx| form.load(server, window, cx));

        let form = self.form.clone();
        let form_on_cancel = form.clone();
        let title = if server.is_some() {
            t!("server.form.editTitle").to_string()
        } else {
            t!("server.form.addTitle").to_string()
        };
        let dialog_id = window.open_dialog(cx, move |dialog, _window, cx| {
            dialog
                .title(SharedString::from(title.clone()))
                .w(px(560.))
                .bg(theme::dialog_fill(cx))
                .overlay_closable(false)
                .on_cancel({
                    let form = form_on_cancel.clone();
                    move |_, _, cx| !form.read(cx).is_saving()
                })
                .child(form.clone())
        });
        self.form
            .update(cx, |form, _| form.set_dialog_id(dialog_id));
    }

    fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_form(None, window, cx);
    }

    pub(super) fn open_edit(
        &mut self,
        server: &Server,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_form(Some(server), window, cx);
    }

    pub(super) fn confirm_delete(
        &mut self,
        server_id: i64,
        server_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();

        window.open_dialog(cx, move |dialog, _window, cx| {
            let message = t!("server.deleteConfirm", name = server_name.clone()).to_string();
            let confirm_view = view.clone();

            dialog
                .title(SharedString::from(t!("server.delete").to_string()))
                .w(px(420.))
                .bg(theme::dialog_fill(cx))
                .child(div().text_sm().child(message))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new(("server-delete-cancel", server_id as u64))
                                .label(t!("common.cancel").to_string())
                                .on_click(|_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            Button::new(("server-delete-confirm", server_id as u64))
                                .danger()
                                .label(t!("common.confirm").to_string())
                                .on_click(
                                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                        window.close_dialog(cx);
                                        let _ = confirm_view.update(cx, |this, cx| {
                                            this.change_server(server_id, ServerChange::Delete, cx);
                                        });
                                    },
                                ),
                        ),
                )
        });
    }

    pub(super) fn change_server(
        &mut self,
        server_id: i64,
        change: ServerChange,
        cx: &mut Context<Self>,
    ) {
        if self.loading || self.writing {
            return;
        }
        self.writing = true;
        cx.notify();

        let (pool, runtime) = {
            let services = cx.global::<Services>();
            (services.initialized.pool.clone(), services.runtime.handle())
        };
        let window_handle = self.window_handle;
        cx.spawn(async move |this, cx| {
            let result = runtime
                .spawn(async move {
                    let response = match change {
                        ServerChange::Enable(enabled) => {
                            set_server_enabled(&pool, server_id, enabled).await
                        }
                        ServerChange::Pin(pinned) => {
                            set_server_pinned(&pool, server_id, pinned).await
                        }
                        ServerChange::Delete => {
                            let response = delete_server(&pool, server_id).await;
                            return if response.success {
                                Ok(None)
                            } else {
                                Err(response.msg)
                            };
                        }
                    };
                    response.data.map(Some).ok_or(response.msg)
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));

            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                match result {
                    Ok(Some(server)) => {
                        this.apply_saved(server, matches!(change, ServerChange::Enable(true)));
                    }
                    Ok(None) => {
                        this.servers.retain(|server| server.id != server_id);
                        this.test_results.remove(&server_id);
                        push_notice(
                            cx,
                            window_handle,
                            None,
                            t!("server.deleteSuccess").to_string(),
                            NotificationType::Success,
                        );
                    }
                    Err(message) => {
                        push_notice(cx, window_handle, None, message, NotificationType::Error);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn test_server(&mut self, server_id: i64, cx: &mut Context<Self>) {
        let Some(server) = self
            .servers
            .iter()
            .find(|server| server.id == server_id)
            .cloned()
        else {
            return;
        };
        if !self.testing_ids.insert(server_id) {
            return;
        }
        cx.notify();

        let (pool, runtime, probe, paths) = {
            let services = cx.global::<Services>();
            (
                services.initialized.pool.clone(),
                services.runtime.handle(),
                services.probe.clone(),
                services.initialized.paths.clone(),
            )
        };
        let window_handle = self.window_handle;

        cx.spawn(async move |this, cx| {
            let response = runtime
                .spawn(async move { test_server(&pool, &probe, paths, server_id, None).await })
                .await
                .unwrap_or_else(|error| ApiResponse::error(500, &error.to_string()));

            let _ = this.update(cx, |this, cx| {
                this.testing_ids.remove(&server_id);
                cx.notify();
                let Some(current) = this.servers.iter().find(|item| item.id == server_id) else {
                    return;
                };
                if !same_probe_settings(current, &server) {
                    return;
                }
                let notice = match response.data {
                    Some(result) => {
                        let notice = test_result_notice(&current.name, &result);
                        this.test_results.insert(server_id, result);
                        notice
                    }
                    None => test_error_notice(&current.name, response.msg),
                };
                push_notice(
                    cx,
                    window_handle,
                    Some(notice.title),
                    notice.message,
                    notification_type(notice.kind),
                );
            });
        })
        .detach();
    }

    fn render_skeleton_grid(&self, columns: u16, cx: &App) -> AnyElement {
        let tokens = theme::tokens(cx);
        let border_color = cx.theme().border.opacity(0.6);
        let count = usize::from(columns) * 2;

        let mut grid = div().grid().grid_cols(columns).gap_4().w_full();
        for _ in 0..count {
            grid = grid.child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .p_4()
                    .rounded(px(tokens.radius))
                    .bg(tokens.card_fill(false))
                    .border_1()
                    .border_color(border_color)
                    .child(Skeleton::new().w(px(148.)).h(px(20.)))
                    .child(Skeleton::new().w_full().h(px(14.)))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Skeleton::new().w(px(56.)).h(px(20.)))
                            .child(Skeleton::new().w(px(56.)).h(px(20.))),
                    )
                    .child(Skeleton::new().w_full().h(px(64.)))
                    .child(Skeleton::new().w(px(88.)).h(px(24.))),
            );
        }
        grid.into_any_element()
    }

    fn render_empty(&self, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .py_16()
            .items_center()
            .justify_center()
            .child(
                Empty::new().header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new().child(Icon::new(IconName::Server).text_color(muted)),
                        )
                        .title(EmptyTitle::new().child(if self.load_error.is_some() {
                            t!("server.loadFailed").to_string()
                        } else {
                            t!("server.empty").to_string()
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_content(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let columns = grid_columns(window);

        if self.loading && self.servers.is_empty() {
            return self.render_skeleton_grid(columns, cx);
        }
        if self.servers.is_empty() {
            return self.render_empty(cx);
        }

        let mut grid = div().grid().grid_cols(columns).gap_4().w_full();
        for server in &self.servers {
            let testing = self.testing_ids.contains(&server.id);
            grid = grid.child(render_card(
                server,
                testing,
                self.loading || self.writing,
                self.test_results.get(&server.id),
                cx,
            ));
        }
        grid.into_any_element()
    }
}

impl Render for ServersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = theme::tokens(cx);
        let border_color = cx.theme().border.opacity(0.6);

        let header = h_flex()
            .flex_shrink_0()
            .w_full()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .px_5()
            .py_3()
            .rounded(px(tokens.radius))
            .bg(tokens.card_fill(false))
            .border_1()
            .border_color(border_color)
            .child(
                div()
                    .text_lg()
                    .font_semibold()
                    .child(t!("menu.servers").to_string()),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("servers-import-config")
                            .label(t!("server.config.import").to_string())
                            .disabled(self.loading || self.writing)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.transfer_config(ConfigAction::Import, cx);
                            })),
                    )
                    .child(
                        Button::new("servers-export-config")
                            .label(t!("server.config.export").to_string())
                            .disabled(self.loading || self.writing)
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.transfer_config(ConfigAction::Export, cx);
                            })),
                    )
                    .child(
                        Button::new("servers-refresh")
                            .icon(IconName::RefreshCw)
                            .label(t!("server.refresh").to_string())
                            .loading(self.loading)
                            .disabled(self.loading || self.writing)
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.refresh(cx);
                            })),
                    )
                    .child(
                        Button::new("servers-add")
                            .primary()
                            .icon(IconName::Plus)
                            .label(t!("server.add").to_string())
                            .disabled(
                                self.loading
                                    || self.writing
                                    || (self.servers.is_empty() && self.load_error.is_some()),
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_create(window, cx);
                            })),
                    ),
            );

        let content = self.render_content(window, cx);

        v_flex().size_full().gap_3().child(header).child(
            div()
                .id("servers-content")
                .flex_1()
                .min_h_0()
                .w_full()
                .rounded(px(tokens.radius))
                .bg(tokens.card_fill(false))
                .border_1()
                .border_color(border_color)
                .overflow_y_scrollbar()
                .child(div().w_full().p_5().child(content)),
        )
    }
}
