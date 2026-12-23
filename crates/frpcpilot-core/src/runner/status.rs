use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io;
use std::net::{IpAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::rand::{SecureRandom as _, SystemRandom};
use serde::Deserialize;

use super::{diagnostics::Diagnosis, system_event};
use crate::config::{proxy_config, split_list, toml_str};
use crate::models::{
    Failure, FrpcLogDetail, FrpcLogEvent, ProbeTcp, Registration, Server, Tunnel, TunnelSummary,
};
use crate::repo::tunnel;

const ADMIN_USER: &str = "frpcpilot";
const STATUS_LIMIT: usize = 2 * 1024 * 1024;
const RELATED_LIMIT: usize = 20;

pub(super) struct Admin {
    pub(super) listener: Option<TcpListener>,
    port: u16,
    password: String,
    http: reqwest::Client,
}

impl Admin {
    pub(super) fn for_version(version: &str) -> Option<Self> {
        // v0.52 introduced the TOML webServer configuration. The app also accepts
        // older download/import records and keeps their original launch configuration.
        let mut parts = version.trim_start_matches('v').split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        if major == 0 && minor < 52 {
            return None;
        }
        Self::new().ok()
    }

    fn new() -> io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let mut password = [0; 32];
        SystemRandom::new()
            .fill(&mut password)
            .map_err(|_| io::Error::other("could not generate frpc admin credentials"))?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(800))
            .build()
            .map_err(io::Error::other)?;
        Ok(Self {
            listener: Some(listener),
            port,
            password: URL_SAFE_NO_PAD.encode(password),
            http,
        })
    }

    pub(super) fn listens_on(&self, address: &str) -> bool {
        address
            .parse::<std::net::SocketAddr>()
            .is_ok_and(|address| address.ip().is_loopback() && address.port() == self.port)
    }

    pub(super) fn config(&self) -> (u16, &str, &str) {
        (self.port, ADMIN_USER, &self.password)
    }

    pub(super) async fn status(&self) -> Option<StatusResponse> {
        let mut response = self
            .http
            .get(format!("http://127.0.0.1:{}/api/status", self.port))
            .basic_auth(ADMIN_USER, Some(&self.password))
            .send()
            .await
            .ok()?;
        if response.status() != reqwest::StatusCode::OK {
            return None;
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if chunk.len() > STATUS_LIMIT - body.len() {
                return None;
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).ok()
    }
}

pub(super) type StatusResponse = HashMap<String, Option<Vec<ProxyStatus>>>;

#[derive(Deserialize)]
pub(super) struct ProxyStatus {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    status: String,
    #[serde(default)]
    err: String,
    #[serde(default)]
    remote_addr: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TunnelStatus {
    pub registration: Registration,
    pub failure: Option<Failure>,
    pub error: Option<String>,
    pub addresses: Vec<String>,
    pub connect_targets: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MissingAddress {
    Server,
    RemotePort,
    Domain,
    ConcreteDomain,
    SubdomainHost,
    WebPort,
    MuxPort,
    Visitor,
}

fn host(value: &str) -> Option<String> {
    let value = value.trim();
    let unbracketed = value
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(value);
    if let Ok(ip) = unbracketed.parse::<IpAddr>() {
        return (!ip.is_unspecified()).then(|| match ip {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("[{ip}]"),
        });
    }
    if value
        .chars()
        .any(|ch| !(ch.is_alphanumeric() || matches!(ch, '-' | '.')))
    {
        return None;
    }
    let url = reqwest::Url::parse(&format!("http://{value}/")).ok()?;
    let name = url.host_str()?;
    (name != "0.0.0.0").then(|| name.to_owned())
}

pub fn configured_address(
    server: Option<&str>,
    tunnel: &Tunnel,
) -> Result<Vec<String>, MissingAddress> {
    if tunnel::uses_remote_port(&tunnel.proxy_type) {
        let port = tunnel
            .remote_port
            .and_then(|port| u16::try_from(port).ok())
            .filter(|port| *port != 0)
            .ok_or(MissingAddress::RemotePort)?;
        let host = server.and_then(host).ok_or(MissingAddress::Server)?;
        return Ok(vec![format!("{host}:{port}")]);
    }
    if tunnel::uses_secret(&tunnel.proxy_type) {
        return Err(MissingAddress::Visitor);
    }
    let domains = tunnel.custom_domains.as_deref().unwrap_or_default();
    if !domains.split(',').any(|name| host(name).is_some()) {
        if domains.split(',').any(|name| name.trim().starts_with("*.")) {
            return Err(MissingAddress::ConcreteDomain);
        }
        return Err(
            if tunnel
                .subdomain
                .as_deref()
                .is_some_and(|name| !name.trim().is_empty())
            {
                MissingAddress::SubdomainHost
            } else {
                MissingAddress::Domain
            },
        );
    }
    Err(if tunnel.proxy_type == "tcpmux" {
        MissingAddress::MuxPort
    } else {
        MissingAddress::WebPort
    })
}

fn tcp_target(tunnel: &Tunnel) -> Option<(String, u16)> {
    let ip = tunnel.local_ip.trim();
    let port = u16::try_from(tunnel.local_port)
        .ok()
        .filter(|port| *port != 0)?;
    // The saved local endpoint accepts an IP literal or localhost.
    if matches!(tunnel.proxy_type.as_str(), "udp" | "sudp")
        || (ip.parse::<IpAddr>().is_err() && !ip.eq_ignore_ascii_case("localhost"))
    {
        return None;
    }
    Some((ip.to_owned(), port))
}

fn reported_addresses(
    proxy: &LoadedTunnel,
    server: &str,
    remote: &str,
) -> (Vec<String>, Vec<String>) {
    let kind = proxy.kind.as_str();
    let mut addresses = Vec::new();
    let mut connect_targets = Vec::new();
    for value in remote.split(',').map(str::trim) {
        if let Some((name, port)) = value.rsplit_once(':')
            && let Ok(port) = port.parse::<u16>()
            && port != 0
            && let Some(host) = if tunnel::uses_remote_port(kind) {
                host(server)
            } else {
                host(name)
            }
        {
            match kind {
                "http" | "https" => {
                    for path in &proxy.locations {
                        let Ok(mut url) = reqwest::Url::parse(&format!("{kind}://{host}:{port}"))
                        else {
                            continue;
                        };
                        url.set_path(path);
                        let address = url.to_string();
                        if !addresses.contains(&address) {
                            addresses.push(address);
                        }
                    }
                }
                "tcpmux" => {
                    // The reported host is a CONNECT route key, which does not
                    // have to resolve to the frps listener.
                    if let Some(server) = self::host(server) {
                        let address = format!("{server}:{port}");
                        if !addresses.contains(&address) {
                            addresses.push(address);
                        }
                        if !connect_targets.contains(&host) {
                            connect_targets.push(host);
                        }
                    }
                }
                "tcp" | "udp" => {
                    let address = format!("{host}:{port}");
                    if !addresses.contains(&address) {
                        addresses.push(address);
                    }
                }
                _ => {}
            }
        }
    }
    (addresses, connect_targets)
}

pub struct RunConfig {
    server: String,
    proxies: BTreeMap<i64, LoadedTunnel>,
    ids_by_name: HashMap<String, Option<i64>>,
}

struct LoadedTunnel {
    name: String,
    kind: String,
    locations: Vec<String>,
    local_endpoint: Option<String>,
    tcp_target: Option<(String, u16)>,
    config: String,
    address: Result<Vec<String>, MissingAddress>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct PendingChanges {
    pub tunnels: Vec<i64>,
    pub deleted: Vec<String>,
}

impl PendingChanges {
    pub fn is_empty(&self) -> bool {
        self.tunnels.is_empty() && self.deleted.is_empty()
    }
}

impl RunConfig {
    pub(super) fn new(server: &str, tunnels: &[Tunnel]) -> Self {
        let mut config = Self {
            server: server.to_owned(),
            proxies: BTreeMap::new(),
            ids_by_name: HashMap::new(),
        };
        for tunnel in tunnels.iter().filter(|tunnel| tunnel.enabled) {
            config
                .ids_by_name
                .entry(tunnel.name.clone())
                .and_modify(|id| *id = None)
                .or_insert(Some(tunnel.id));
            config.proxies.insert(
                tunnel.id,
                LoadedTunnel {
                    name: tunnel.name.clone(),
                    kind: tunnel.proxy_type.clone(),
                    locations: split_list(&tunnel.locations).unwrap_or_else(|| vec!["/".into()]),
                    local_endpoint: host(&tunnel.local_ip)
                        .map(|host| format!("{host}:{}", tunnel.local_port)),
                    tcp_target: tcp_target(tunnel),
                    config: proxy_config(tunnel),
                    address: configured_address(Some(server), tunnel),
                },
            );
        }
        config
    }

    pub fn changes(&self, saved: &[Tunnel]) -> PendingChanges {
        let saved: BTreeMap<_, _> = saved.iter().map(|tunnel| (tunnel.id, tunnel)).collect();
        PendingChanges {
            tunnels: saved
                .iter()
                .filter(
                    |(id, tunnel)| match (self.proxies.get(id), tunnel.enabled) {
                        (Some(loaded), true) => loaded.config != proxy_config(tunnel),
                        (None, false) => false,
                        _ => true,
                    },
                )
                .map(|(id, _)| *id)
                .collect(),
            deleted: self
                .proxies
                .iter()
                .filter(|(id, _)| !saved.contains_key(id))
                .map(|(_, proxy)| proxy.name.clone())
                .collect(),
        }
    }

    pub fn address(&self, id: i64) -> Option<Result<Vec<String>, MissingAddress>> {
        self.proxies.get(&id).map(|proxy| proxy.address.clone())
    }

    fn id(&self, name: &str) -> Option<i64> {
        self.ids_by_name.get(name).copied().flatten()
    }
}

#[derive(Clone, Default)]
pub(super) struct Redactor(Vec<String>);

impl Redactor {
    pub(super) fn new(secrets: impl IntoIterator<Item = String>) -> Self {
        let mut values = Vec::new();
        for secret in secrets {
            let secret = secret.trim();
            if secret.is_empty() {
                continue;
            }
            // frpc errors may quote config values or split them across log lines.
            let quoted = toml_str(secret);
            values.push(quoted[1..quoted.len() - 1].to_owned());
            let json = serde_json::to_string(secret).expect("string serializes");
            values.push(json[1..json.len() - 1].to_owned());
            values.extend(
                secret
                    .lines()
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned),
            );
            values.push(secret.to_owned());
        }
        values.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        values.dedup();
        Self(values)
    }

    pub(super) fn redact(&self, text: &str) -> String {
        let mut matches: Vec<_> = self
            .0
            .iter()
            .flat_map(|secret| {
                text.match_indices(secret)
                    .map(|(start, value)| (start, start + value.len()))
            })
            .collect();
        matches.sort_unstable();
        let mut clean = String::new();
        let mut copied = 0;
        let mut matches = matches.into_iter().peekable();
        while let Some((start, mut end)) = matches.next() {
            while let Some(&(next_start, next_end)) = matches.peek() {
                if next_start >= end {
                    break;
                }
                end = end.max(next_end);
                matches.next();
            }
            clean.push_str(&text[copied..start]);
            clean.push_str("[redacted]");
            copied = end;
        }
        clean.push_str(&text[copied..]);
        clean
    }
}

#[derive(Clone)]
pub struct TunnelRun {
    pub config: Arc<RunConfig>,
    pub statuses: BTreeMap<i64, TunnelStatus>,
}

pub(super) struct Run {
    pub(super) state: TunnelRun,
    pub(super) started: String,
    pub(super) version: String,
    pub(super) admin_ready: bool,
    pub(super) redactor: Redactor,
    pub(super) failure: Option<Failure>,
    pub(super) connecting: bool,
    pub(super) last_error: Option<String>,
    related: HashMap<i64, VecDeque<FrpcLogEvent>>,
    shared: VecDeque<FrpcLogEvent>,
}

impl Run {
    pub(super) fn new(
        config: Arc<RunConfig>,
        started: String,
        version: String,
        redactor: Redactor,
        admin: bool,
    ) -> Self {
        let statuses = config
            .proxies
            .iter()
            .map(|(&id, proxy)| {
                let registration = if admin && config.id(&proxy.name).is_some() {
                    Registration::Waiting
                } else {
                    Registration::Unknown
                };
                (
                    id,
                    TunnelStatus {
                        registration,
                        ..TunnelStatus::default()
                    },
                )
            })
            .collect();
        Self {
            state: TunnelRun { config, statuses },
            started,
            version,
            admin_ready: false,
            redactor,
            failure: None,
            connecting: false,
            last_error: None,
            related: HashMap::new(),
            shared: VecDeque::new(),
        }
    }

    pub(super) fn connection_log(&self, server: &Server) -> FrpcLogEvent {
        let endpoint = host(&server.addr).map_or_else(
            || "—".to_owned(),
            |host| self.redactor.redact(&format!("{host}:{}", server.port)),
        );
        let protocol = self
            .redactor
            .redact(&server.protocol.replace(char::is_control, " "));
        let version = self.redactor.redact(&self.version);
        let tls_enabled = server.tls_enable;
        let mut event = system_event(
            "INFO",
            format!("frps {endpoint} · {protocol} · TLS {tls_enabled} · frpc {version}"),
        );
        event.detail = Some(FrpcLogDetail::Connection {
            endpoint,
            protocol,
            tls_enabled,
            version,
        });
        event
    }

    pub(super) fn update(&mut self, response: Option<StatusResponse>) -> (bool, Vec<Diagnosis>) {
        let mut observed = BTreeMap::new();
        if let Some(response) = &response {
            for row in response.values().flatten().flatten() {
                let Some(id) = self.state.config.id(&row.name) else {
                    continue;
                };
                if self.state.config.proxies[&id].kind != row.kind {
                    continue;
                }
                let phase = row.status.as_str();
                let (registration, failure) = match phase {
                    "new" | "wait start" => (Registration::Waiting, None),
                    "running" => (Registration::Registered, None),
                    "start error" => (
                        Registration::Failed,
                        Some(registration_failure(&row.name, &row.err)),
                    ),
                    "check failed" => (Registration::Failed, Some(Failure::HealthCheck)),
                    _ => (Registration::Unknown, None),
                };
                let (addresses, connect_targets) = if registration == Registration::Registered {
                    reported_addresses(
                        &self.state.config.proxies[&id],
                        &self.state.config.server,
                        &row.remote_addr,
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                let status = TunnelStatus {
                    registration,
                    failure,
                    error: (failure.is_some() && !row.err.is_empty())
                        .then(|| self.redactor.redact(&row.err)),
                    addresses,
                    connect_targets,
                };
                // A name must resolve to exactly one loaded proxy and one status row.
                observed
                    .entry(id)
                    .and_modify(|entry| *entry = TunnelStatus::default())
                    .or_insert(status);
            }
        }
        let mut changed = false;
        let mut diagnoses = Vec::new();
        for (id, status) in &mut self.state.statuses {
            let next = if let Some(failure) = self.failure {
                TunnelStatus {
                    registration: Registration::Failed,
                    failure: Some(failure),
                    error: self.last_error.clone(),
                    ..TunnelStatus::default()
                }
            } else {
                observed.remove(id).unwrap_or_else(|| {
                    let waiting = self.connecting
                        && response.is_some()
                        && self
                            .state
                            .config
                            .id(&self.state.config.proxies[id].name)
                            .is_some();
                    TunnelStatus {
                        registration: if waiting {
                            Registration::Waiting
                        } else {
                            Registration::Unknown
                        },
                        ..TunnelStatus::default()
                    }
                })
            };
            changed |= *status != next;
            if matches!(
                next.registration,
                Registration::Registered | Registration::Failed
            ) && (status.registration != next.registration
                || status.failure != next.failure
                || status.addresses != next.addresses
                || status.connect_targets != next.connect_targets)
            {
                diagnoses.push(*id);
            }
            *status = next;
        }
        (
            changed,
            diagnoses
                .into_iter()
                .map(|id| self.diagnosis_event(id))
                .collect(),
        )
    }

    fn diagnosis_event(&self, id: i64) -> Diagnosis {
        let status = &self.state.statuses[&id];
        let proxy = &self.state.config.proxies[&id];
        let summary = self.summary(proxy, Some(status));
        let local_endpoint = proxy
            .local_endpoint
            .as_ref()
            .map(|endpoint| self.redactor.redact(endpoint));
        let remote =
            if status.registration == Registration::Registered && status.addresses.is_empty() {
                proxy.address.as_deref().unwrap_or_default()
            } else {
                &status.addresses
            };
        let addresses: Vec<_> = remote
            .iter()
            .map(|address| self.redactor.redact(address))
            .collect();
        let connect_targets = status
            .connect_targets
            .iter()
            .map(|target| self.redactor.redact(target))
            .collect();
        let level = if summary.failure.is_some() {
            "WARN"
        } else {
            "INFO"
        };
        let reason = summary
            .failure
            .map(|failure| format!(" · {failure:?}"))
            .unwrap_or_default();
        let remote = if addresses.is_empty() {
            String::new()
        } else {
            format!(" · {}", addresses.join(", "))
        };
        let mut event = system_event(
            level,
            format!(
                "Tunnel diagnosis · {} · {:?}{reason}{remote}",
                summary.name, status.registration
            ),
        );
        event.detail = Some(FrpcLogDetail::Diagnosis {
            summary,
            local_endpoint,
            local_tcp: ProbeTcp::Skipped,
            addresses,
            connect_targets,
        });
        Diagnosis {
            tunnel_id: id,
            event,
            target: proxy.tcp_target.clone(),
        }
    }

    pub(super) fn record_diagnosis(&mut self, id: i64, event: &FrpcLogEvent) {
        retain_log(self.related.entry(id).or_default(), event);
    }

    pub(super) fn log(&mut self, attribution: &LogAttribution<'_>, event: &FrpcLogEvent) -> bool {
        let (logs, refresh) = match attribution {
            LogAttribution::Proxy(message) => {
                let Some((id, body)) = self.proxy_message(message) else {
                    return false;
                };
                let status = &self.state.statuses[&id];
                let refresh = match body {
                    "start proxy success" => status.registration != Registration::Registered,
                    "health check success" | "health check failed" => true,
                    _ => body.strip_prefix("start error: ").is_some_and(|error| {
                        status.registration != Registration::Failed
                            || status.error.as_deref() != Some(self.redactor.redact(error).as_str())
                    }),
                };
                (self.related.entry(id).or_default(), refresh)
            }
            LogAttribution::Session(_) | LogAttribution::Login | LogAttribution::StartupError => {
                (&mut self.shared, false)
            }
            _ => return false,
        };
        retain_log(logs, event);
        refresh
    }

    fn proxy_message<'a>(&self, message: &'a str) -> Option<(i64, &'a str)> {
        let message = message.strip_prefix('[')?;
        let (name, body) = self
            .state
            .config
            .ids_by_name
            .keys()
            .filter_map(|name| {
                let body = message.strip_prefix(name.as_str())?.strip_prefix("] ")?;
                Some((name, body))
            })
            .max_by_key(|(name, _)| name.len())?;
        Some((self.state.config.id(name)?, body))
    }

    pub(super) fn diagnostic(&self, id: i64, running: bool) -> Option<TunnelDiagnostic> {
        let proxy = self.state.config.proxies.get(&id)?;
        let mut logs: Vec<_> = self
            .shared
            .iter()
            .chain(self.related.get(&id).into_iter().flatten())
            .cloned()
            .collect();
        logs.sort_by(|a, b| a.time.cmp(&b.time));
        let status = running.then(|| &self.state.statuses[&id]);
        Some(TunnelDiagnostic {
            summary: self.summary(proxy, status),
            error: status.and_then(|status| status.error.clone()),
            logs,
        })
    }

    fn summary(&self, proxy: &LoadedTunnel, status: Option<&TunnelStatus>) -> TunnelSummary {
        TunnelSummary {
            started: self.started.clone(),
            version: self.redactor.redact(&self.version),
            name: self
                .redactor
                .redact(&proxy.name)
                .replace(char::is_control, " "),
            registration: status
                .map(|status| status.registration)
                .or_else(|| self.failure.map(|_| Registration::Failed)),
            failure: status.and_then(|status| status.failure).or(self.failure),
        }
    }
}

fn retain_log(logs: &mut VecDeque<FrpcLogEvent>, event: &FrpcLogEvent) {
    if logs.len() == RELATED_LIMIT {
        logs.pop_front();
    }
    logs.push_back(event.clone());
}

pub struct TunnelDiagnostic {
    pub summary: TunnelSummary,
    pub error: Option<String>,
    pub logs: Vec<FrpcLogEvent>,
}

fn registration_failure(name: &str, error: &str) -> Failure {
    let prefix = format!("new proxy [{name}] error: ");
    match error.strip_prefix(&prefix).unwrap_or(error) {
        "port already used" => Failure::PortConflict,
        "port unavailable" => Failure::PortUnavailable,
        "port not allowed" => Failure::PortDenied,
        _ => Failure::Registration,
    }
}

pub(super) enum LogAttribution<'a> {
    Login,
    AdminReady(&'a str),
    Connecting,
    Session(Failure),
    Proxy(&'a str),
    StartupError,
    Poll,
    Other,
}

pub(super) fn attribute<'a>(level: &str, message: &'a str) -> LogAttribution<'a> {
    let Some((file, mut message)) = bracket(message) else {
        return match message.strip_prefix("login to the server failed: ") {
            Some(error) => {
                let error = error
                    .strip_suffix(
                        ". With loginFailExit enabled, no additional retries will be attempted",
                    )
                    .unwrap_or(error);
                LogAttribution::Session(session_failure(error.trim_end_matches('.')))
            }
            None => LogAttribution::StartupError,
        };
    };
    let file = file.rsplit('/').next().unwrap_or(file);
    let status_access_log = match file.split_once(':').map(|(file, _)| file) {
        Some("admin_api.go") => matches!(
            message,
            "Http request [/api/status]" | "Http response [/api/status]"
        ),
        Some("middleware.go") => {
            message == "http request: [/api/status]"
                || message.starts_with("http response [/api/status]: code [")
        }
        _ => false,
    };
    if status_access_log {
        return LogAttribution::Poll;
    }
    if file.starts_with("service.go:") {
        while let Some((_, rest)) = bracket(message) {
            message = rest;
        }
        if level == "INFO" {
            if let Some(address) = message.strip_prefix("admin server listen on ") {
                return LogAttribution::AdminReady(address);
            }
            if message.starts_with("login to server success, get run id [") {
                return LogAttribution::Login;
            }
            if matches!(
                message,
                "try to connect to server..." | "try to reconnect to server..."
            ) {
                return LogAttribution::Connecting;
            }
        }
        if level == "ERROR" && session_failure(message) == Failure::Authentication {
            return LogAttribution::Session(Failure::Authentication);
        }
        if level == "WARN"
            && let Some(error) = message
                .strip_prefix("connect to server error: ")
                .or_else(|| message.strip_prefix("login to server failed: "))
        {
            return LogAttribution::Session(session_failure(error));
        }
    }
    if file.starts_with("control.go:")
        || file.starts_with("proxy_wrapper.go:")
        || file.starts_with("proxy.go:")
    {
        // frpc attaches the run ID before the proxy name.
        if let Some((_, rest)) = bracket(message)
            && rest.starts_with('[')
        {
            return LogAttribution::Proxy(rest);
        }
    }
    LogAttribution::Other
}

fn session_failure(error: &str) -> Failure {
    if error == "token in login doesn't match token from configuration" {
        Failure::Authentication
    } else if ["dial ", "lookup ", "connectex:", "tls:", "x509:"]
        .iter()
        .any(|prefix| error.starts_with(prefix))
    {
        Failure::ServerConnection
    } else {
        Failure::Session
    }
}

fn bracket(message: &str) -> Option<(&str, &str)> {
    message.strip_prefix('[')?.split_once("] ")
}
