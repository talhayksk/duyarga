//! Platform boundary for installing/removing and querying the privileged D
//! service (architecture §13.5). Only `install/{windows,linux,macos}.rs` and
//! `d_service/src/platform_{windows,linux,macos}.rs` may spawn OS processes
//! inside module D (architecture §13.8); every other D module uses platform
//! APIs or std I/O only.

pub mod linux;
pub mod macos;
pub mod windows;

use duyarga_contract::d_event::{DInstallStep, DInstallStepStatus};
use std::path::Path;

/// Typed platform failure mapped to the contract error codes at the core edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformErrorKind {
    /// Kernel/platform cannot run the backend (Linux: no BTF / kernel < 5.8;
    /// or the platform backend is not available in this build).
    UnsupportedKernel,
    /// The OS permission (macOS Network Extension / system extension) was not granted.
    PermissionRequired,
    /// The user denied/cancelled the OS elevation prompt (UAC / sudo / auth dialog).
    ElevationDenied,
    /// The service could not be installed/registered/started/uninstalled.
    InstallFailed,
    /// Platform backend not implemented / unavailable.
    Unavailable,
}

impl PlatformErrorKind {
    /// Stable contract error code string.
    pub fn code(self) -> &'static str {
        match self {
            PlatformErrorKind::UnsupportedKernel => "UNSUPPORTED_KERNEL",
            PlatformErrorKind::PermissionRequired => "D_PERMISSION_REQUIRED",
            PlatformErrorKind::ElevationDenied => "D_ELEVATION_DENIED",
            PlatformErrorKind::InstallFailed => "D_INSTALL_FAILED",
            PlatformErrorKind::Unavailable => "D_SERVICE_UNAVAILABLE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformError {
    pub kind: PlatformErrorKind,
    pub message: String,
}

impl PlatformError {
    pub fn new(kind: PlatformErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.kind.code()
    }
}

/// OS service state as seen from the OS service manager (SCM / systemd /
/// launchd), independent of the D service IPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceOsState {
    NotInstalled,
    Stopped,
    Running,
    Unknown,
}

/// Progress callback invoked by `install` for each E-44 step.
pub type StepCallback<'a> = &'a dyn Fn(DInstallStep, DInstallStepStatus, Option<&str>);

/// Platform install/OS-state operations for the D service.
pub trait DPlatformOps: Send + Sync {
    /// Checks platform/kernel prerequisites (no side effects).
    fn probe_support(&self) -> Result<(), PlatformError>;
    /// Installs, registers and starts the service, emitting `on_step` for
    /// `elevation` → `register` → `start` → `verify`.
    fn install(&self, data_dir: &Path, on_step: StepCallback<'_>) -> Result<(), PlatformError>;
    /// Stops and removes the service registration.
    fn uninstall(&self) -> Result<(), PlatformError>;
    /// OS service-manager state (never contacts the D IPC socket).
    fn os_state(&self) -> ServiceOsState;
}

/// Returns the platform implementation of `DPlatformOps`.
pub fn ops() -> Box<dyn DPlatformOps> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsOps)
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(linux::LinuxOps)
    }
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacosOps)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Box::new(UnsupportedOps)
    }
}

/// Fallback for unsupported operating systems.
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub struct UnsupportedOps;

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
impl DPlatformOps for UnsupportedOps {
    fn probe_support(&self) -> Result<(), PlatformError> {
        Err(PlatformError::new(
            PlatformErrorKind::UnsupportedKernel,
            "module D is not supported on this operating system",
        ))
    }

    fn install(&self, _data_dir: &Path, _on_step: StepCallback<'_>) -> Result<(), PlatformError> {
        self.probe_support()
    }

    fn uninstall(&self) -> Result<(), PlatformError> {
        self.probe_support()
    }

    fn os_state(&self) -> ServiceOsState {
        ServiceOsState::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_error_kinds_map_to_stable_contract_codes() {
        assert_eq!(PlatformError::new(PlatformErrorKind::UnsupportedKernel, "x").code(), "UNSUPPORTED_KERNEL");
        assert_eq!(PlatformError::new(PlatformErrorKind::PermissionRequired, "x").code(), "D_PERMISSION_REQUIRED");
        assert_eq!(PlatformError::new(PlatformErrorKind::ElevationDenied, "x").code(), "D_ELEVATION_DENIED");
        assert_eq!(PlatformError::new(PlatformErrorKind::InstallFailed, "x").code(), "D_INSTALL_FAILED");
        assert_eq!(PlatformError::new(PlatformErrorKind::Unavailable, "x").code(), "D_SERVICE_UNAVAILABLE");
    }

    #[test]
    fn ops_returns_a_send_sync_platform_implementation() {
        let ops = ops();
        let state = ops.os_state();
        assert!(matches!(
            state,
            ServiceOsState::NotInstalled | ServiceOsState::Stopped | ServiceOsState::Running | ServiceOsState::Unknown
        ));
    }
}
