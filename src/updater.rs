//! Tells the user when a newer release is available on GitHub.
//!
//! Installing it is left to the package manager or the installer.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use semver::Version;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::app::state::SharedState;

const GITHUB_API_URL: &str = "https://api.github.com/repos/jmmanzano/alquife/releases/latest";
const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// GitHub Release API response
#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
}

/// Update check state
#[derive(Debug, Serialize, Deserialize)]
struct UpdateState {
    /// Last checked version
    last_checked_version: String,
    /// Timestamp of last check
    last_check_time: i64,
}

impl UpdateState {
    fn file_path() -> Option<PathBuf> {
        crate::config::paths::config_dir().map(|dir| dir.join(".update_check"))
    }

    fn load() -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(Self::file_path()?).ok()?).ok()
    }

    fn save(&self) -> Result<()> {
        let path = Self::file_path().context("Could not determine config directory")?;
        std::fs::write(path, serde_json::to_string(self)?)?;
        Ok(())
    }
}

/// Check for a newer release, at most once a day, and show a notice if there is one
pub async fn check_for_update(current_version: &str, state: SharedState) -> Result<()> {
    let now = chrono::Local::now().timestamp();
    let tag = match UpdateState::load() {
        Some(last) if now - last.last_check_time < CHECK_INTERVAL_SECS => last.last_checked_version,
        _ => {
            let tag = fetch_latest_release().await?.tag_name;
            UpdateState { last_checked_version: tag.clone(), last_check_time: now }.save()?;
            tag
        }
    };

    if is_newer(&tag, current_version)? {
        info!("New version available: {} -> {}", current_version, tag);
        // Let the messages of the start go first
        tokio::time::sleep(Duration::from_secs(5)).await;
        state.write().await.notify_for(
            format!("Alquife {} is available at github.com/jmmanzano/alquife/releases", tag),
            false,
            Duration::from_secs(10),
        );
    }
    Ok(())
}

/// Fetch latest release info from GitHub
async fn fetch_latest_release() -> Result<GitHubRelease> {
    let release = reqwest::Client::new()
        .get(GITHUB_API_URL)
        .header("User-Agent", "alquife")
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(release)
}

fn is_newer(tag: &str, current: &str) -> Result<bool> {
    let latest = Version::parse(tag.trim_start_matches('v')).context("Invalid release version")?;
    let current = Version::parse(current).context("Invalid current version")?;
    Ok(latest > current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_release_tags() {
        assert!(is_newer("v0.0.10", "0.0.9").unwrap());
        assert!(!is_newer("v0.0.9", "0.0.9").unwrap());
        assert!(!is_newer("0.0.8", "0.0.9").unwrap());
        assert!(is_newer("latest", "0.0.9").is_err());
    }
}
