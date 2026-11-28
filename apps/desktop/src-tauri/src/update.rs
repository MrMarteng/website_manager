//! Online update: checking GitHub for a newer release and installing it.
//!
//! Releases publish a `latest.json` (written by `.github/scripts/release.py`). The check reads
//! it directly, so it works on every platform; installing uses the Tauri updater, which verifies
//! the update's signature against the public key in `tauri.conf.json`. Every installed package
//! type we ship updates itself: the Windows installers, the macOS app, the `AppImage` and the
//! Debian package (the system asks for the administrator password there). Development builds and
//! unknown package types link to the release page instead.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Update manifest of the newest regular release.
pub const LATEST_URL: &str =
    "https://github.com/MrMarteng/website_manager/releases/latest/download/latest.json";
/// Release page of a version, for downloading by hand.
const RELEASE_PAGE: &str = "https://github.com/MrMarteng/website_manager/releases/tag/v";
/// Upper limit for the check, so a slow network never blocks the app.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// A newer version than the running one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    /// Version available.
    pub version: String,
    /// Version running now.
    pub current: String,
    /// Release notes (Markdown from the changelog).
    pub notes: String,
    /// Publication time (RFC 3339), if known.
    pub date: Option<String>,
    /// Whether this installation can update itself; otherwise the user downloads it.
    pub can_install: bool,
    /// Release page for downloading by hand.
    pub page: String,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: String,
    pub_date: Option<String>,
}

/// Parses `1.2.3` (an optional leading `v` is ignored); `None` for anything else.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let version = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(version)
}

/// Whether `available` is a newer version than `current`.
#[must_use]
pub fn is_newer(available: &str, current: &str) -> bool {
    match (parse_version(available), parse_version(current)) {
        (Some(available), Some(current)) => available > current,
        _ => false,
    }
}

/// Whether this installation can replace itself: a release build installed from one of the
/// package types the release publishes an update for.
#[must_use]
pub fn can_install_here() -> bool {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    !cfg!(debug_assertions)
        && matches!(
            bundle_type(),
            Some(
                BundleType::Nsis
                    | BundleType::Msi
                    | BundleType::App
                    | BundleType::AppImage
                    | BundleType::Deb
            )
        )
}

/// Release page of `version`; `None` for anything that is not a plain version number.
#[must_use]
pub fn release_page(version: &str) -> Option<String> {
    parse_version(version)
        .map(|(major, minor, patch)| format!("{RELEASE_PAGE}{major}.{minor}.{patch}"))
}

/// Interprets a downloaded manifest for the running `current` version.
///
/// # Errors
/// Fails if the manifest is not valid JSON or has no valid version.
pub fn evaluate(manifest: &str, current: &str) -> Result<Option<UpdateInfo>, String> {
    let manifest: Manifest =
        serde_json::from_str(manifest).map_err(|e| format!("code:update-check-failed {e}"))?;
    let page = release_page(&manifest.version)
        .ok_or_else(|| format!("code:update-check-failed version {:?}", manifest.version))?;
    if !is_newer(&manifest.version, current) {
        return Ok(None);
    }
    Ok(Some(UpdateInfo {
        version: manifest.version,
        current: current.to_owned(),
        notes: manifest.notes,
        date: manifest.pub_date,
        can_install: can_install_here(),
        page,
    }))
}

/// Downloads the manifest of the newest release and compares it with `current`. No release
/// with a manifest yet counts as "no update".
///
/// # Errors
/// Fails if GitHub cannot be reached or the manifest is invalid.
pub fn check(current: &str) -> Result<Option<UpdateInfo>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(CHECK_TIMEOUT))
        .build()
        .into();
    let text = match agent.get(LATEST_URL).call() {
        Ok(response) => response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("code:update-check-failed {e}"))?,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(format!("code:update-check-failed {error}")),
    };
    evaluate(&text, current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_numerically() {
        assert!(is_newer("0.10.0", "0.9.3"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("v0.7.0", "0.6.0"));
        assert!(!is_newer("0.6.0", "0.6.0"));
        assert!(!is_newer("0.5.9", "0.6.0"));
        assert!(!is_newer("0.7.0-beta", "0.6.0"));
        assert!(!is_newer("garbage", "0.6.0"));
    }

    #[test]
    fn manifests_are_evaluated() {
        let manifest = r#"{"version":"0.7.0","notes":"Online update.","pub_date":"2026-11-28T12:00:00Z","platforms":{}}"#;
        let update = evaluate(manifest, "0.6.0").unwrap().unwrap();
        assert_eq!(update.version, "0.7.0");
        assert_eq!(update.current, "0.6.0");
        assert_eq!(update.notes, "Online update.");
        assert_eq!(
            update.page,
            "https://github.com/MrMarteng/website_manager/releases/tag/v0.7.0"
        );
        assert_eq!(evaluate(manifest, "0.7.0").unwrap(), None);
        assert!(evaluate("{}", "0.6.0").is_err());
        assert!(evaluate(r#"{"version":"../x"}"#, "0.6.0").is_err());
    }
}
