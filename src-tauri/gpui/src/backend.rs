use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use chrono::Local;
use frpcpilot_core::models::{
    FrpDownload, FrpDownloadPayload, FrpDownloadProgress, FrpRelease, FrpcExitEvent, FrpcLogEvent,
    Server, ServerPayload, Tunnel, TunnelPayload,
};
use frpcpilot_core::services::error::OperationError;
use frpcpilot_core::services::{
    frp,
    runner::{FrpcRunner, RunnerEvents},
    server_probe::ServerProbe,
    servers,
    session::{self, FrpcSessionError},
    storage::{self, StoragePaths},
    tunnels,
};
use sqlx::SqlitePool;

use crate::{desktop, preferences::Preferences};

pub enum Command {
    Refresh,
    SaveServer(ServerPayload),
    SaveTunnel(TunnelPayload),
    EnableServer(i64, bool),
    EnableTunnel(i64, bool),
    PinServer(i64, bool),
    PinTunnel(i64, bool),
    DeleteServer(i64),
    DeleteTunnel(i64),
    Import(Vec<PathBuf>),
    ListReleases,
    Download(FrpDownloadPayload),
    TestServer(i64, Option<i64>),
    SetPreference(&'static str, String),
    SetAutostart(bool),
    SetBackground(PathBuf),
    CheckUpdate,
    Start(i64),
    Stop,
    Shutdown,
}

#[derive(Default)]
pub struct Snapshot {
    pub servers: Vec<Server>,
    pub tunnels: Vec<Tunnel>,
    pub downloads: Vec<FrpDownload>,
    pub preferences: Preferences,
    pub autostart: Option<bool>,
    pub update_url: Option<String>,
    pub data_path: String,
}

pub struct Reply {
    pub snapshot: Result<Snapshot, String>,
    pub result: Result<Option<String>, String>,
    pub releases: Option<Vec<FrpRelease>>,
}

#[derive(Default)]
pub struct Logs(Mutex<VecDeque<FrpcLogEvent>>);

impl RunnerEvents for Logs {
    fn log(&self, event: FrpcLogEvent) {
        let mut logs = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if logs.len() >= 500 {
            logs.pop_front();
        }
        logs.push_back(event);
    }

    fn exit(&self, _: FrpcExitEvent) {}
}

impl Logs {
    pub fn take(&self) -> VecDeque<FrpcLogEvent> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|error| error.into_inner()))
    }
}

pub struct Backend {
    pub commands: mpsc::Sender<Command>,
    pub replies: mpsc::Receiver<Reply>,
    pub runner: Arc<FrpcRunner>,
    pub logs: Arc<Logs>,
    pub progress: Arc<Mutex<Option<FrpDownloadProgress>>>,
    cancel: tokio::sync::watch::Sender<bool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Backend {
    pub fn new() -> Self {
        Self::with_paths(desktop::storage_paths())
    }

    fn with_paths(paths: Result<StoragePaths, String>) -> Self {
        let (commands, requests) = mpsc::channel();
        let (responses, replies) = mpsc::channel();
        let runner = Arc::new(FrpcRunner::default());
        let logs = Arc::new(Logs::default());
        let progress = Arc::new(Mutex::new(None));
        let worker_progress = progress.clone();
        let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
        let worker_runner = runner.clone();
        let worker_logs = logs.clone();
        let worker = thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = responses.send(Reply {
                        snapshot: Err(error.to_string()),
                        result: Err(error.to_string()),
                        releases: None,
                    });
                    return;
                }
            };
            let initialized = runtime.block_on(async {
                let paths = paths?;
                let (pool, lock) = storage::initialize(&paths).await?;
                Ok::<_, String>((paths, pool, lock))
            });
            let (paths, pool, _lock) = match initialized {
                Ok(initialized) => initialized,
                Err(error) => {
                    let _ = responses.send(Reply {
                        snapshot: Err(error.clone()),
                        result: Err(error),
                        releases: None,
                    });
                    return;
                }
            };
            let mut update_url = None;
            let _ = responses.send(Reply {
                snapshot: runtime.block_on(snapshot(&pool, &paths, None)),
                result: Ok(None),
                releases: None,
            });
            let probe = ServerProbe::default();
            while let Ok(command) = requests.recv() {
                if matches!(command, Command::Shutdown) || *cancelled.borrow() {
                    break;
                }
                let mut releases = None;
                let result = runtime.block_on(async {
                    tokio::select! {
                        result = async {
                            if matches!(command, Command::ListReleases) {
                                releases = Some(frp::releases(&pool).await?);
                                Ok(None)
                            } else if matches!(command, Command::CheckUpdate) {
                                update_url = None;
                                match crate::updates::check().await? {
                                    Some(update) => {
                                        update_url = Some(update.url);
                                        Ok(Some(format!("FrpcPilot GPUI Preview {}", update.version)))
                                    }
                                    None => Ok(Some("Already on the latest preview".into())),
                                }
                            } else {
                                execute(command, &pool, &paths, &worker_runner, &worker_logs, &probe, &worker_progress).await
                            }
                        } => result,
                        _ = cancelled.changed() => Err("任务已取消".into()),
                    }
                });
                if *cancelled.borrow() {
                    break;
                }
                if responses
                    .send(Reply {
                        snapshot: runtime.block_on(snapshot(&pool, &paths, update_url.clone())),
                        result,
                        releases,
                    })
                    .is_err()
                {
                    break;
                }
            }
            probe.shutdown();
            worker_runner.shutdown();
            runtime.block_on(pool.close());
        });
        Self {
            commands,
            replies,
            runner,
            logs,
            progress,
            cancel,
            worker: Some(worker),
        }
    }
}

impl Backend {
    pub fn shutdown(&mut self) {
        let _ = self.cancel.send(true);
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

async fn snapshot(
    pool: &SqlitePool,
    paths: &StoragePaths,
    update_url: Option<String>,
) -> Result<Snapshot, String> {
    let preferences = storage::read_preferences(paths)?;
    Ok(Snapshot {
        preferences: Preferences(preferences),
        autostart: desktop::autostart()
            .and_then(|entry| entry.is_enabled().map_err(|error| error.to_string()))
            .ok(),
        update_url,
        data_path: paths.root.display().to_string(),
        servers: servers::list(pool)
            .await
            .map_err(|error| error.to_string())?,
        tunnels: tunnels::list(pool)
            .await
            .map_err(|error| error.to_string())?,
        downloads: frp::fetch_locals(pool)
            .await
            .map_err(|error| error.to_string())?,
    })
}

fn write_preference(paths: &StoragePaths, key: &str, value: String) -> Result<(), String> {
    let mut preferences = storage::read_preferences(paths)?;
    preferences.insert(key.into(), value);
    storage::write_json(&paths.data().join("preferences.json"), &preferences)
}

fn error_message(error: OperationError) -> String {
    match error {
        OperationError::InvalidInput(message) => message,
        OperationError::NotFound => "记录不存在，请刷新列表".into(),
        OperationError::Database(error) => error.to_string(),
    }
}

fn session_error(error: FrpcSessionError) -> String {
    match error {
        FrpcSessionError::DownloadNotFound => "所选版本不存在，请刷新列表".into(),
        FrpcSessionError::ClientMissing => "所选版本缺少 frpc".into(),
        FrpcSessionError::BinaryMissing(path) => format!("frpc 文件不存在：{path}"),
        FrpcSessionError::ServerMissing => "请先启用一个服务器".into(),
        FrpcSessionError::TunnelsMissing => "请先启用至少一个隧道".into(),
        FrpcSessionError::Database(error) => error.to_string(),
    }
}

async fn execute(
    command: Command,
    pool: &SqlitePool,
    paths: &StoragePaths,
    runner: &FrpcRunner,
    logs: &Arc<Logs>,
    probe: &ServerProbe,
    progress: &Mutex<Option<FrpDownloadProgress>>,
) -> Result<Option<String>, String> {
    match command {
        Command::Refresh => {}
        Command::SaveServer(payload) => {
            if payload.id.is_some() {
                servers::update(pool, &payload).await
            } else {
                servers::create(pool, &payload).await
            }
            .map_err(error_message)?;
        }
        Command::SaveTunnel(payload) => {
            if payload.id.is_some() {
                tunnels::update(pool, &payload).await
            } else {
                tunnels::create(pool, &payload).await
            }
            .map_err(error_message)?;
        }
        Command::EnableServer(id, value) => {
            servers::set_enabled(pool, id, value)
                .await
                .map_err(error_message)?;
        }
        Command::EnableTunnel(id, value) => {
            tunnels::set_enabled(pool, id, value)
                .await
                .map_err(error_message)?;
        }
        Command::PinServer(id, value) => {
            servers::set_pinned(pool, id, value)
                .await
                .map_err(error_message)?;
        }
        Command::PinTunnel(id, value) => {
            tunnels::set_pinned(pool, id, value)
                .await
                .map_err(error_message)?;
        }
        Command::DeleteServer(id) => {
            servers::delete(pool, id).await.map_err(error_message)?;
        }
        Command::DeleteTunnel(id) => {
            tunnels::delete(pool, id).await.map_err(error_message)?;
        }
        Command::Import(files) => {
            frp::import(pool, paths, files).await?;
        }
        Command::Download(payload) => {
            if runner.is_running() {
                return Err("请先停止 Frpc".into());
            }
            frp::download(
                paths,
                &|event| {
                    *progress.lock().unwrap_or_else(|error| error.into_inner()) = Some(event);
                },
                pool,
                &payload,
            )
            .await?;
        }
        Command::TestServer(id, selected) => {
            let server = servers::find(pool, id)
                .await
                .map_err(|error| error.to_string())?
                .ok_or("服务器不存在")?;
            let client = frp::probe_client(pool, selected).await?;
            let result = probe.test(server, client, paths.run()).await?;
            return Ok(Some(format!(
                "检测结果：连接 {:?} · 鉴权 {:?} · {:?} · {} ms",
                result.connection, result.auth, result.reason, result.duration_ms
            )));
        }
        Command::SetPreference(key, value) => write_preference(paths, key, value)?,
        Command::SetAutostart(enabled) => {
            let entry = desktop::autostart()?;
            let current = entry.is_enabled().map_err(|error| error.to_string())?;
            if enabled != current {
                let result = if enabled {
                    entry.enable()
                } else {
                    entry.disable()
                };
                result.map_err(|error| error.to_string())?;
            }
        }
        Command::SetBackground(path) => {
            crate::preferences::import_background(&path, &paths.data().join("background.png"))?;
            write_preference(paths, crate::preferences::BACKGROUND, "custom".into())?;
        }
        Command::Start(id) => {
            if runner.is_running() {
                return Err("Frpc 已在运行中".into());
            }
            let session = session::prepare(pool, id).await.map_err(session_error)?;
            let config = paths.run().join("frpc.toml");
            std::fs::write(&config, session.config).map_err(|error| error.to_string())?;
            let log = paths
                .logs()
                .join(format!("frpc-{}.log", Local::now().format("%Y-%m-%d")));
            runner.spawn(
                logs.clone(),
                &session.binary_path,
                &config.to_string_lossy(),
                &session.version,
                &log,
            )?;
        }
        Command::Stop => {
            runner.stop(logs.as_ref())?;
        }
        Command::Shutdown | Command::ListReleases | Command::CheckUpdate => unreachable!(),
    }
    Ok(None)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn receive(backend: &Backend) -> Snapshot {
        let reply = backend
            .replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        reply.result.unwrap();
        reply.snapshot.unwrap()
    }

    fn submit(backend: &Backend, command: Command) -> Snapshot {
        backend.commands.send(command).unwrap();
        receive(backend)
    }

    #[test]
    fn native_backend_configures_and_runs_a_local_client() {
        let fixture = tempfile::tempdir().unwrap();
        let binary = fixture.path().join("frpc-v0.60.0");
        std::fs::write(&binary, "#!/bin/sh\ntest \"$1\" = -c && test -s \"$2\" || exit 1\necho '[I] fixture ready'\nexec /bin/sleep 20\n").unwrap();
        let paths = StoragePaths {
            root: fixture.path().join("preview"),
        };
        let backend = Backend::with_paths(Ok(paths.clone()));
        assert!(receive(&backend).servers.is_empty());

        let server = ServerPayload {
            id: None,
            name: "测试服务器".into(),
            addr: "127.0.0.1".into(),
            port: 7000,
            token: None,
            protocol: "tcp".into(),
            tls_enable: false,
            remark: None,
            sort: 0,
            pinned: false,
            enabled: true,
        };
        let snapshot = submit(&backend, Command::SaveServer(server));
        assert!(snapshot.servers[0].enabled);
        let tunnel = serde_json::from_value(serde_json::json!({
            "name": "测试隧道", "type": "tcp", "local_ip": "127.0.0.1", "local_port": 8080,
            "remote_port": 18080, "use_encryption": false, "use_compression": false,
            "sort": 0, "pinned": false, "enabled": true
        }))
        .unwrap();
        submit(&backend, Command::SaveTunnel(tunnel));
        let snapshot = submit(&backend, Command::Import(vec![binary]));
        let client_id = snapshot.downloads[0].id;
        submit(&backend, Command::Start(client_id));
        assert!(backend.runner.is_running());
        let config = std::fs::read_to_string(paths.run().join("frpc.toml")).unwrap();
        assert!(config.contains("remotePort = 18080"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while !backend
            .logs
            .take()
            .iter()
            .any(|line| line.message.contains("fixture ready"))
        {
            assert!(Instant::now() < deadline, "expected stdout log");
            std::thread::sleep(Duration::from_millis(10));
        }
        submit(&backend, Command::Stop);
        assert!(!backend.runner.is_running());
        assert!(
            backend
                .logs
                .take()
                .iter()
                .any(|line| line.message.contains("已停止"))
        );
        drop(backend);
        assert_eq!(receive(&Backend::with_paths(Ok(paths))).tunnels.len(), 1);
    }
}
