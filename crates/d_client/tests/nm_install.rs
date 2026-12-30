//! Native messaging host manifest tests (architecture 13.4, 5.8): manifest
//! JSON shapes (Chromium `allowed_origins`, Firefox `allowed_extensions`),
//! Windows registry installation through an injected fake writer (the real HKCU
//! is never touched), macOS/Linux manifest paths under a temporary home and
//! idempotent uninstall.

use duyarga_d_client::nm_install::{
    allowed_origin, current_platform, ensure_host_manifest_with, linux_manifest_path,
    macos_manifest_path, manifest_json, manifest_path_for, uninstall_host_manifest_with,
    validate_extension_id, windows_manifest_path, windows_registry_subkey, ManifestPlatform,
    NativeHostBrowser, RegistryWriter, ALL_BROWSERS, DEFAULT_CHROME_EXTENSION_ID,
    FIREFOX_EXTENSION_ID, NM_HOST_NAME,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

static COUNTER: AtomicU32 = AtomicU32::new(0);

const EXT_ID: &str = "ocjmidhlcjendanhhifhfbfebmoldoin";

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-nm-install-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_host_exe(root: &Path) -> PathBuf {
    #[cfg(windows)]
    let exe = root.join("bin").join("duyarga-nm-host.exe");
    #[cfg(not(windows))]
    let exe = root.join("bin").join("duyarga-nm-host");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    exe
}

/// In-memory registry: records default values per subkey and can be told to
/// fail one subkey.
#[derive(Default)]
struct FakeRegistry {
    values: Mutex<BTreeMap<String, String>>,
    deleted: Mutex<Vec<String>>,
    fail_key: Mutex<Option<String>>,
}

impl FakeRegistry {
    fn values(&self) -> BTreeMap<String, String> {
        self.values.lock().unwrap().clone()
    }

    fn deleted(&self) -> Vec<String> {
        self.deleted.lock().unwrap().clone()
    }

    fn fail_on(&self, subkey: &str) {
        *self.fail_key.lock().unwrap() = Some(subkey.to_string());
    }
}

impl RegistryWriter for FakeRegistry {
    fn set_default_value(&self, subkey: &str, value: &str) -> Result<(), String> {
        if self.fail_key.lock().unwrap().as_deref() == Some(subkey) {
            return Err(format!("denied writing HKCU\\{subkey} (fake)"));
        }
        self.values
            .lock()
            .unwrap()
            .insert(subkey.to_string(), value.to_string());
        Ok(())
    }

    fn delete_key(&self, subkey: &str) -> Result<(), String> {
        self.values.lock().unwrap().remove(subkey);
        self.deleted.lock().unwrap().push(subkey.to_string());
        Ok(())
    }
}

fn json_of(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn chromium_manifest_uses_allowed_origins_with_the_fixed_extension_id() {
    let root = temp_dir("manifest-chromium");
    let exe = fake_host_exe(&root);
    for browser in [NativeHostBrowser::Chrome, NativeHostBrowser::Edge] {
        let text = manifest_json(browser, &exe, EXT_ID).unwrap();
        let manifest: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(manifest["name"], NM_HOST_NAME);
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(manifest["path"], exe.to_string_lossy().as_ref());
        assert_eq!(
            manifest["allowed_origins"],
            serde_json::json!([format!("chrome-extension://{EXT_ID}/")])
        );
        assert!(manifest.get("allowed_extensions").is_none());
        assert!(
            manifest["description"].as_str().is_some_and(|d| !d.is_empty()),
            "description is set"
        );
        assert!(!text.contains("\\u0000"));
    }
    assert_eq!(
        allowed_origin(DEFAULT_CHROME_EXTENSION_ID),
        "chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn firefox_manifest_uses_allowed_extensions() {
    let root = temp_dir("manifest-firefox");
    let exe = fake_host_exe(&root);
    let manifest: Value =
        serde_json::from_str(&manifest_json(NativeHostBrowser::Firefox, &exe, EXT_ID).unwrap())
            .unwrap();
    assert_eq!(manifest["name"], "com.duyarga.bridge");
    assert_eq!(manifest["type"], "stdio");
    assert_eq!(manifest["path"], exe.to_string_lossy().as_ref());
    assert_eq!(
        manifest["allowed_extensions"],
        serde_json::json!([FIREFOX_EXTENSION_ID])
    );
    assert_eq!(manifest["allowed_extensions"][0], "duyarga@duyarga.app");
    assert!(manifest.get("allowed_origins").is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn relative_host_path_and_bad_extension_ids_are_rejected() {
    let relative = Path::new("duyarga-nm-host.exe");
    let err = manifest_json(NativeHostBrowser::Chrome, relative, EXT_ID).unwrap_err();
    assert!(err.contains("absolute"));
    for bad in ["", "abc/def", "abc def", "abc\"def", "../evil"] {
        assert!(validate_extension_id(bad).is_err(), "{bad:?} must be rejected");
        if !bad.contains('/') || bad == "abc/def" {
            let abs = std::env::temp_dir().join("duyarga-nm-host.exe");
            let err = manifest_json(NativeHostBrowser::Chrome, &abs, bad).unwrap_err();
            assert!(err.contains("extension id"), "{bad:?}: {err}");
        }
    }
    // Edge is also a Chromium manifest and validates the id.
    let abs = std::env::temp_dir().join("duyarga-nm-host.exe");
    assert!(manifest_json(NativeHostBrowser::Edge, &abs, "has space").is_err());
}

#[test]
fn windows_install_writes_manifests_and_registers_hkcu_default_values() {
    let root = temp_dir("win-install");
    let data_dir = root.join("data");
    let home = root.join("home");
    let exe = fake_host_exe(&root);
    let registry = FakeRegistry::default();

    let installed = ensure_host_manifest_with(
        &registry,
        ManifestPlatform::Windows,
        &home,
        &data_dir,
        &exe,
        EXT_ID,
    )
    .unwrap();
    assert_eq!(installed.len(), 3);
    assert_eq!(
        installed.iter().map(|m| m.browser).collect::<Vec<_>>(),
        ALL_BROWSERS.to_vec()
    );

    // Manifest files under {data_dir}/nm-manifests/<browser>/com.duyarga.bridge.json
    for browser in ALL_BROWSERS {
        let path = windows_manifest_path(&data_dir, browser);
        assert!(path.exists(), "{} written", path.display());
        assert_eq!(path, manifest_path_for(ManifestPlatform::Windows, &home, &data_dir, browser));
        let manifest = json_of(&path);
        assert_eq!(manifest["path"], exe.to_string_lossy().as_ref());
        assert_eq!(manifest["name"], "com.duyarga.bridge");
    }

    // Registry default values point at the manifest files; nothing was written
    // to the real HKCU (the fake writer is the only sink).
    let values = registry.values();
    assert_eq!(values.len(), 3);
    assert_eq!(
        values
            .get(r"Software\Google\Chrome\NativeMessagingHosts\com.duyarga.bridge")
            .map(String::as_str),
        Some(windows_manifest_path(&data_dir, NativeHostBrowser::Chrome).to_string_lossy().as_ref())
    );
    assert_eq!(
        values
            .get(r"Software\Microsoft\Edge\NativeMessagingHosts\com.duyarga.bridge")
            .map(String::as_str),
        Some(windows_manifest_path(&data_dir, NativeHostBrowser::Edge).to_string_lossy().as_ref())
    );
    assert_eq!(
        values
            .get(r"Software\Mozilla\NativeMessagingHosts\com.duyarga.bridge")
            .map(String::as_str),
        Some(windows_manifest_path(&data_dir, NativeHostBrowser::Firefox).to_string_lossy().as_ref())
    );
    assert_eq!(
        windows_registry_subkey(NativeHostBrowser::Chrome),
        r"Software\Google\Chrome\NativeMessagingHosts\com.duyarga.bridge"
    );
    assert_eq!(
        windows_registry_subkey(NativeHostBrowser::Edge),
        r"Software\Microsoft\Edge\NativeMessagingHosts\com.duyarga.bridge"
    );
    assert_eq!(
        windows_registry_subkey(NativeHostBrowser::Firefox),
        r"Software\Mozilla\NativeMessagingHosts\com.duyarga.bridge"
    );
    // The macOS/Linux home was not touched by the Windows layout.
    assert!(!home.exists());

    // Uninstall removes the manifests and the registry keys; it is idempotent.
    uninstall_host_manifest_with(&registry, ManifestPlatform::Windows, &home, &data_dir).unwrap();
    for browser in ALL_BROWSERS {
        assert!(!windows_manifest_path(&data_dir, browser).exists());
    }
    assert!(registry.values().is_empty());
    assert_eq!(registry.deleted().len(), 3);
    uninstall_host_manifest_with(&registry, ManifestPlatform::Windows, &home, &data_dir).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn registry_failure_is_reported_and_does_not_panic() {
    let root = temp_dir("win-reg-fail");
    let data_dir = root.join("data");
    let home = root.join("home");
    let exe = fake_host_exe(&root);
    let registry = FakeRegistry::default();
    registry.fail_on(r"Software\Microsoft\Edge\NativeMessagingHosts\com.duyarga.bridge");
    let err = ensure_host_manifest_with(
        &registry,
        ManifestPlatform::Windows,
        &home,
        &data_dir,
        &exe,
        EXT_ID,
    )
    .unwrap_err();
    assert!(err.contains("NativeMessagingHosts\\com.duyarga.bridge"), "{err}");
    assert!(err.contains("fake"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn macos_layout_writes_the_three_manifests_under_the_home_library() {
    let root = temp_dir("macos");
    let data_dir = root.join("data");
    let home = root.join("home");
    let exe = fake_host_exe(&root);
    let registry = FakeRegistry::default();

    let installed = ensure_host_manifest_with(
        &registry,
        ManifestPlatform::MacOs,
        &home,
        &data_dir,
        &exe,
        EXT_ID,
    )
    .unwrap();
    assert_eq!(installed.len(), 3);
    for item in &installed {
        assert!(item.registry_key.is_none(), "no registry on macOS");
    }
    assert!(registry.values().is_empty(), "registry untouched on macOS");

    let chrome = home.join("Library/Application Support/Google/Chrome/NativeMessagingHosts/com.duyarga.bridge.json");
    let edge = home.join("Library/Application Support/Microsoft Edge/NativeMessagingHosts/com.duyarga.bridge.json");
    let firefox = home.join("Library/Application Support/Mozilla/NativeMessagingHosts/com.duyarga.bridge.json");
    assert_eq!(manifest_path_for(ManifestPlatform::MacOs, &home, &data_dir, NativeHostBrowser::Chrome), chrome);
    assert_eq!(manifest_path_for(ManifestPlatform::MacOs, &home, &data_dir, NativeHostBrowser::Edge), edge);
    assert_eq!(manifest_path_for(ManifestPlatform::MacOs, &home, &data_dir, NativeHostBrowser::Firefox), firefox);
    assert_eq!(macos_manifest_path(&home, NativeHostBrowser::Chrome), chrome);
    for path in [&chrome, &edge, &firefox] {
        assert!(path.exists(), "{} written", path.display());
        let manifest = json_of(path);
        assert_eq!(manifest["name"], "com.duyarga.bridge");
        assert_eq!(manifest["path"], exe.to_string_lossy().as_ref());
    }
    assert_eq!(
        json_of(&chrome)["allowed_origins"],
        serde_json::json!([format!("chrome-extension://{EXT_ID}/")])
    );
    assert_eq!(
        json_of(&edge)["allowed_origins"],
        serde_json::json!([format!("chrome-extension://{EXT_ID}/")])
    );
    assert_eq!(json_of(&firefox)["allowed_extensions"], serde_json::json!([FIREFOX_EXTENSION_ID]));
    assert!(!data_dir.exists(), "Windows layout directory not used on macOS");

    uninstall_host_manifest_with(&registry, ManifestPlatform::MacOs, &home, &data_dir).unwrap();
    for path in [&chrome, &edge, &firefox] {
        assert!(!path.exists(), "{} removed", path.display());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn linux_layout_writes_the_three_manifests_under_the_home_config_and_mozilla_dirs() {
    let root = temp_dir("linux");
    let data_dir = root.join("data");
    let home = root.join("home");
    let exe = fake_host_exe(&root);
    let registry = FakeRegistry::default();

    let installed = ensure_host_manifest_with(
        &registry,
        ManifestPlatform::Linux,
        &home,
        &data_dir,
        &exe,
        EXT_ID,
    )
    .unwrap();
    assert_eq!(installed.len(), 3);
    assert!(installed.iter().all(|m| m.registry_key.is_none()));
    assert!(registry.values().is_empty());

    let chrome = home.join(".config/google-chrome/NativeMessagingHosts/com.duyarga.bridge.json");
    let edge = home.join(".config/microsoft-edge/NativeMessagingHosts/com.duyarga.bridge.json");
    let firefox = home.join(".mozilla/native-messaging-hosts/com.duyarga.bridge.json");
    assert_eq!(manifest_path_for(ManifestPlatform::Linux, &home, &data_dir, NativeHostBrowser::Chrome), chrome);
    assert_eq!(manifest_path_for(ManifestPlatform::Linux, &home, &data_dir, NativeHostBrowser::Edge), edge);
    assert_eq!(manifest_path_for(ManifestPlatform::Linux, &home, &data_dir, NativeHostBrowser::Firefox), firefox);
    assert_eq!(linux_manifest_path(&home, NativeHostBrowser::Chrome), chrome);
    assert_eq!(linux_manifest_path(&home, NativeHostBrowser::Firefox), firefox);
    for path in [&chrome, &edge, &firefox] {
        assert!(path.exists(), "{} written", path.display());
        assert_eq!(json_of(path)["name"], "com.duyarga.bridge");
    }
    assert_eq!(json_of(&firefox)["allowed_extensions"], serde_json::json!([FIREFOX_EXTENSION_ID]));
    assert!(!data_dir.exists(), "Windows layout directory not used on Linux");

    uninstall_host_manifest_with(&registry, ManifestPlatform::Linux, &home, &data_dir).unwrap();
    for path in [&chrome, &edge, &firefox] {
        assert!(!path.exists(), "{} removed", path.display());
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn platform_defaults_are_consistent_with_the_running_os() {
    let platform = current_platform();
    #[cfg(windows)]
    assert_eq!(platform, ManifestPlatform::Windows);
    #[cfg(target_os = "macos")]
    assert_eq!(platform, ManifestPlatform::MacOs);
    #[cfg(all(unix, not(target_os = "macos")))]
    assert_eq!(platform, ManifestPlatform::Linux);
    let _ = platform;
}
