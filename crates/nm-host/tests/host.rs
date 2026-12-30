//! Host argument / data directory resolution tests.

use duyarga_nm_host::host::{
    default_data_dir_from, parse_data_dir_arg, resolve_data_dir_with, APP_DATA_DIR_NAME,
};
use std::path::PathBuf;

#[test]
fn data_dir_argument_is_parsed_and_browser_arguments_are_ignored() {
    let args = vec![
        "chrome-extension://ocjmidhlcjendanhhifhfbfebmoldoin/".to_string(),
        "--parent-window=1234".to_string(),
        "--data-dir".to_string(),
        "C:/duyarga-data".to_string(),
    ];
    assert_eq!(
        parse_data_dir_arg(&args),
        Some(PathBuf::from("C:/duyarga-data"))
    );
    assert_eq!(
        parse_data_dir_arg(&["--data-dir=/tmp/duyarga".to_string()]),
        Some(PathBuf::from("/tmp/duyarga"))
    );
    assert_eq!(parse_data_dir_arg(&["chrome-extension://abc/".to_string()]), None);
    assert_eq!(parse_data_dir_arg(&["--data-dir".to_string()]), None);
}

#[test]
fn resolution_order_is_argument_then_env_then_platform_default() {
    let args = vec!["--data-dir".to_string(), "/arg/dir".to_string()];
    assert_eq!(
        resolve_data_dir_with(&args, Some("/env/dir"), Some(PathBuf::from("/default"))),
        Some(PathBuf::from("/arg/dir"))
    );
    assert_eq!(
        resolve_data_dir_with(&[], Some("/env/dir"), Some(PathBuf::from("/default"))),
        Some(PathBuf::from("/env/dir"))
    );
    assert_eq!(
        resolve_data_dir_with(&[], Some("  "), Some(PathBuf::from("/default"))),
        Some(PathBuf::from("/default"))
    );
    assert_eq!(resolve_data_dir_with(&[], None, None), None);
}

#[test]
fn platform_default_matches_the_app_data_directory_identifier() {
    let appdata = PathBuf::from("/appdata");
    let home = PathBuf::from("/home/user");
    let xdg = PathBuf::from("/home/user/.local/share");
    let resolved = default_data_dir_from(Some(appdata.clone()), Some(home.clone()), Some(xdg.clone()))
        .expect("default data dir");
    assert!(resolved.ends_with(APP_DATA_DIR_NAME));
    #[cfg(windows)]
    assert_eq!(resolved, appdata.join(APP_DATA_DIR_NAME));
    #[cfg(target_os = "macos")]
    assert_eq!(
        resolved,
        home.join("Library")
            .join("Application Support")
            .join(APP_DATA_DIR_NAME)
    );
    #[cfg(all(unix, not(target_os = "macos")))]
    assert_eq!(resolved, xdg.join(APP_DATA_DIR_NAME));
}
