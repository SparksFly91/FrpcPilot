mod diagnostics;
mod status;
#[cfg(test)]
#[path = "runner/status_tests.rs"]
mod status_tests;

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
use crate::config::{generate_config, load_enabled_config};
pub use crate::models::{Failure, Registration};
use crate::models::{FrpDownload, FrpcExitEvent, FrpcLogEvent, FrpcStatus};
use crate::repo::current_platform;
use diagnostics::{Diagnosis, DiagnosisChecks};
use status::{Admin, LogAttribution, Redactor, Run, StatusResponse, attribute};
pub use status::{
    MissingAddress, PendingChanges, RunConfig, TunnelDiagnostic, TunnelRun, TunnelStatus,
    configured_address,
};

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
    #[error("No frpc run is available to restart")]
    NotRunning,
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Clone, Default)]
pub struct FrpcRunner(Arc<Mutex<State>>, Arc<tokio::sync::Mutex<()>>);

#[derive(Default)]
struct State {
    closing: bool,
    active: Option<Active>,
    exit: Option<FrpcExitEvent>,
    logs: VecDeque<FrpcLogEvent>,
    cursor: u64,
    tunnel_revision: u64,
    last_run: Option<Run>,
    restart: Option<Restart>,
}

struct Active {
    download_id: i64,
    status: FrpcStatus,
    stop: Option<oneshot::Sender<()>>,
    done: watch::Receiver<()>,
    run: Run,
    applying: bool,
    ready: bool,
    started_at: tokio::time::Instant,
    status_requests: watch::Sender<()>,
    session: u64,
}

struct Restart {
    download_id: i64,
    previous: Arc<RunConfig>,
    progress: RestartProgress,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestartProgress {
    Applying,
    StartFailed(String),
    Exited {
        code: Option<i32>,
        failure: Option<Failure>,
        detail: Option<String>,
    },
    Timeout,
}

pub struct TunnelSnapshot {
    pub running: Option<TunnelRun>,
    pub baseline: Option<Arc<RunConfig>>,
    pub restart: Option<RestartProgress>,
    pub diagnostics: Option<Arc<RunConfig>>,
    pub exit_failure: Option<Failure>,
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
    pub fn tunnel_revision(&self) -> u64 {
        self.0.lock().tunnel_revision
    }

    pub fn refresh_tunnel_status(&self) {
        if let Some(active) = &self.0.lock().active {
            active.status_requests.send_replace(());
        }
    }

    pub fn tunnel_snapshot(&self) -> TunnelSnapshot {
        let state = self.0.lock();
        let active = state.active.as_ref().filter(|active| active.stop.is_some());
        let running = active.map(|active| active.run.state.clone());
        let baseline = state
            .restart
            .as_ref()
            .map(|restart| restart.previous.clone())
            .or_else(|| running.as_ref().map(|run| run.config.clone()));
        TunnelSnapshot {
            baseline,
            diagnostics: running
                .as_ref()
                .map(|run| run.config.clone())
                .or_else(|| state.last_run.as_ref().map(|run| run.state.config.clone())),
            running,
            restart: state
                .restart
                .as_ref()
                .map(|restart| restart.progress.clone()),
            exit_failure: state.last_run.as_ref().and_then(|run| run.failure),
        }
    }

    pub fn tunnel_diagnostic(&self, id: i64) -> Option<TunnelDiagnostic> {
        let state = self.0.lock();
        if let Some(active) = &state.active {
            active.run.diagnostic(id, active.stop.is_some())
        } else {
            state.last_run.as_ref()?.diagnostic(id, false)
        }
    }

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
        let _operation = self.1.lock().await;
        self.start_inner(pool, paths, download_id, false).await
    }

    pub async fn restart(&self, pool: &SqlitePool, paths: &StoragePaths) -> Result<(), StartError> {
        let _operation = self.1.lock().await;
        let download_id = {
            let mut state = self.0.lock();
            if state.closing {
                return Err(StartError::Closing);
            }
            if let Some(restart) = &mut state.restart {
                if restart.progress == RestartProgress::Applying {
                    return Err(StartError::Running);
                }
                restart.progress = RestartProgress::Applying;
            } else if let Some(active) = &state.active {
                state.restart = Some(Restart {
                    download_id: active.download_id,
                    previous: active.run.state.config.clone(),
                    progress: RestartProgress::Applying,
                });
            } else {
                return Err(StartError::NotRunning);
            }
            state.tunnel_revision += 1;
            state.restart.as_ref().expect("restart was set").download_id
        };
        self.request_stop(false).await;
        let result = self.start_inner(pool, paths, download_id, true).await;
        if let Err(error) = &result {
            let message = error.to_string();
            let mut state = self.0.lock();
            if let Some(restart) = state.restart.as_mut() {
                restart.progress = RestartProgress::StartFailed(message.clone());
            }
            state.tunnel_revision += 1;
            drop(state);
            self.report_start_error(message);
        }
        result
    }

    async fn start_inner(
        &self,
        pool: &SqlitePool,
        paths: &StoragePaths,
        download_id: i64,
        applying: bool,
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
        let (server, tunnels) = load_enabled_config(pool, &mut tx)
            .await?
            .ok_or(StartError::ServerMissing)?;
        tx.commit().await?;

        let run_dir = paths.run();
        let config_dir = run_dir.clone();
        let mut record = record;
        let actual_version = if record.source == "import" {
            read_version(&executable).await
        } else {
            Some(record.version.clone())
        };
        let admin = actual_version.as_deref().and_then(Admin::for_version);
        if let Some(version) = actual_version {
            record.version = version;
        }
        let config = generate_config(&server, &tunnels, admin.as_ref().map(Admin::config));
        let loaded = Arc::new(RunConfig::new(&server.addr, &tunnels));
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
        let credentials = admin.as_ref().map(|admin| admin.config().2.to_owned());
        let redactor = Redactor::new(server.token.iter().cloned().chain(credentials).chain(
            tunnels.into_iter().flat_map(|tunnel| {
                [tunnel.secret_key, tunnel.load_balancer_group_key]
                    .into_iter()
                    .flatten()
            }),
        ));
        let run = Run::new(
            loaded,
            now().unwrap_or_default(),
            record.version.clone(),
            redactor,
            admin.is_some(),
        );
        let connection = run.connection_log(&server);
        self.launch(
            command,
            (record.id, executable),
            config_path,
            log,
            (run, admin, Some(connection)),
            applying,
        )
    }

    fn launch(
        &self,
        mut command: Command,
        client: (i64, PathBuf),
        config: TempPath,
        log: File,
        (run, mut admin, connection): (Run, Option<Admin>, Option<FrpcLogEvent>),
        applying: bool,
    ) -> Result<(), StartError> {
        let (download_id, executable) = client;
        let mut state = self.0.lock();
        check_start(&state)?;
        // frpc must bind the selected port itself. Keep it reserved until spawn.
        if let Some(admin) = &mut admin {
            drop(admin.listener.take());
        }
        let process = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let (stop, stop_requested) = oneshot::channel();
        let (done, finished) = watch::channel(());
        let (status_requests, requests) = watch::channel(());
        let version = run.version.clone();
        let redactor = run.redactor.clone();
        state.exit = None;
        state.last_run = None;
        if !applying {
            state.restart = None;
        }
        state.tunnel_revision += 1;
        state.active = Some(Active {
            download_id,
            status: FrpcStatus {
                running: true,
                pid: process.id(),
                version: Some(version.clone()),
                frpc_path: Some(executable.to_string_lossy().into_owned()),
                config_path: Some(config.to_string_lossy().into_owned()),
            },
            stop: Some(stop),
            done: finished,
            run,
            applying,
            ready: false,
            started_at: tokio::time::Instant::now(),
            status_requests,
            session: 0,
        });
        drop(state);
        let runner = self.clone();
        tokio::spawn(async move {
            runner
                .supervise(
                    process,
                    stop_requested,
                    version,
                    config,
                    log,
                    (admin, redactor, requests, connection),
                )
                .await;
            drop(done);
        });
        Ok(())
    }

    pub async fn stop(&self) {
        let _operation = self.1.lock().await;
        self.request_stop(false).await;
        let mut state = self.0.lock();
        if state.restart.take().is_some() {
            state.tunnel_revision += 1;
        }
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
            let stop = active.stop.take();
            let done = active.done.clone();
            if let Some(stop) = stop {
                state.tunnel_revision += 1;
                let _ = stop.send(());
            }
            done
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
        (admin, redactor, requests, connection): (
            Option<Admin>,
            Redactor,
            watch::Receiver<()>,
            Option<FrpcLogEvent>,
        ),
    ) {
        let mut stdout = LogPipe::new(process.stdout.take().expect("piped stdout"), "stdout");
        let mut stderr = LogPipe::new(process.stderr.take().expect("piped stderr"), "stderr");
        let mut disk = Some(log);
        let mut checks = DiagnosisChecks::default();
        self.record(
            system_event("INFO", format!("Started frpc {version}")),
            &mut disk,
        )
        .await;
        if let Some(event) = connection {
            self.record(event, &mut disk).await;
        }
        let next_status = self.next_status(admin.as_ref(), requests);
        let startup_grace = tokio::time::sleep(Duration::from_secs(1));
        let apply_deadline = tokio::time::sleep(Duration::from_secs(25));
        tokio::pin!(stop_requested, next_status, apply_deadline, startup_grace);
        let mut timed_out = false;
        let mut grace_elapsed = false;
        let (stopped, exit) = loop {
            tokio::select! {
                biased;
                _ = &mut stop_requested => break (true, process.kill().await.map(|()| None)),
                exit = process.wait() => break (false, exit.map(|status| status.code())),
                (session, response, requests) = &mut next_status => {
                    next_status.set(self.next_status(admin.as_ref(), requests));
                    checks.extend(self.update_tunnels(session, response));
                }
                Some(diagnosis) = checks.next(), if !checks.is_empty() => {
                    self.record_diagnosis(diagnosis, &mut disk).await;
                }
                _ = &mut startup_grace, if !grace_elapsed => {
                    grace_elapsed = true;
                    confirm_restart(&mut self.0.lock());
                }
                _ = &mut apply_deadline, if !timed_out => {
                    timed_out = true;
                    let mut state = self.0.lock();
                    if state.active.as_ref().is_some_and(|active| active.applying)
                        && let Some(restart) = &mut state.restart
                    {
                        restart.progress = RestartProgress::Timeout;
                        state.tunnel_revision += 1;
                    }
                }
                line = stdout.next(), if stdout.open => self.pipe_event(line, stdout.source, (&redactor, admin.as_ref()), &mut disk, &mut checks).await,
                line = stderr.next(), if stderr.open => self.pipe_event(line, stderr.source, (&redactor, admin.as_ref()), &mut disk, &mut checks).await,
            }
        };
        {
            let mut state = self.0.lock();
            if let Some(active) = &mut state.active {
                active.stop.take();
            }
            state.tunnel_revision += 1;
        }
        // The pipes may still contain the last lines after the OS has reaped the process.
        let _ = tokio::time::timeout(Duration::from_millis(100), async {
            while stdout.open || stderr.open {
                tokio::select! {
                    line = stdout.next(), if stdout.open => self.pipe_event(line, stdout.source, (&redactor, admin.as_ref()), &mut disk, &mut checks).await,
                    line = stderr.next(), if stderr.open => self.pipe_event(line, stderr.source, (&redactor, admin.as_ref()), &mut disk, &mut checks).await,
                }
            }
        }).await;
        if !stopped {
            // A fatal login failure can emit diagnoses just before frpc exits.
            let deadline = tokio::time::Instant::now() + crate::probe::TCP_TIMEOUT;
            while let Ok(Some(diagnosis)) = tokio::time::timeout_at(deadline, checks.next()).await {
                self.record_diagnosis(diagnosis, &mut disk).await;
            }
        }
        for diagnosis in checks.finish() {
            self.record_diagnosis(diagnosis, &mut disk).await;
        }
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
        if let Some(active) = state.active.take() {
            if active.applying
                && !stopped
                && let Some(restart) = &mut state.restart
            {
                restart.progress = RestartProgress::Exited {
                    code,
                    failure: active.run.failure,
                    detail: active.run.last_error.clone(),
                };
            }
            let mut run = active.run;
            run.state.statuses.clear();
            if stopped {
                run.failure = None;
            }
            state.last_run = Some(run);
        }
        state.tunnel_revision += 1;
    }

    async fn next_status(
        &self,
        admin: Option<&Admin>,
        mut requests: watch::Receiver<()>,
    ) -> (u64, Option<StatusResponse>, watch::Receiver<()>) {
        if let Some(admin) = admin {
            while requests.changed().await.is_ok() {
                // Login and its proxy responses usually arrive as one burst.
                tokio::time::sleep(Duration::from_millis(150)).await;
                requests.borrow_and_update();
                let session = self
                    .0
                    .lock()
                    .active
                    .as_ref()
                    .filter(|active| {
                        active.stop.is_some()
                            && active.ready
                            && !active.run.state.statuses.is_empty()
                    })
                    .map(|active| (active.session, active.run.admin_ready));
                if let Some((session, admin_ready)) = session {
                    let response = if admin_ready {
                        admin.status().await
                    } else {
                        None
                    };
                    return (session, response, requests);
                }
            }
        }
        std::future::pending().await
    }

    fn update_tunnels(&self, session: u64, response: Option<StatusResponse>) -> Vec<Diagnosis> {
        let mut state = self.0.lock();
        let Some(active) = state
            .active
            .as_mut()
            .filter(|active| active.stop.is_some() && active.ready && active.session == session)
        else {
            return Vec::new();
        };
        let (changed, diagnoses) = active.run.update(response);
        if changed {
            state.tunnel_revision += 1;
        }
        diagnoses
    }

    async fn pipe_event(
        &self,
        line: io::Result<Option<String>>,
        source: &'static str,
        (redactor, admin): (&Redactor, Option<&Admin>),
        log: &mut Option<File>,
        checks: &mut DiagnosisChecks,
    ) {
        match line {
            Ok(Some(line)) => {
                let mut event = parse_log(&line, source);
                if event.message.is_empty() {
                    return;
                }
                let message = std::mem::take(&mut event.message);
                event.message = redactor.redact(&message);
                let attribution = attribute(&event.level, &message);
                if matches!(attribution, LogAttribution::Poll) {
                    return;
                }
                {
                    let mut state = self.0.lock();
                    if let Some(active) = &mut state.active {
                        if (!matches!(attribution, LogAttribution::StartupError) || !active.ready)
                            && active.run.log(&attribution, &event)
                        {
                            active.status_requests.send_replace(());
                        }
                        match attribution {
                            LogAttribution::Login if active.stop.is_some() => {
                                active.ready = true;
                                active.session += 1;
                                active.run.connecting = false;
                                active.status_requests.send_replace(());
                                if active.run.failure.take().is_some() {
                                    active.run.last_error = None;
                                    active.run.update(None);
                                    state.tunnel_revision += 1;
                                }
                                confirm_restart(&mut state);
                            }
                            LogAttribution::AdminReady(address) => {
                                active.run.admin_ready =
                                    admin.is_some_and(|admin| admin.listens_on(address));
                                if active.run.admin_ready && active.ready {
                                    active.status_requests.send_replace(());
                                }
                            }
                            LogAttribution::Connecting => {
                                active.ready = false;
                                active.run.connecting = true;
                                if active.run.update(admin.map(|_| StatusResponse::new())).0 {
                                    state.tunnel_revision += 1;
                                }
                            }
                            LogAttribution::Session(failure) => {
                                active.ready = false;
                                active.run.failure = Some(failure);
                                active.run.last_error = Some(event.message.clone());
                                let (changed, events) = active.run.update(None);
                                checks.extend(events);
                                if changed {
                                    state.tunnel_revision += 1;
                                }
                            }
                            LogAttribution::StartupError => {
                                if !active.ready && active.run.failure.is_none() {
                                    active.run.last_error = Some(event.message.clone());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                self.record(event, log).await;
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

    async fn record_diagnosis(&self, (id, event): (i64, FrpcLogEvent), disk: &mut Option<File>) {
        if let Some(active) = self.0.lock().active.as_mut() {
            active.run.record_diagnosis(id, &event);
        }
        self.record(event, disk).await;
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

fn confirm_restart(state: &mut State) {
    if let Some(active) = &mut state.active
        && active.applying
        && active.ready
        && active.stop.is_some()
        && active.started_at.elapsed() >= Duration::from_secs(1)
    {
        active.applying = false;
        state.restart = None;
        state.tunnel_revision += 1;
    }
}

async fn read_version(executable: &Path) -> Option<String> {
    let mut command = Command::new(executable);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let mut child = command.spawn().ok()?;
    let mut stdout = LogPipe::new(child.stdout.take()?, "stdout");
    tokio::time::timeout(Duration::from_secs(2), async {
        let version = stdout.next().await.ok()??;
        if child.wait().await.ok()?.success() {
            crate::frp_release::normalize_version(&version)
        } else {
            None
        }
    })
    .await
    .ok()?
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
        let line = String::from_utf8_lossy(&self.buffer).into_owned();
        self.buffer.clear();
        if std::mem::take(&mut self.truncated) {
            return "[frpc log line omitted because it exceeded the size limit]".into();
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

fn parse_log(line: &str, source: &str) -> FrpcLogEvent {
    let clean = strip_ansi(line);
    let clean = clean.trim();
    let mut time = None;
    let mut text = clean;
    if let Some((date, rest)) = clean.get(..19).zip(clean.get(19..))
        && ["%Y-%m-%d %H:%M:%S", "%Y/%m/%d %H:%M:%S"]
            .iter()
            .any(|format| NaiveDateTime::parse_from_str(date, format).is_ok())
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
    FrpcLogEvent {
        time: time.or_else(now),
        level: level.into(),
        message: text.to_owned(),
        source: source.into(),
        detail: None,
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
        detail: None,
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
        );
        let redactor = Redactor::new(["dummy-secret".into()]);
        assert_eq!(message.time.as_deref(), Some("2026-12-18 12:00:01.234"));
        assert_eq!(message.level, "WARN");
        assert_eq!(
            redactor.redact(&message.message),
            "[service.go:50] login token=[redacted]"
        );
        assert_eq!(parse_log("standard error", "stderr").level, "ERROR");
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
                (record.id, executable),
                config,
                disk,
                (
                    Run::new(
                        Arc::new(RunConfig::new("localhost", &[])),
                        now().unwrap(),
                        record.version,
                        Redactor::new(["dummy-secret".into()]),
                        false,
                    ),
                    None,
                    None,
                ),
                false,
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
    async fn status_requests_wait_for_a_signal_and_coalesce_a_burst() {
        let dir = tempfile::tempdir().unwrap();
        let runner = FrpcRunner::default();
        fixture(&runner, dir.path(), "wait");
        {
            let mut state = runner.0.lock();
            let active = state.active.as_mut().unwrap();
            active.ready = true;
            active.run.admin_ready = true;
            active.run.state.statuses.insert(1, TunnelStatus::default());
        }
        let mut admin = Admin::for_version("v0.61.1").unwrap();
        let listener = admin.listener.take().unwrap();
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let (trigger, requests) = watch::channel(());
        let response = runner.next_status(Some(&admin), requests);
        tokio::pin!(response);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), &mut response)
                .await
                .is_err()
        );

        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line, "GET /api/status HTTP/1.1\r\n");
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .await
                .unwrap();
            listener
        });
        for _ in 0..3 {
            trigger.send_replace(());
        }
        let (_, result, requests) = tokio::time::timeout(Duration::from_secs(2), &mut response)
            .await
            .unwrap();
        assert!(result.is_some());
        let listener = server.await.unwrap();
        let next = runner.next_status(Some(&admin), requests);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), next)
                .await
                .is_err()
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
        runner.stop().await;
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
