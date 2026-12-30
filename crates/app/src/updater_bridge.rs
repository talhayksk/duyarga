//! Tauri updater bridge for the core's `UpdateTransport` boundary (#32, P0 -> P1).
//!
//! The core (`crates/core/src/update_cmd.rs`) owns the update state machine
//! (`appUpdate.check` -> `appUpdate.prepareInstall` -> `appUpdate.install`) and
//! never touches the network itself: every request/verify/install goes through
//! the injected `UpdateTransport`. This module implements that trait with
//! `tauri-plugin-updater`:
//!
//! - `fetch_latest`  -> `updater.check()`: one read-only GET of `latest.json`
//!   (endpoint + platform selection come from `plugins.updater` in
//!   `tauri.conf.json`). The plugin's version filter is a strict semver
//!   "strictly newer" gate ([`is_newer_release`]): a downgrade, an equal
//!   version or an unparseable version is rejected as an update. When nothing
//!   newer is offered the bridge reports the running version as latest so the
//!   core records `up_to_date`.
//! - `download_and_verify` -> `Update::download()`: downloads the package for
//!   the announced version and verifies the minisign signature against the
//!   embedded `plugins.updater.pubkey` (a signature failure is mapped to
//!   `UpdateTransportErrorKind::Signature` -> `APP_UPDATE_SIGNATURE`). With
//!   `plugins.updater.requireSignedVersion: true` the plugin also requires the
//!   signature's trusted comment to name the announced version, so a tampered
//!   `latest.json` cannot pair a new version number with an older, validly
//!   signed package.
//! - `install` -> `Update::install()`: verifies the bytes again, extracts the
//!   NSIS installer, launches it with `/P /UPDATE ...` and exits this process
//!   on Windows (Tauri's NSIS `/R` relaunches the new version). On other
//!   platforms `install` returns after replacing the app and this bridge
//!   relaunches with `AppHandle::restart()`.
//!
//! `install` runs on a dedicated thread: `tauri-plugin-updater` terminates the
//! Windows process from inside `install()`, and the core must first persist
//! `state = 'installing'` and emit `evt.appUpdate` after `install` returns.
//! The short delay below gives `update_cmd::run_install` time to commit the
//! state and emit the event before the installer takes over.

use duyarga_core::{
    AppUpdateLatest, DownloadedUpdate, SystemUpdateClock, UpdateClock, UpdateRuntime,
    UpdateTransport, UpdateTransportError, UpdateTransportErrorKind,
};
use std::cmp::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_updater::{Error as PluginError, Update, UpdaterExt};

/// Delay before the updater plugin launches the installer and exits the
/// process, so the core can persist `installing` and emit `evt.appUpdate`.
const INSTALL_LAUNCH_DELAY: Duration = Duration::from_millis(500);

/// `UpdateTransport` backed by `tauri-plugin-updater`.
pub struct TauriUpdaterTransport {
    app: AppHandle,
    /// Last checked update handle (manifest version + signature + download
    /// URL) so `download_and_verify`/`install` do not re-fetch `latest.json`.
    cached: Mutex<Option<(String, Update)>>,
}

impl TauriUpdaterTransport {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            cached: Mutex::new(None),
        }
    }

    /// Builds an updater from `plugins.updater` in `tauri.conf.json`. The
    /// comparator is a strict semver gate (S3-05): only a release that is
    /// strictly newer than the running version is returned by `check()`;
    /// downgrades, equal versions and unparseable versions are rejected here
    /// and again by the core state machine.
    fn check(&self) -> Result<Option<Update>, UpdateTransportError> {
        let updater = self
            .app
            .updater_builder()
            .version_comparator(|current, release| {
                is_newer_release(&release.version.to_string(), &current.to_string())
            })
            .build()
            .map_err(|err| map_plugin_error(Stage::Check, &err))?;
        tauri::async_runtime::block_on(updater.check()).map_err(|err| map_plugin_error(Stage::Check, &err))
    }

    /// Returns the update handle for `version`: from the cache when it matches,
    /// otherwise from a fresh `check()` (mapped to `NotAvailable` when the
    /// channel no longer offers that version).
    fn update_for(&self, version: &str) -> Result<Update, UpdateTransportError> {
        if let Some(found) = self.take_cached(version) {
            return Ok(found);
        }
        match self.check()? {
            Some(update) if update.version == version => Ok(update),
            _ => Err(UpdateTransportError::new(
                UpdateTransportErrorKind::NotAvailable,
                format!("the update channel no longer offers version {version}"),
            )),
        }
    }

    fn store_cached(&self, update: Update) {
        let version = update.version.clone();
        *self.cached.lock().unwrap_or_else(|e| e.into_inner()) = Some((version, update));
    }

    fn take_cached(&self, version: &str) -> Option<Update> {
        let mut guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_ref() {
            Some((cached_version, _)) if cached_version == version => {
                guard.take().map(|(_, update)| update)
            }
            _ => None,
        }
    }
}

impl UpdateTransport for TauriUpdaterTransport {
    fn fetch_latest(&self) -> Result<AppUpdateLatest, UpdateTransportError> {
        let update = match self.check()? {
            Some(update) => update,
            None => {
                // `check()` returned no update: the channel's `latest.json`
                // announces the running version, an older version or a
                // version that is not valid semver. Reject it as an update and
                // report the running version as latest so the core records
                // `up_to_date` (never `available`).
                let current = self.app.package_info().version.to_string();
                return Ok(AppUpdateLatest {
                    version: current,
                    notes: None,
                    pub_date: None,
                    signature: None,
                    url: None,
                });
            }
        };
        // `pub_date` is kept as the raw RFC 3339 string published in latest.json.
        let pub_date = update
            .raw_json
            .get("pub_date")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let latest = AppUpdateLatest {
            version: update.version.clone(),
            notes: update.body.clone(),
            pub_date,
            signature: Some(update.signature.clone()),
            url: Some(update.download_url.to_string()),
        };
        self.store_cached(update);
        Ok(latest)
    }

    fn download_and_verify(&self, version: &str) -> Result<DownloadedUpdate, UpdateTransportError> {
        let update = self.update_for(version)?;
        // `Update::download` downloads the announced asset and verifies its
        // minisign signature (and signed version) before returning the bytes.
        let bytes = tauri::async_runtime::block_on(update.download(|_chunk, _total| {}, || {}))
            .map_err(|err| map_plugin_error(Stage::Download, &err))?;
        let downloaded = DownloadedUpdate {
            version: update.version.clone(),
            bytes,
        };
        self.store_cached(update);
        Ok(downloaded)
    }

    fn install(&self, update: &DownloadedUpdate) -> Result<(), UpdateTransportError> {
        let handle = self.update_for(&update.version)?;
        let bytes = update.bytes.clone();
        let app = self.app.clone();
        std::thread::Builder::new()
            .name("duyarga-update-install".into())
            .spawn(move || {
                std::thread::sleep(INSTALL_LAUNCH_DELAY);
                match handle.install(&bytes) {
                    // Windows never reaches this line: the plugin launches the
                    // NSIS installer and exits the process. On other platforms
                    // the app was replaced in place, so relaunch it.
                    Ok(()) => app.restart(),
                    Err(err) => eprintln!("duyarga: application update install failed: {err}"),
                }
            })
            .map_err(|err| {
                UpdateTransportError::new(
                    UpdateTransportErrorKind::Failed,
                    format!("could not start the update installer thread: {err}"),
                )
            })?;
        Ok(())
    }
}

/// Production application-update runtime injected into the engine: the Tauri
/// updater transport with the system clock.
pub fn production_update_runtime(app: AppHandle) -> Arc<UpdateRuntime> {
    let clock: Arc<dyn UpdateClock> = Arc::new(SystemUpdateClock);
    Arc::new(UpdateRuntime::new(Arc::new(TauriUpdaterTransport::new(app)), clock))
}

#[derive(Clone, Copy)]
enum Stage {
    Check,
    Download,
}

/// Maps a `tauri-plugin-updater` error to the core's four update error kinds.
fn map_plugin_error(stage: Stage, err: &PluginError) -> UpdateTransportError {
    let kind = match err {
        PluginError::Reqwest(_) | PluginError::Network(_) | PluginError::Io(_) => {
            UpdateTransportErrorKind::Network
        }
        PluginError::Minisign(_)
        | PluginError::Base64(_)
        | PluginError::SignatureUtf8(_)
        | PluginError::SignedVersionMismatch { .. }
        | PluginError::MissingSignedVersion => UpdateTransportErrorKind::Signature,
        PluginError::ReleaseNotFound
        | PluginError::TargetNotFound(_)
        | PluginError::TargetsNotFound(_)
        | PluginError::UnsupportedArch
        | PluginError::UnsupportedOs => UpdateTransportErrorKind::NotAvailable,
        _ => match stage {
            Stage::Check => UpdateTransportErrorKind::Network,
            Stage::Download => UpdateTransportErrorKind::Failed,
        },
    };
    UpdateTransportError::new(kind, format!("updater: {err}"))
}

/// A pre-release identifier (SemVer 2.0.0 §11): numeric identifiers compare
/// numerically and sort before alphanumeric ones.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Text(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (PreId::Num(a), PreId::Num(b)) => a.cmp(b),
            (PreId::Num(_), PreId::Text(_)) => Ordering::Less,
            (PreId::Text(_), PreId::Num(_)) => Ordering::Greater,
            (PreId::Text(a), PreId::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Semver {
    core: (u64, u64, u64),
    pre: Vec<PreId>,
}

impl Semver {
    /// Parses `major.minor.patch[-prerelease][+build]` (optional leading `v`,
    /// build metadata ignored/validated). Returns `None` for anything else.
    fn parse(input: &str) -> Option<Self> {
        fn number(text: &str) -> Option<u64> {
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            text.parse::<u64>().ok()
        }
        let input = input.strip_prefix('v').unwrap_or(input);
        let (without_build, build) = match input.split_once('+') {
            Some((core, build)) => (core, Some(build)),
            None => (input, None),
        };
        if let Some(build) = build {
            let valid = !build.is_empty()
                && build.split('.').all(|id| {
                    !id.is_empty()
                        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                });
            if !valid {
                return None;
            }
        }
        let (core, pre) = match without_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = number(parts.next()?)?;
        let minor = number(parts.next()?)?;
        let patch = number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let mut pre_ids = Vec::new();
        if let Some(pre) = pre {
            if pre.is_empty() {
                return None;
            }
            for id in pre.split('.') {
                if id.is_empty()
                    || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return None;
                }
                if id.bytes().all(|b| b.is_ascii_digit()) {
                    pre_ids.push(PreId::Num(number(id)?));
                } else {
                    pre_ids.push(PreId::Text(id.to_string()));
                }
            }
        }
        Some(Semver { core: (major, minor, patch), pre: pre_ids })
    }
}

impl Ord for Semver {
    fn cmp(&self, other: &Self) -> Ordering {
        let core = self.core.cmp(&other.core);
        if core != Ordering::Equal {
            return core;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            // A release sorts after any of its pre-releases.
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                    let ord = a.cmp(b);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        }
    }
}

impl PartialOrd for Semver {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Update gate (S3-05): accepts a release only when it is a valid SemVer 2.0.0
/// version strictly greater than the running version. Downgrades, equal
/// versions and unparseable versions are rejected.
fn is_newer_release(latest: &str, current: &str) -> bool {
    match (Semver::parse(latest), Semver::parse(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_newer_release;

    #[test]
    fn accepts_strictly_newer_semver() {
        assert!(is_newer_release("0.1.1", "0.1.0"));
        assert!(is_newer_release("0.2.0", "0.1.9"));
        assert!(is_newer_release("1.0.0", "0.9.9"));
        assert!(is_newer_release("0.10.0", "0.9.0"));
        assert!(is_newer_release("v0.2.0", "0.1.0"));
        assert!(is_newer_release("0.2.0+build.5", "0.1.0"));
        assert!(is_newer_release("0.2.0-beta.1", "0.1.0"));
        assert!(is_newer_release("0.1.0", "0.1.0-rc.1"));
        assert!(is_newer_release("0.1.0-rc.2", "0.1.0-rc.1"));
        assert!(is_newer_release("0.1.0-beta", "0.1.0-alpha"));
        assert!(is_newer_release("0.1.0-alpha.2", "0.1.0-alpha.1"));
    }

    #[test]
    fn rejects_downgrade() {
        assert!(!is_newer_release("0.0.9", "0.1.0"));
        assert!(!is_newer_release("0.1.0", "0.2.0"));
        assert!(!is_newer_release("0.9.9", "1.0.0"));
        assert!(!is_newer_release("0.1.0-rc.1", "0.1.0"));
        assert!(!is_newer_release("1.0.0-alpha", "1.0.0-alpha.1"));
        assert!(!is_newer_release("0.1.0-alpha", "0.1.0-beta"));
    }

    #[test]
    fn rejects_equal_version() {
        assert!(!is_newer_release("0.1.0", "0.1.0"));
        assert!(!is_newer_release("v0.1.0", "0.1.0"));
        // Build metadata does not change precedence (SemVer 2.0.0 §10).
        assert!(!is_newer_release("0.1.0+build.5", "0.1.0"));
        assert!(!is_newer_release("0.1.0-rc.1", "0.1.0-rc.1"));
    }

    #[test]
    fn rejects_invalid_semver() {
        assert!(!is_newer_release("", "0.1.0"));
        assert!(!is_newer_release("0.2.0", ""));
        assert!(!is_newer_release("not-a-version", "0.1.0"));
        assert!(!is_newer_release("0.2.0", "unknown"));
        assert!(!is_newer_release("0.2", "0.1.0"));
        assert!(!is_newer_release("0.2.0.1", "0.1.0"));
        assert!(!is_newer_release("0.2.0-", "0.1.0"));
        assert!(!is_newer_release("0.2.0+", "0.1.0"));
        assert!(!is_newer_release("0.2.0-beta..1", "0.1.0"));
        assert!(!is_newer_release(" 0.2.0", "0.1.0"));
        assert!(!is_newer_release("0.2.0", "0.1.0+bad build"));
        assert!(!is_newer_release("v", "0.1.0"));
        assert!(!is_newer_release("0.99999999999999999999.0", "0.1.0"));
    }
}
