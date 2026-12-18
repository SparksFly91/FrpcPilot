//! 新增 / 编辑服务器弹窗表单。
//!
//! 复用同一个实体并在打开前重置字段，避免在 `open_dialog` 的 builder 中创建持久状态。

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogFooter, DialogId};
use gpui_kit::component::input::{Input, InputState, NumberInput, Textarea, TextareaState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, IndexPath, WindowExt, h_flex, v_flex};
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::models::{ApiResponse, Server, ServerPayload};
use frpcpilot_core::repo::server::{create_server, update_server};

use crate::services::Services;

/// 表单保存成功后把数据库返回的记录交给列表。
pub enum ServerFormEvent {
    Saved(Server),
}

/// 协议下拉选项：界面显示 Title Case，提交值为小写协议名。
#[derive(Clone)]
struct ProtocolOption {
    value: &'static str,
    label: &'static str,
}

impl SearchableListItem for ProtocolOption {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        SharedString::from(self.label)
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

const PROTOCOL_OPTIONS: [(&str, &str); 4] = [
    ("tcp", "TCP"),
    ("kcp", "KCP"),
    ("quic", "QUIC"),
    ("websocket", "WebSocket"),
];

fn protocol_options() -> SearchableVec<ProtocolOption> {
    SearchableVec::new(
        PROTOCOL_OPTIONS
            .iter()
            .map(|(value, label)| ProtocolOption { value, label })
            .collect::<Vec<_>>(),
    )
}

fn canonical_protocol(protocol: &str) -> &'static str {
    match protocol.trim().to_ascii_lowercase().as_str() {
        "kcp" => "kcp",
        "quic" => "quic",
        "websocket" => "websocket",
        _ => "tcp",
    }
}

/// 与 v1 表单一致：合法 IPv4 或主机名/域名。
fn is_valid_addr(value: &str) -> bool {
    let addr = value.trim();
    if addr.is_empty() {
        return false;
    }

    let parts: Vec<&str> = addr.split('.').collect();
    let looks_ipv4 = parts.len() == 4
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 3 && part.bytes().all(|byte| byte.is_ascii_digit())
        });
    if looks_ipv4 {
        return parts.iter().all(|part| {
            part.parse::<u16>()
                .map(|value| value <= 255)
                .unwrap_or(false)
        });
    }

    if addr.len() > 253 {
        return false;
    }
    addr.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

#[derive(Default)]
struct FormErrors {
    name: Option<String>,
    addr: Option<String>,
    port: Option<String>,
    submit: Option<String>,
}

impl FormErrors {
    fn has_field_errors(&self) -> bool {
        self.name.is_some() || self.addr.is_some() || self.port.is_some()
    }
}

pub struct ServerForm {
    editing_id: Option<i64>,
    name: Entity<InputState>,
    addr: Entity<InputState>,
    port: Entity<InputState>,
    token: Entity<InputState>,
    protocol: Entity<SelectState<SearchableVec<ProtocolOption>>>,
    remark: Entity<TextareaState>,
    sort: Entity<InputState>,
    tls_enable: bool,
    pinned: bool,
    enabled: bool,
    saving: bool,
    errors: FormErrors,
    dialog_id: Option<DialogId>,
}

impl ServerForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("server.namePlaceholder").to_string())
        });
        let addr = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("server.addrPlaceholder").to_string())
        });
        let port = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("7000")
                .step(1.)
                .min(1.)
                .max(65535.)
        });
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("server.tokenPlaceholder").to_string())
                .masked(true)
        });
        let protocol = cx.new(|cx| {
            SelectState::new(
                protocol_options(),
                Some(IndexPath::default().row(0)),
                window,
                cx,
            )
        });
        let remark = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(t!("server.remarkPlaceholder").to_string())
        });
        let sort = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("0")
                .step(1.)
                .min(f64::from(i32::MIN))
                .max(f64::from(i32::MAX))
        });

        Self {
            editing_id: None,
            name,
            addr,
            port,
            token,
            protocol,
            remark,
            sort,
            tls_enable: false,
            pinned: false,
            enabled: false,
            saving: false,
            errors: FormErrors::default(),
            dialog_id: None,
        }
    }

    pub(super) fn is_saving(&self) -> bool {
        self.saving
    }

    /// 按编辑对象或默认值重置表单（与 v1 `resetForm` 一致）。
    pub fn load(&mut self, server: Option<&Server>, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_id = server.map(|server| server.id);
        self.dialog_id = None;
        let name = server.map(|server| server.name.clone()).unwrap_or_default();
        let addr = server.map(|server| server.addr.clone()).unwrap_or_default();
        let port = server
            .map(|server| server.port.to_string())
            .unwrap_or_else(|| "7000".to_string());
        let token = server
            .and_then(|server| server.token.clone())
            .unwrap_or_default();
        let remark = server
            .and_then(|server| server.remark.clone())
            .unwrap_or_default();
        let sort = server
            .map(|server| server.sort.to_string())
            .unwrap_or_else(|| "0".to_string());
        let protocol = server
            .map(|server| canonical_protocol(&server.protocol))
            .unwrap_or("tcp");

        self.name.update(cx, |state, cx| {
            state.set_placeholder(t!("server.namePlaceholder").to_string(), window, cx);
            state.set_value(name, window, cx);
        });
        self.addr.update(cx, |state, cx| {
            state.set_placeholder(t!("server.addrPlaceholder").to_string(), window, cx);
            state.set_value(addr, window, cx);
        });
        self.port
            .update(cx, |state, cx| state.set_value(port, window, cx));
        self.token.update(cx, |state, cx| {
            state.set_placeholder(t!("server.tokenPlaceholder").to_string(), window, cx);
            state.set_masked(true, window, cx);
            state.set_value(token, window, cx);
        });
        self.remark.update(cx, |state, cx| {
            state.set_placeholder(t!("server.remarkPlaceholder").to_string(), window, cx);
            state.set_value(remark, window, cx);
        });
        self.sort
            .update(cx, |state, cx| state.set_value(sort, window, cx));
        self.protocol.update(cx, |state, cx| {
            state.set_selected_value(&protocol, window, cx)
        });

        self.tls_enable = server.is_some_and(|server| server.tls_enable);
        self.pinned = server.is_some_and(|server| server.pinned);
        self.enabled = server.is_some_and(|server| server.enabled);
        self.saving = false;
        self.errors = FormErrors::default();
        cx.notify();
    }

    pub fn set_dialog_id(&mut self, dialog_id: DialogId) {
        self.dialog_id = Some(dialog_id);
    }

    fn collect(&self, cx: &App) -> Result<ServerPayload, FormErrors> {
        let mut errors = FormErrors::default();

        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            errors.name = Some(t!("server.form.nameRequired").to_string());
        }

        let addr = self.addr.read(cx).value().trim().to_string();
        if addr.is_empty() {
            errors.addr = Some(t!("server.form.addrRequired").to_string());
        } else if !is_valid_addr(&addr) {
            errors.addr = Some(t!("server.form.addrInvalid").to_string());
        }

        let port_raw = self.port.read(cx).value().trim().to_string();
        let port = if port_raw.is_empty() {
            errors.port = Some(t!("server.form.portRequired").to_string());
            0
        } else {
            match port_raw.parse::<i32>() {
                Ok(value) if (1..=65535).contains(&value) => value,
                _ => {
                    errors.port = Some(t!("server.form.portRange").to_string());
                    0
                }
            }
        };

        if errors.has_field_errors() {
            return Err(errors);
        }

        let token =
            Some(self.token.read(cx).value().trim().to_string()).filter(|value| !value.is_empty());
        let remark =
            Some(self.remark.read(cx).value().trim().to_string()).filter(|value| !value.is_empty());
        let sort = self
            .sort
            .read(cx)
            .value()
            .trim()
            .parse::<i32>()
            .unwrap_or(0);
        let protocol = self
            .protocol
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or("tcp")
            .to_string();

        Ok(ServerPayload {
            id: self.editing_id,
            name,
            addr,
            port,
            token,
            protocol,
            tls_enable: self.tls_enable,
            remark,
            sort,
            pinned: self.pinned,
            enabled: self.enabled,
        })
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let payload = match self.collect(cx) {
            Ok(payload) => payload,
            Err(errors) => {
                self.errors = errors;
                cx.notify();
                return;
            }
        };

        self.errors = FormErrors::default();
        self.saving = true;
        cx.notify();

        let pool = cx.global::<Services>().initialized.pool.clone();
        let runtime = cx.global::<Services>().runtime.handle();
        let is_edit = payload.id.is_some();
        let dialog_id = self.dialog_id;

        cx.spawn_in(window, async move |this, cx| {
            let response = runtime
                .spawn(async move {
                    if is_edit {
                        update_server(&pool, &payload).await
                    } else {
                        create_server(&pool, &payload).await
                    }
                })
                .await
                .unwrap_or_else(|error| ApiResponse::error(500, &error.to_string()));
            let _ = cx.update(|window, cx| {
                if let Some(server) = response.data {
                    let _ = this.update(cx, |this, cx| {
                        this.saving = false;
                        this.dialog_id = None;
                        cx.emit(ServerFormEvent::Saved(server));
                        cx.notify();
                    });
                    if let Some(dialog_id) = dialog_id {
                        window.close_dialog_by_id(dialog_id, cx);
                    }
                    window.push_notification(
                        Notification::new()
                            .message(t!("server.saveSuccess").to_string())
                            .with_type(NotificationType::Success),
                        cx,
                    );
                } else {
                    let _ = this.update(cx, |this, cx| {
                        this.saving = false;
                        this.errors.submit = Some(response.msg);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }
}

impl EventEmitter<ServerFormEvent> for ServerForm {}

fn labeled_field(
    label: String,
    control: impl IntoElement,
    error: Option<&String>,
    cx: &App,
) -> Div {
    let mut field = v_flex()
        .gap_1()
        .min_w(px(0.))
        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(label))
        .child(control);
    if let Some(error) = error {
        field = field.child(
            div()
                .text_xs()
                .text_color(cx.theme().danger)
                .child(error.clone()),
        );
    }
    field
}

impl Render for ServerForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let disabled = self.saving;

        let mut root = v_flex()
            .w_full()
            .gap_3()
            .child(labeled_field(
                t!("server.name").to_string(),
                Input::new(&self.name).cleanable(true).disabled(disabled),
                self.errors.name.as_ref(),
                cx,
            ))
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(div().flex_1().min_w(px(0.)).child(labeled_field(
                        t!("server.addr").to_string(),
                        Input::new(&self.addr).cleanable(true).disabled(disabled),
                        self.errors.addr.as_ref(),
                        cx,
                    )))
                    .child(
                        div().w(px(140.)).flex_shrink_0().child(labeled_field(
                            t!("server.port").to_string(),
                            NumberInput::new(&self.port)
                                .stepper(true)
                                .disabled(disabled),
                            self.errors.port.as_ref(),
                            cx,
                        )),
                    ),
            )
            .child(labeled_field(
                t!("server.token").to_string(),
                Input::new(&self.token)
                    .cleanable(true)
                    .mask_toggle()
                    .disabled(disabled),
                None,
                cx,
            ))
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(div().flex_1().min_w(px(0.)).child(labeled_field(
                        t!("server.protocol").to_string(),
                        Select::new(&self.protocol).disabled(disabled).w_full(),
                        None,
                        cx,
                    )))
                    .child(
                        div().w(px(150.)).flex_shrink_0().child(labeled_field(
                            t!("server.tls").to_string(),
                            div().h(px(32.)).flex().items_center().child(
                                Switch::new("server-form-tls")
                                    .checked(self.tls_enable)
                                    .disabled(disabled)
                                    .accessibility_label(t!("server.tls").to_string())
                                    .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                                        this.tls_enable = *checked;
                                        cx.notify();
                                    })),
                            ),
                            None,
                            cx,
                        )),
                    ),
            )
            .child(labeled_field(
                t!("server.remark").to_string(),
                Textarea::new(&self.remark)
                    .h(px(72.))
                    .disabled(disabled)
                    .w_full(),
                None,
                cx,
            ))
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        div().flex_1().min_w(px(0.)).child(labeled_field(
                            t!("server.sort").to_string(),
                            NumberInput::new(&self.sort)
                                .stepper(true)
                                .disabled(disabled),
                            None,
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).child(labeled_field(
                            t!("server.pinned").to_string(),
                            div().h(px(32.)).flex().items_center().child(
                                Switch::new("server-form-pinned")
                                    .checked(self.pinned)
                                    .disabled(disabled)
                                    .accessibility_label(t!("server.pinned").to_string())
                                    .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                                        this.pinned = *checked;
                                        cx.notify();
                                    })),
                            ),
                            None,
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w(px(0.)).child(labeled_field(
                            t!("server.enabled").to_string(),
                            div().h(px(32.)).flex().items_center().child(
                                Switch::new("server-form-enabled")
                                    .checked(self.enabled)
                                    .disabled(disabled)
                                    .accessibility_label(t!("server.enabled").to_string())
                                    .tooltip(t!("server.enabledTip").to_string())
                                    .on_change(cx.listener(|this, checked: &bool, _window, cx| {
                                        this.enabled = *checked;
                                        cx.notify();
                                    })),
                            ),
                            None,
                            cx,
                        )),
                    ),
            );

        if let Some(error) = &self.errors.submit {
            root = root.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }

        root.child(
            DialogFooter::new()
                .child(
                    Button::new("server-form-cancel")
                        .label(t!("common.cancel").to_string())
                        .disabled(self.saving)
                        .on_click(cx.listener(|_this, _: &ClickEvent, window, cx| {
                            window.close_dialog(cx);
                        })),
                )
                .child(
                    Button::new("server-form-save")
                        .primary()
                        .label(t!("common.save").to_string())
                        .loading(self.saving)
                        .disabled(self.saving)
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.submit(window, cx);
                        })),
                ),
        )
    }
}
