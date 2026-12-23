use super::*;
use crate::models::{ProbeTcp, ServerPayload, Tunnel};
use crate::repo::{server, tunnel};
use serde_json::json;

async fn insert_tunnel(pool: &SqlitePool, name: &str, remote_port: u16) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO tunnels (name, proxy_type, local_port, remote_port, enabled)
         VALUES (?, 'tcp', 4000, ?, 1) RETURNING id",
    )
    .bind(name)
    .bind(i32::from(remote_port))
    .fetch_one(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn compares_only_effective_saved_proxy_configurations() {
    let dir = tempfile::tempdir().unwrap();
    let pool = crate::db::init_pool(&dir.path().join("config.db"))
        .await
        .unwrap();
    let first = insert_tunnel(&pool, "first", 6000).await;
    let deleted = insert_tunnel(&pool, "deleted", 6001).await;
    let disabled = insert_tunnel(&pool, "disabled", 6002).await;
    tunnel::set_enabled(&pool, disabled, false).await.unwrap();
    let saved = tunnel::list(&pool).await.unwrap();
    let config = RunConfig::new("frps.example.net", &saved);

    let mut edited = saved;
    edited.reverse();
    let entry = edited.iter_mut().find(|item| item.id == first).unwrap();
    entry.remark = Some("note".into());
    entry.pinned = true;
    entry.updated_at = "later".into();
    assert!(config.changes(&edited).is_empty());

    let added = insert_tunnel(&pool, "added", 6003).await;
    let mut new_config = tunnel::list(&pool).await.unwrap();
    new_config.retain(|item| item.id != deleted);
    new_config
        .iter_mut()
        .find(|item| item.id == disabled)
        .unwrap()
        .enabled = true;
    new_config
        .iter_mut()
        .find(|item| item.id == first)
        .unwrap()
        .local_port += 1;
    let changes = config.changes(&new_config);
    assert_eq!(changes.tunnels, [first, disabled, added]);
    assert_eq!(changes.deleted, ["deleted"]);
    new_config
        .iter_mut()
        .find(|item| item.id == first)
        .unwrap()
        .enabled = false;
    assert!(config.changes(&new_config).tunnels.contains(&first));
    assert!(
        RunConfig::new("frps.example.net", &new_config)
            .changes(&new_config)
            .is_empty()
    );
}

#[tokio::test]
async fn keeps_registration_independent_and_redacts_status_errors() {
    let dir = tempfile::tempdir().unwrap();
    let pool = crate::db::init_pool(&dir.path().join("status.db"))
        .await
        .unwrap();
    let good = insert_tunnel(&pool, "good", 6000).await;
    let bad = insert_tunnel(&pool, "bad", 6001).await;
    let missing = insert_tunnel(&pool, "missing", 6002).await;
    let mux: i64 = sqlx::query_scalar(
        "INSERT INTO tunnels (name, proxy_type, local_port, custom_domains, enabled)
         VALUES ('mux', 'tcpmux', 4001, 'connect.internal', 1) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let udp: i64 = sqlx::query_scalar(
        "INSERT INTO tunnels (name, proxy_type, local_port, remote_port, enabled)
         VALUES ('datagrams', 'udp', 4002, 6003, 1) RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let config = Arc::new(RunConfig::new(
        "2001:db8::1",
        &tunnel::list(&pool).await.unwrap(),
    ));
    let redactor = Redactor::new([
        "test-token".into(),
        "test-key".into(),
        "test-password".into(),
    ]);
    let mut run = Run::new(config, "time".into(), "v0.61.1".into(), redactor, true);
    assert_eq!(
        run.state.statuses[&good].registration,
        Registration::Waiting
    );
    let response = serde_json::from_value(json!({
        "tcp": [
            {"name": "good", "type": "tcp", "status": "running", "remote_addr": "2001:db8::1:6000"},
            {"name": "bad", "type": "tcp", "status": "start error", "err": "token=test-token key=test-key password=test-password"},
            {"name": "unloaded", "type": "tcp", "status": "running"}
        ],
        "tcpmux": [
            {"name": "mux", "type": "tcpmux", "status": "running", "remote_addr": "connect.internal:1337"}
        ],
        "http": null,
        "udp": [
            {"name": "datagrams", "type": "udp", "status": "running", "remote_addr": "2001:db8::1:6003"}
        ],
    })).unwrap();
    let (changed, diagnoses) = run.update(Some(response));
    assert!(changed);
    assert_eq!(diagnoses.len(), 4);
    assert!(
        diagnoses
            .iter()
            .any(|diagnosis| diagnosis.tunnel_id == udp && diagnosis.target.is_none())
    );
    assert!(diagnoses.iter().any(|diagnosis| {
        diagnosis.tunnel_id == good
            && diagnosis
                .target
                .as_ref()
                .is_some_and(|(host, port)| host == "127.0.0.1" && *port == 4000)
    }));
    assert!(
        diagnoses
            .iter()
            .all(|diagnosis| !diagnosis.event.message.contains("test-"))
    );
    assert_eq!(
        run.state.statuses[&good].registration,
        Registration::Registered
    );
    assert_eq!(run.state.statuses[&good].addresses, ["[2001:db8::1]:6000"]);
    assert_eq!(run.state.statuses[&bad].registration, Registration::Failed);
    assert_eq!(
        run.state.statuses[&bad].failure,
        Some(Failure::Registration)
    );
    assert_eq!(
        run.state.statuses[&missing].registration,
        Registration::Unknown
    );
    assert_eq!(
        run.diagnostic(bad, true).unwrap().error.as_deref(),
        Some("token=[redacted] key=[redacted] password=[redacted]")
    );
    assert_eq!(run.state.statuses[&mux].addresses, ["[2001:db8::1]:1337"]);
    assert_eq!(
        run.state.statuses[&mux].connect_targets,
        ["connect.internal"]
    );
    let confirmed = parse_log(
        "[I] [client/control.go:30] [session] [good] start proxy success",
        "stdout",
    );
    assert!(!run.log(&attribute(&confirmed.level, &confirmed.message), &confirmed));
    let repeat = parse_log(
        "[W] [client/control.go:30] [session] [bad] start error: token=test-token key=test-key password=test-password",
        "stdout",
    );
    assert!(!run.log(&attribute(&repeat.level, &repeat.message), &repeat));
    let health = parse_log(
        "[I] [client/proxy_wrapper.go:30] [session] [good] health check failed",
        "stdout",
    );
    assert!(run.log(&attribute(&health.level, &health.message), &health));
    run.update(None);
    assert_eq!(run.state.statuses[&good], TunnelStatus::default());
    assert_eq!(run.state.statuses[&bad], TunnelStatus::default());
}

#[test]
fn only_confident_log_reasons_are_specific() {
    for (line, expected) in [
        (
            "2026/12/18 12:00:01 [W] [service.go:20] login to server failed: dial tcp 127.0.0.1:7000: connect: connection refused",
            Failure::ServerConnection,
        ),
        (
            "2026-12-18 12:00:01 [W] [client/service.go:20] [session] connect to server error: token in login doesn't match token from configuration",
            Failure::Authentication,
        ),
        (
            "2026-12-18 12:00:01 [W] [client/service.go:20] [session] connect to server error: register control error",
            Failure::Session,
        ),
    ] {
        let event = parse_log(line, "stdout");
        assert!(
            matches!(attribute(&event.level, &event.message), LogAttribution::Session(failure) if failure == expected)
        );
    }
    let unrelated = parse_log(
        "[E] [proxy/proxy.go:13] [session] [bad] token in login doesn't match token from configuration",
        "stdout",
    );
    assert!(matches!(
        attribute(&unrelated.level, &unrelated.message),
        LogAttribution::Proxy(_)
    ));
}

#[test]
fn hides_status_access_logs_across_frpc_versions() {
    for line in [
        "[admin_api.go:158] Http request [/api/status]",
        "[admin_api.go:160] Http response [/api/status]",
        "[http/middleware.go:32] http request: [/api/status]",
        "[http/middleware.go:35] http response [/api/status]: code [200]",
    ] {
        assert!(matches!(attribute("INFO", line), LogAttribution::Poll));
    }
    assert!(!matches!(
        attribute(
            "INFO",
            "[http/middleware.go:32] http request: [/api/config]"
        ),
        LogAttribution::Poll
    ));
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn until<T>(
    runner: &FrpcRunner,
    description: &str,
    mut condition: impl FnMut() -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(value) = condition() {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "timed out waiting for {description}: {:?}\n{:?}",
            runner.tunnel_snapshot().restart,
            runner.snapshot(0).logs
        )
    })
}

#[tokio::test]
#[ignore = "requires official frpc/frps binaries via FRPCPILOT_TEST_FRPC and FRPCPILOT_TEST_FRPS"]
async fn real_frp_tunnel_status_and_restart() {
    let frpc = PathBuf::from(std::env::var_os("FRPCPILOT_TEST_FRPC").unwrap());
    let frps = PathBuf::from(std::env::var_os("FRPCPILOT_TEST_FRPS").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let storage = crate::storage::initialize(&StoragePaths::from_root(dir.path()))
        .await
        .unwrap();
    let pool = &storage.pool;
    let paths = &storage.paths;
    let (bind_port, remote_port, web_port) = (free_port(), free_port(), free_port());
    let local = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let local_port = local.local_addr().unwrap().port();
    let web_backend = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let web_backend_port = web_backend.local_addr().unwrap().port();
    drop(local);
    let server_config = dir.path().join("frps.toml");
    std::fs::write(&server_config, format!(
        "bindAddr = \"127.0.0.1\"\nbindPort = {bind_port}\nvhostHTTPPort = {web_port}\nsubDomainHost = \"example.net\"\nauth.token = \"real-frp-token\"\n"
    )).unwrap();
    let mut process = Command::new(frps)
        .arg("-c")
        .arg(server_config)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while tokio::net::TcpStream::connect(("127.0.0.1", bind_port))
            .await
            .is_err()
        {
            assert!(process.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
    let mut server_payload = ServerPayload {
        id: None,
        name: "local".into(),
        addr: "127.0.0.1".into(),
        port: bind_port.into(),
        token: Some("real-frp-token".into()),
        protocol: "tcp".into(),
        tls_enable: true,
        remark: None,
        sort: 0,
        pinned: false,
        enabled: true,
    };
    let server = server::create_server(pool, &server_payload)
        .await
        .data
        .unwrap();
    server_payload.id = Some(server.id);
    let a = insert_tunnel(pool, "first", remote_port).await;
    let b = insert_tunnel(pool, "second", remote_port).await;
    sqlx::query("UPDATE tunnels SET local_port = ?")
        .bind(i32::from(local_port))
        .execute(pool)
        .await
        .unwrap();
    let web: i64 = sqlx::query_scalar(
        "INSERT INTO tunnels (name, proxy_type, local_port, subdomain, locations, enabled)
         VALUES ('web', 'http', ?, 'docs', '/guide,/examples', 1) RETURNING id",
    )
    .bind(i32::from(web_backend_port))
    .fetch_one(pool)
    .await
    .unwrap();
    let downloaded = crate::frp_release::import(pool, paths, frpc, "0.99.0")
        .await
        .unwrap();
    let runner = FrpcRunner::default();
    runner.start(pool, paths, downloaded.id).await.unwrap();
    let initial = runner.tunnel_snapshot().running.unwrap();
    assert!(
        initial
            .statuses
            .values()
            .all(|status| status.registration == Registration::Waiting)
    );

    let (successful, failed) = until(&runner, "independent TCP registration states", || {
        let running = runner.tunnel_snapshot().running?;
        match (
            running.statuses[&a].registration,
            running.statuses[&b].registration,
        ) {
            (Registration::Registered, Registration::Failed) => Some((a, b)),
            (Registration::Failed, Registration::Registered) => Some((b, a)),
            _ => None,
        }
    })
    .await;
    let running = until(&runner, "HTTP registration", || {
        let running = runner.tunnel_snapshot().running?;
        (running.statuses[&web].registration == Registration::Registered).then_some(running)
    })
    .await;
    let config_path = runner
        .snapshot(u64::MAX)
        .status
        .unwrap()
        .config_path
        .unwrap();
    let text = std::fs::read_to_string(config_path).unwrap();
    let config: toml::Table =
        toml::from_str(&text).unwrap_or_else(|_| panic!("generated frpc config is not valid TOML"));
    let admin = &config["webServer"];
    assert_eq!(admin["addr"].as_str(), Some("127.0.0.1"));
    let admin_port = admin["port"].as_integer().unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        http.get(format!("http://127.0.0.1:{admin_port}/api/status"))
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::UNAUTHORIZED,
    );
    assert!(
        runner
            .snapshot(0)
            .logs
            .iter()
            .all(|log| !log.message.contains(admin["password"].as_str().unwrap()))
    );
    assert_eq!(
        running.statuses[&failed].failure,
        Some(Failure::PortConflict)
    );
    assert_eq!(
        running.statuses[&web].addresses,
        [
            format!("http://docs.example.net:{web_port}/guide"),
            format!("http://docs.example.net:{web_port}/examples"),
        ]
    );
    assert_eq!(
        crate::probe::test_local_tcp("127.0.0.1", local_port).await,
        ProbeTcp::Failed
    );
    assert_eq!(
        runner.tunnel_snapshot().running.unwrap().statuses[&successful].registration,
        Registration::Registered
    );
    let logs = until(&runner, "diagnoses with local TCP results", || {
        let logs = runner.snapshot(0).logs;
        (logs
            .iter()
            .filter(|event| {
                matches!(
                    event.detail,
                    Some(crate::models::FrpcLogDetail::Diagnosis { .. })
                )
            })
            .count()
            == 3)
            .then_some(logs)
    })
    .await;
    assert!(logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Connection { endpoint, protocol, tls_enabled: true, .. })
            if endpoint == &format!("127.0.0.1:{bind_port}") && protocol == "tcp"
    )));
    assert!(logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Diagnosis { summary, local_endpoint: Some(local), local_tcp: ProbeTcp::Failed, addresses, .. })
            if summary.registration == Some(Registration::Registered)
                && event.level == "WARN"
                && local == &format!("127.0.0.1:{local_port}")
                && addresses == &[format!("127.0.0.1:{remote_port}")]
    )));
    assert!(logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Diagnosis { summary, local_tcp: ProbeTcp::Failed, .. })
            if summary.failure == Some(Failure::PortConflict)
    )));
    assert!(logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Diagnosis { summary, local_tcp: ProbeTcp::Passed, .. })
            if summary.name == "web" && summary.registration == Some(Registration::Registered)
                && event.level == "INFO"
    )));
    assert!(
        logs.iter()
            .all(|event| !event.message.contains("/api/status"))
    );
    let failure = runner.tunnel_diagnostic(failed).unwrap();
    assert!(
        failure
            .logs
            .iter()
            .any(|log| log.message.contains("start error"))
    );
    assert!(
        failure
            .logs
            .iter()
            .all(|log| !log.message.contains("start proxy success"))
    );
    assert!(failure.logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Diagnosis {
            local_tcp: ProbeTcp::Failed,
            ..
        })
    )));
    assert_ne!(failure.summary.version, "v0.99.0");

    tunnel::set_enabled(pool, failed, false).await.unwrap();
    sqlx::query("UPDATE tunnels SET name = 'updated' WHERE id = ?")
        .bind(successful)
        .execute(pool)
        .await
        .unwrap();
    let saved: Vec<Tunnel> = tunnel::list(pool).await.unwrap();
    assert_eq!(running.config.changes(&saved).tunnels, [a, b]);

    server_payload.token = Some("failed-login-token".into());
    assert!(server::update_server(pool, &server_payload).await.success);
    runner.restart(pool, paths).await.unwrap();
    let failed_restart = until(&runner, "failed authentication after restart", || {
        let snapshot = runner.tunnel_snapshot();
        matches!(
            snapshot.restart,
            Some(RestartProgress::Exited {
                failure: Some(Failure::Authentication),
                ..
            })
        )
        .then_some(snapshot)
    })
    .await;
    assert!(failed_restart.running.is_none());
    assert_eq!(
        failed_restart.baseline.unwrap().changes(&saved).tunnels,
        [a, b]
    );
    let diagnosis = runner.tunnel_diagnostic(successful).unwrap();
    assert_eq!(diagnosis.summary.name, "updated");
    assert_eq!(diagnosis.summary.failure, Some(Failure::Authentication));
    assert!(diagnosis.logs.iter().any(|event| matches!(
        &event.detail,
        Some(crate::models::FrpcLogDetail::Diagnosis {
            local_tcp: ProbeTcp::Failed,
            ..
        })
    )));
    assert!(
        diagnosis
            .logs
            .iter()
            .all(|log| !log.message.contains("failed-login-token"))
    );

    assert!(
        server::set_server_enabled(pool, server.id, false)
            .await
            .success
    );
    assert!(matches!(
        runner.restart(pool, paths).await,
        Err(StartError::ServerMissing)
    ));
    assert!(matches!(
        runner.tunnel_snapshot().restart,
        Some(RestartProgress::StartFailed(_))
    ));
    assert!(
        server::set_server_enabled(pool, server.id, true)
            .await
            .success
    );
    server_payload.token = Some("real-frp-token".into());
    assert!(server::update_server(pool, &server_payload).await.success);
    runner.restart(pool, paths).await.unwrap();
    let reapplied = until(&runner, "successful reapplication", || {
        let snapshot = runner.tunnel_snapshot();
        (snapshot.restart.is_none())
            .then_some(snapshot.running)
            .flatten()
    })
    .await;
    assert!(reapplied.config.changes(&saved).is_empty());
    assert!(!reapplied.statuses.contains_key(&failed));
    assert_eq!(
        reapplied.statuses[&successful].registration,
        Registration::Registered
    );
    assert!(runner.tunnel_diagnostic(failed).is_none());

    runner.stop().await;
    let stopped = runner.tunnel_snapshot();
    assert!(stopped.running.is_none() && stopped.baseline.is_none());
    assert_ne!(
        runner
            .tunnel_diagnostic(successful)
            .unwrap()
            .summary
            .registration,
        Some(Registration::Registered)
    );
    process.kill().await.unwrap();
}
