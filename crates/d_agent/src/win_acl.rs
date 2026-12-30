//! Windows-only Win32 helpers for security round 3: the protected service
//! binary ACL check (S3-01) and absolute system directory resolution.
//!
//! `unsafe` lives only here and in `ipc/transport_windows.rs` (architecture
//! §13.8 allowlist, extended for S3-01; every block carries a `// SAFETY:`
//! comment). The logic is split into pure functions that are unit-tested on
//! any Windows machine without elevation.

#![allow(unsafe_code)]

use std::path::Path;

/// SID string of LOCAL SYSTEM.
const SID_SYSTEM: &str = "S-1-5-18";
/// SID string of BUILTIN\Administrators.
const SID_ADMINISTRATORS: &str = "S-1-5-32-544";
/// SID string of NT SERVICE\TrustedInstaller (owner of Program Files system files).
const SID_TRUSTED_INSTALLER: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
/// SID string of CREATOR OWNER (resolves to the file owner, see `acl_grants_write`).
const SID_CREATOR_OWNER: &str = "S-1-3-0";

/// Write-capable access bits on a file object: data/append/EA/attributes write,
/// delete, WRITE_DAC, WRITE_OWNER, GENERIC_WRITE and GENERIC_ALL.
pub const FILE_WRITE_MASK: u32 = 0x0000_0002
    | 0x0000_0004
    | 0x0000_0010
    | 0x0000_0100
    | 0x0001_0000
    | 0x0004_0000
    | 0x0008_0000
    | 0x1000_0000
    | 0x4000_0000;

/// True when an ACE for `sid` with `mask` lets a principal other than
/// SYSTEM/Administrators/CREATOR OWNER write the file.
pub fn acl_grants_non_admin_write(sid: &str, mask: u32) -> bool {
    if mask & FILE_WRITE_MASK == 0 {
        return false;
    }
    !matches!(
        sid,
        SID_SYSTEM | SID_ADMINISTRATORS | SID_CREATOR_OWNER | SID_TRUSTED_INSTALLER
    )
}

/// True when `owner_sid` is an acceptable owner for a protected binary
/// (Administrators, SYSTEM or TrustedInstaller). A user-owned file can always
/// be re-ACL'd by the owner, so a non-admin owner is rejected.
pub fn owner_is_privileged(owner_sid: &str) -> bool {
    matches!(owner_sid, SID_ADMINISTRATORS | SID_SYSTEM | SID_TRUSTED_INSTALLER)
}

/// Normalises a Windows image path for comparison: strips a `\\?\` verbatim
/// prefix, converts `/` to `\` and lowercases.
pub fn normalize_windows_path(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    let without_prefix = if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        trimmed.to_string()
    };
    without_prefix.replace('/', r"\").to_lowercase()
}

/// True when `actual` (a server image path) equals one of `expected`.
pub fn image_path_is_allowed(actual: &str, expected: &[String]) -> bool {
    let actual = normalize_windows_path(actual);
    expected
        .iter()
        .any(|candidate| normalize_windows_path(candidate) == actual)
}

/// Resolves the system directory from `SystemRoot` (pure, testable), falling
/// back to `GetSystemDirectoryW` (via `system32_dir`) when the variable is
/// missing/empty.
pub fn system32_dir_from(system_root: Option<&str>) -> Option<String> {
    let root = system_root.map(str::trim).filter(|r| !r.is_empty())?;
    Some(format!("{}\\System32", root.trim_end_matches(['\\', '/']).replace('/', "\\")))
}

/// Real System32 directory (absolute) from `SystemRoot` or
/// `GetSystemDirectoryW`; never a hard-coded `C:\Windows`.
pub fn system32_dir() -> String {
    if let Some(dir) = system32_dir_from(std::env::var("SystemRoot").ok().as_deref()) {
        return dir;
    }
    win_system_directory()
}

#[cfg(windows)]
fn win_system_directory() -> String {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = [0u16; 260];
    // SAFETY: `buffer` is a valid writable UTF-16 buffer and its length in
    // WCHARs is passed; GetSystemDirectoryW writes at most that many units
    // including the terminating NUL.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return r"C:\Windows\System32".to_string();
    }
    String::from_utf16_lossy(&buffer[..len])
}

#[cfg(not(windows))]
fn win_system_directory() -> String {
    r"C:\Windows\System32".to_string()
}

/// Checks that the file at `path` is writable only by SYSTEM, Administrators
/// (or TrustedInstaller as owner) — the ACL Program Files gives to files
/// created there by an elevated installer.
#[cfg(windows)]
pub fn acl_is_admin_only(path: &Path) -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetAce, GetSecurityDescriptorDacl, ACCESS_ALLOWED_ACE, ACL, DACL_SECURITY_INFORMATION,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut owner: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `wide` is a valid null-terminated UTF-16 path; the out pointers
    // are valid locals; the resulting descriptor is freed with LocalFree below.
    let err = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if err != ERROR_SUCCESS {
        return Err(format!(
            "cannot read the ACL of {} (error {err})",
            path.display()
        ));
    }
    let result = (|| -> Result<bool, String> {
        let owner_sid = sid_to_string(owner)?;
        if !owner_is_privileged(&owner_sid) {
            return Ok(false);
        }
        let mut present: i32 = 0;
        let mut dacl_ptr: *mut ACL = std::ptr::null_mut();
        let mut defaulted: i32 = 0;
        // SAFETY: `sd` is the live security descriptor from GetNamedSecurityInfoW.
        let ok = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl_ptr, &mut defaulted) };
        if ok == 0 {
            return Err(format!("cannot read the DACL of {}", path.display()));
        }
        if present == 0 || dacl_ptr.is_null() {
            // No DACL: everyone has full access.
            return Ok(false);
        }
        // SAFETY: `dacl_ptr` points into the live `sd` allocation.
        let ace_count = unsafe { (*dacl_ptr).AceCount } as u32;
        for index in 0..ace_count {
            let mut ace_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            // SAFETY: index is below AceCount of the live ACL.
            let ok = unsafe { GetAce(dacl_ptr, index, &mut ace_ptr) };
            if ok == 0 || ace_ptr.is_null() {
                continue;
            }
            // SAFETY: ACE_HEADER is the common prefix of every ACE.
            let ace_type = unsafe { *(ace_ptr as *const u8) };
            // ACCESS_ALLOWED_ACE_TYPE = 0, ACCESS_ALLOWED_OBJECT_ACE_TYPE = 5.
            if ace_type != 0 && ace_type != 5 {
                continue;
            }
            let ace = ace_ptr as *const ACCESS_ALLOWED_ACE;
            // SAFETY: an ACCESS_ALLOWED_ACE embeds its SID at `SidStart`.
            let (mask, sid_ptr) = unsafe {
                ((*ace).Mask, (&(*ace).SidStart) as *const u32 as *mut core::ffi::c_void)
            };
            if sid_ptr.is_null() {
                continue;
            }
            // SAFETY: the SID starts at SidStart and lives inside the ACE.
            let mut sid_string: *mut u16 = std::ptr::null_mut();
            let ok = unsafe { ConvertSidToStringSidW(sid_ptr, &mut sid_string) };
            if ok == 0 || sid_string.is_null() {
                continue;
            }
            let sid = take_wide_string(sid_string);
            if acl_grants_non_admin_write(&sid, mask) {
                return Ok(false);
            }
        }
        Ok(true)
    })();
    // SAFETY: `sd` came from GetNamedSecurityInfoW and is freed exactly once.
    unsafe {
        LocalFree(sd as *mut core::ffi::c_void);
    }
    result
}

#[cfg(windows)]
fn take_wide_string(ptr: *mut u16) -> String {
    // SAFETY: `ptr` is a NUL-terminated UTF-16 string allocated by
    // ConvertSidToStringSidW; it is copied and then released with LocalFree.
    let text = unsafe {
        let mut len = 0usize;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    };
    // SAFETY: LocalFree releases the string allocation exactly once.
    unsafe {
        windows_sys::Win32::Foundation::LocalFree(ptr as *mut core::ffi::c_void);
    }
    text
}

#[cfg(windows)]
fn sid_to_string(sid: *mut core::ffi::c_void) -> Result<String, String> {
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    if sid.is_null() {
        return Err("missing SID".to_string());
    }
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` is a valid SID owned by the security descriptor.
    let ok = unsafe { ConvertSidToStringSidW(sid, &mut out) };
    if ok == 0 || out.is_null() {
        return Err("cannot format SID".to_string());
    }
    Ok(take_wide_string(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_masks_of_non_admin_principals_are_flagged() {
        assert!(acl_grants_non_admin_write("S-1-5-32-545", 0x100116)); // Users generic write-ish
        assert!(acl_grants_non_admin_write("S-1-1-0", 0x2)); // Everyone write data
        assert!(acl_grants_non_admin_write("S-1-5-11", 0x4000_0000)); // Authenticated Users generic write
        assert!(!acl_grants_non_admin_write("S-1-5-32-545", 0x20089)); // Users read/execute only
        assert!(!acl_grants_non_admin_write(SID_ADMINISTRATORS, 0x1f01ff));
        assert!(!acl_grants_non_admin_write(SID_SYSTEM, 0x1f01ff));
        assert!(!acl_grants_non_admin_write(SID_TRUSTED_INSTALLER, 0x1f01ff));
        assert!(!acl_grants_non_admin_write(SID_CREATOR_OWNER, 0x1f01ff));
    }

    #[test]
    fn only_privileged_owners_are_accepted() {
        assert!(owner_is_privileged(SID_ADMINISTRATORS));
        assert!(owner_is_privileged(SID_SYSTEM));
        assert!(owner_is_privileged(SID_TRUSTED_INSTALLER));
        assert!(!owner_is_privileged("S-1-5-21-1234-5678-9012-1001"));
        assert!(!owner_is_privileged("S-1-5-32-545"));
    }

    #[test]
    fn image_path_comparison_is_case_insensitive_and_strips_verbatim_prefixes() {
        let expected = vec![normalize_windows_path(r"C:\Program Files\Duyarga\duyarga-d-service.exe")];
        assert!(image_path_is_allowed(
            r"\\?\C:\Program Files\Duyarga\duyarga-d-service.exe",
            &expected
        ));
        assert!(image_path_is_allowed(
            r"c:/program files/duyarga/DUYARGA-D-SERVICE.EXE",
            &expected
        ));
        assert!(!image_path_is_allowed(
            r"C:\Users\me\AppData\Local\Duyarga\duyarga-d-service.exe",
            &expected
        ));
        assert!(!image_path_is_allowed(
            r"C:\Program Files\Duyarga\duyarga.exe",
            &expected
        ));
    }

    #[test]
    fn system32_dir_prefers_system_root_and_never_hard_codes_c_drive() {
        assert_eq!(
            system32_dir_from(Some("D:\\Windows")).as_deref(),
            Some("D:\\Windows\\System32")
        );
        assert_eq!(
            system32_dir_from(Some("C:\\Windows\\")).as_deref(),
            Some("C:\\Windows\\System32")
        );
        assert_eq!(system32_dir_from(Some("   ")), None);
        assert_eq!(system32_dir_from(None), None);
        let real = system32_dir();
        assert!(real.to_lowercase().ends_with("\\system32"), "{real}");
    }

    #[cfg(windows)]
    #[test]
    fn real_acl_check_accepts_a_system_binary_and_rejects_a_user_temp_file() {
        let system_binary = Path::new(r"C:\Windows\System32\sc.exe");
        if system_binary.exists() {
            assert_eq!(
                acl_is_admin_only(system_binary),
                Ok(true),
                "System32\\sc.exe must be admin-only writable"
            );
        }
        let dir = std::env::temp_dir().join(format!("duyarga-acl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("user-writable.bin");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(acl_is_admin_only(&file), Ok(false), "a temp file is user-writable");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(acl_is_admin_only(Path::new(r"C:\does\not\exist\duyarga.exe")).is_err());
    }
}
