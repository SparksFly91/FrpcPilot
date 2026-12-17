use frpcpilot_core::models::{Server, ServerPayload, Tunnel, TunnelPayload};
use gpui_kit::{App, AppContext, Entity, Window, component::input::InputState};
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Server,
    Tunnel,
}

#[derive(Clone, Copy)]
pub enum FieldKind {
    Text,
    Secret,
    Integer,
    OptionalInteger,
    OptionalText,
    Boolean,
    Choice(&'static [&'static str]),
}

pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: FieldKind,
    pub input: Option<Entity<InputState>>,
    pub value: Value,
}

pub struct Form {
    pub kind: Kind,
    pub id: Option<i64>,
    pub fields: Vec<Field>,
}

const SERVER_FIELDS: &[(&str, &str, FieldKind)] = &[
    ("name", "server.name", FieldKind::Text),
    ("addr", "server.addr", FieldKind::Text),
    ("port", "server.port", FieldKind::Integer),
    ("token", "server.token", FieldKind::Secret),
    (
        "protocol",
        "server.protocol",
        FieldKind::Choice(&["tcp", "websocket", "kcp", "quic"]),
    ),
    ("tls_enable", "server.tls", FieldKind::Boolean),
    ("remark", "server.remark", FieldKind::OptionalText),
    ("sort", "server.sort", FieldKind::Integer),
    ("pinned", "server.pinned", FieldKind::Boolean),
    ("enabled", "server.enabled", FieldKind::Boolean),
];

const TUNNEL_FIELDS: &[(&str, &str, FieldKind)] = &[
    ("name", "server.name", FieldKind::Text),
    (
        "type",
        "tunnel.type",
        FieldKind::Choice(&[
            "tcp", "udp", "http", "https", "stcp", "xtcp", "sudp", "tcpmux",
        ]),
    ),
    ("local_ip", "tunnel.localIp", FieldKind::Text),
    ("local_port", "tunnel.localPort", FieldKind::Integer),
    (
        "remote_port",
        "tunnel.remotePort",
        FieldKind::OptionalInteger,
    ),
    (
        "custom_domains",
        "tunnel.customDomains",
        FieldKind::OptionalText,
    ),
    ("subdomain", "tunnel.subdomain", FieldKind::OptionalText),
    ("locations", "tunnel.locations", FieldKind::OptionalText),
    ("secret_key", "tunnel.secretKey", FieldKind::Secret),
    ("use_encryption", "tunnel.useEncryption", FieldKind::Boolean),
    (
        "use_compression",
        "tunnel.useCompression",
        FieldKind::Boolean,
    ),
    (
        "bandwidth_limit",
        "tunnel.bandwidthLimit",
        FieldKind::OptionalText,
    ),
    (
        "proxy_protocol_version",
        "tunnel.proxyProtocolVersion",
        FieldKind::Choice(&["", "v1", "v2"]),
    ),
    (
        "health_check_type",
        "tunnel.healthCheckType",
        FieldKind::Choice(&["", "tcp", "http"]),
    ),
    (
        "health_check_timeout",
        "tunnel.healthCheckTimeout",
        FieldKind::OptionalInteger,
    ),
    (
        "health_check_max_failed",
        "tunnel.healthCheckMaxFailed",
        FieldKind::OptionalInteger,
    ),
    (
        "health_check_interval",
        "tunnel.healthCheckInterval",
        FieldKind::OptionalInteger,
    ),
    (
        "health_check_path",
        "tunnel.healthCheckPath",
        FieldKind::OptionalText,
    ),
    (
        "load_balancer_group",
        "tunnel.loadBalancerGroup",
        FieldKind::OptionalText,
    ),
    (
        "load_balancer_group_key",
        "tunnel.loadBalancerGroupKey",
        FieldKind::Secret,
    ),
    ("remark", "server.remark", FieldKind::OptionalText),
    ("sort", "server.sort", FieldKind::Integer),
    ("pinned", "server.pinned", FieldKind::Boolean),
    ("enabled", "server.enabled", FieldKind::Boolean),
];

impl Form {
    pub fn server(server: Option<&Server>, window: &mut Window, cx: &mut App) -> Self {
        let data = server.map(|server| json!(server)).unwrap_or_else(|| json!({"name": "", "addr": "", "port": 7000, "protocol": "tcp", "tls_enable": false, "sort": 0, "pinned": false, "enabled": false}));
        Self::new(
            Kind::Server,
            server.map(|server| server.id),
            SERVER_FIELDS,
            data,
            window,
            cx,
        )
    }

    pub fn tunnel(tunnel: Option<&Tunnel>, window: &mut Window, cx: &mut App) -> Self {
        let data = tunnel.map(|tunnel| json!(tunnel)).unwrap_or_else(|| json!({"name": "", "type": "tcp", "local_ip": "127.0.0.1", "local_port": 8080, "sort": 0, "use_encryption": false, "use_compression": false, "pinned": false, "enabled": false}));
        Self::new(
            Kind::Tunnel,
            tunnel.map(|tunnel| tunnel.id),
            TUNNEL_FIELDS,
            data,
            window,
            cx,
        )
    }

    fn new(
        kind: Kind,
        id: Option<i64>,
        fields: &'static [(&'static str, &'static str, FieldKind)],
        data: Value,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let fields = fields
            .iter()
            .map(|&(key, label, kind)| {
                let value = data.get(key).cloned().unwrap_or(Value::Null);
                let input = match kind {
                    FieldKind::Boolean | FieldKind::Choice(_) => None,
                    _ => {
                        let text = if value.is_null() {
                            String::new()
                        } else if let Some(text) = value.as_str() {
                            text.to_owned()
                        } else {
                            value.to_string()
                        };
                        Some(cx.new(|cx| {
                            InputState::new(window, cx)
                                .default_value(text)
                                .masked(matches!(kind, FieldKind::Secret))
                        }))
                    }
                };
                Field {
                    key,
                    label,
                    kind,
                    input,
                    value,
                }
            })
            .collect();
        Self { kind, id, fields }
    }

    pub fn toggle(&mut self, key: &str) {
        if let Some(field) = self.fields.iter_mut().find(|field| field.key == key) {
            field.value = json!(!field.value.as_bool().unwrap_or(false));
        }
    }

    pub fn choose(&mut self, key: &str, choice: &'static str) {
        if let Some(field) = self.fields.iter_mut().find(|field| field.key == key) {
            field.value = json!(choice);
        }
    }

    pub fn command(&self, cx: &App, locale: &str) -> Result<super::backend::Command, String> {
        let mut data = Map::new();
        data.insert("id".into(), json!(self.id));
        for field in &self.fields {
            let text = field
                .input
                .as_ref()
                .map(|input| input.read(cx).value().to_string())
                .unwrap_or_default();
            let value = match field.kind {
                FieldKind::Text => json!(text),
                FieldKind::OptionalText | FieldKind::Secret => {
                    if text.trim().is_empty() {
                        Value::Null
                    } else {
                        json!(text)
                    }
                }
                FieldKind::Integer | FieldKind::OptionalInteger => {
                    if text.trim().is_empty() && matches!(field.kind, FieldKind::OptionalInteger) {
                        Value::Null
                    } else {
                        json!(text.trim().parse::<i32>().map_err(|_| format!(
                            "{}: {}",
                            super::preferences::tr(locale, field.label),
                            super::preferences::tr(locale, "preview.integerRequired")
                        ))?)
                    }
                }
                FieldKind::Boolean => json!(field.value.as_bool().unwrap_or(false)),
                FieldKind::Choice(_) => {
                    let choice = field.value.as_str().unwrap_or("");
                    if choice.is_empty() {
                        Value::Null
                    } else {
                        json!(choice)
                    }
                }
            };
            data.insert(field.key.into(), value);
        }
        match self.kind {
            Kind::Server => serde_json::from_value::<ServerPayload>(Value::Object(data))
                .map(super::backend::Command::SaveServer),
            Kind::Tunnel => serde_json::from_value::<TunnelPayload>(Value::Object(data))
                .map(super::backend::Command::SaveTunnel),
        }
        .map_err(|error| error.to_string())
    }
}
