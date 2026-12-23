//! 用无隧道的独立 frpc 进程验证登录，不复用正式运行器或日志流。
//!
//! 迁移自 v1 `services/server_probe.rs`：临时配置 → 启动独立 frpc →
//! 解析日志 → 分类（成功 / token 错误 / 连接失败 / 超时）。
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::config::generate_frpc_config;
use crate::models::{ProbeAuth, ProbeConnection, ProbeReason, ProbeTcp, Server, ServerTestResult};

pub(crate) const TCP_TIMEOUT: Duration = Duration::from_secs(3);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const MAX_LINE: usize = 8192;

/// Checks whether a TCP connection can be established within the deadline.
pub async fn test_local_tcp(host: &str, port: u16) -> ProbeTcp {
    match timeout(TCP_TIMEOUT, TcpStream::connect((host, port))).await {
        Ok(Ok(_)) => ProbeTcp::Passed,
        _ => ProbeTcp::Failed,
    }
}

pub struct ProbeClient {
    pub version: String,
    pub path: String,
}

type SharedChild = Arc<Mutex<Child>>;

#[derive(Default)]
struct State {
    closed: bool,
    active: HashSet<i64>,
    children: HashMap<i64, SharedChild>,
    directories: HashMap<i64, PathBuf>,
}

struct Inner {
    state: Mutex<State>,
    slots: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct ServerProbe(Arc<Inner>);

impl Default for ServerProbe {
    fn default() -> Self {
        Self(Arc::new(Inner {
            state: Mutex::new(State::default()),
            slots: Arc::new(Semaphore::new(3)),
        }))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// 从排队直到进程清理完成都保留同服务器的互斥状态。
struct ActiveProbe {
    inner: Arc<Inner>,
    id: i64,
}

impl Drop for ActiveProbe {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        state.active.remove(&self.id);
        state.directories.remove(&self.id);
    }
}

struct ProbeProcess {
    child: SharedChild,
    inner: Arc<Inner>,
    id: i64,
}

fn terminate(child: &SharedChild) {
    let mut child = lock(child);
    // 即使进程已退出，也调用 wait 回收操作系统进程资源。
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for ProbeProcess {
    fn drop(&mut self) {
        terminate(&self.child);
        lock(&self.inner.state).children.remove(&self.id);
    }
}

impl ServerProbe {
    fn reserve(&self, id: i64) -> Result<ActiveProbe, String> {
        let mut state = lock(&self.0.state);
        if state.closed {
            return Err("检测服务已关闭".into());
        }
        if !state.active.insert(id) {
            return Err("该服务器正在检测中".into());
        }
        Ok(ActiveProbe {
            inner: self.0.clone(),
            id,
        })
    }

    pub async fn test(
        &self,
        server: Server,
        client: Option<ProbeClient>,
        run_dir: PathBuf,
    ) -> Result<ServerTestResult, String> {
        let active = self.reserve(server.id)?;
        let permit = self
            .0
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| "检测服务已关闭".to_string())?;
        let started = Instant::now();
        let mut result = ServerTestResult {
            server_id: server.id,
            client_version: client.as_ref().map(|client| client.version.clone()),
            connection: ProbeConnection::Unknown,
            tcp_probe: ProbeTcp::Skipped,
            auth: ProbeAuth::NotVerified,
            reason: ProbeReason::Unknown,
            duration_ms: 0,
        };
        if matches!(server.protocol.as_str(), "tcp" | "websocket") {
            // 地址和端口分开传递，支持 IPv6；不以 TCP 失败阻止真实协议登录。
            let addr = server
                .addr
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']');
            result.tcp_probe = test_local_tcp(addr, server.port as u16).await;
            if result.tcp_probe == ProbeTcp::Passed {
                result.connection = ProbeConnection::Reachable;
            }
        }
        let service = self.clone();
        // 阻塞进程轮询放在线程池中，不占用 UI 主线程。
        tokio::task::spawn_blocking(move || {
            let (_active, _permit) = (active, permit);
            let reason = if lock(&service.0.state).closed {
                ProbeReason::Unknown
            } else if let Some(client) = client {
                service.login(&server, &client, &run_dir)
            } else {
                ProbeReason::ClientUnavailable
            };
            apply_reason(&mut result, reason);
            result.duration_ms = started.elapsed().as_millis() as u64;
            result
        })
        .await
        .map_err(|_| "服务器检测任务异常".to_string())
    }

    fn login(&self, server: &Server, client: &ProbeClient, run_dir: &Path) -> ProbeReason {
        // 配置创建、进程启动与注册共用退出锁，退出时不会漏掉尚未注册的临时文件。
        let mut state = lock(&self.0.state);
        if state.closed {
            return ProbeReason::Unknown;
        }
        let Ok(dir) = tempfile::Builder::new()
            .prefix("server-test-")
            .tempdir_in(run_dir)
        else {
            return ProbeReason::ConfigError;
        };
        let Ok(mut config) = tempfile::Builder::new()
            .suffix(".toml")
            .tempfile_in(dir.path())
        else {
            return ProbeReason::ConfigError;
        };
        if config
            .write_all(probe_config(server).as_bytes())
            .and_then(|_| config.flush())
            .is_err()
        {
            return ProbeReason::ConfigError;
        }
        // 关闭配置文件句柄，保留自动删除路径；shutdown 也能立即删除目录。
        let config_path = config.into_temp_path();
        let mut command = Command::new(&client.path);
        command
            .arg("-c")
            .arg(&config_path)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        // 与 shutdown 同锁，避免应用退出与进程注册间出现未托管子进程。
        let Ok(mut child) = command.spawn() else {
            return ProbeReason::ClientUnavailable;
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        state.children.insert(server.id, child.clone());
        state
            .directories
            .insert(server.id, dir.path().to_path_buf());
        drop(state);
        let process = ProbeProcess {
            child,
            inner: self.0.clone(),
            id: server.id,
        };
        let (sender, receiver) = mpsc::sync_channel(128);
        let mut readers = Vec::new();
        if let Some(stdout) = stdout {
            readers.push(read_output(stdout, sender.clone()));
        }
        if let Some(stderr) = stderr {
            readers.push(read_output(stderr, sender.clone()));
        }
        drop(sender);

        let reason = wait_for_login(&receiver, &process, LOGIN_TIMEOUT);
        // 先关闭进程和管道，再等待读取线程结束，最后由 RAII 删除私有临时文件。
        drop(process);
        for reader in readers {
            let _ = reader.join();
        }
        reason
    }

    pub fn shutdown(&self) {
        let (children, directories) = {
            let mut state = lock(&self.0.state);
            state.closed = true;
            self.0.slots.close();
            (
                state.children.values().cloned().collect::<Vec<_>>(),
                state.directories.values().cloned().collect::<Vec<_>>(),
            )
        };
        for child in children {
            terminate(&child);
        }
        for directory in directories {
            let _ = std::fs::remove_dir_all(directory);
        }
    }
}

fn probe_config(server: &Server) -> String {
    // 复用现有 TOML 转义及公共连接设置，传空隧道列表，不创建测试代理。
    let mut config = generate_frpc_config(server, &[]);
    config.push_str("\nloginFailExit = true\ntransport.dialServerTimeout = 5\n");
    config
}

fn apply_reason(result: &mut ServerTestResult, reason: ProbeReason) {
    result.reason = reason;
    match reason {
        ProbeReason::Ok => {
            result.connection = ProbeConnection::Reachable;
            result.auth = ProbeAuth::Passed;
        }
        ProbeReason::TokenMismatch | ProbeReason::LoginRejected => {
            result.connection = ProbeConnection::Reachable;
            result.auth = ProbeAuth::Rejected;
        }
        ProbeReason::DnsError | ProbeReason::ConnectError => {
            if result.tcp_probe != ProbeTcp::Passed {
                result.connection = ProbeConnection::Unreachable;
            }
        }
        _ => {}
    }
}

/// 限制单行和队列大小；从不保存或回传原始日志，防止诊断信息暴露 token。
fn read_output(
    output: impl Read + Send + 'static,
    sender: mpsc::SyncSender<String>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut output = output;
        let mut buffer = [0; 2048];
        let mut line = Vec::new();
        let mut overflow = false;
        loop {
            let count = match output.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => count,
            };
            for &byte in &buffer[..count] {
                if byte == b'\n' {
                    if !overflow {
                        let _ = sender.try_send(String::from_utf8_lossy(&line).into_owned());
                    }
                    line.clear();
                    overflow = false;
                } else if line.len() < MAX_LINE {
                    line.push(byte);
                } else {
                    overflow = true;
                }
            }
        }
        if !line.is_empty() && !overflow {
            let _ = sender.try_send(String::from_utf8_lossy(&line).into_owned());
        }
    })
}

fn wait_for_login(
    receiver: &mpsc::Receiver<String>,
    process: &ProbeProcess,
    limit: Duration,
) -> ProbeReason {
    let deadline = Instant::now() + limit;
    let mut exited = false;
    loop {
        if Instant::now() >= deadline {
            return ProbeReason::Timeout;
        }
        match receiver.recv_timeout(POLL_INTERVAL) {
            Ok(line) => {
                if let Some(reason) = classify_log(&line) {
                    return reason;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) if exited => return ProbeReason::Unknown,
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(POLL_INTERVAL),
            Err(_) => {}
        }
        if lock(&process.inner.state).closed {
            return ProbeReason::Unknown;
        }
        exited = lock(&process.child).try_wait().ok().flatten().is_some();
        // 退出后继续读取到管道关闭，避免丢失最后的成功 / 失败行。
    }
}

fn classify_log(line: &str) -> Option<ProbeReason> {
    let lower = line.trim().to_ascii_lowercase();
    // frpc 日志格式：[时间] [级别] [文件:行号] [可选 runID] 消息。
    let mut message = lower.as_str();
    // 官方日志时间戳可能没有方括号，先定位级别，再剥离源码位置与 runID。
    for level in ["[i] ", "[w] ", "[e] "] {
        if let Some(index) = lower.find(level) {
            message = &lower[index + level.len()..];
            break;
        }
    }
    while message.starts_with('[') {
        let end = message.find("] ")?;
        message = message[end + 2..].trim_start();
    }
    if lower.contains("[i]") && message.starts_with("login to server success, get run id [") {
        return Some(ProbeReason::Ok);
    }
    let error = message
        .strip_prefix("connect to server error: ")
        .unwrap_or(message);
    if error == "token in login doesn't match token from configuration" {
        return Some(ProbeReason::TokenMismatch);
    }
    if error.contains("no such host")
        || error.contains("getaddrinfo")
        || error.contains("server misbehaving")
        || error.contains("name resolution")
    {
        return Some(ProbeReason::DnsError);
    }
    if error.contains("connection refused")
        || error.contains("actively refused")
        || error.contains("network is unreachable")
        || error.contains("no route to host")
    {
        return Some(ProbeReason::ConnectError);
    }
    if error.contains("tls:")
        || error.contains("x509:")
        || error.contains("websocket: bad handshake")
        || error.contains("invalid message type")
        || error.contains("message type error")
        || error.contains("eof")
        || error.contains("connection reset")
    {
        return Some(ProbeReason::HandshakeError);
    }
    if error.contains("i/o timeout")
        || error.contains("deadline exceeded")
        || error.contains("timeout: no recent network activity")
    {
        return Some(ProbeReason::Timeout);
    }
    if error.contains("unmarshal")
        || error.contains("unknown field")
        || error.contains("parse config")
        || error.contains("invalid character")
        || error.contains("toml:")
        || error.contains("unsupported protocol")
        || error.contains("not support protocol")
    {
        return Some(ProbeReason::ConfigError);
    }
    // 官方 service.go 在读取 LoginResp.Error 后才输出该级别的拒绝原因。
    if lower.contains("[e]") && (lower.contains("[service.go:") || lower.contains("/service.go:")) {
        return Some(ProbeReason::LoginRejected);
    }
    None
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
