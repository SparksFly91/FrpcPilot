//! 自动更新契约：沿用 v1 的 `latest.json` 格式与 minisign 公钥。
//!
//! 设置页读取发行信息。下载、签名验证和安装由独立的更新流程负责。

use std::time::Duration;

use frpcpilot_core::HttpClient;
use semver::Version;

/// 更新检查端点（镜像优先，失败回退 GitHub 直连）。
pub const UPDATE_ENDPOINTS: [&str; 2] = [
    "https://ghproxy.net/https://github.com/SparksFly91/FrpcPilot/releases/latest/download/latest.json",
    "https://github.com/SparksFly91/FrpcPilot/releases/latest/download/latest.json",
];

/// 与 v1 `tauri.conf.json` 一致的公钥（base64 编码的 minisign 公钥）。
pub const UPDATE_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEU0REVGMTREODFFOTI2MUEKUldRYUp1bUJUZkhlNU1qRmlPQm5xSmdQd24waFltVmNtTjlUallYVmdva1VGNkp5bTVGcVlsZUgK";

/// 更新流程状态机。
#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    Available,
    Downloading {
        downloaded: u64,
        total: u64,
    },
    Verifying,
    ReadyToRestart,
    Failed(String),
}

/// `latest.json` 的平台条目。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PlatformUpdate {
    pub url: String,
    pub signature: String,
}

/// `latest.json` 描述。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct LatestRelease {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub platforms: std::collections::BTreeMap<String, PlatformUpdate>,
}

fn version(value: &str) -> Result<Version, semver::Error> {
    Version::parse(value.trim().trim_start_matches('v'))
}

pub fn same_version(left: &str, right: &str) -> bool {
    match (version(left), version(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

pub async fn check(http: &HttpClient, current: &str) -> Result<Option<LatestRelease>, String> {
    let current = version(current).map_err(|error| error.to_string())?;
    let mut last_error = String::new();
    for endpoint in UPDATE_ENDPOINTS {
        match fetch_manifest(http, endpoint).await {
            Ok(release) => match version(&release.version) {
                Ok(latest) => {
                    return Ok(latest.cmp_precedence(&current).is_gt().then_some(release));
                }
                Err(error) => last_error = error.to_string(),
            },
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

async fn fetch_manifest(http: &HttpClient, endpoint: &str) -> Result<LatestRelease, String> {
    const MAX_SIZE: usize = 512 * 1024;
    let mut response = http
        .raw()
        .get(endpoint)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if bytes.len() + chunk.len() > MAX_SIZE {
            return Err("Update manifest is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_original_manifest_versions_semantically() {
        assert!(same_version("v2.3.0", "2.3.0"));
        assert!(!same_version("bad", "bad"));
        let installed = version("2.0.0").unwrap();
        assert!(
            version("v2.10.0")
                .unwrap()
                .cmp_precedence(&version("2.9.0").unwrap())
                .is_gt()
        );
        assert!(
            version("2.0.0-beta.2")
                .unwrap()
                .cmp_precedence(&installed)
                .is_lt()
        );
        assert!(
            version("2.0.0+build.1")
                .unwrap()
                .cmp_precedence(&installed)
                .is_eq()
        );
    }
}
