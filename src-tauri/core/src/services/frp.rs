use super::storage::StoragePaths;
use crate::models::{FrpDownload, FrpDownloadPayload, FrpDownloadProgress, FrpRelease};
use futures_util::StreamExt;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

macro_rules! frp_fields {
    () => {
        "id, version, os, arch, platform, file_name, archive_path, frpc_path, frps_path, file_size, source, created_at, updated_at"
    };
}

pub fn current_platform() -> (String, String) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    }
    .to_string();
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        other => other,
    }
    .to_string();
    (os, arch)
}

pub fn parse_version(name: &str) -> Option<String> {
    for raw in name.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == 'v' || c == 'V')) {
        let token = raw.trim_start_matches(|c| c == 'v' || c == 'V');
        let parts: Vec<&str> = token.split('.').collect();
        let valid = parts.len() >= 3
            && parts[..3]
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
        if valid {
            return Some(format!("v{}.{}.{}", parts[0], parts[1], parts[2]));
        }
    }
    None
}

pub async fn fetch_locals(pool: &SqlitePool) -> Result<Vec<FrpDownload>, sqlx::Error> {
    sqlx::query_as::<_, FrpDownload>(concat!(
        "SELECT ",
        frp_fields!(),
        " FROM frp_downloads ORDER BY id ASC"
    ))
    .fetch_all(pool)
    .await
}

pub async fn fetch_local(
    pool: &SqlitePool,
    version: &str,
    platform: &str,
) -> Result<FrpDownload, sqlx::Error> {
    sqlx::query_as::<_, FrpDownload>(concat!(
        "SELECT ",
        frp_fields!(),
        " FROM frp_downloads WHERE version = ? AND platform = ?"
    ))
    .bind(version)
    .bind(platform)
    .fetch_one(pool)
    .await
}

pub fn version_directory(version: &str) -> String {
    if version != "."
        && version != ".."
        && !version.is_empty()
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        version.to_string()
    } else {
        // 将任意 Unicode 文件名编码为十六进制，保证导入目录名称唯一。
        format!(
            "import-{}",
            version
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
}

#[cfg(unix)]
pub fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(0o755);
        let _ = std::fs::set_permissions(path, perms);
    }
}

#[cfg(not(unix))]
pub fn make_executable(_path: &Path) {}

pub async fn import(
    pool: &SqlitePool,
    paths: &StoragePaths,
    files: Vec<PathBuf>,
) -> Result<Vec<FrpDownload>, String> {
    let (os, arch) = current_platform();
    let platform = format!("{os}_{arch}");
    let mut result = Vec::new();

    for path in files {
        let file_name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let size = std::fs::metadata(&path)
            .map(|m| m.len() as i64)
            .unwrap_or(0);
        let lower = file_name.to_ascii_lowercase();
        let is_frps = lower.contains("frps");
        let version = parse_version(&file_name).unwrap_or_else(|| file_name.clone());
        let binary_name = if is_frps { "frps" } else { "frpc" };
        // 对用户选择的文件名进行编码后再构造存储目录。
        let import_dir = paths
            .versions()
            .join(version_directory(&version))
            .join(&platform)
            .join("import");
        std::fs::create_dir_all(&import_dir).map_err(|e| e.to_string())?;
        let destination = import_dir.join(if cfg!(windows) {
            format!("{binary_name}.exe")
        } else {
            binary_name.to_string()
        });
        let same_file = match (
            std::fs::canonicalize(&destination),
            std::fs::canonicalize(&path),
        ) {
            (Ok(destination), Ok(source)) => destination == source,
            _ => false,
        };
        if !same_file {
            std::fs::copy(&path, &destination).map_err(|e| format!("导入 Frp 失败：{e}"))?;
        }
        make_executable(&destination);
        let full = destination.to_string_lossy().to_string();
        let (frpc_path, frps_path) = if is_frps {
            (None, Some(full))
        } else {
            (Some(full), None)
        };

        let exec = sqlx::query(
            "INSERT INTO frp_downloads (version, os, arch, platform, file_name, frpc_path, frps_path, file_size, source) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'import') \
             ON CONFLICT(version, platform) DO UPDATE SET \
                frpc_path = COALESCE(excluded.frpc_path, frp_downloads.frpc_path), \
                frps_path = COALESCE(excluded.frps_path, frp_downloads.frps_path), \
                file_size = CASE WHEN excluded.file_size > 0 THEN excluded.file_size ELSE frp_downloads.file_size END, \
                source = 'import', updated_at = datetime('now', 'localtime')",
        )
        .bind(&version)
        .bind(&os)
        .bind(&arch)
        .bind(&platform)
        .bind(&file_name)
        .bind(frpc_path)
        .bind(frps_path)
        .bind(size)
        .execute(pool)
        .await;

        match exec {
            Ok(_) => {
                if let Ok(row) = fetch_local(pool, &version, &platform).await {
                    result.push(row);
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }

    Ok(result)
}

const GITHUB_MIRROR: &str = "https://gh-proxy.com/";
const RELEASES_API: &str = "https://api.github.com/repos/fatedier/frp/releases?per_page=30";

fn http_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .user_agent("FrpcPilot/0.1 (+https://github.com/fatedier/frp)")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
}

/// 当前运行平台（os + arch），并映射为 frp 发行包的命名
/// 解析发行包文件名，返回 (版本, os, arch)
///
/// 形如 `frp_0.71.0_windows_amd64.zip` / `frp_0.71.0_linux_arm_hf.tar.gz`，
/// arch 部分可能包含下划线（如 arm_hf、mips_softfloat），故剩余部分整体拼接。
pub fn parse_asset(name: &str) -> Option<(String, String, String)> {
    let rest = name.strip_prefix("frp_")?;
    let rest = rest
        .strip_suffix(".tar.gz")
        .or_else(|| rest.strip_suffix(".zip"))?;
    let mut parts = rest.split('_');
    let version = parts.next()?.to_string();
    let os = parts.next()?.to_string();
    let arch = parts.collect::<Vec<_>>().join("_");
    if version.is_empty() || os.is_empty() || arch.is_empty() {
        return None;
    }
    Some((version, os, arch))
}

/// 从文件名中解析版本号（形如 0.71.0），返回带 v 前缀的版本号
/// 拉取 frp releases（镜像优先，失败回退直连）
async fn fetch_releases(client: &reqwest::Client) -> Result<Vec<Value>, String> {
    let urls = [
        format!("{GITHUB_MIRROR}{RELEASES_API}"),
        RELEASES_API.to_string(),
    ];
    let mut last_err = String::new();
    for url in urls {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(Value::Array(list)) => return Ok(list),
                Ok(_) => last_err = "返回数据格式异常".to_string(),
                Err(e) => last_err = e.to_string(),
            },
            Ok(resp) => last_err = format!("HTTP {}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
    }
    Err(format!("获取 Frp 版本列表失败：{last_err}"))
}

/// 发送下载进度事件
fn emit_progress(
    progress: &impl Fn(FrpDownloadProgress),
    payload: &FrpDownloadPayload,
    downloaded: u64,
    total: u64,
    status: &str,
    message: Option<&str>,
) {
    let percent = if total > 0 {
        ((downloaded as f64 / total as f64) * 100.0)
            .clamp(0.0, 100.0)
            .round() as u8
    } else {
        0
    };
    progress(FrpDownloadProgress {
        key: payload.file_name.clone(),
        version: payload.version.clone(),
        platform: payload.platform.clone(),
        downloaded,
        total,
        percent,
        status: status.to_string(),
        message: message.map(|m| m.to_string()),
    });
}

pub async fn releases(pool: &SqlitePool) -> Result<Vec<FrpRelease>, String> {
    let client = http_client().map_err(|error| error.to_string())?;
    let releases = fetch_releases(&client).await?;
    let locals = fetch_locals(pool)
        .await
        .map_err(|error| error.to_string())?;

    let (cur_os, cur_arch) = current_platform();
    let cur_platform = format!("{cur_os}_{cur_arch}");

    let mut list: Vec<FrpRelease> = Vec::new();
    let mut matched: HashSet<String> = HashSet::new();

    for rel in &releases {
        let version = rel
            .get("tag_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if version.is_empty() {
            continue;
        }
        let published_at = rel
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let Some(assets) = rel.get("assets").and_then(Value::as_array) else {
            continue;
        };

        for asset in assets {
            let name = asset
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let Some((_v, os, arch)) = parse_asset(name) else {
                continue;
            };
            let platform = format!("{os}_{arch}");
            let matches = os == cur_os && arch == cur_arch;

            let size = asset.get("size").and_then(Value::as_i64).unwrap_or(0);
            let download_count = asset
                .get("download_count")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let url = asset
                .get("browser_download_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();

            let local = locals
                .iter()
                .find(|l| l.version == version && l.platform == platform);
            if let Some(l) = local {
                matched.insert(format!("{}|{}", l.version, l.platform));
            }

            list.push(FrpRelease {
                version: version.clone(),
                os,
                arch,
                platform,
                file_name: name.to_string(),
                size,
                download_count,
                published_at: published_at.clone(),
                mirror_url: format!("{GITHUB_MIRROR}{url}"),
                download_url: url,
                downloaded: local.is_some(),
                is_current: matches,
                local_only: false,
                local_id: local.map(|l| l.id),
                frpc_path: local.and_then(|l| l.frpc_path.clone()),
                frps_path: local.and_then(|l| l.frps_path.clone()),
            });
        }
    }

    // 本机已下载 / 导入但未匹配到发行包的记录，单独作为本地卡片展示
    for l in &locals {
        if matched.contains(&format!("{}|{}", l.version, l.platform)) {
            continue;
        }
        list.push(FrpRelease {
            version: l.version.clone(),
            os: l.os.clone(),
            arch: l.arch.clone(),
            platform: l.platform.clone(),
            file_name: l.file_name.clone(),
            size: l.file_size,
            download_count: 0,
            published_at: String::new(),
            download_url: String::new(),
            mirror_url: String::new(),
            downloaded: true,
            is_current: l.platform == cur_platform,
            local_only: true,
            local_id: Some(l.id),
            frpc_path: l.frpc_path.clone(),
            frps_path: l.frps_path.clone(),
        });
    }

    // 当前平台优先，其次版本新到旧
    list.sort_by(|a, b| {
        let ap = a.platform == cur_platform;
        let bp = b.platform == cur_platform;
        bp.cmp(&ap)
            .then_with(|| b.published_at.cmp(&a.published_at))
            .then_with(|| b.version.cmp(&a.version))
    });

    Ok(list)
}

pub async fn download(
    paths: &StoragePaths,
    progress: &impl Fn(FrpDownloadProgress),
    pool: &SqlitePool,
    payload: &FrpDownloadPayload,
) -> Result<FrpDownload, String> {
    let client = http_client().map_err(|e| e.to_string())?;

    if payload.platform != format!("{}_{}", payload.os, payload.arch)
        || ![&payload.version, &payload.platform, &payload.file_name]
            .iter()
            .all(|name| version_directory(name) == **name)
    {
        return Err("发行包文件名或平台无效".into());
    }
    let ver_dir = paths.versions().join(&payload.version);
    let extract_dir = ver_dir.join(&payload.platform);
    tokio::fs::create_dir_all(&extract_dir)
        .await
        .map_err(|e| e.to_string())?;
    let archive_path = ver_dir.join(&payload.file_name);

    // 压缩包不存在（或为空）时才重新下载
    let need_download = match tokio::fs::metadata(&archive_path).await {
        Ok(meta) => meta.len() == 0,
        Err(_) => true,
    };
    if need_download {
        download_file(progress, &client, payload, &archive_path).await?;
    }

    // 已解压过则跳过解压
    if find_binary(&extract_dir, "frpc").is_none() && find_binary(&extract_dir, "frps").is_none() {
        emit_progress(progress, payload, 0, 0, "extracting", None);
        if let Err(error) = extract_archive(&archive_path, &extract_dir).await {
            let _ = tokio::fs::remove_file(&archive_path).await;
            return Err(error);
        }
    }

    let frpc = find_binary(&extract_dir, "frpc");
    let frps = find_binary(&extract_dir, "frps");
    if frpc.is_none() && frps.is_none() {
        return Err("解压完成，但未找到 frpc / frps 可执行文件".to_string());
    }
    if let Some(path) = &frpc {
        make_executable(path);
    }
    if let Some(path) = &frps {
        make_executable(path);
    }

    let size = tokio::fs::metadata(&archive_path)
        .await
        .map(|m| m.len() as i64)
        .unwrap_or(0);

    sqlx::query(
        "INSERT INTO frp_downloads (version, os, arch, platform, file_name, archive_path, frpc_path, frps_path, file_size, source) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'download') \
         ON CONFLICT(version, platform) DO UPDATE SET \
            file_name = excluded.file_name, archive_path = excluded.archive_path, \
            frpc_path = excluded.frpc_path, frps_path = excluded.frps_path, \
            file_size = excluded.file_size, source = 'download', \
            updated_at = datetime('now', 'localtime')",
    )
    .bind(&payload.version)
    .bind(&payload.os)
    .bind(&payload.arch)
    .bind(&payload.platform)
    .bind(&payload.file_name)
    .bind(archive_path.to_string_lossy().to_string())
    .bind(frpc.as_ref().map(|p| p.to_string_lossy().to_string()))
    .bind(frps.as_ref().map(|p| p.to_string_lossy().to_string()))
    .bind(size)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;

    emit_progress(progress, payload, 1, 1, "done", None);
    fetch_local(pool, &payload.version, &payload.platform)
        .await
        .map_err(|e| e.to_string())
}

/// 下载压缩包（镜像优先，失败回退直连），并持续上报进度
async fn download_file(
    progress: &impl Fn(FrpDownloadProgress),
    client: &reqwest::Client,
    payload: &FrpDownloadPayload,
    archive_path: &Path,
) -> Result<(), String> {
    let urls = [
        format!("{GITHUB_MIRROR}{}", payload.download_url),
        payload.download_url.clone(),
    ];
    let mut last_err = String::new();
    let partial_path = archive_path.with_extension("part");

    for url in urls {
        match client.get(&url).send().await {
            Ok(resp) if resp.status().is_success() => {
                let total = resp.content_length().unwrap_or(0);
                let mut file = tokio::fs::File::create(&partial_path)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut downloaded: u64 = 0;
                let mut stream = resp.bytes_stream();
                let mut stream_err: Option<String> = None;
                emit_progress(progress, payload, 0, total, "downloading", None);

                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(bytes) => {
                            file.write_all(&bytes).await.map_err(|e| e.to_string())?;
                            downloaded += bytes.len() as u64;
                            emit_progress(
                                progress,
                                payload,
                                downloaded,
                                total,
                                "downloading",
                                None,
                            );
                        }
                        Err(e) => {
                            stream_err = Some(e.to_string());
                            break;
                        }
                    }
                }

                if let Some(err) = stream_err {
                    // 本次下载中断，清理残缺文件后尝试下一个源
                    let _ = file.shutdown().await;
                    drop(file);
                    let _ = tokio::fs::remove_file(&partial_path).await;
                    last_err = err;
                    continue;
                }

                file.flush().await.map_err(|error| error.to_string())?;
                drop(file);
                tokio::fs::rename(&partial_path, archive_path)
                    .await
                    .map_err(|error| error.to_string())?;
                return Ok(());
            }
            Ok(resp) => last_err = format!("HTTP {}", resp.status()),
            Err(e) => last_err = e.to_string(),
        }
    }

    Err(format!("下载失败：{last_err}"))
}

/// 解压发行包。Windows 为 zip、类 Unix 为 tar.gz，统一使用系统 tar 命令
/// （Windows 10+ 内置 bsdtar，可同时处理 zip 与 tar.gz）
async fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let archive = archive.to_path_buf();
    let dest = dest.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let output = std::process::Command::new("tar")
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(&dest)
            .output()
            .map_err(|e| format!("调用 tar 解压失败：{e}"))?;
        if !output.status.success() {
            return Err(format!(
                "解压失败：{}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 在目录中递归查找 frpc / frps 可执行文件
fn find_binary(dir: &Path, stem: &str) -> Option<PathBuf> {
    let stem_lower = stem.to_ascii_lowercase();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Some(name) = path
                .file_name()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
            else {
                continue;
            };
            if name == stem_lower || name == format!("{stem_lower}.exe") {
                return Some(path);
            }
        }
    }
    None
}

pub async fn probe_client(
    pool: &SqlitePool,
    download_id: Option<i64>,
) -> Result<Option<super::server_probe::ProbeClient>, String> {
    let (os, arch) = current_platform();
    let clients = sqlx::query_as::<_, (String, Option<String>, String, String)>(
        "SELECT version, frpc_path, os, arch FROM frp_downloads \
         WHERE (? IS NULL OR id = ?) ORDER BY created_at DESC, id DESC",
    )
    .bind(download_id)
    .bind(download_id)
    .fetch_all(pool)
    .await
    .map_err(|error| error.to_string())?;
    Ok(clients
        .into_iter()
        .find_map(|(version, path, client_os, client_arch)| {
            let path = path.filter(|path| !path.trim().is_empty())?;
            (client_os == os && client_arch == arch && std::path::Path::new(&path).is_file())
                .then_some(super::server_probe::ProbeClient { version, path })
        }))
}
