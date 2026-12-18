use super::*;

fn server(protocol: &str) -> Server {
    Server {
        id: 1,
        name: "probe".into(),
        addr: "127.0.0.1".into(),
        port: 7000,
        token: Some("secret\"\\\n\tend".into()),
        protocol: protocol.into(),
        tls_enable: true,
        remark: None,
        sort: 0,
        pinned: false,
        enabled: false,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn recognizes_only_explicit_login_success() {
    for line in [
        "2024-10-01 10:00:00.000 [I] [client/service.go:310] [abc] login to server success, get run id [abc]",
        "[2024/10/01] [I] [service.go:310] login to server success, get run id [abc]",
    ] {
        assert_eq!(classify_log(line), Some(ProbeReason::Ok));
    }
    for line in [
        "try to connect to server...",
        "process started",
        "start proxy success",
        "[E] [service.go:300] login to server success, get run id [fake]",
        "[I] [service.go:300] config error: login to server success, get run id [fake]",
    ] {
        assert_ne!(classify_log(line), Some(ProbeReason::Ok));
    }
}

#[test]
fn authentication_errors_are_not_inferred_from_transport_errors() {
    assert_eq!(
        classify_log(
            "[W] [service.go:330] connect to server error: token in login doesn't match token from configuration"
        ),
        Some(ProbeReason::TokenMismatch)
    );
    assert_eq!(
        classify_log("[E] [service.go:300] token in login doesn't match token from configuration"),
        Some(ProbeReason::TokenMismatch)
    );
    for (error, reason) in [
        ("dial tcp: connection refused", ProbeReason::ConnectError),
        ("lookup host: no such host", ProbeReason::DnsError),
        ("dial tcp: i/o timeout", ProbeReason::Timeout),
        (
            "tls: first record does not look like a TLS handshake",
            ProbeReason::HandshakeError,
        ),
        (
            "x509: certificate signed by unknown authority",
            ProbeReason::HandshakeError,
        ),
        ("websocket: bad handshake", ProbeReason::HandshakeError),
        ("EOF", ProbeReason::HandshakeError),
    ] {
        assert_eq!(
            classify_log(&format!(
                "[W] [service.go:330] connect to server error: {error}"
            )),
            Some(reason)
        );
    }
    assert_eq!(classify_log("invalid token field"), None);
    assert_eq!(classify_log("login failed: unknown reason"), None);
    assert_eq!(
        classify_log("[E] [service.go:300] client version is not supported"),
        Some(ProbeReason::LoginRejected)
    );
    assert_eq!(
        classify_log("unmarshal: unknown field \"transport\""),
        Some(ProbeReason::ConfigError)
    );
}

#[test]
fn temporary_config_has_no_tunnels_and_escapes_credentials() {
    let config = probe_config(&server("quic"));
    assert!(!config.contains("[[proxies]]"));
    assert!(!config.contains("visitors"));
    assert!(!config.contains("includes"));
    assert!(config.contains("transport.protocol = \"quic\""));
    assert!(config.contains("transport.tls.enable = true"));
    assert!(config.contains("auth.token = \"secret\\\"\\\\\\n\\tend\""));
    assert!(config.contains("loginFailExit = true"));
}

#[test]
fn duplicate_reservations_are_released_and_shutdown_stops_new_probes() {
    let service = ServerProbe::default();
    let active = service.reserve(1).unwrap();
    assert!(service.reserve(1).is_err());
    assert!(service.reserve(2).is_ok());
    drop(active);
    assert!(service.reserve(1).is_ok());
    service.shutdown();
    assert!(service.reserve(1).is_err());
}

#[test]
fn oversized_output_does_not_grow_without_bound_or_block_cleanup() {
    let mut data = vec![b'x'; MAX_LINE + 1];
    data.extend_from_slice(b"\nlast line without newline");
    let (sender, receiver) = mpsc::sync_channel(1);
    read_output(std::io::Cursor::new(data), sender)
        .join()
        .unwrap();
    assert_eq!(receiver.recv().unwrap(), "last line without newline");
    assert!(receiver.recv().is_err());
}

#[tokio::test]
async fn udp_probe_does_not_require_a_tcp_listener() {
    let service = ServerProbe::default();
    let dir = tempfile::tempdir().unwrap();
    for protocol in ["quic", "kcp"] {
        let result = service
            .test(server(protocol), None, dir.path().to_path_buf())
            .await
            .unwrap();
        assert_eq!(result.tcp_probe, ProbeTcp::Skipped);
        assert_eq!(result.connection, ProbeConnection::Unknown);
        assert_eq!(result.auth, ProbeAuth::NotVerified);
        assert_eq!(result.reason, ProbeReason::ClientUnavailable);
    }
}

#[tokio::test]
async fn tcp_diagnostic_can_succeed_even_without_a_client() {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let mut server = server("tcp");
    server.port = listener.local_addr().unwrap().port().into();
    let dir = tempfile::tempdir().unwrap();
    let result = ServerProbe::default()
        .test(server, None, dir.path().to_path_buf())
        .await
        .unwrap();
    assert_eq!(result.tcp_probe, ProbeTcp::Passed);
    assert_eq!(result.connection, ProbeConnection::Reachable);
    assert_eq!(result.auth, ProbeAuth::NotVerified);
    assert_eq!(result.reason, ProbeReason::ClientUnavailable);
}

/// 显式设置两个环境变量后运行：cargo test --lib real_frp_login -- --ignored --nocapture
#[tokio::test]
#[ignore = "requires official frpc/frps binaries via FRPCPILOT_TEST_FRPC and FRPCPILOT_TEST_FRPS"]
async fn real_frp_login() {
    let frpc = std::env::var("FRPCPILOT_TEST_FRPC").expect("set FRPCPILOT_TEST_FRPC");
    let frps = std::env::var("FRPCPILOT_TEST_FRPS").expect("set FRPCPILOT_TEST_FRPS");
    let dir = tempfile::tempdir().unwrap();
    let tcp_port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let udp_port = std::net::UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let quic_port = std::net::UdpSocket::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = dir.path().join("frps.json");
    std::fs::write(
        &config,
        serde_json::to_vec(&serde_json::json!({
            "bindAddr": "127.0.0.1", "bindPort": tcp_port,
            "kcpBindPort": udp_port, "quicBindPort": quic_port,
            "auth": { "method": "token", "token": "probe-secret" },
            "log": { "to": "console", "disablePrintColor": true }
        }))
        .unwrap(),
    )
    .unwrap();
    let mut command = Command::new(frps);
    command
        .arg("-c")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    struct Fixture(Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut fixture = Fixture(command.spawn().unwrap());
    let ready = Instant::now();
    loop {
        if std::net::TcpStream::connect(("127.0.0.1", tcp_port)).is_ok() {
            break;
        }
        assert!(
            fixture.0.try_wait().unwrap().is_none(),
            "frps exited before readiness"
        );
        assert!(
            ready.elapsed() < Duration::from_secs(5),
            "frps did not become ready"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let service = ServerProbe::default();
    for (protocol, tls, port) in [
        ("tcp", true, tcp_port),
        ("tcp", false, tcp_port),
        ("websocket", true, tcp_port),
        ("websocket", false, tcp_port),
        ("kcp", true, udp_port),
        ("quic", true, quic_port),
    ] {
        for (token, expected) in [
            (Some("probe-secret"), ProbeReason::Ok),
            (Some("wrong"), ProbeReason::TokenMismatch),
            (None, ProbeReason::TokenMismatch),
        ] {
            let mut server = server(protocol);
            server.port = port.into();
            server.tls_enable = tls;
            server.token = token.map(str::to_string);
            let result = service
                .test(
                    server,
                    Some(ProbeClient {
                        version: "integration".into(),
                        path: frpc.clone(),
                    }),
                    dir.path().to_path_buf(),
                )
                .await
                .unwrap();
            println!("{protocol} TLS={tls} token={token:?}: {result:?}");
            assert_eq!(result.reason, expected);
            assert_eq!(result.connection, ProbeConnection::Reachable);
            assert_eq!(
                result.auth,
                if expected == ProbeReason::Ok {
                    ProbeAuth::Passed
                } else {
                    ProbeAuth::Rejected
                }
            );
            assert!(lock(&service.0.state).children.is_empty());
            assert!(lock(&service.0.state).active.is_empty());
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                1,
                "temporary probe files were not removed"
            );
        }
    }
    drop(fixture);
    let mut closed_server = server("tcp");
    closed_server.port = tcp_port.into();
    let result = service
        .test(
            closed_server,
            Some(ProbeClient {
                version: "integration".into(),
                path: frpc.clone(),
            }),
            dir.path().to_path_buf(),
        )
        .await
        .unwrap();
    assert_eq!(result.reason, ProbeReason::ConnectError);
    assert_eq!(result.auth, ProbeAuth::NotVerified);

    // 一个接受 TCP 但不返回 frp 响应的端口：验证外部总超时与退出时清理。
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let mut hanging_server = server("tcp");
    hanging_server.port = listener.local_addr().unwrap().port().into();
    let result = service
        .test(
            server_with_port("tcp", hanging_server.port),
            Some(ProbeClient {
                version: "integration".into(),
                path: frpc.clone(),
            }),
            dir.path().to_path_buf(),
        )
        .await
        .unwrap();
    assert_eq!(result.reason, ProbeReason::Timeout);
    assert_eq!(result.auth, ProbeAuth::NotVerified);
    assert!(result.duration_ms < 15_000);
    assert!(lock(&service.0.state).children.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

    // HTTP 端口可建立 TCP 连接，但不能被误报成 frp 登录或 token 错误。
    let http_listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let http_port = http_listener.local_addr().unwrap().port();
    let responder = tokio::spawn(async move {
        use tokio::io::AsyncWriteExt;
        for _ in 0..2 {
            let (mut stream, _) = http_listener.accept().await.unwrap();
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let result = service
        .test(
            server_with_port("tcp", http_port.into()),
            Some(ProbeClient {
                version: "integration".into(),
                path: frpc.clone(),
            }),
            dir.path().to_path_buf(),
        )
        .await
        .unwrap();
    responder.await.unwrap();
    assert_eq!(result.connection, ProbeConnection::Reachable);
    assert_eq!(result.auth, ProbeAuth::NotVerified);
    assert_ne!(result.reason, ProbeReason::TokenMismatch);
    assert_ne!(result.reason, ProbeReason::Ok);
    let service_task = service.clone();
    let run_dir = dir.path().to_path_buf();
    let task = tokio::spawn(async move {
        service_task
            .test(
                hanging_server,
                Some(ProbeClient {
                    version: "integration".into(),
                    path: frpc,
                }),
                run_dir,
            )
            .await
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while lock(&service.0.state).children.is_empty() {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let pids = lock(&service.0.state)
        .children
        .values()
        .cloned()
        .collect::<Vec<_>>();
    service.shutdown();
    let result = task.await.unwrap().unwrap();
    assert_eq!(result.auth, ProbeAuth::NotVerified);
    for child in pids {
        assert!(lock(&child).try_wait().unwrap().is_some());
    }
    assert!(lock(&service.0.state).children.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

fn server_with_port(protocol: &str, port: i32) -> Server {
    let mut server = server(protocol);
    server.port = port;
    server
}
