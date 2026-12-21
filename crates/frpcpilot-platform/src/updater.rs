//! 检查 GitHub Releases 上已发布的 GPUI 安装包。

use std::time::Duration;

mod install;
pub use install::StagedUpdate;

use frpcpilot_core::HttpClient;
use semver::Version;
use serde::Deserialize;

const RELEASES_PAGE: &str = "https://github.com/SparksFly91/FrpcPilot/releases";
const RELEASES_API: &str =
    "https://api.github.com/repos/SparksFly91/FrpcPilot/releases?per_page=30";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LatestRelease {
    pub version: String,
    pub notes: String,
    pub url: String,
    download: Option<ReleaseDownload>,
}

#[derive(Debug, Clone)]
struct ReleaseDownload {
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    size: u64,
    state: String,
    digest: Option<String>,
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

fn package_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("FrpcPilot-windows-x64.zip"),
        ("macos", "aarch64") => Some("FrpcPilot-macos-arm64.dmg"),
        ("linux", "x86_64") => Some("FrpcPilot-linux-x64.tar.gz"),
        _ => None,
    }
}

pub async fn check(http: &HttpClient, current: &str) -> Result<Option<LatestRelease>, String> {
    let current = version(current).map_err(|error| error.to_string())?;
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let package = package_for(os, arch)
        .ok_or_else(|| format!("FrpcPilot release packages are unavailable for {os}/{arch}"))?;

    let (releases, trusted) = match fetch_releases(http, RELEASES_API).await {
        Ok(releases) => (releases, true),
        Err(direct_error) => (
            fetch_releases(http, &HttpClient::mirror_url(RELEASES_API))
                .await
                .map_err(|mirror_error| format!("{direct_error} (mirror: {mirror_error})"))?,
            false,
        ),
    };
    let mut update = select_update(releases, &current, package);
    if !trusted && let Some(release) = &mut update {
        release.download = None;
    }
    Ok(update)
}

fn select_update(
    releases: Vec<GithubRelease>,
    current: &Version,
    package: &str,
) -> Option<LatestRelease> {
    let (version, release) = releases
        .into_iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
            let has_package = release
                .assets
                .iter()
                .any(|asset| asset.name == package && asset.state == "uploaded" && asset.size > 0);
            (version.major >= 2
                && version.pre.is_empty()
                && version.cmp_precedence(current).is_gt()
                && has_package)
                .then_some((version, release))
        })
        .max_by(|(left, _), (right, _)| left.cmp_precedence(right))?;

    Some(LatestRelease {
        version: release.tag_name,
        notes: release.body.unwrap_or_default(),
        url: format!("{RELEASES_PAGE}/tag/v{version}"),
        download: release.assets.into_iter().find_map(|asset| {
            let sha256 = asset.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
            (asset.name == package
                && asset.state == "uploaded"
                && asset.size > 0
                && sha256.len() == 64
                && sha256.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| ReleaseDownload {
                url: format!("{RELEASES_PAGE}/download/v{version}/{package}"),
                sha256,
                size: asset.size,
            })
        }),
    })
}

async fn fetch_releases(http: &HttpClient, endpoint: &str) -> Result<Vec<GithubRelease>, String> {
    let mut response = http
        .raw()
        .get(endpoint)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .and_then(|response| response.error_for_status())
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("GitHub Releases response is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = "FrpcPilot-windows-x64.zip";

    fn release(tag: &str, package: &str) -> GithubRelease {
        GithubRelease {
            tag_name: tag.into(),
            body: Some("Release notes".into()),
            draft: false,
            prerelease: false,
            assets: vec![GithubAsset {
                name: package.into(),
                state: "uploaded".into(),
                size: 1,
                digest: None,
            }],
        }
    }

    #[test]
    fn chooses_newest_compatible_published_release_by_version() {
        let mut draft = release("v2.13.0", WINDOWS);
        draft.draft = true;
        let mut prerelease = release("v2.12.0", WINDOWS);
        prerelease.prerelease = true;
        let mut pending = release("v2.11.0", WINDOWS);
        pending.assets[0].state = "new".into();
        let mut newest = release("v2.10.0", WINDOWS);
        let digest = "b1".repeat(32);
        newest.assets[0].digest = Some(format!("sha256:{digest}"));
        let update = select_update(
            vec![
                release("v1.99.0", WINDOWS),
                release("v2.9.0", WINDOWS),
                prerelease,
                newest,
                release("v3.0.0-alpha.1", WINDOWS),
                draft,
                pending,
                release("v2.14.0", "FrpcPilot-macos-arm64.dmg"),
            ],
            &version("2.0.0").unwrap(),
            WINDOWS,
        )
        .unwrap();
        assert_eq!(update.version, "v2.10.0");
        assert_eq!(update.notes, "Release notes");
        assert_eq!(update.url, format!("{RELEASES_PAGE}/tag/v2.10.0"));
        let download = update.download.unwrap();
        assert_eq!(download.sha256, digest);
        assert_eq!(
            download.url,
            format!("{RELEASES_PAGE}/download/v2.10.0/{WINDOWS}")
        );
    }

    #[test]
    fn ignores_current_and_legacy_releases() {
        assert!(
            select_update(
                vec![
                    release("v2.0.0+build.1", WINDOWS),
                    release("v1.99.0", WINDOWS),
                    release("nightly", WINDOWS),
                ],
                &version("2.0.0").unwrap(),
                WINDOWS,
            )
            .is_none()
        );
        assert!(same_version("v2.3.0", "2.3.0"));
        assert!(!same_version("bad", "bad"));
    }

    #[test]
    fn matches_the_three_release_packages() {
        assert_eq!(package_for("windows", "x86_64"), Some(WINDOWS));
        assert_eq!(
            package_for("macos", "aarch64"),
            Some("FrpcPilot-macos-arm64.dmg")
        );
        assert_eq!(
            package_for("linux", "x86_64"),
            Some("FrpcPilot-linux-x64.tar.gz")
        );
        assert_eq!(package_for("macos", "x86_64"), None);
    }
}
