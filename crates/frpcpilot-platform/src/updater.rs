//! Fetch and verify the signed GPUI update manifest.

use std::collections::BTreeMap;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use frpcpilot_core::HttpClient;
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::Deserialize;

mod install;
pub use install::StagedUpdate;

const RELEASES_PAGE: &str = "https://github.com/SparksFly91/FrpcPilot/releases";
const MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/SparksFly91/FrpcPilot/gpui-updates/manifest.json";
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LatestRelease {
    pub version: String,
    pub notes: String,
    pub url: String,
    download: ReleaseDownload,
}

#[derive(Deserialize)]
struct ManifestPackage {
    sha256: String,
    size: u64,
}

#[derive(Debug, Clone)]
struct ReleaseDownload {
    url: String,
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct SignedEnvelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    channel: String,
    version: Version,
    notes: String,
    packages: BTreeMap<String, ManifestPackage>,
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
    let public_key = option_env!("FRPCPILOT_UPDATE_PUBLIC_KEY")
        .filter(|key| !key.is_empty())
        .ok_or("This build has no FrpcPilot update public key")?;
    let public_key = URL_SAFE_NO_PAD
        .decode(public_key)
        .map_err(|_| "Invalid FrpcPilot update public key")?;
    let public_key: [u8; 32] = public_key
        .try_into()
        .map_err(|_| "Invalid FrpcPilot update public key length")?;

    let direct = match fetch_manifest(http, MANIFEST_URL, &public_key).await {
        Ok(manifest) => return select_update(manifest, &current, package),
        Err(error) => error,
    };
    let mirror = HttpClient::mirror_url(MANIFEST_URL);
    let manifest = fetch_manifest(http, &mirror, &public_key)
        .await
        .map_err(|error| format!("{direct} (mirror: {error})"))?;
    select_update(manifest, &current, package)
}

fn verify_manifest(bytes: &[u8], public_key: &[u8; 32]) -> Result<Manifest, String> {
    let envelope: SignedEnvelope = serde_json::from_slice(bytes)
        .map_err(|error| format!("Invalid signed update envelope: {error}"))?;
    let signature = STANDARD
        .decode(envelope.signature)
        .map_err(|_| "Invalid update signature encoding")?;
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(envelope.payload.as_bytes(), &signature)
        .map_err(|_| "Update manifest signature verification failed")?;

    let manifest: Manifest = serde_json::from_str(&envelope.payload)
        .map_err(|error| format!("Invalid update manifest: {error}"))?;
    if manifest.schema != 1 || manifest.channel != "frpcpilot-gpui-stable" {
        return Err("Unsupported update manifest schema or channel".into());
    }
    if manifest.version.major < 2
        || !manifest.version.pre.is_empty()
        || !manifest.version.build.is_empty()
    {
        return Err("Invalid stable GPUI version in update manifest".into());
    }
    Ok(manifest)
}

fn select_update(
    manifest: Manifest,
    current: &Version,
    package: &str,
) -> Result<Option<LatestRelease>, String> {
    if !manifest.version.cmp_precedence(current).is_gt() {
        return Ok(None);
    }
    let asset = manifest
        .packages
        .get(package)
        .ok_or_else(|| format!("Update manifest is missing {package}"))?;
    if asset.size == 0
        || asset.sha256.len() != 64
        || !asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(format!("Invalid update package metadata for {package}"));
    }
    let version = format!("v{}", manifest.version);
    Ok(Some(LatestRelease {
        url: format!("{RELEASES_PAGE}/tag/{version}"),
        download: ReleaseDownload {
            url: format!("{RELEASES_PAGE}/download/{version}/{package}"),
            sha256: asset.sha256.to_ascii_lowercase(),
            size: asset.size,
        },
        notes: manifest.notes,
        version,
    }))
}

async fn fetch_manifest(
    http: &HttpClient,
    endpoint: &str,
    public_key: &[u8; 32],
) -> Result<Manifest, String> {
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
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("Update manifest is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    verify_manifest(&bytes, public_key)
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    use serde_json::json;

    use super::*;

    const WINDOWS: &str = "FrpcPilot-windows-x64.zip";

    fn payload() -> serde_json::Value {
        json!({
            "schema": 1,
            "channel": "frpcpilot-gpui-stable",
            "version": "2.10.0",
            "notes": "发布说明\n第二行",
            "packages": { (WINDOWS): { "size": 123, "sha256": "b1".repeat(32) } }
        })
    }

    fn signed(payload: &serde_json::Value) -> (serde_json::Value, [u8; 32]) {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let payload = payload.to_string();
        let signature = STANDARD.encode(key.sign(payload.as_bytes()));
        let envelope = json!({ "payload": payload, "signature": signature });
        (envelope, key.public_key().as_ref().try_into().unwrap())
    }

    #[test]
    fn selects_a_newer_signed_platform_update() {
        let (envelope, key) = signed(&payload());
        let manifest = verify_manifest(envelope.to_string().as_bytes(), &key).unwrap();
        let update = select_update(manifest, &version("2.9.0").unwrap(), WINDOWS)
            .unwrap()
            .unwrap();
        assert_eq!(update.version, "v2.10.0");
        assert_eq!(update.notes, "发布说明\n第二行");
        assert_eq!(update.download.sha256, "b1".repeat(32));
        assert_eq!(update.download.size, 123);
        assert_eq!(
            update.download.url,
            format!("{RELEASES_PAGE}/download/v2.10.0/{WINDOWS}")
        );
    }

    #[test]
    fn rejects_modified_payload_and_untrusted_signing_key() {
        let (mut envelope, key) = signed(&payload());
        let wrong_key = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        assert!(
            verify_manifest(
                envelope.to_string().as_bytes(),
                wrong_key.public_key().as_ref().try_into().unwrap()
            )
            .is_err()
        );
        envelope["payload"] = json!(
            envelope["payload"]
                .as_str()
                .unwrap()
                .replace("2.10.0", "2.11.0")
        );
        assert!(verify_manifest(envelope.to_string().as_bytes(), &key).is_err());
    }

    #[test]
    fn rejects_other_channels_and_prereleases_and_prevents_downgrades() {
        for (field, value) in [
            ("channel", "other"),
            ("version", "3.0.0-beta.1"),
            ("version", "1.99.0"),
        ] {
            let mut payload = payload();
            payload[field] = json!(value);
            let (envelope, key) = signed(&payload);
            assert!(verify_manifest(envelope.to_string().as_bytes(), &key).is_err());
        }
        let (envelope, key) = signed(&payload());
        for current in ["2.10.0", "2.11.0"] {
            let manifest = verify_manifest(envelope.to_string().as_bytes(), &key).unwrap();
            assert!(
                select_update(manifest, &version(current).unwrap(), WINDOWS)
                    .unwrap()
                    .is_none()
            );
        }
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
