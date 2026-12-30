//! Kernel prerequisite checks and eBPF object resolution (architecture §6.6:
//! Linux eBPF needs kernel >= 5.8, BTF at `/sys/kernel/btf/vmlinux` and
//! root or `CAP_BPF + CAP_PERFMON`; otherwise `UnsupportedKernel` /
//! `PermissionRequired` is reported).

use duyarga_d_agent::capture::CaptureError;
use std::path::{Path, PathBuf};

/// Minimum supported Linux kernel version (ring buffer map exists since 5.8).
pub const MIN_SUPPORTED_KERNEL: (u32, u32) = (5, 8);
/// Recommended kernel version (architecture §6.6).
pub const RECOMMENDED_KERNEL: (u32, u32) = (5, 15);

/// Linux capability numbers used for eBPF capture (uapi/linux/capability.h).
pub const CAP_SYS_ADMIN: u32 = 21;
pub const CAP_PERFMON: u32 = 38;
pub const CAP_BPF: u32 = 39;

/// Default install location of the compiled eBPF object.
pub const INSTALLED_OBJECT_PATH: &str = "/usr/lib/duyarga/duyarga-ebpf.o";
/// File name of the compiled eBPF object beside the service binary.
pub const OBJECT_FILE_NAME: &str = "duyarga-ebpf.o";

/// Parses a `uname -r` release string such as `5.15.0-91-generic` or `6.8.0`.
pub fn parse_kernel_release(release: &str) -> Option<(u32, u32, u32)> {
    let trimmed = release.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split(|c| c == '.' || c == '-');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = match parts.next() {
        Some(p) => {
            let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                0
            } else {
                digits.parse::<u32>().ok()?
            }
        }
        None => 0,
    };
    Some((major, minor, patch))
}

/// Returns the parsed version when the kernel meets the 5.8 minimum.
pub fn kernel_version_supported(release: &str) -> Result<(u32, u32, u32), CaptureError> {
    let version = parse_kernel_release(release).ok_or_else(|| {
        CaptureError::UnsupportedKernel(format!("cannot parse Linux kernel release '{release}'"))
    })?;
    if (version.0, version.1) < MIN_SUPPORTED_KERNEL {
        return Err(CaptureError::UnsupportedKernel(format!(
            "Linux kernel {}.{}.{} is older than the minimum {}.{} (eBPF ring buffer required)",
            version.0, version.1, version.2, MIN_SUPPORTED_KERNEL.0, MIN_SUPPORTED_KERNEL.1
        )));
    }
    Ok(version)
}

/// Pure prerequisite decision for the Linux eBPF backend.
pub fn probe_prerequisites(
    kernel_release: &str,
    btf_present: bool,
    privileged: bool,
) -> Result<(), CaptureError> {
    kernel_version_supported(kernel_release)?;
    if !btf_present {
        return Err(CaptureError::UnsupportedKernel(
            "kernel BTF (/sys/kernel/btf/vmlinux) is required by the eBPF backend".to_string(),
        ));
    }
    if !privileged {
        return Err(CaptureError::PermissionRequired(
            "root or CAP_BPF + CAP_PERFMON is required for eBPF capture".to_string(),
        ));
    }
    Ok(())
}

/// Parses the effective UID from `/proc/self/status` (`Uid: real eff saved fs`).
pub fn parse_effective_uid(status: &str) -> Option<u32> {
    let line = status.lines().find(|l| l.trim_start().starts_with("Uid:"))?;
    let rest = line.trim_start().strip_prefix("Uid:")?;
    let mut fields = rest.split_whitespace();
    let _real = fields.next()?;
    fields.next()?.parse::<u32>().ok()
}

/// Parses `CapEff:` (hexadecimal capability mask) from `/proc/self/status`.
pub fn parse_cap_eff(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.trim_start().starts_with("CapEff:"))?;
    let rest = line.trim_start().strip_prefix("CapEff:")?.trim();
    u64::from_str_radix(rest, 16).ok()
}

/// True when the capability mask grants eBPF capture: `CAP_BPF + CAP_PERFMON`
/// or `CAP_SYS_ADMIN`.
pub fn has_capture_capability(cap_eff: u64) -> bool {
    let has = |bit: u32| cap_eff & (1u64 << bit) != 0;
    (has(CAP_BPF) && has(CAP_PERFMON)) || has(CAP_SYS_ADMIN)
}

/// True when `/proc/self/status` shows effective UID 0 or the capture caps.
pub fn is_privileged_status(status: &str) -> bool {
    match parse_effective_uid(status) {
        Some(0) => true,
        Some(_) => parse_cap_eff(status)
            .map(has_capture_capability)
            .unwrap_or(false),
        None => false,
    }
}

/// Chooses the eBPF object path: explicit override, beside the running
/// executable, then the installed location.
pub fn choose_object_path(
    env_override: Option<PathBuf>,
    current_exe: Option<PathBuf>,
    exists: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(path) = env_override {
        candidates.push(path);
    }
    if let Some(exe) = current_exe {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(OBJECT_FILE_NAME));
        }
    }
    candidates.push(PathBuf::from(INSTALLED_OBJECT_PATH));
    candidates.into_iter().find(|path| exists(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_release_variants() {
        assert_eq!(parse_kernel_release("5.15.0-91-generic"), Some((5, 15, 0)));
        assert_eq!(parse_kernel_release("6.8.12"), Some((6, 8, 12)));
        assert_eq!(parse_kernel_release("5.8.0"), Some((5, 8, 0)));
        assert_eq!(parse_kernel_release(" 5.4.0-150-generic\n"), Some((5, 4, 0)));
        assert_eq!(parse_kernel_release("5.10"), Some((5, 10, 0)));
        assert_eq!(parse_kernel_release("linux"), None);
        assert_eq!(parse_kernel_release(""), None);
        assert_eq!(parse_kernel_release("5"), None);
    }

    #[test]
    fn kernel_older_than_5_8_is_unsupported() {
        for old in ["5.4.0-150-generic", "5.7.19", "4.19.0", "5.0.0"] {
            match kernel_version_supported(old) {
                Err(CaptureError::UnsupportedKernel(msg)) => {
                    assert!(msg.contains("5.8"), "message should name the minimum: {msg}");
                }
                other => panic!("{old} should be UnsupportedKernel, got {other:?}"),
            }
        }
        assert!(kernel_version_supported("5.8.0").is_ok());
        assert!(kernel_version_supported("5.15.0-91-generic").is_ok());
        assert!(kernel_version_supported("6.8.0-45-generic").is_ok());
        assert!(matches!(
            kernel_version_supported("garbage"),
            Err(CaptureError::UnsupportedKernel(_))
        ));
    }

    #[test]
    fn probe_prerequisites_checks_kernel_then_btf_then_privilege() {
        assert!(probe_prerequisites("5.15.0", true, true).is_ok());
        assert!(matches!(
            probe_prerequisites("5.4.0", true, true),
            Err(CaptureError::UnsupportedKernel(_))
        ));
        match probe_prerequisites("5.15.0", false, true) {
            Err(CaptureError::UnsupportedKernel(msg)) => assert!(msg.contains("BTF"), "{msg}"),
            other => panic!("expected UnsupportedKernel, got {other:?}"),
        }
        match probe_prerequisites("5.15.0", true, false) {
            Err(CaptureError::PermissionRequired(_)) => {}
            other => panic!("expected PermissionRequired, got {other:?}"),
        }
    }

    #[test]
    fn parses_proc_status_uid_and_capabilities() {
        let root = "Name:\tduyarga-d-service\nUid:\t0\t0\t0\t0\nCapEff:\t0000000000000000\n";
        assert_eq!(parse_effective_uid(root), Some(0));
        assert!(is_privileged_status(root));

        let bpf_caps = format!("Uid:\t1000\t1000\t1000\t1000\nCapEff:\t{:016x}\n", (1u64 << CAP_BPF) | (1u64 << CAP_PERFMON));
        assert_eq!(parse_effective_uid(&bpf_caps), Some(1000));
        assert_eq!(
            parse_cap_eff(&bpf_caps),
            Some((1u64 << CAP_BPF) | (1u64 << CAP_PERFMON))
        );
        assert!(is_privileged_status(&bpf_caps));

        let sys_admin = format!("Uid:\t1000\t1000\t1000\t1000\nCapEff:\t{:016x}\n", 1u64 << CAP_SYS_ADMIN);
        assert!(is_privileged_status(&sys_admin));

        let only_bpf = format!("Uid:\t1000\t1000\t1000\t1000\nCapEff:\t{:016x}\n", 1u64 << CAP_BPF);
        assert!(!is_privileged_status(&only_bpf), "CAP_BPF alone is not enough");

        let unprivileged = "Uid:\t1000\t1000\t1000\t1000\nCapEff:\t0000000000000000\n";
        assert!(!is_privileged_status(unprivileged));
        assert!(!is_privileged_status(""));
    }

    #[test]
    fn object_path_prefers_env_then_sibling_then_installed_location() {
        let exe = PathBuf::from("/opt/duyarga/duyarga-d-service");
        let sibling = PathBuf::from("/opt/duyarga/duyarga-ebpf.o");
        let installed = PathBuf::from(INSTALLED_OBJECT_PATH);
        let env_path = PathBuf::from("/custom/duyarga-ebpf.o");

        let all = |p: &Path| p == env_path || p == sibling || p == installed;
        assert_eq!(
            choose_object_path(Some(env_path.clone()), Some(exe.clone()), &all),
            Some(env_path.clone())
        );
        let no_env = |p: &Path| p == sibling || p == installed;
        assert_eq!(
            choose_object_path(Some(env_path.clone()), Some(exe.clone()), &no_env),
            Some(sibling)
        );
        let only_installed = |p: &Path| p == installed;
        assert_eq!(
            choose_object_path(None, Some(exe), &only_installed),
            Some(installed)
        );
        assert_eq!(choose_object_path(None, None, &|_| false), None);
    }
}
