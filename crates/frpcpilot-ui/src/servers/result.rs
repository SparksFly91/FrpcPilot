//! 连通性检测结果的提示文案与通知级别（F-28）。

use frpcpilot_core::models::{ProbeAuth, ProbeConnection, ProbeReason, ProbeTcp, ServerTestResult};
use rust_i18n::t;

/// 通知级别（与 `NotificationType` 对应，保持纯逻辑便于单测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Success,
    Warning,
    Error,
}

pub(super) fn result_status(result: &ServerTestResult) -> (NoticeKind, String) {
    if result.auth == ProbeAuth::Passed {
        (NoticeKind::Success, auth_text(result.auth))
    } else if result.auth == ProbeAuth::Rejected {
        (NoticeKind::Error, auth_text(result.auth))
    } else if result.connection == ProbeConnection::Unreachable {
        (NoticeKind::Error, connection_text(result.connection))
    } else {
        (NoticeKind::Warning, auth_text(result.auth))
    }
}

/// 检测结果通知（标题、多行正文、级别）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestNotice {
    pub title: String,
    pub message: String,
    pub kind: NoticeKind,
}

fn reason_text(reason: ProbeReason) -> String {
    match reason {
        ProbeReason::Ok => t!("server.testResult.reasons.ok").to_string(),
        ProbeReason::DnsError => t!("server.testResult.reasons.dns_error").to_string(),
        ProbeReason::ConnectError => t!("server.testResult.reasons.connect_error").to_string(),
        ProbeReason::TokenMismatch => t!("server.testResult.reasons.token_mismatch").to_string(),
        ProbeReason::LoginRejected => t!("server.testResult.reasons.login_rejected").to_string(),
        ProbeReason::HandshakeError => t!("server.testResult.reasons.handshake_error").to_string(),
        ProbeReason::Timeout => t!("server.testResult.reasons.timeout").to_string(),
        ProbeReason::ClientUnavailable => {
            t!("server.testResult.reasons.client_unavailable").to_string()
        }
        ProbeReason::ConfigError => t!("server.testResult.reasons.config_error").to_string(),
        ProbeReason::Unknown => t!("server.testResult.reasons.unknown").to_string(),
    }
}

fn connection_text(connection: ProbeConnection) -> String {
    match connection {
        ProbeConnection::Reachable => t!("server.testResult.connection.reachable").to_string(),
        ProbeConnection::Unreachable => t!("server.testResult.connection.unreachable").to_string(),
        ProbeConnection::Unknown => t!("server.testResult.connection.unknown").to_string(),
    }
}

fn tcp_text(tcp: ProbeTcp) -> String {
    match tcp {
        ProbeTcp::Passed => t!("server.testResult.tcp.passed").to_string(),
        ProbeTcp::Failed => t!("server.testResult.tcp.failed").to_string(),
        ProbeTcp::Skipped => String::new(),
    }
}

fn auth_text(auth: ProbeAuth) -> String {
    match auth {
        ProbeAuth::Passed => t!("server.testResult.auth.passed").to_string(),
        ProbeAuth::Rejected => t!("server.testResult.auth.rejected").to_string(),
        ProbeAuth::NotVerified => t!("server.testResult.auth.not_verified").to_string(),
    }
}

/// 按 v1 `Servers.vue` 的规则组织检测结果通知与类型。
pub fn test_result_notice(name: &str, result: &ServerTestResult) -> TestNotice {
    let title = t!("server.testResult.title", name = name).to_string();

    let mut lines = vec![
        reason_text(result.reason),
        connection_text(result.connection),
    ];
    if result.tcp_probe != ProbeTcp::Skipped {
        lines.push(tcp_text(result.tcp_probe));
    }
    lines.push(auth_text(result.auth));

    let version = result
        .client_version
        .clone()
        .unwrap_or_else(|| t!("server.testResult.noClient").to_string());
    let seconds = format!("{:.1}", result.duration_ms as f64 / 1000.0);
    lines.push(
        t!(
            "server.testResult.meta",
            version = version,
            seconds = seconds
        )
        .to_string(),
    );

    TestNotice {
        title,
        message: lines.join("\n"),
        kind: result_status(result).0,
    }
}

/// 检测调用失败时的错误通知。
pub fn test_error_notice(name: &str, message: impl Into<String>) -> TestNotice {
    TestNotice {
        title: t!("server.testResult.title", name = name).to_string(),
        message: message.into(),
        kind: NoticeKind::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        reason: ProbeReason,
        connection: ProbeConnection,
        tcp: ProbeTcp,
        auth: ProbeAuth,
    ) -> ServerTestResult {
        ServerTestResult {
            server_id: 1,
            client_version: Some("0.71.0".to_string()),
            connection,
            tcp_probe: tcp,
            auth,
            reason,
            duration_ms: 1500,
        }
    }

    #[test]
    fn success_result_includes_all_lines_and_formats_meta() {
        let result = sample(
            ProbeReason::Ok,
            ProbeConnection::Reachable,
            ProbeTcp::Passed,
            ProbeAuth::Passed,
        );
        let notice = test_result_notice("香港节点", &result);

        assert_eq!(notice.kind, NoticeKind::Success);
        assert!(notice.title.contains("香港节点"));
        let lines: Vec<&str> = notice.message.split('\n').collect();
        assert_eq!(lines.len(), 5);
        assert!(lines[4].contains("0.71.0"));
        assert!(lines[4].contains("1.5"));
    }

    #[test]
    fn skipped_tcp_line_is_omitted() {
        let result = sample(
            ProbeReason::ClientUnavailable,
            ProbeConnection::Unknown,
            ProbeTcp::Skipped,
            ProbeAuth::NotVerified,
        );
        let notice = test_result_notice("node", &result);

        assert_eq!(notice.kind, NoticeKind::Warning);
        let lines: Vec<&str> = notice.message.split('\n').collect();
        assert_eq!(lines.len(), 4);
    }

    #[test]
    fn no_client_version_uses_fallback() {
        let mut result = sample(
            ProbeReason::Unknown,
            ProbeConnection::Unknown,
            ProbeTcp::Skipped,
            ProbeAuth::NotVerified,
        );
        result.client_version = None;
        result.duration_ms = 0;
        let notice = test_result_notice("node", &result);
        let fallback = t!("server.testResult.noClient").to_string();
        assert!(notice.message.contains(&fallback));
        assert!(notice.message.contains("0.0"));
    }

    #[test]
    fn notice_kind_matches_v1_priority() {
        // auth passed 优先 => success
        let passed = sample(
            ProbeReason::Ok,
            ProbeConnection::Unreachable,
            ProbeTcp::Failed,
            ProbeAuth::Passed,
        );
        assert_eq!(test_result_notice("n", &passed).kind, NoticeKind::Success);

        // auth rejected => error
        let rejected = sample(
            ProbeReason::LoginRejected,
            ProbeConnection::Reachable,
            ProbeTcp::Passed,
            ProbeAuth::Rejected,
        );
        assert_eq!(test_result_notice("n", &rejected).kind, NoticeKind::Error);

        // connection unreachable => error
        let unreachable = sample(
            ProbeReason::ConnectError,
            ProbeConnection::Unreachable,
            ProbeTcp::Failed,
            ProbeAuth::NotVerified,
        );
        assert_eq!(
            test_result_notice("n", &unreachable).kind,
            NoticeKind::Error
        );

        // 其余 => warning
        let timeout = sample(
            ProbeReason::Timeout,
            ProbeConnection::Unknown,
            ProbeTcp::Failed,
            ProbeAuth::NotVerified,
        );
        assert_eq!(test_result_notice("n", &timeout).kind, NoticeKind::Warning);
    }

    #[test]
    fn error_notice_uses_error_kind_and_message() {
        let notice = test_error_notice("node", "boom");
        assert_eq!(notice.kind, NoticeKind::Error);
        assert_eq!(notice.message, "boom");
        assert!(notice.title.contains("node"));
    }
}
