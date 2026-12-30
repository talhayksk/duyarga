//! Browser native-messaging host manifest installation (architecture 13.4,
//! 5.8).
//!
//! Host name `com.duyarga.bridge`; host executable `<exe dir>/duyarga-nm-host
//! (.exe)`; fixed extension ids give the browser permission list:
//! - Chrome/Edge manifest: `allowed_origins: ["chrome-extension://<ext_id>/"]`;
//! - Firefox manifest: `allowed_extensions: ["duyarga@duyarga.app"]`.
//!
//! Install locations:
//! - Windows: manifest JSON under `{data_dir}/nm-manifests/<browser>/` and the
//!   default value of `HKCU\Software\{Google\Chrome,Microsoft\Edge,Mozilla}\
//!   NativeMessagingHosts\com.duyarga.bridge` points at it (registry writes go
//!   through the injectable [`RegistryWriter`], never a child process);
//! - macOS: `~/Library/Application Support/{Google/Chrome,Microsoft Edge,
//!   Mozilla}/NativeMessagingHosts/com.duyarga.bridge.json`;
//! - Linux: `~/.config/{google-chrome,microsoft-edge}/NativeMessagingHosts/
//!   com.duyarga.bridge.json` and `~/.mozilla/native-messaging-hosts/...`.
//!
//! D activation calls [`ensure_host_manifest`]; a failure never disables D
//! (the extension is optional, #28).

use serde::Serialize;
use std::path::{Path, PathBuf};

/// Fixed native messaging host name (5.8).
pub const NM_HOST_NAME: &str = "com.duyarga.bridge";
/// Fixed Firefox extension id (5.8).
pub const FIREFOX_EXTENSION_ID: &str = "duyarga@duyarga.app";
/// Fixed Chrome/Edge extension id derived from the extension manifest `key`
/// (packages/extension/keys/chrome-key.json: SHA-256(DER) first 16 bytes mapped
/// to a-p). Overridable with `DUYARGA_EXTENSION_ID` and as a parameter of the
/// testable `*_with` functions.
pub const DEFAULT_CHROME_EXTENSION_ID: &str = "ocjmidhlcjendanhhifhfbfebmoldoin";
/// Environment override for the Chromium extension id.
pub const EXTENSION_ID_ENV: &str = "DUYARGA_EXTENSION_ID";
/// Host executable file name beside the Duyarga executable.
pub const NM_HOST_EXE_NAME: &str = if cfg!(windows) {
    "duyarga-nm-host.exe"
} else {
    "duyarga-nm-host"
};

const MANIFEST_FILE_NAME: &str = "com.duyarga.bridge.json";
const MANIFEST_DIR_NAME: &str = "nm-manifests";
const MANIFEST_DESCRIPTION: &str = "Duyarga browser bridge for module D web submission metadata (field types, file name and MIME only).";
const EXTENSION_ID_MAX_LEN: usize = 64;

/// Browsers the companion extension supports (Safari is out of v1.0 scope).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeHostBrowser {
    Chrome,
    Edge,
    Firefox,
}

/// All supported browsers in manifest install order.
pub const ALL_BROWSERS: [NativeHostBrowser; 3] = [
    NativeHostBrowser::Chrome,
    NativeHostBrowser::Edge,
    NativeHostBrowser::Firefox,
];

/// Manifest path layout of a platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestPlatform {
    Windows,
    MacOs,
    Linux,
}

impl NativeHostBrowser {
    pub fn key(self) -> &'static str {
        match self {
            NativeHostBrowser::Chrome => "chrome",
            NativeHostBrowser::Edge => "edge",
            NativeHostBrowser::Firefox => "firefox",
        }
    }
}

/// Platform of the running process.
pub fn current_platform() -> ManifestPlatform {
    #[cfg(windows)]
    {
        ManifestPlatform::Windows
    }
    #[cfg(target_os = "macos")]
    {
        ManifestPlatform::MacOs
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ManifestPlatform::Linux
    }
    #[cfg(not(any(windows, unix)))]
    {
        ManifestPlatform::Linux
    }
}

/// `chrome-extension://<ext_id>/` origin for Chrome/Edge manifests.
pub fn allowed_origin(ext_id: &str) -> String {
    format!("chrome-extension://{ext_id}/")
}

/// Validates the Chromium extension id: 1..=64 ASCII alphanumeric characters
/// (prevents injecting anything into `allowed_origins`).
pub fn validate_extension_id(ext_id: &str) -> Result<(), String> {
    if ext_id.is_empty() || ext_id.len() > EXTENSION_ID_MAX_LEN {
        return Err(format!(
            "extension id must be 1..={EXTENSION_ID_MAX_LEN} characters"
        ));
    }
    if !ext_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("extension id must be ASCII alphanumeric".to_string());
    }
    Ok(())
}

/// HKCU subkey of the NativeMessagingHosts registration for `browser`.
pub fn windows_registry_subkey(browser: NativeHostBrowser) -> &'static str {
    match browser {
        NativeHostBrowser::Chrome => r"Software\Google\Chrome\NativeMessagingHosts\com.duyarga.bridge",
        NativeHostBrowser::Edge => r"Software\Microsoft\Edge\NativeMessagingHosts\com.duyarga.bridge",
        NativeHostBrowser::Firefox => r"Software\Mozilla\NativeMessagingHosts\com.duyarga.bridge",
    }
}

/// Windows manifest file path (the registry default value points here).
pub fn windows_manifest_path(data_dir: &Path, browser: NativeHostBrowser) -> PathBuf {
    data_dir
        .join(MANIFEST_DIR_NAME)
        .join(browser.key())
        .join(MANIFEST_FILE_NAME)
}

/// macOS manifest path under the user's `Library/Application Support`.
pub fn macos_manifest_path(home: &Path, browser: NativeHostBrowser) -> PathBuf {
    let dir = match browser {
        NativeHostBrowser::Chrome => "Library/Application Support/Google/Chrome/NativeMessagingHosts",
        NativeHostBrowser::Edge => "Library/Application Support/Microsoft Edge/NativeMessagingHosts",
        NativeHostBrowser::Firefox => "Library/Application Support/Mozilla/NativeMessagingHosts",
    };
    home.join(dir).join(MANIFEST_FILE_NAME)
}

/// Linux manifest path under the user's home (`~/.config/...`, `~/.mozilla/...`).
pub fn linux_manifest_path(home: &Path, browser: NativeHostBrowser) -> PathBuf {
    let dir = match browser {
        NativeHostBrowser::Chrome => ".config/google-chrome/NativeMessagingHosts",
        NativeHostBrowser::Edge => ".config/microsoft-edge/NativeMessagingHosts",
        NativeHostBrowser::Firefox => ".mozilla/native-messaging-hosts",
    };
    home.join(dir).join(MANIFEST_FILE_NAME)
}

/// Manifest path for `browser` on `platform`.
pub fn manifest_path_for(
    platform: ManifestPlatform,
    home: &Path,
    data_dir: &Path,
    browser: NativeHostBrowser,
) -> PathBuf {
    match platform {
        ManifestPlatform::Windows => windows_manifest_path(data_dir, browser),
        ManifestPlatform::MacOs => macos_manifest_path(home, browser),
        ManifestPlatform::Linux => linux_manifest_path(home, browser),
    }
}

#[derive(Serialize)]
struct ChromiumManifest<'a> {
    name: &'a str,
    description: &'a str,
    path: String,
    #[serde(rename = "type")]
    transport: &'a str,
    allowed_origins: Vec<String>,
}

#[derive(Serialize)]
struct FirefoxManifest<'a> {
    name: &'a str,
    description: &'a str,
    path: String,
    #[serde(rename = "type")]
    transport: &'a str,
    allowed_extensions: Vec<String>,
}

/// Builds the manifest JSON for `browser`:
/// - Chrome/Edge: `allowed_origins: ["chrome-extension://<ext_id>/"]`;
/// - Firefox: `allowed_extensions: ["duyarga@duyarga.app"]` (5.8; the 13.4
///   table's parenthetical is inverted, Firefox rejects `allowed_origins`).
pub fn manifest_json(
    browser: NativeHostBrowser,
    nm_host_path: &Path,
    ext_id: &str,
) -> Result<String, String> {
    if !nm_host_path.is_absolute() {
        return Err(format!(
            "the native messaging host path must be absolute: {}",
            nm_host_path.display()
        ));
    }
    let host_path = nm_host_path.to_string_lossy().to_string();
    let json = match browser {
        NativeHostBrowser::Chrome | NativeHostBrowser::Edge => {
            validate_extension_id(ext_id)?;
            serde_json::to_string_pretty(&ChromiumManifest {
                name: NM_HOST_NAME,
                description: MANIFEST_DESCRIPTION,
                path: host_path,
                transport: "stdio",
                allowed_origins: vec![allowed_origin(ext_id)],
            })
        }
        NativeHostBrowser::Firefox => serde_json::to_string_pretty(&FirefoxManifest {
            name: NM_HOST_NAME,
            description: MANIFEST_DESCRIPTION,
            path: host_path,
            transport: "stdio",
            allowed_extensions: vec![FIREFOX_EXTENSION_ID.to_string()],
        }),
    }
    .map_err(|e| format!("cannot serialize native messaging manifest: {e}"))?;
    Ok(format!("{json}\n"))
}

/// Platform registry abstraction (HKCU `NativeMessagingHosts` default values).
/// Production uses `winreg` in this crate (no child process, no unsafe here);
/// tests inject an in-memory writer and never touch the real HKCU.
pub trait RegistryWriter: Send + Sync {
    /// Sets the default value (empty value name) of `subkey` under HKCU.
    fn set_default_value(&self, subkey: &str, value: &str) -> Result<(), String>;
    /// Deletes `subkey` under HKCU (a missing key is success).
    fn delete_key(&self, subkey: &str) -> Result<(), String>;
}

/// No-op registry for platforms without a Windows registry.
pub struct NullRegistry;

impl RegistryWriter for NullRegistry {
    fn set_default_value(&self, _subkey: &str, _value: &str) -> Result<(), String> {
        Err("the Windows registry is not available on this platform".to_string())
    }

    fn delete_key(&self, _subkey: &str) -> Result<(), String> {
        Ok(())
    }
}

/// Production HKCU registry writer (Windows only, safe `winreg` API).
#[cfg(windows)]
pub struct HkcuRegistryWriter;

#[cfg(windows)]
impl RegistryWriter for HkcuRegistryWriter {
    fn set_default_value(&self, subkey: &str, value: &str) -> Result<(), String> {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _disposition) = hkcu
            .create_subkey(subkey)
            .map_err(|e| format!("cannot create HKCU\\{subkey}: {e}"))?;
        key.set_value("", &value.to_string())
            .map_err(|e| format!("cannot set the default value of HKCU\\{subkey}: {e}"))
    }

    fn delete_key(&self, subkey: &str) -> Result<(), String> {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        match hkcu.delete_subkey_all(subkey) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("cannot delete HKCU\\{subkey}: {err}")),
        }
    }
}

/// Production registry writer of the running platform.
pub fn platform_registry() -> Box<dyn RegistryWriter> {
    #[cfg(windows)]
    {
        Box::new(HkcuRegistryWriter)
    }
    #[cfg(not(windows))]
    {
        Box::new(NullRegistry)
    }
}

/// One manifest written by [`ensure_host_manifest_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledManifest {
    pub browser: NativeHostBrowser,
    pub manifest_path: PathBuf,
    pub registry_key: Option<String>,
}

/// Writes the Chrome, Edge and Firefox host manifests (and, on Windows, the
/// HKCU `NativeMessagingHosts` default values through `registry`). The
/// parameterized implementation is shared by production and tests so all
/// three platform layouts are exercised on any host.
pub fn ensure_host_manifest_with(
    registry: &dyn RegistryWriter,
    platform: ManifestPlatform,
    home: &Path,
    data_dir: &Path,
    nm_host_path: &Path,
    ext_id: &str,
) -> Result<Vec<InstalledManifest>, String> {
    let mut installed = Vec::with_capacity(ALL_BROWSERS.len());
    for browser in ALL_BROWSERS {
        let content = manifest_json(browser, nm_host_path, ext_id)?;
        let path = manifest_path_for(platform, home, data_dir, browser);
        if !path.is_absolute() {
            return Err(format!(
                "the native messaging manifest path must be absolute: {}",
                path.display()
            ));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "cannot create the native messaging manifest directory {}: {e}",
                    parent.display()
                )
            })?;
        }
        std::fs::write(&path, content)
            .map_err(|e| format!("cannot write native messaging manifest {}: {e}", path.display()))?;
        let registry_key = match platform {
            ManifestPlatform::Windows => {
                let subkey = windows_registry_subkey(browser);
                registry.set_default_value(subkey, &path.to_string_lossy())?;
                Some(subkey.to_string())
            }
            ManifestPlatform::MacOs | ManifestPlatform::Linux => None,
        };
        installed.push(InstalledManifest {
            browser,
            manifest_path: path,
            registry_key,
        });
    }
    Ok(installed)
}

/// Removes the host manifests and, on Windows, the HKCU registration keys.
/// Missing files/keys are not an error (uninstall is idempotent).
pub fn uninstall_host_manifest_with(
    registry: &dyn RegistryWriter,
    platform: ManifestPlatform,
    home: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    let mut errors: Vec<String> = Vec::new();
    for browser in ALL_BROWSERS {
        let path = manifest_path_for(platform, home, data_dir, browser);
        if let Err(err) = std::fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!(
                    "cannot remove native messaging manifest {}: {err}",
                    path.display()
                ));
            }
        }
        if platform == ManifestPlatform::Windows {
            let subkey = windows_registry_subkey(browser);
            if let Err(err) = registry.delete_key(subkey) {
                errors.push(err);
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

/// The host executable beside the running executable (the Duyarga app or the
/// host itself).
pub fn default_nm_host_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot resolve the current executable: {e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "the current executable has no parent directory".to_string())?;
    Ok(dir.join(NM_HOST_EXE_NAME))
}

/// Chromium extension id: `DUYARGA_EXTENSION_ID` when set and valid, otherwise
/// the fixed id derived from the extension manifest `key`.
pub fn extension_id() -> String {
    if let Ok(value) = std::env::var(EXTENSION_ID_ENV) {
        let trimmed = value.trim();
        if validate_extension_id(trimmed).is_ok() {
            return trimmed.to_string();
        }
    }
    DEFAULT_CHROME_EXTENSION_ID.to_string()
}

/// Production entry point called by `approve_d_activate` (5.8, 13.4): writes
/// the Chrome/Edge/Firefox native messaging host manifests for `data_dir`
/// (and the HKCU keys on Windows). Errors are returned to the caller and never
/// disable D.
pub fn ensure_host_manifest(data_dir: &Path) -> Result<(), String> {
    let registry = platform_registry();
    let home = home_dir().ok_or_else(|| "cannot resolve the user home directory".to_string())?;
    let nm_host_path = default_nm_host_path()?;
    let ext_id = extension_id();
    ensure_host_manifest_with(
        registry.as_ref(),
        current_platform(),
        &home,
        data_dir,
        &nm_host_path,
        &ext_id,
    )
    .map(|_| ())
}

/// Production uninstall: removes the manifests and the HKCU keys.
pub fn uninstall_host_manifest(data_dir: &Path) -> Result<(), String> {
    let registry = platform_registry();
    let home = home_dir().ok_or_else(|| "cannot resolve the user home directory".to_string())?;
    uninstall_host_manifest_with(
        registry.as_ref(),
        current_platform(),
        &home,
        data_dir,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_names_match_the_architecture() {
        assert_eq!(NM_HOST_NAME, "com.duyarga.bridge");
        assert_eq!(FIREFOX_EXTENSION_ID, "duyarga@duyarga.app");
        assert_eq!(allowed_origin("abcdef"), "chrome-extension://abcdef/");
        assert_eq!(DEFAULT_CHROME_EXTENSION_ID.len(), 32);
        assert!(validate_extension_id(DEFAULT_CHROME_EXTENSION_ID).is_ok());
        assert!(validate_extension_id("../evil").is_err());
    }
}
