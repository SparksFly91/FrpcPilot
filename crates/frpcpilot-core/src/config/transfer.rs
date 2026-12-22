use std::collections::HashSet;
use std::io::{self, Write as _};
use std::path::Path;

use serde::Deserialize;
use sqlx::SqlitePool;

use super::{generate_frpc_config, load_enabled_config};
use crate::models::{ServerPayload, TunnelPayload};
use crate::repo::{server, tunnel};

#[derive(Debug, thiserror::Error)]
pub enum ConfigFileError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("Invalid TOML at line {0}")]
    InvalidToml(usize),
    #[error("Invalid or unsupported frpc configuration field: {0}")]
    InvalidField(String),
    #[error("Duplicate proxy name: {0}")]
    DuplicateProxy(String),
    #[error("No server is enabled")]
    NoEnabledServer,
    #[error(transparent)]
    Tunnel(#[from] tunnel::SaveError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

/// 新增服务器和隧道，并保留当前启用的配置。
pub async fn import_frpc_config(pool: &SqlitePool, path: &Path) -> Result<usize, ConfigFileError> {
    let content = tokio::fs::read_to_string(path).await?;
    let file = parse_config(content.trim_start_matches('\u{feff}'))?;
    let (server, tunnels) = file.into_payloads(path.file_stem().and_then(|stem| stem.to_str()))?;

    let mut tx = pool.begin().await?;
    server::insert_server_row(pool, &mut tx, &server).await?;
    for tunnel in &tunnels {
        tunnel::save_on(&mut *tx, tunnel).await?;
    }
    tx.commit().await?;
    Ok(tunnels.len())
}

/// 导出与启动 frpc 时相同的已启用配置。
pub async fn export_frpc_config(pool: &SqlitePool, path: &Path) -> Result<(), ConfigFileError> {
    let mut tx = pool.begin().await?;
    let (server, tunnels) = load_enabled_config(pool, &mut tx)
        .await?
        .ok_or(ConfigFileError::NoEnabledServer)?;
    tx.commit().await?;

    let config = generate_frpc_config(&server, &tunnels);
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(config.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path).map_err(|error| error.error)?;
        Ok::<_, io::Error>(())
    })
    .await??;
    Ok(())
}

fn parse_config(content: &str) -> Result<ClientConfig, ConfigFileError> {
    toml::from_str(content).map_err(|error| {
        if let Some((field, _)) = error
            .message()
            .strip_prefix("unknown field `")
            .and_then(|message| message.split_once('`'))
        {
            return ConfigFileError::InvalidField(field.to_owned());
        }
        // TOML 的完整错误会回显原文，可能包含 token 或密钥。
        let line = error.span().map_or(1, |span| {
            content
                .as_bytes()
                .iter()
                .take(span.start)
                .filter(|&&byte| byte == b'\n')
                .count()
                + 1
        });
        ConfigFileError::InvalidToml(line)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClientConfig {
    server_addr: Option<String>,
    server_port: Option<i32>,
    #[serde(default)]
    auth: Auth,
    #[serde(default)]
    transport: ClientTransport,
    #[serde(default)]
    proxies: Vec<Proxy>,
    // FrpcPilot 将日志定向到控制台，由界面统一采集。
    #[serde(rename = "log")]
    _log: Option<toml::Table>,
}

impl ClientConfig {
    fn into_payloads(
        self,
        file_stem: Option<&str>,
    ) -> Result<(ServerPayload, Vec<TunnelPayload>), ConfigFileError> {
        if self.server_addr.is_none() && self.proxies.is_empty() {
            return Err(ConfigFileError::InvalidField("serverAddr".into()));
        }
        if self
            .auth
            .method
            .as_deref()
            .is_some_and(|method| method != "token")
        {
            return Err(ConfigFileError::InvalidField("auth.method".into()));
        }
        let protocol = self.transport.protocol.unwrap_or_else(|| "tcp".into());
        if !server::PROTOCOLS.contains(&protocol.as_str()) {
            return Err(ConfigFileError::InvalidField("transport.protocol".into()));
        }
        let addr = self.server_addr.unwrap_or_else(|| "0.0.0.0".into());
        let port = self.server_port.unwrap_or(7000);
        if addr.trim().is_empty() {
            return Err(ConfigFileError::InvalidField("serverAddr".into()));
        }
        if !(1..=65535).contains(&port) {
            return Err(ConfigFileError::InvalidField("serverPort".into()));
        }
        let server = ServerPayload {
            id: None,
            name: file_stem
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&addr)
                .to_owned(),
            addr,
            port,
            token: self.auth.token,
            protocol,
            tls_enable: self.transport.tls.enable.unwrap_or(true),
            remark: None,
            sort: 0,
            pinned: false,
            enabled: false,
        };
        let mut names = HashSet::new();
        let mut tunnels = Vec::with_capacity(self.proxies.len());
        for proxy in self.proxies {
            let tunnel = proxy.into_payload()?;
            if !names.insert(tunnel.name.clone()) {
                return Err(ConfigFileError::DuplicateProxy(tunnel.name));
            }
            tunnels.push(tunnel);
        }
        Ok((server, tunnels))
    }
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Auth {
    method: Option<String>,
    token: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientTransport {
    protocol: Option<String>,
    #[serde(default)]
    tls: Tls,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Tls {
    enable: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proxy {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "localIP")]
    local_ip: Option<String>,
    local_port: i32,
    remote_port: Option<i32>,
    custom_domains: Option<Vec<String>>,
    subdomain: Option<String>,
    locations: Option<Vec<String>>,
    secret_key: Option<String>,
    multiplexer: Option<String>,
    #[serde(default)]
    transport: ProxyTransport,
    #[serde(default)]
    health_check: HealthCheck,
    #[serde(default)]
    load_balancer: LoadBalancer,
}

impl Proxy {
    fn into_payload(self) -> Result<TunnelPayload, ConfigFileError> {
        if self
            .multiplexer
            .as_deref()
            .is_some_and(|mode| self.kind != "tcpmux" || mode != "httpconnect")
        {
            return Err(ConfigFileError::InvalidField("proxies.multiplexer".into()));
        }
        Ok(TunnelPayload {
            id: None,
            name: self.name.trim().to_owned(),
            proxy_type: self.kind,
            local_ip: self.local_ip.unwrap_or_else(|| "127.0.0.1".into()),
            local_port: self.local_port,
            remote_port: self.remote_port,
            custom_domains: list_field(self.custom_domains, "proxies.customDomains")?,
            subdomain: self.subdomain,
            locations: list_field(self.locations, "proxies.locations")?,
            secret_key: self.secret_key,
            use_encryption: self.transport.use_encryption,
            use_compression: self.transport.use_compression,
            bandwidth_limit: self.transport.bandwidth_limit,
            proxy_protocol_version: self.transport.proxy_protocol_version,
            health_check_type: self.health_check.kind,
            health_check_timeout: self.health_check.timeout_seconds,
            health_check_max_failed: self.health_check.max_failed,
            health_check_interval: self.health_check.interval_seconds,
            health_check_path: self.health_check.path,
            load_balancer_group: self.load_balancer.group,
            load_balancer_group_key: self.load_balancer.group_key,
            remark: None,
            sort: 0,
            pinned: false,
            enabled: false,
        })
    }
}

fn list_field(values: Option<Vec<String>>, field: &str) -> Result<Option<String>, ConfigFileError> {
    if values
        .as_ref()
        .is_some_and(|values| values.iter().any(|value| value.contains(',')))
    {
        return Err(ConfigFileError::InvalidField(field.into()));
    }
    Ok(values.map(|values| values.join(", ")))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProxyTransport {
    #[serde(default)]
    use_encryption: bool,
    #[serde(default)]
    use_compression: bool,
    bandwidth_limit: Option<String>,
    proxy_protocol_version: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HealthCheck {
    #[serde(rename = "type")]
    kind: Option<String>,
    timeout_seconds: Option<i32>,
    max_failed: Option<i32>,
    interval_seconds: Option<i32>,
    path: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LoadBalancer {
    group: Option<String>,
    group_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn imports_disabled_and_exports_only_the_enabled_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::init_pool(&dir.path().join("test.db"))
            .await
            .unwrap();
        let input = dir.path().join("example.toml");
        let source = r#"
serverAddr = "frp.example.com"
auth.token = 'a"b\c'
transport.protocol = "quic"

[[proxies]]
name = "web"
type = "http"
localPort = 8080
customDomains = ["a.example.com", "b.example.com"]
locations = ["/status", "/docs"]
transport.useCompression = true
healthCheck.type = "http"
healthCheck.path = "/status"
loadBalancer.group = "web"
loadBalancer.groupKey = "key"

[[proxies]]
name = "ssh"
type = "tcp"
localPort = 22
remotePort = 6000
"#;
        tokio::fs::write(&input, format!("\u{feff}{source}"))
            .await
            .unwrap();
        assert_eq!(import_frpc_config(&pool, &input).await.unwrap(), 2);
        let servers = server::get_server_list(&pool).await.data.unwrap();
        let tunnels = tunnel::list(&pool).await.unwrap();
        assert_eq!(servers[0].name, "example");
        assert!(!servers[0].enabled && tunnels.iter().all(|item| !item.enabled));
        let output = dir.path().join("frpc.toml");
        assert!(matches!(
            export_frpc_config(&pool, &output).await,
            Err(ConfigFileError::NoEnabledServer)
        ));
        assert!(!output.exists());

        server::set_server_enabled(&pool, servers[0].id, true).await;
        tunnel::set_enabled(&pool, tunnels[0].id, true)
            .await
            .unwrap();
        assert_eq!(import_frpc_config(&pool, &input).await.unwrap(), 2);
        tokio::fs::write(&output, "previous contents")
            .await
            .unwrap();
        export_frpc_config(&pool, &output).await.unwrap();
        let exported = tokio::fs::read_to_string(output).await.unwrap();
        let (server, proxies) = parse_config(&exported)
            .unwrap()
            .into_payloads(None)
            .unwrap();
        assert_eq!(server.addr, "frp.example.com");
        assert_eq!(server.port, 7000);
        assert!(server.tls_enable);
        assert_eq!(server.token.as_deref(), Some(r#"a"b\c"#));
        assert_eq!(proxies.len(), 1);
        let web = &proxies[0];
        assert_eq!(web.name, "web");
        assert_eq!(web.local_ip, "127.0.0.1");
        assert_eq!(
            web.custom_domains.as_deref(),
            Some("a.example.com, b.example.com")
        );
        assert_eq!(web.health_check_path.as_deref(), Some("/status"));
        assert_eq!(web.load_balancer_group_key.as_deref(), Some("key"));
        assert!(web.use_compression);
    }

    #[tokio::test]
    async fn a_validation_error_rolls_back_the_server_and_any_earlier_proxies() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::init_pool(&dir.path().join("test.db"))
            .await
            .unwrap();
        let input = dir.path().join("invalid.toml");
        tokio::fs::write(
            &input,
            r#"
serverAddr = "frp.example.com"
[[proxies]]
name = "ssh"
type = "tcp"
localPort = 22
remotePort = 6000
[[proxies]]
name = "invalid"
type = "tcp"
localPort = 22
"#,
        )
        .await
        .unwrap();
        assert!(matches!(
            import_frpc_config(&pool, &input).await,
            Err(ConfigFileError::Tunnel(_))
        ));
        assert!(
            server::get_server_list(&pool)
                .await
                .data
                .unwrap()
                .is_empty()
        );
        assert!(tunnel::list(&pool).await.unwrap().is_empty());
    }

    #[test]
    fn reports_unsupported_fields_without_echoing_secrets() {
        let unsupported = r#"serverAddr = "example.com"
auth.oidc.clientSecret = "sensitive""#;
        assert!(
            matches!(parse_config(unsupported), Err(ConfigFileError::InvalidField(field)) if field == "oidc")
        );
        let invalid = "serverAddr = \"example.com\"\nauth.token = [\"sensitive\"]";
        assert!(matches!(
            parse_config(invalid),
            Err(ConfigFileError::InvalidToml(2))
        ));
    }
}
