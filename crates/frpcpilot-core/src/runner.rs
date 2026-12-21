use std::collections::VecDeque;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, NaiveDateTime};
use parking_lot::Mutex;
use sqlx::SqlitePool;
use tempfile::TempPath;
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{oneshot, watch};

use crate::StoragePaths;
use crate::config::generate_frpc_config;
use crate::models::{FrpDownload, FrpcExitEvent, FrpcLogEvent, FrpcStatus, Server, Tunnel};
use crate::repo::current_platform;

pub const LOG_LIMIT: usize = 5000;
const LINE_LIMIT: usize = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("Frpc is already running")]
    Running,
    #[error("Frpc is shutting down")]
    Closing,
    #[error("No usable frpc executable was found for this platform")]
    ClientUnavailable,
    #[error("No server is enabled")]
    ServerMissing,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Clone, Default)]
pub struct FrpcRunner(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    closing: bool,
    active: Option<Active>,
    exit: Option<FrpcExitEvent>,
    logs: VecDeque<FrpcLogEvent>,
    cursor: u64,
}

struct Active {
    download_id: i64,
    status: FrpcStatus,
    stop: Option<oneshot::Sender<()>>,
    done: watch::Receiver<()>,
}

pub struct Snapshot {
    pub status: Option<FrpcStatus>,
    pub exit: Option<FrpcExitEvent>,
    pub next_cursor: u64,
    pub logs: Vec<FrpcLogEvent>,
}

pub async fn installed_clients(
    pool: &SqlitePool,
    paths: &StoragePaths,
) -> Result<Vec<FrpDownload>, sqlx::Error> {
    let (os, arch) = current_platform();
    let mut records: Vec<FrpDownload> = sqlx::query_as(
        "SELECT * FROM frp_downloads WHERE os = ? AND arch = ? ORDER BY created_at DESC, id DESC",
    )
    .bind(os)
    .bind(arch)
    .fetch_all(pool)
    .await?;
    records.retain(|record| usable_path(paths, record).is_some());
    Ok(records)
}

fn usable_path(paths: &StoragePaths, record: &FrpDownload) -> Option<PathBuf> {
    let path = paths.resolve_path(record.frpc_path.as_deref()?)?;
    path.is_file().then_some(path)
}

impl FrpcRunner {
    pub fn snapshot(&self, after: u64) -> Snapshot {
        let state = self.0.lock();
        let pending = state
            .cursor
            .saturating_sub(after)
            .min(state.logs.len() as u64) as usize;
        Snapshot {
            status: state.active.as_ref().map(|active| active.status.clone()),
            exit: state.exit.clone(),
            next_cursor: state.cursor,
            logs: state
                .logs
                .iter()
                .skip(state.logs.len() - pending)
                .cloned()
                .collect(),
        }
    }

    pub fn clear(&self) -> u64 {
        let mut state = self.0.lock();
        state.logs.clear();
        state.cursor
    }

    pub fn report_start_error(&self, message: String) {
        self.push_log(system_event("ERROR", message));
    }

    pub fn uses_download(&self, id: i64) -> bool {
        self.0
            .lock()
            .active
            .as_ref()
            .is_some_and(|active| active.download_id == id)
    }

    pub async fn start(
        &self,
        pool: &SqlitePool,
        paths: &StoragePaths,
        download_id: i64,
    ) -> Result<(), StartError> {
        check_start(&self.0.lock())?;
        let (os, arch) = current_platform();
        let mut tx = pool.begin().await?;
        let record: FrpDownload =
            sqlx::query_as("SELECT * FROM frp_downloads WHERE id = ? AND os = ? AND arch = ?")
                .bind(download_id)
                .bind(os)
                .bind(arch)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(StartError::ClientUnavailable)?;
        let executable = usable_path(paths, &record)
            .ok_or(StartError::ClientUnavailable)?
            .canonicalize()?;
        let server: Server = sqlx::query_as(
            "SELECT * FROM servers WHERE enabled = 1 ORDER BY pinned DESC, sort ASC, id ASC LIMIT 1",
        ).fetch_optional(&mut *tx).await?.ok_or(StartError::ServerMissing)?;
        let server = crate::server_token::decrypt(pool, server)?;
        let tunnels: Vec<Tunnel> = sqlx::query_as(
            "SELECT * FROM tunnels WHERE enabled = 1 ORDER BY pinned DESC, sort ASC, id ASC",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;

        let run_dir = paths.run();
        let config_dir = run_dir.clone();
        let config = generate_frpc_config(&server, &tunnels);
        let config_path =
            tokio::task::spawn_blocking(move || write_config(&config_dir, &config)).await??;
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(
                paths
                    .logs()
                    .join(format!("frpc-{}.log", Local::now().format("%Y-%m-%d"))),
            )
            .await?;
        let mut command = Command::new(&executable);
        command.arg("-c").arg(&config_path).current_dir(run_dir);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut secrets: Vec<String> = server
            .token
            .into_iter()
            .chain(tunnels.into_iter().flat_map(|tunnel| {
                [tunnel.secret_key, tunnel.load_balancer_group_key]
                    .into_iter()
                    .flatten()
            }))
            .filter(|value| !value.trim().is_empty())
            .map(|value| value.trim().to_owned())
            .collect();
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        self.launch(command, record, executable, config_path, log, secrets)
    }

    fn launch(
        &self,
        mut command: Command,
        record: FrpDownload,
        executable: PathBuf,
        config: TempPath,
        log: File,
        secrets: Vec<String>,
    ) -> Result<(), StartError> {
        let mut state = self.0.lock();
        check_start(&state)?;
        let process = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let (stop, stop_requested) = oneshot::channel();
        let (done, finished) = watch::channel(());
        let version = record.version;
        state.exit = None;
        state.active = Some(Active {
            download_id: record.id,
            status: FrpcStatus {
                running: true,
                pid: process.id(),
                version: Some(version.clone()),
                frpc_path: Some(executable.to_string_lossy().into_owned()),
                config_path: Some(config.to_string_lossy().into_owned()),
            },
            stop: Some(stop),
            done: finished,
        });
        drop(state);
        let runner = self.clone();
        tokio::spawn(async move {
            runner
                .supervise(process, stop_requested, version, config, log, &secrets)
                .await;
            drop(done);
        });
        Ok(())
    }

    pub async fn stop(&self) {
        self.request_stop(false).await;
    }

    pub async fn shutdown(&self) {
        self.request_stop(true).await;
    }

    async fn request_stop(&self, closing: bool) {
        let mut done = {
            let mut state = self.0.lock();
            state.closing |= closing;
            let Some(active) = state.active.as_mut() else {
                return;
            };
            if let Some(stop) = active.stop.take() {
                let _ = stop.send(());
            }
            active.done.clone()
        };
        let _ = done.changed().await;
    }

    async fn supervise(
        &self,
        mut process: Child,
        stop_requested: oneshot::Receiver<()>,
        version: String,
        config: TempPath,
        log: File,
        secrets: &[String],
    ) {
        let mut stdout = LogPipe::new(process.stdout.take().expect("piped stdout"), "stdout");
        let mut stderr = LogPipe::new(process.stderr.take().expect("piped stderr"), "stderr");
        let mut disk = Some(log);
        self.record(
            system_event("INFO", format!("Started frpc {version}")),
            &mut disk,
        )
        .await;
        tokio::pin!(stop_requested);
        let (stopped, exit) = loop {
            tokio::select! {
                biased;
                _ = &mut stop_requested => break (true, process.kill().await.map(|()| None)),
                exit = process.wait() => break (false, exit.map(|status| status.code())),
                line = stdout.next(), if stdout.open => self.pipe_event(line, stdout.source, secrets, &mut disk).await,
                line = stderr.next(), if stderr.open => self.pipe_event(line, stderr.source, secrets, &mut disk).await,
            }
        };
        // The pipes may still contain the last lines after the OS has reaped the process.
        let _ = tokio::time::timeout(Duration::from_millis(100), async {
            while stdout.open || stderr.open {
                tokio::select! {
                    line = stdout.next(), if stdout.open => self.pipe_event(line, stdout.source, secrets, &mut disk).await,
                    line = stderr.next(), if stderr.open => self.pipe_event(line, stderr.source, secrets, &mut disk).await,
                }
            }
        }).await;
        let (reason, code, level, message) = match exit {
            Ok(_) if stopped => ("stopped", None, "INFO", "Frpc stopped".to_owned()),
            Ok(code) => (
                "exited",
                code,
                if code == Some(0) { "INFO" } else { "ERROR" },
                match code {
                    Some(code) => format!("Frpc exited (code {code})"),
                    None => "Frpc terminated".to_owned(),
                },
            ),
            Err(error) => (
                "exited",
                None,
                "ERROR",
                format!("Frpc process error: {error}"),
            ),
        };
        self.record(system_event(level, message), &mut disk).await;
        if let Some(file) = disk.as_mut() {
            let _ = file.flush().await;
        }
        drop(process);
        drop(config);
        let mut state = self.0.lock();
        state.exit = Some(FrpcExitEvent {
            reason: reason.into(),
            code,
            version: Some(version),
        });
        state.active = None;
    }

    async fn pipe_event(
        &self,
        line: io::Result<Option<String>>,
        source: &'static str,
        secrets: &[String],
        log: &mut Option<File>,
    ) {
        match line {
            Ok(Some(line)) => {
                let event = parse_log(&line, source, secrets);
                if !event.message.is_empty() {
                    self.record(event, log).await;
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.record(
                    system_event("WARN", format!("Could not read frpc {source}: {error}")),
                    log,
                )
                .await
            }
        }
    }

    async fn record(&self, event: FrpcLogEvent, disk: &mut Option<File>) {
        let disk_line = disk.as_ref().map(|_| {
            format!(
                "{} [{}] [{}] {}\n",
                event.time.as_deref().unwrap_or_default(),
                event.level,
                event.source,
                event.message
            )
        });
        self.push_log(event);
        if let (Some(file), Some(line)) = (disk.as_mut(), disk_line)
            && let Err(error) = file.write_all(line.as_bytes()).await
        {
            tracing::warn!("Failed to persist frpc logs: {error}");
            *disk = None;
        }
    }

    fn push_log(&self, event: FrpcLogEvent) {
        let mut state = self.0.lock();
        if state.logs.len() == LOG_LIMIT {
            state.logs.pop_front();
        }
        state.logs.push_back(event);
        state.cursor += 1;
    }
}

fn check_start(state: &State) -> Result<(), StartError> {
    if state.closing {
        return Err(StartError::Closing);
    }
    if state.active.is_some() {
        return Err(StartError::Running);
    }
    Ok(())
}

fn write_config(directory: &Path, config: &str) -> io::Result<TempPath> {
    let mut file = tempfile::Builder::new()
        .prefix("frpc-")
        .suffix(".toml")
        .tempfile_in(directory)?;
    file.write_all(config.as_bytes())?;
    file.flush()?;
    Ok(file.into_temp_path())
}

struct LogPipe<R> {
    reader: BufReader<R>,
    source: &'static str,
    open: bool,
    buffer: Vec<u8>,
    truncated: bool,
}

impl<R: AsyncRead + Unpin> LogPipe<R> {
    fn new(reader: R, source: &'static str) -> Self {
        Self {
            reader: BufReader::new(reader),
            source,
            open: true,
            buffer: Vec::new(),
            truncated: false,
        }
    }

    async fn next(&mut self) -> io::Result<Option<String>> {
        loop {
            let bytes = match self.reader.fill_buf().await {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.open = false;
                    return Err(error);
                }
            };
            if bytes.is_empty() {
                self.open = false;
                return Ok((!self.buffer.is_empty()).then(|| self.take_line()));
            }
            let newline = bytes.iter().position(|byte| *byte == b'\n');
            let length = newline.unwrap_or(bytes.len());
            let keep = length.min(LINE_LIMIT - self.buffer.len());
            self.buffer.extend_from_slice(&bytes[..keep]);
            self.truncated |= keep < length;
            self.reader.consume(length + usize::from(newline.is_some()));
            if newline.is_some() {
                return Ok(Some(self.take_line()));
            }
        }
    }

    fn take_line(&mut self) -> String {
        let mut line = String::from_utf8_lossy(&self.buffer).into_owned();
        self.buffer.clear();
        if std::mem::take(&mut self.truncated) {
            line.push('…');
        }
        line
    }
}

fn strip_ansi(line: &str) -> String {
    let mut clean = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            match chars.next() {
                Some('[') => {
                    for ch in chars.by_ref() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let mut escape = false;
                    for ch in chars.by_ref() {
                        if ch == '\u{7}' || (escape && ch == '\\') {
                            break;
                        }
                        escape = ch == '\u{1b}';
                    }
                }
                _ => {}
            }
        } else if !ch.is_control() || ch == '\t' {
            clean.push(ch);
        }
    }
    clean
}

fn parse_log(line: &str, source: &str, secrets: &[String]) -> FrpcLogEvent {
    let clean = strip_ansi(line);
    let clean = clean.trim();
    let mut time = None;
    let mut text = clean;
    if let Some((date, rest)) = clean.get(..19).zip(clean.get(19..))
        && NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S").is_ok()
    {
        let suffix = rest
            .strip_prefix('.')
            .map(|fraction| fraction.bytes().take_while(u8::is_ascii_digit).count() + 1)
            .unwrap_or(0);
        time = clean.get(..19 + suffix).map(str::to_owned);
        text = rest[suffix..].trim_start();
    }
    let mut level = if source == "stderr" { "ERROR" } else { "INFO" };
    for (prefix, name) in [
        ("[I]", "INFO"),
        ("[W]", "WARN"),
        ("[E]", "ERROR"),
        ("[D]", "DEBUG"),
        ("[T]", "TRACE"),
    ] {
        if let Some(message) = text.strip_prefix(prefix) {
            level = name;
            text = message.trim_start();
            break;
        }
    }
    let mut message = text.to_owned();
    for secret in secrets {
        message = message.replace(secret, "[redacted]");
    }
    FrpcLogEvent {
        time: time.or_else(now),
        level: level.into(),
        message,
        source: source.into(),
    }
}

fn now() -> Option<String> {
    Some(Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string())
}

fn system_event(level: &str, message: String) -> FrpcLogEvent {
    FrpcLogEvent {
        time: now(),
        level: level.into(),
        message,
        source: "system".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colored_frpc_output_and_redacts_credentials() {
        let message = parse_log(
            "2026-12-18 12:00:01.234 \u{1b}[33m[W]\u{1b}[0m [service.go:50] login token=dummy-secret\r\n",
            "stdout",
            &["dummy-secret".into()],
        );
        assert_eq!(message.time.as_deref(), Some("2026-12-18 12:00:01.234"));
        assert_eq!(message.level, "WARN");
        assert_eq!(message.message, "[service.go:50] login token=[redacted]");
        assert_eq!(parse_log("standard error", "stderr", &[]).level, "ERROR");
    }

    #[test]
    fn retains_only_recent_lines_and_preserves_cursor_after_clear() {
        let runner = FrpcRunner::default();
        for index in 0..LOG_LIMIT + 2 {
            runner.push_log(system_event("INFO", index.to_string()));
        }
        let snapshot = runner.snapshot(0);
        assert_eq!(snapshot.logs.len(), LOG_LIMIT);
        assert_eq!(snapshot.logs[0].message, "2");
        let cursor = runner.clear();
        assert_eq!(cursor, snapshot.next_cursor);
        assert!(runner.snapshot(0).logs.is_empty());
        runner.push_log(system_event("INFO", "new".into()));
        assert_eq!(runner.snapshot(cursor).logs[0].message, "new");
    }

    #[test]
    fn frpc_fixture() {
        match std::env::var("FRPCPILOT_RUNNER_FIXTURE").as_deref() {
            Ok("wait") | Ok("exit") => {
                println!("2026-12-18 12:00:01.234 [I] fixture stdout");
                eprintln!("fixture stderr dummy-secret");
                io::stdout().flush().unwrap();
                io::stderr().flush().unwrap();
                if std::env::var("FRPCPILOT_RUNNER_FIXTURE").as_deref() == Ok("exit") {
                    std::process::exit(7);
                }
                std::thread::sleep(Duration::from_secs(10));
            }
            _ => {}
        }
    }

    fn fixture(runner: &FrpcRunner, directory: &Path, mode: &str) -> PathBuf {
        let (os, arch) = current_platform();
        let executable = std::env::current_exe().unwrap();
        let record = FrpDownload {
            id: 1,
            version: "v0.71.0".into(),
            platform: format!("{os}_{arch}"),
            os,
            arch,
            file_name: "frpc".into(),
            archive_path: None,
            frpc_path: None,
            frps_path: None,
            file_size: 0,
            source: "import".into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let config = write_config(directory, "serverAddr = \"localhost\"").unwrap();
        let config_path = config.to_path_buf();
        let mut command = Command::new(&executable);
        command
            .args(["--exact", "runner::tests::frpc_fixture", "--nocapture"])
            .env("FRPCPILOT_RUNNER_FIXTURE", mode);
        let disk =
            File::from_std(std::fs::File::create(directory.join(format!("{mode}.log"))).unwrap());
        runner
            .launch(
                command,
                record,
                executable,
                config,
                disk,
                vec!["dummy-secret".into()],
            )
            .unwrap();
        config_path
    }

    async fn wait_until(mut condition: impl FnMut() -> bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await
        .expect("runner did not publish the expected state");
    }

    #[tokio::test]
    async fn captures_both_pipes_reaps_child_and_cleans_config() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FrpcRunner::default();
        let path = fixture(&runner, dir.path(), "wait");
        wait_until(|| {
            runner
                .snapshot(0)
                .logs
                .iter()
                .any(|line| line.message.contains("fixture stderr"))
        })
        .await;
        assert!(runner.uses_download(1));
        assert!(matches!(
            check_start(&runner.0.lock()),
            Err(StartError::Running)
        ));
        runner.stop().await;
        let stopped = runner.snapshot(0);
        assert!(stopped.status.is_none());
        assert_eq!(stopped.exit.unwrap().reason, "stopped");
        assert!(
            stopped
                .logs
                .iter()
                .any(|line| line.source == "stdout" && line.message == "fixture stdout")
        );
        assert!(
            stopped
                .logs
                .iter()
                .any(|line| line.source == "stderr" && line.message == "fixture stderr [redacted]")
        );
        assert!(!path.exists());
        let disk = std::fs::read_to_string(dir.path().join("wait.log")).unwrap();
        assert!(disk.contains("fixture stderr [redacted]"));
        assert!(!disk.contains("dummy-secret"));

        let path = fixture(&runner, dir.path(), "exit");
        wait_until(|| runner.snapshot(0).status.is_none()).await;
        assert_eq!(runner.snapshot(0).exit.unwrap().code, Some(7));
        assert!(!path.exists());

        let path = fixture(&runner, dir.path(), "wait");
        runner.shutdown().await;
        assert!(!path.exists());
        assert!(matches!(
            check_start(&runner.0.lock()),
            Err(StartError::Closing)
        ));
    }
}
