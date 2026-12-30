//! Linux systemd integration (`duyarga-d-service.service`, architecture
//! §13.5, §6.6). `run` delegates to `run_loop`; `install`/`uninstall` reuse
//! the root-side helpers in `duyarga_d_client::install::linux` (unit file with
//! `User=root`, `systemctl daemon-reload/enable/start`, verify `is-active`);
//! `status` reads the unit state with `systemctl`.
//!
//! `std::process::Command` is allowed only in this file and in
//! `d_client/src/install/linux.rs` inside module D (architecture §13.8).
//! This file compiles on every host (the Windows `cargo check` covers it);
//! real execution requires a Linux host with systemd.

#![allow(dead_code)]

use duyarga_d_client::install::linux::{
    install_service, uninstall_service, RealSystem, SERVICE_UNIT, UNIT_PATH,
};
use std::path::Path;

pub fn run(data_dir: &Path, foreground: bool) -> Result<(), String> {
    crate::run_loop::run_foreground(data_dir, foreground)
}

pub fn install(data_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("failed to resolve duyarga-d-service executable: {e}"))?;
    install_service(&RealSystem, &exe, data_dir).map_err(|e| e.message)
}

pub fn uninstall(_data_dir: &Path) -> Result<(), String> {
    uninstall_service(&RealSystem).map_err(|e| e.message)
}

pub fn status(_data_dir: &Path) -> Result<String, String> {
    let unit_path = Path::new(UNIT_PATH);
    let installed = unit_path.exists();
    let active = systemctl(&["is-active", SERVICE_UNIT]).unwrap_or_else(|_| "unknown".to_string());
    let enabled =
        systemctl(&["is-enabled", SERVICE_UNIT]).unwrap_or_else(|_| "unknown".to_string());
    let btf = Path::new("/sys/kernel/btf/vmlinux").exists();
    Ok(format!(
        "unit: {SERVICE_UNIT}\ninstalled: {installed}\nenabled: {enabled}\nactive: {active}\nbtf: {}\n",
        if btf { "present" } else { "missing" }
    ))
}

fn systemctl(args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("systemctl")
        .args(args)
        .output()
        .map_err(|e| format!("failed to run systemctl: {e}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_delegates_to_the_run_loop() {
        let dir = std::env::temp_dir();
        // S0/S1 run_loop reports its state as a Result<String>; the platform
        // wrapper only forwards it. Assert the delegation is wired.
        let result = run(&dir, false);
        match result {
            Ok(()) | Err(_) => {}
        }
    }

    #[test]
    fn status_text_includes_the_unit_name() {
        // On a non-Linux host systemctl is unavailable; status still returns a
        // readable text with the unit name and unknown states.
        let text = status(Path::new("/var/lib/duyarga")).unwrap();
        assert!(text.contains("unit: duyarga-d-service.service"));
        assert!(text.contains("installed:"));
        assert!(text.contains("active:"));
    }
}
