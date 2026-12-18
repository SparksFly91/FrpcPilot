use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogFooter, DialogId};
use gpui_kit::component::input::{Input, InputState, NumberInput, Textarea, TextareaState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::models::{Tunnel, TunnelPayload};
use frpcpilot_core::repo::tunnel::{
    self, PROXY_TYPES, SaveError, uses_domains, uses_remote_port, uses_secret,
};

use super::TunnelsView;
use crate::page_controls::{Choice, ChoiceState, choices, notify};
use crate::services::Services;

pub(super) struct TunnelForm {
    id: Option<i64>,
    owner: WeakEntity<TunnelsView>,
    dialog_id: Option<DialogId>,
    saving: bool,
    advanced: bool,
    error: Option<String>,
    pinned: bool,
    enabled: bool,
    encryption: bool,
    compression: bool,
    kind: Entity<ChoiceState>,
    protocol: Entity<ChoiceState>,
    health: Entity<ChoiceState>,
    _selects: [Subscription; 2],
    name: Entity<InputState>,
    local_ip: Entity<InputState>,
    local_port: Entity<InputState>,
    remote_port: Entity<InputState>,
    custom_domains: Entity<InputState>,
    subdomain: Entity<InputState>,
    locations: Entity<InputState>,
    secret_key: Entity<InputState>,
    bandwidth: Entity<InputState>,
    health_timeout: Entity<InputState>,
    health_max_failed: Entity<InputState>,
    health_interval: Entity<InputState>,
    health_path: Entity<InputState>,
    balance_group: Entity<InputState>,
    balance_key: Entity<InputState>,
    sort: Entity<InputState>,
    remark: Entity<TextareaState>,
}

impl TunnelForm {
    pub(super) fn new(
        owner: WeakEntity<TunnelsView>,
        item: Option<&Tunnel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let kind = cx.new(|cx| {
            choices(
                PROXY_TYPES
                    .into_iter()
                    .map(|kind| Choice(kind, t!(format!("tunnel.types.{kind}")).to_string()))
                    .collect(),
                item.map_or("tcp", |t| t.proxy_type.as_str()),
                window,
                cx,
            )
        });
        let protocol = cx.new(|cx| {
            choices(
                vec![
                    Choice("", t!("tunnel.proxyProtocolVersionDefault").to_string()),
                    Choice("v1", "v1".into()),
                    Choice("v2", "v2".into()),
                ],
                item.and_then(|t| t.proxy_protocol_version.as_deref())
                    .unwrap_or(""),
                window,
                cx,
            )
        });
        let health = cx.new(|cx| {
            choices(
                vec![
                    Choice("", t!("tunnel.healthCheckTypeDefault").to_string()),
                    Choice("tcp", "TCP".into()),
                    Choice("http", "HTTP".into()),
                ],
                item.and_then(|t| t.health_check_type.as_deref())
                    .unwrap_or(""),
                window,
                cx,
            )
        });
        let selects = [
            cx.subscribe(&kind, |_, _, _: &SelectEvent<_>, cx| cx.notify()),
            cx.subscribe(&health, |_, _, _: &SelectEvent<_>, cx| cx.notify()),
        ];
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let number = |value: Option<i32>| value.map(|n| n.to_string()).unwrap_or_default();
        let mut input =
            |value: String, placeholder: &str, bounds: Option<(i32, i32)>, masked: bool| {
                cx.new(|cx| {
                    let state = InputState::new(window, cx)
                        .default_value(value)
                        .placeholder(placeholder.to_owned())
                        .masked(masked);
                    match bounds {
                        Some((min, max)) => state.step(1.).min(f64::from(min)).max(f64::from(max)),
                        None => state,
                    }
                })
            };
        let name = input(
            item.map(|t| t.name.clone()).unwrap_or_default(),
            &t!("tunnel.namePlaceholder"),
            None,
            false,
        );
        let local_ip = input(
            item.map(|t| t.local_ip.clone())
                .unwrap_or_else(|| "127.0.0.1".into()),
            &t!("tunnel.localIpPlaceholder"),
            None,
            false,
        );
        let local_port = input(
            item.map(|t| t.local_port.to_string()).unwrap_or_default(),
            "",
            Some((1, 65535)),
            false,
        );
        let remote_port = input(
            item.map(|t| number(t.remote_port)).unwrap_or_default(),
            "",
            Some((1, 65535)),
            false,
        );
        let custom_domains = input(
            item.map(|t| text(&t.custom_domains)).unwrap_or_default(),
            &t!("tunnel.customDomainsPlaceholder"),
            None,
            false,
        );
        let subdomain = input(
            item.map(|t| text(&t.subdomain)).unwrap_or_default(),
            &t!("tunnel.subdomainPlaceholder"),
            None,
            false,
        );
        let locations = input(
            item.map(|t| text(&t.locations)).unwrap_or_default(),
            &t!("tunnel.locationsPlaceholder"),
            None,
            false,
        );
        let secret_key = input(
            item.map(|t| text(&t.secret_key)).unwrap_or_default(),
            &t!("tunnel.secretKeyPlaceholder"),
            None,
            true,
        );
        let bandwidth = input(
            item.map(|t| text(&t.bandwidth_limit)).unwrap_or_default(),
            &t!("tunnel.bandwidthLimitPlaceholder"),
            None,
            false,
        );
        let health_timeout = input(
            item.map(|t| number(t.health_check_timeout))
                .unwrap_or_default(),
            "",
            Some((1, i32::MAX)),
            false,
        );
        let health_max_failed = input(
            item.map(|t| number(t.health_check_max_failed))
                .unwrap_or_default(),
            "",
            Some((1, i32::MAX)),
            false,
        );
        let health_interval = input(
            item.map(|t| number(t.health_check_interval))
                .unwrap_or_default(),
            "",
            Some((1, i32::MAX)),
            false,
        );
        let health_path = input(
            item.map(|t| text(&t.health_check_path)).unwrap_or_default(),
            &t!("tunnel.healthCheckPathPlaceholder"),
            None,
            false,
        );
        let balance_group = input(
            item.map(|t| text(&t.load_balancer_group))
                .unwrap_or_default(),
            &t!("tunnel.loadBalancerGroupPlaceholder"),
            None,
            false,
        );
        let balance_key = input(
            item.map(|t| text(&t.load_balancer_group_key))
                .unwrap_or_default(),
            "",
            None,
            true,
        );
        let sort = input(
            item.map(|t| t.sort.to_string())
                .unwrap_or_else(|| "0".into()),
            "",
            Some((i32::MIN, i32::MAX)),
            false,
        );
        let remark = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(item.and_then(|t| t.remark.clone()).unwrap_or_default())
                .placeholder(t!("tunnel.remarkPlaceholder").to_string())
        });

        Self {
            id: item.map(|t| t.id),
            owner,
            dialog_id: None,
            saving: false,
            error: None,
            advanced: item.is_some_and(|t| {
                t.use_encryption
                    || t.use_compression
                    || t.bandwidth_limit.is_some()
                    || t.proxy_protocol_version.is_some()
                    || t.health_check_type.is_some()
                    || t.load_balancer_group.is_some()
            }),
            pinned: item.is_some_and(|t| t.pinned),
            enabled: item.is_some_and(|t| t.enabled),
            encryption: item.is_some_and(|t| t.use_encryption),
            compression: item.is_some_and(|t| t.use_compression),
            kind,
            protocol,
            health,
            _selects: selects,
            name,
            local_ip,
            local_port,
            remote_port,
            custom_domains,
            subdomain,
            locations,
            secret_key,
            bandwidth,
            health_timeout,
            health_max_failed,
            health_interval,
            health_path,
            balance_group,
            balance_key,
            sort,
            remark,
        }
    }

    pub(super) fn attach(&mut self, id: DialogId) {
        self.dialog_id = Some(id);
    }

    pub(super) fn can_cancel(&self) -> bool {
        !self.saving
    }

    fn collect(&self, cx: &App) -> Result<TunnelPayload, &'static str> {
        let value = |state: &Entity<InputState>| state.read(cx).value().trim().to_string();
        let optional = |state| Some(value(state)).filter(|text| !text.is_empty());
        let selected =
            |state: &Entity<ChoiceState>| state.read(cx).selected_value().copied().unwrap_or("");
        let number = |state, min, key| -> Result<Option<i32>, &'static str> {
            optional(state)
                .map(|text| text.parse::<i32>().ok().filter(|n| *n >= min).ok_or(key))
                .transpose()
        };
        let kind = selected(&self.kind);
        let health = selected(&self.health);
        let check_number = |state| {
            if health.is_empty() {
                Ok(None)
            } else {
                number(state, 1, "tunnel.form.positiveInteger")
            }
        };
        let name = value(&self.name);
        if name.is_empty() {
            return Err("tunnel.form.nameRequired");
        }
        let local_ip = value(&self.local_ip);
        if local_ip.is_empty() {
            return Err("tunnel.form.localIpRequired");
        }
        let local_port = number(&self.local_port, 1, "tunnel.form.portRange")?
            .ok_or("tunnel.form.localPortRequired")?;
        let remote_port = if uses_remote_port(kind) {
            Some(
                number(&self.remote_port, 1, "tunnel.form.portRange")?
                    .ok_or("tunnel.form.remotePortRequired")?,
            )
        } else {
            None
        };
        Ok(TunnelPayload {
            id: self.id,
            name,
            local_ip,
            local_port,
            remote_port,
            proxy_type: kind.into(),
            custom_domains: optional(&self.custom_domains),
            subdomain: optional(&self.subdomain),
            locations: optional(&self.locations),
            secret_key: optional(&self.secret_key),
            use_encryption: self.encryption,
            use_compression: self.compression,
            bandwidth_limit: optional(&self.bandwidth),
            proxy_protocol_version: Some(selected(&self.protocol).to_owned()),
            health_check_type: Some(health.to_owned()),
            health_check_timeout: check_number(&self.health_timeout)?,
            health_check_max_failed: check_number(&self.health_max_failed)?,
            health_check_interval: check_number(&self.health_interval)?,
            health_check_path: optional(&self.health_path),
            load_balancer_group: optional(&self.balance_group),
            load_balancer_group_key: optional(&self.balance_key),
            remark: Some(self.remark.read(cx).value().trim().to_string())
                .filter(|text| !text.is_empty()),
            sort: number(&self.sort, i32::MIN, "tunnel.form.integer")?.unwrap_or(0),
            pinned: self.pinned,
            enabled: self.enabled,
        })
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let payload = match self.collect(cx) {
            Ok(data) => data,
            Err(key) => {
                self.error = Some(t!(key).to_string());
                cx.notify();
                return;
            }
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let services = cx.global::<Services>();
        let pool = services.initialized.pool.clone();
        let runtime = services.runtime.handle();
        let owner = self.owner.clone();
        let id = self.dialog_id;
        cx.spawn_in(window, async move |this, cx| {
            let result = match runtime
                .spawn(async move { tunnel::save(&pool, &payload).await })
                .await
            {
                Ok(Ok(tunnel)) => Ok(tunnel),
                Ok(Err(SaveError::Validation(key))) => Err(t!(key).to_string()),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            let _ = cx.update(|window, cx| match result {
                Ok(tunnel) => {
                    let _ = owner.update(cx, |view, cx| view.saved(tunnel, cx));
                    if let Some(id) = id {
                        window.close_dialog_by_id(id, cx);
                    }
                    notify(
                        window,
                        cx,
                        t!("tunnel.saveSuccess").to_string(),
                        NotificationType::Success,
                    );
                }
                Err(message) => {
                    let _ = this.update(cx, |form, cx| {
                        form.error = Some(message);
                        form.saving = false;
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn text(&self, key: &str, state: &Entity<InputState>, masked: bool) -> Div {
        field(
            key,
            Input::new(state)
                .disabled(self.saving)
                .when(masked, |input| input.mask_toggle()),
        )
    }

    fn number(&self, key: &str, state: &Entity<InputState>) -> Div {
        field(
            key,
            NumberInput::new(state)
                .stepper(true)
                .disabled(self.saving)
                .accessibility_label(t!(key).to_string()),
        )
    }

    fn select(&self, key: &str, state: &Entity<ChoiceState>) -> Div {
        field(
            key,
            Select::new(state)
                .w_full()
                .disabled(self.saving)
                .accessibility_label(t!(key).to_string()),
        )
    }

    fn flag(
        &self,
        key: &'static str,
        checked: bool,
        set: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let label = t!(key).to_string();
        h_flex()
            .gap_2()
            .text_sm()
            .items_center()
            .child(
                Switch::new(key)
                    .checked(checked)
                    .disabled(self.saving)
                    .accessibility_label(label.clone())
                    .on_change(cx.listener(move |this, value: &bool, _, cx| {
                        set(this, *value);
                        cx.notify();
                    })),
            )
            .child(label)
    }
}

fn field(key: &str, control: impl IntoElement) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(div().text_sm().font_medium().child(t!(key).to_string()))
        .child(control)
}

impl Render for TunnelForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self
            .kind
            .read(cx)
            .selected_value()
            .copied()
            .unwrap_or("tcp");
        let health = self.health.read(cx).selected_value().copied().unwrap_or("");
        v_flex()
            .gap_3()
            .w_full()
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(self.text("tunnel.name", &self.name, false))
                    .child(self.select("tunnel.type", &self.kind)),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(self.text("tunnel.localIp", &self.local_ip, false))
                    .child(self.number("tunnel.localPort", &self.local_port))
                    .when(uses_remote_port(kind), |row| {
                        row.child(self.number("tunnel.remotePort", &self.remote_port))
                    }),
            )
            .when(uses_domains(kind), |form| {
                form.child(
                    h_flex()
                        .gap_3()
                        .child(self.text("tunnel.customDomains", &self.custom_domains, false))
                        .child(self.text("tunnel.subdomain", &self.subdomain, false)),
                )
            })
            .when(kind == "http", |form| {
                form.child(self.text("tunnel.locations", &self.locations, false))
            })
            .when(uses_secret(kind), |form| {
                form.child(self.text("tunnel.secretKey", &self.secret_key, true))
            })
            .child(field(
                "tunnel.remark",
                Textarea::new(&self.remark)
                    .h(px(56.))
                    .w_full()
                    .disabled(self.saving),
            ))
            .child(
                h_flex()
                    .items_center()
                    .gap_4()
                    .flex_wrap()
                    .child(self.number("tunnel.sort", &self.sort))
                    .child(self.flag(
                        "tunnel.pinned",
                        self.pinned,
                        |form, value| form.pinned = value,
                        cx,
                    ))
                    .child(self.flag(
                        "tunnel.enabled",
                        self.enabled,
                        |form, value| form.enabled = value,
                        cx,
                    )),
            )
            .child(
                Button::new("tunnel-advanced")
                    .ghost()
                    .icon(if self.advanced {
                        gpui_kit::assets::IconName::ChevronDown
                    } else {
                        gpui_kit::assets::IconName::ChevronRight
                    })
                    .label(t!("tunnel.advanced").to_string())
                    .on_click(cx.listener(|form, _: &ClickEvent, _, cx| {
                        form.advanced = !form.advanced;
                        cx.notify();
                    })),
            )
            .when(self.advanced, |form| {
                form.child(
                    v_flex()
                        .gap_3()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_4()
                                .child(self.flag(
                                    "tunnel.useEncryption",
                                    self.encryption,
                                    |form, value| form.encryption = value,
                                    cx,
                                ))
                                .child(self.flag(
                                    "tunnel.useCompression",
                                    self.compression,
                                    |form, value| form.compression = value,
                                    cx,
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .child(self.text("tunnel.bandwidthLimit", &self.bandwidth, false))
                                .child(self.select("tunnel.proxyProtocolVersion", &self.protocol)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t!("tunnel.healthCheck").to_string()),
                        )
                        .child(self.select("tunnel.healthCheckType", &self.health))
                        .when(!health.is_empty(), |section| {
                            section.child(
                                h_flex()
                                    .items_start()
                                    .gap_3()
                                    .child(
                                        self.number(
                                            "tunnel.healthCheckTimeout",
                                            &self.health_timeout,
                                        ),
                                    )
                                    .child(self.number(
                                        "tunnel.healthCheckMaxFailed",
                                        &self.health_max_failed,
                                    ))
                                    .child(self.number(
                                        "tunnel.healthCheckInterval",
                                        &self.health_interval,
                                    )),
                            )
                        })
                        .when(health == "http", |section| {
                            section.child(self.text(
                                "tunnel.healthCheckPath",
                                &self.health_path,
                                false,
                            ))
                        })
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .child(t!("tunnel.loadBalancer").to_string()),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .child(self.text(
                                    "tunnel.loadBalancerGroup",
                                    &self.balance_group,
                                    false,
                                ))
                                .child(self.text(
                                    "tunnel.loadBalancerGroupKey",
                                    &self.balance_key,
                                    true,
                                )),
                        ),
                )
            })
            .when_some(self.error.clone(), |form, message| {
                form.child(div().text_sm().text_color(cx.theme().danger).child(message))
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("tunnel-cancel")
                            .label(t!("common.cancel").to_string())
                            .disabled(self.saving)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("tunnel-save")
                            .primary()
                            .label(t!("common.save").to_string())
                            .loading(self.saving)
                            .disabled(self.saving)
                            .on_click(cx.listener(|form, _: &ClickEvent, window, cx| {
                                form.submit(window, cx)
                            })),
                    ),
            )
    }
}
