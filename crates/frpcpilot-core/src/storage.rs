//! 按安装位置分类存储应用数据。
//!
//! 数据目录保持 v1 的约定：位于安装目录下（开发构建使用 `FrpcPilot-dev`），
//! 内含 `data/`（数据库、偏好设置、自定义背景）、`frp/versions/`、`run/`、
//! `logs/`、`cache/`、`tmp/`。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::SqlitePool;

use crate::db::init_pool;
use crate::models::FrpDownload;

#[derive(Clone, Debug)]
pub struct StoragePaths {
    pub root: PathBuf,
}

impl StoragePaths {
    /// 根据当前可执行文件位置推导安装目录。
    pub fn discover() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        // APPIMAGE 指向实际安装文件，避免使用只读的 /tmp/.mount_* 挂载目录。
        let appimage = if cfg!(target_os = "linux") && !cfg!(debug_assertions) {
            std::env::var_os("APPIMAGE").map(PathBuf::from)
        } else {
            None
        };
        let mut root = installation_root(&exe, appimage.as_deref(), cfg!(target_os = "macos"))?;
        // 开发和测试使用独立的数据目录，避免影响正式版配置。
        if cfg!(debug_assertions) {
            root = root.join("FrpcPilot-dev");
        }
        Ok(Self { root })
    }

    /// 测试或自定义根目录。
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn db(&self) -> PathBuf {
        self.data().join("frpcpilot.db")
    }
    pub fn preferences(&self) -> PathBuf {
        self.data().join("preferences.json")
    }
    pub fn versions(&self) -> PathBuf {
        self.root.join("frp").join("versions")
    }
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }
    pub fn lock_file(&self) -> PathBuf {
        self.data().join("storage.lock")
    }

    pub(crate) fn relative_path(&self, path: &Path) -> io::Result<String> {
        let relative = path.strip_prefix(&self.root).map_err(io::Error::other)?;
        if !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid managed path",
            ));
        }
        Ok(relative.to_string_lossy().replace('\\', "/"))
    }

    pub(crate) fn resolve_path(&self, value: &str) -> Option<PathBuf> {
        let path = Path::new(value);
        if path.is_absolute() {
            return Some(path.to_owned());
        }
        (!value.is_empty()
            && path
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_))))
        .then(|| self.root.join(path))
    }
}

fn installation_root(exe: &Path, appimage: Option<&Path>, macos: bool) -> Result<PathBuf, String> {
    if macos
        && let Some(bundle) = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
    {
        // 数据保存在应用包同级目录，避免 macOS 更新器替换签名应用包时丢失数据。
        return Ok(bundle.with_file_name("FrpcPilot-data"));
    }
    let location = appimage.unwrap_or(exe);
    if !location.is_absolute() {
        return Err(format!("安装位置必须为绝对路径：{}", location.display()));
    }
    location
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "无法确定安装目录".into())
}

/// 在应用整个生命周期内持有文件锁，进程崩溃后操作系统也会自动释放锁。
pub struct StorageLock(File);

impl StorageLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|e| {
                format!(
                    "无法写入 {}：{e}。请将软件安装到当前用户可写的目录。",
                    path.display()
                )
            })?;
        file.try_lock().map_err(|e| {
            format!(
                "数据目录正在被另一个 FrpcPilot 使用：{}（{e}）。请先退出其他实例。",
                path.display()
            )
        })?;
        Ok(Self(file))
    }
}

impl Drop for StorageLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// 初始化完成后持有的全部存储资源。
pub struct InitializedStorage {
    pub paths: StoragePaths,
    pub pool: SqlitePool,
    /// 进程生命周期内必须一直持有，drop 时释放单实例锁。
    pub lock: StorageLock,
}

/// 创建目录、获取单实例文件锁并初始化数据库连接池。
pub async fn initialize(paths: &StoragePaths) -> Result<InitializedStorage, String> {
    let data = paths.data();
    fs::create_dir_all(&data).map_err(|error| data_directory_error(&data, error))?;
    let lock = StorageLock::acquire(&paths.lock_file())?;
    for dir in [
        paths.versions(),
        paths.run(),
        paths.cache(),
        paths.logs(),
        paths.tmp(),
    ] {
        fs::create_dir_all(&dir).map_err(|e| format!("无法创建 {}：{e}", dir.display()))?;
    }
    let pool = init_pool(&paths.db())
        .await
        .map_err(|e| format!("初始化数据库失败：{e}"))?;
    migrate_paths(&pool, paths)
        .await
        .map_err(|e| format!("迁移 Frp 路径失败：{e}"))?;
    Ok(InitializedStorage {
        paths: paths.clone(),
        pool,
        lock,
    })
}

async fn migrate_paths(pool: &SqlitePool, paths: &StoragePaths) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    let records: Vec<FrpDownload> = sqlx::query_as("SELECT * FROM frp_downloads")
        .fetch_all(&mut *tx)
        .await?;
    for record in records {
        let convert = |value: &Option<String>| {
            value.as_ref().map(|value| {
                let path = Path::new(value);
                if !path.is_absolute() {
                    return value.clone();
                }
                if let Ok(relative) = paths.relative_path(path) {
                    return relative;
                }
                let normalized = value.replace('\\', "/");
                for prefix in ["/frp/versions/", "/data/frp/"] {
                    if let Some(index) = normalized.rfind(prefix) {
                        let relative = &normalized[index + 1..];
                        if paths.resolve_path(relative).is_some() {
                            return relative.to_owned();
                        }
                    }
                }
                value.clone()
            })
        };
        let archive = convert(&record.archive_path);
        let frpc = convert(&record.frpc_path);
        let frps = convert(&record.frps_path);
        if archive != record.archive_path || frpc != record.frpc_path || frps != record.frps_path {
            sqlx::query("UPDATE frp_downloads SET archive_path = ?, frpc_path = ?, frps_path = ? WHERE id = ?")
                .bind(archive).bind(frpc).bind(frps).bind(record.id).execute(&mut *tx).await?;
        }
    }
    tx.commit().await
}

fn data_directory_error(path: &Path, error: io::Error) -> String {
    #[cfg(target_os = "macos")]
    if error.kind() == io::ErrorKind::ReadOnlyFilesystem {
        return "FrpcPilot 正在从只读位置运行。请退出应用，在 Finder 中将 FrpcPilot.app 拖到可写的应用程序目录（例如 ~/Applications），再双击安装后的应用。数据会保存在应用同级的 FrpcPilot-data 目录。".into();
    }

    format!(
        "无法创建数据目录 {}：{error}。请使用可写的安装目录。",
        path.display()
    )
}

/// 原子写入 JSON 文件（先写临时文件并 fsync，再重命名替换）。
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    let mut file = File::create(&temp).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    // std::fs::rename 在 Windows 和 Unix 上均以原子方式替换已有文件。
    fs::rename(&temp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
