//! HTTP 基础设施：统一 User-Agent、超时、镜像回退与流式下载。

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use tokio::io::AsyncWriteExt;

use crate::error::{CoreError, Result};

/// GitHub 镜像加速前缀（国内访问 GitHub 不稳定，拉取版本与下载统一走镜像）。
pub const GITHUB_MIRROR: &str = "https://gh-proxy.com/";
pub const USER_AGENT: &str = "FrpcPilot/0.1 (+https://github.com/fatedier/frp)";

/// 共享的异步 HTTP 客户端。
#[derive(Clone)]
pub struct HttpClient {
    client: reqwest::Client,
}

impl HttpClient {
    pub fn new() -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { client })
    }

    pub fn raw(&self) -> &reqwest::Client {
        &self.client
    }

    /// 拼接镜像地址。
    pub fn mirror_url(url: &str) -> String {
        format!("{GITHUB_MIRROR}{url}")
    }

    /// 请求 JSON，镜像优先，失败后回退直连。
    pub async fn get_json_mirrored<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let mut last_error = String::new();
        for target in [Self::mirror_url(url), url.to_string()] {
            match self
                .client
                .get(&target)
                .timeout(Duration::from_secs(25))
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => match resp.json::<T>().await {
                    Ok(value) => return Ok(value),
                    Err(e) => last_error = e.to_string(),
                },
                Ok(resp) => last_error = format!("HTTP {}", resp.status()),
                Err(e) => last_error = e.to_string(),
            }
        }
        Err(CoreError::Message(format!("请求失败：{last_error}")))
    }

    /// 从候选 URL 列表依次尝试下载并写入目标文件。
    /// `on_progress(downloaded, total)` 用于回传进度（total 为 0 表示未知）。
    pub async fn download_to_file<F>(
        &self,
        urls: &[String],
        destination: &Path,
        max_bytes: u64,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64, u64) + Send,
    {
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = partial_path(destination);
        let mut last_error = String::new();

        for url in urls {
            match self.client.get(url).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let total = resp.content_length().unwrap_or(0);
                    match stream_to_file(resp, &temp, total, max_bytes, &mut on_progress).await {
                        Ok(downloaded) => {
                            tokio::fs::rename(&temp, destination).await?;
                            return Ok(downloaded);
                        }
                        Err(e) => {
                            let _ = tokio::fs::remove_file(&temp).await;
                            last_error = e.to_string();
                        }
                    }
                }
                Ok(resp) => last_error = format!("HTTP {}", resp.status()),
                Err(e) => last_error = e.to_string(),
            }
        }
        Err(CoreError::Message(format!("下载失败：{last_error}")))
    }
}

fn partial_path(destination: &Path) -> PathBuf {
    let mut name = destination.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    destination.with_file_name(name)
}

async fn stream_to_file<F>(
    response: reqwest::Response,
    temp: &Path,
    total: u64,
    max_bytes: u64,
    on_progress: &mut F,
) -> Result<u64>
where
    F: FnMut(u64, u64) + Send,
{
    if total > max_bytes {
        return Err(CoreError::Message("下载大小超过预期".into()));
    }
    let mut file = tokio::fs::File::create(temp).await?;
    let mut stream = response.bytes_stream();
    let mut downloaded: u64 = 0;
    on_progress(0, total);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| CoreError::Message(e.to_string()))?;
        downloaded += chunk.len() as u64;
        if downloaded > max_bytes {
            return Err(CoreError::Message("下载大小超过预期".into()));
        }
        file.write_all(&chunk).await?;
        on_progress(downloaded, total);
    }
    if total != 0 && downloaded != total {
        return Err(CoreError::Message("下载大小与响应头不一致".into()));
    }
    file.flush().await?;
    file.sync_all().await?;
    Ok(downloaded)
}
