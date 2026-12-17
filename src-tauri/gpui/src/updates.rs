use semver::Version;
use serde_json::Value;
use std::time::Duration;

const FEED: &str = "https://api.github.com/repos/SparksFly91/FrpcPilot/releases/tags/gpui-preview";
const RELEASE: &str = "https://github.com/SparksFly91/FrpcPilot/releases/tag/gpui-preview";

pub struct Update {
    pub version: Version,
    pub url: String,
}

pub async fn check() -> Result<Option<Update>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("FrpcPilot-GPUI-Preview")
        .build()
        .map_err(|error| error.to_string())?;
    let release = client
        .get(FEED)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if release.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("The GPUI preview update channel has not been published".into());
    }
    let release: Value = release
        .error_for_status()
        .map_err(|error| error.to_string())?
        .json()
        .await
        .map_err(|error| error.to_string())?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("valid package version");
    let Some(version) = release["name"]
        .as_str()
        .and_then(|name| name.strip_prefix("FrpcPilot GPUI Preview "))
        .and_then(|version| Version::parse(version).ok())
        .filter(|_| release["prerelease"] == true && release["tag_name"] == "gpui-preview")
    else {
        return Err("Invalid GPUI preview release metadata".into());
    };
    Ok((version > current).then(|| Update {
        version,
        url: RELEASE.into(),
    }))
}
