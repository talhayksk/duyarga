//! Live Windows ETW capture backend (architecture §6.6, §13.5).
//!
//! A private real-time ETW session named `DuyargaD` enables
//! `Microsoft-Windows-Kernel-Network` (IPv4/IPv6 keywords, informational
//! level) and `Microsoft-Windows-DNS-Client` (all keywords, informational
//! level). `ProcessTrace` runs on its own thread; the event-record callback
//! parses the payload with `crate::parse`, resolves the process image and
//! signer, resolves the destination hostname through the shared DNS
//! `(pid, ip)` TTL map and hands a `RawEvent` to the sink.
//!
//! Requires an elevated (administrator/SYSTEM) token. The live session is
//! verified only by compilation and pure parser unit tests on this machine
//! (elevation is not available to automated tests) — see the build report.
//! Every `unsafe` block carries a `// SAFETY:` comment.

#![allow(unsafe_code)]

use crate::parse::{self, DnsAnswer, NetworkSend};
use duyarga_contract::d_event::{DBytesQuality, DCaptureBackend, DHostSource};
use duyarga_d_agent::capture::{CaptureBackend, CaptureError, RawEvent};
use duyarga_d_agent::dns::DnsMap;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::ptr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, FALSE, FILETIME, HANDLE,
};
use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
use windows_sys::Win32::Security::WinTrust::{
    WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    ENABLE_TRACE_PARAMETERS, ENABLE_TRACE_PARAMETERS_VERSION_2, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME,
    TRACE_LEVEL_INFORMATION, WNODE_FLAG_TRACED_GUID,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// ETW session name of the D capture service.
pub const ETW_SESSION_NAME: &str = "DuyargaD";

/// `Microsoft-Windows-Kernel-Network` provider `{7DD42A49-5329-4832-8DFD-43D9FD649B8C}`.
const KERNEL_NETWORK_PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d9fd649b8c);
/// `Microsoft-Windows-DNS-Client` provider `{1C95126E-7EEA-49A9-A3FE-A378B03DDB4D}`.
const DNS_CLIENT_PROVIDER: GUID = GUID::from_u128(0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d);
/// Kernel-Network keywords: IPv4 and IPv6 task groups.
const KERNEL_NETWORK_KEYWORDS: u64 = 0x10 | 0x20;
/// All DNS-Client keywords (level informational and below).
const DNS_CLIENT_KEYWORDS: u64 = u64::MAX;
/// Send buffer size of the session in KiB.
const SESSION_BUFFER_KB: u32 = 64;
/// Flush timer in seconds (bounds latency of small events).
const SESSION_FLUSH_SECONDS: u32 = 1;

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win32_error() -> u32 {
    // SAFETY: GetLastError has no preconditions and reads the per-thread slot.
    unsafe { GetLastError() }
}

/// True when the current process token is elevated (administrator / SYSTEM).
pub fn is_elevated() -> Result<bool, u32> {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: OpenProcessToken receives the pseudo handle of the current
    // process and a writable HANDLE slot; the token handle is closed below.
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 {
        return Err(win32_error());
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned: u32 = 0;
    // SAFETY: `elevation` is a valid TOKEN_ELEVATION buffer of the given size.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    let error = if ok == 0 { Some(win32_error()) } else { None };
    // SAFETY: `token` came from OpenProcessToken and is closed once here.
    unsafe {
        CloseHandle(token);
    }
    match error {
        Some(err) => Err(err),
        None => Ok(elevation.TokenIsElevated != 0),
    }
}

#[derive(Debug, Clone)]
struct ProcessInfo {
    name: String,
    path: String,
    signer: Option<String>,
}

impl ProcessInfo {
    fn unknown(pid: u32) -> Self {
        Self {
            name: format!("unknown-pid-{pid}"),
            path: String::new(),
            signer: None,
        }
    }
}

#[derive(Default)]
struct ProcessResolver {
    /// Keyed by `(pid, process creation time)` so PID reuse never returns a
    /// stale image/signer.
    cache: HashMap<(u32, i64), ProcessInfo>,
    signer_cache: HashMap<String, Option<String>>,
}

impl ProcessResolver {
    fn lookup(&mut self, pid: u32) -> ProcessInfo {
        let Some((path, creation)) = query_process_image(pid) else {
            return ProcessInfo::unknown(pid);
        };
        let key = (pid, creation);
        if let Some(info) = self.cache.get(&key) {
            return info.clone();
        }
        let name = Path::new(&path)
            .file_name()
            .and_then(|f| f.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unknown")
            .to_string();
        let signer = if let Some(cached) = self.signer_cache.get(&path) {
            cached.clone()
        } else {
            let verified = verify_signer(&path);
            self.signer_cache.insert(path.clone(), verified.clone());
            verified
        };
        let info = ProcessInfo { name, path, signer };
        if self.cache.len() > 2048 {
            self.cache.clear();
        }
        self.cache.insert(key, info.clone());
        info
    }
}

/// Queries the image path and creation timestamp (FILETIME ticks) of `pid`.
fn query_process_image(pid: u32) -> Option<(String, i64)> {
    // SAFETY: OpenProcess with query-limited-information access; the handle is
    // checked and closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if handle.is_null() {
        return None;
    }
    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut exit = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut kernel = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut user = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: all four pointers are valid writable FILETIME locals.
    let times_ok = unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` is a writable UTF-16 buffer whose capacity is in `size`.
    let name_ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut size) };
    // SAFETY: `handle` came from OpenProcess and is closed exactly once here.
    unsafe {
        CloseHandle(handle);
    }
    if name_ok == 0 || size == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buffer[..size as usize]);
    let creation_ticks = if times_ok != 0 {
        (((creation.dwHighDateTime as u64) << 32) | creation.dwLowDateTime as u64) as i64
    } else {
        0
    };
    Some((path, creation_ticks))
}

/// Authenticode signer display name for `path` (`WinVerifyTrust` with
/// cache-only revocation checks; `None` when unsigned/untrusted).
fn verify_signer(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let path_wide = wide(path);
    let mut file_info = WINTRUST_FILE_INFO::default();
    file_info.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
    file_info.pcwszFilePath = path_wide.as_ptr();
    // SAFETY: WINTRUST_DATA is a plain C struct; all-zero is the documented
    // initial state and every used field is set explicitly below.
    let mut data: WINTRUST_DATA = unsafe { std::mem::zeroed() };
    data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_NONE;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.Anonymous.pFile = &mut file_info;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE;
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `action` is a valid policy GUID and `data` references a live
    // WINTRUST_FILE_INFO whose path buffer outlives this call.
    let status = unsafe {
        WinVerifyTrust(
            ptr::null_mut(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut c_void,
        )
    };
    let signer = if status == 0 {
        // SAFETY: the state handle is valid while the trust state is open;
        // `signer_name_from_state` only borrows it and re-checks null.
        signer_name_from_state(data.hWVTStateData)
    } else {
        None
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: closes the trust state opened by the verify call above.
    unsafe {
        WinVerifyTrust(
            ptr::null_mut(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut c_void,
        );
    }
    signer
}

/// Extracts the first signer's simple display name from the trust state.
fn signer_name_from_state(state: HANDLE) -> Option<String> {
    if state.is_null() {
        return None;
    }
    // SAFETY: `state` is the open WVT state handle from WinVerifyTrust; the
    // provider data/signer/cert pointers are borrowed for the call only.
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            return None;
        }
        let cert = WTHelperGetProvCertFromChain(signer, 0);
        if cert.is_null() || (*cert).pCert.is_null() {
            return None;
        }
        let mut buffer = [0u16; 256];
        let len = CertGetNameStringW(
            (*cert).pCert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            ptr::null(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        );
        if len <= 1 {
            return None;
        }
        let name = String::from_utf16_lossy(&buffer[..(len as usize - 1).min(buffer.len())]);
        if name.trim().is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// State shared with the ETW event callback for the lifetime of the trace.
struct CallbackContext {
    sink: Box<dyn Fn(RawEvent) + Send + Sync>,
    resolver: Mutex<ProcessResolver>,
    dns: Mutex<DnsMap>,
}

impl CallbackContext {
    fn build_raw_event(&self, send: &NetworkSend, header_pid: u32, ts_utc: String, ts: chrono::DateTime<chrono::Utc>) -> Option<RawEvent> {
        let pid = if send.pid != 0 { send.pid } else { header_pid };
        if pid == 0 {
            return None;
        }
        let info = {
            let mut resolver = self.resolver.lock().unwrap_or_else(|e| e.into_inner());
            resolver.lookup(pid)
        };
        let host = {
            let mut dns = self.dns.lock().unwrap_or_else(|e| e.into_inner());
            dns.resolve(pid, send.dest_ip, ts)
        };
        let (dest_host, host_source) = match host {
            Some(host) => (Some(host), DHostSource::Dns),
            None => (None, DHostSource::Unknown),
        };
        Some(RawEvent {
            ts_utc,
            app_name: info.name,
            app_path: if info.path.is_empty() { None } else { Some(info.path) },
            app_signer: info.signer,
            app_bundle_id: None,
            pid: Some(pid),
            dest_host,
            host_source,
            // Windows Kernel-Network carries no SNI (architecture §6.6).
            sni: None,
            dest_ip: Some(send.dest_ip.to_string()),
            dest_port: Some(send.dest_port),
            protocol: send.protocol,
            bytes_out: send.size as u64,
            bytes_quality: DBytesQuality::Approximate,
        })
    }

    fn record_dns_answer(&self, answer: &DnsAnswer, pid: u32, ts: chrono::DateTime<chrono::Utc>) {
        if pid == 0 {
            return;
        }
        let mut dns = self.dns.lock().unwrap_or_else(|e| e.into_inner());
        // DNS-Client records carry no resolver TTL: the map uses its default
        // bounded TTL.
        dns.record_response(pid, &answer.host, &answer.addresses, None, ts);
        if dns.len() > 8192 {
            dns.prune(ts);
        }
    }
}

fn handle_record(record: &EVENT_RECORD, context: &CallbackContext) {
    let header = &record.EventHeader;
    let event_id = header.EventDescriptor.Id;
    if record.UserData.is_null() || record.UserDataLength == 0 {
        return;
    }
    let is_network = guid_eq(&header.ProviderId, &KERNEL_NETWORK_PROVIDER);
    let is_dns = guid_eq(&header.ProviderId, &DNS_CLIENT_PROVIDER);
    if !is_network && !is_dns {
        return;
    }
    // SAFETY: ETW guarantees `UserData` points to `UserDataLength` valid bytes
    // for the duration of the callback.
    let payload = unsafe { std::slice::from_raw_parts(record.UserData as *const u8, record.UserDataLength as usize) };
    let ts = parse::filetime_to_datetime(header.TimeStamp);
    if is_network {
        let Some(send) = parse::parse_network_send(event_id, payload) else {
            return;
        };
        let ts_utc = parse::format_datetime_utc(ts);
        if let Some(raw) = context.build_raw_event(&send, header.ProcessId, ts_utc, ts) {
            (context.sink)(raw);
        }
    } else if event_id == parse::EVT_DNS_RESPONSE {
        if let Some(answer) = parse::parse_dns_response(payload) {
            context.record_dns_answer(&answer, header.ProcessId, ts);
        }
    }
}

/// ETW event record callback (`EVENT_RECORD_CALLBACK`).
unsafe extern "system" fn event_record_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    // A malformed record must never unwind across the Win32 callback boundary.
    let guarded = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: ETW passes a valid record for the duration of the call.
        let record = &*record;
        let context = record.UserContext as *const CallbackContext;
        if context.is_null() {
            return;
        }
        // SAFETY: `UserContext` is the Box<CallbackContext> kept alive until
        // the ProcessTrace thread has joined (see RunningSession::drop).
        let context = &*context;
        handle_record(record, context);
    }));
    let _ = guarded;
}

/// Owned ETW session buffer (properties + session name) kept alive for the
/// StartTrace/ControlTrace calls.
struct SessionBuffers {
    name_wide: Vec<u16>,
    words: Vec<u64>,
}

impl SessionBuffers {
    fn new(session_name: &str) -> Self {
        let name_wide = wide(session_name);
        let props_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let total = props_size + name_wide.len() * 2;
        let mut words = vec![0u64; total.div_ceil(8)];
        // SAFETY: `words` is 8-byte aligned and large enough for
        // EVENT_TRACE_PROPERTIES + the UTF-16 session name appended after it.
        unsafe {
            let base = words.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            let name_ptr = (words.as_mut_ptr() as *mut u16).add(props_size / 2);
            ptr::copy_nonoverlapping(name_wide.as_ptr(), name_ptr, name_wide.len());
            let props = &mut *base;
            props.Wnode.BufferSize = total as u32;
            props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            // QPC client context (1) gives the callback FILETIME-ish QPC time.
            props.Wnode.ClientContext = 1;
            props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            props.BufferSize = SESSION_BUFFER_KB;
            props.FlushTimer = SESSION_FLUSH_SECONDS;
            props.LoggerNameOffset = props_size as u32;
            props.LogFileNameOffset = 0;
        }
        Self { name_wide, words }
    }

    fn properties_ptr(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.words.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES
    }
}

fn enable_provider(handle: windows_sys::Win32::System::Diagnostics::Etw::CONTROLTRACE_HANDLE, provider: &GUID, keywords: u64) -> u32 {
    // SAFETY: ENABLE_TRACE_PARAMETERS is a plain C struct; the version-2
    // layout with no filters is all that is needed here.
    let mut params: ENABLE_TRACE_PARAMETERS = unsafe { std::mem::zeroed() };
    params.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
    // SAFETY: `handle` is a live trace handle, `provider` a valid GUID.
    unsafe {
        EnableTraceEx2(
            handle,
            provider,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION as u8,
            keywords,
            0,
            0,
            &params,
        )
    }
}

struct RunningSession {
    session: SessionBuffers,
    trace: windows_sys::Win32::System::Diagnostics::Etw::PROCESSTRACE_HANDLE,
    thread: Option<JoinHandle<()>>,
    /// Kept alive while the trace thread runs; the callback reads through a
    /// raw pointer into this box.
    _context: Box<CallbackContext>,
}

impl Drop for RunningSession {
    fn drop(&mut self) {
        // Stop the session so ProcessTrace returns, then join the trace thread
        // before the callback context is freed.
        let zero_handle = windows_sys::Win32::System::Diagnostics::Etw::CONTROLTRACE_HANDLE { Value: 0 };
        // SAFETY: the buffers belong to this session; STOP with a null handle
        // addresses the session by name.
        unsafe {
            ControlTraceW(
                zero_handle,
                self.session.name_wide.as_ptr(),
                self.session.properties_ptr(),
                EVENT_TRACE_CONTROL_STOP,
            );
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        // CloseTrace happened at the end of the trace thread.
        let _ = self.trace;
    }
}

/// Real Windows ETW capture backend.
pub struct EtwBackend {
    _agent_version: String,
    session: Mutex<Option<RunningSession>>,
}

impl EtwBackend {
    pub fn new(agent_version: &str) -> Self {
        Self {
            _agent_version: agent_version.to_string(),
            session: Mutex::new(None),
        }
    }

    /// Checks that the current process can open an ETW session.
    fn check_permission(&self) -> Result<(), CaptureError> {
        match is_elevated() {
            Ok(true) => Ok(()),
            Ok(false) => Err(CaptureError::PermissionRequired(
                "Windows ETW capture requires an elevated (administrator/SYSTEM) process".to_string(),
            )),
            Err(code) => Err(CaptureError::BackendUnavailable(format!(
                "cannot read the process token elevation (Windows error {code})"
            ))),
        }
    }

    fn start_session(
        &self,
        sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        stop: Arc<AtomicBool>,
    ) -> Result<RunningSession, CaptureError> {
        self.check_permission()?;
        let mut session = SessionBuffers::new(ETW_SESSION_NAME);
        // Clean up a stale session left behind by a previous crash.
        // SAFETY: name/properties pointers stay valid for the call.
        unsafe {
            let zero = windows_sys::Win32::System::Diagnostics::Etw::CONTROLTRACE_HANDLE { Value: 0 };
            ControlTraceW(
                zero,
                session.name_wide.as_ptr(),
                session.properties_ptr(),
                EVENT_TRACE_CONTROL_STOP,
            );
        }
        let mut handle = windows_sys::Win32::System::Diagnostics::Etw::CONTROLTRACE_HANDLE { Value: 0 };
        // SAFETY: `handle` and the properties buffer are valid for the call.
        let mut status = unsafe {
            StartTraceW(&mut handle, session.name_wide.as_ptr(), session.properties_ptr())
        };
        if status == ERROR_ALREADY_EXISTS {
            // One retry after the stale-stop above.
            // SAFETY: same invariants as above.
            unsafe {
                let zero = windows_sys::Win32::System::Diagnostics::Etw::CONTROLTRACE_HANDLE { Value: 0 };
                ControlTraceW(
                    zero,
                    session.name_wide.as_ptr(),
                    session.properties_ptr(),
                    EVENT_TRACE_CONTROL_STOP,
                );
                status = StartTraceW(&mut handle, session.name_wide.as_ptr(), session.properties_ptr());
            }
        }
        if status != 0 {
            return Err(match status {
                ERROR_ACCESS_DENIED => CaptureError::PermissionRequired(
                    "Windows ETW session start was denied (administrator/SYSTEM required)".to_string(),
                ),
                code => CaptureError::Io(format!("StartTraceW failed: Windows error {code}")),
            });
        }
        let network_status = enable_provider(handle, &KERNEL_NETWORK_PROVIDER, KERNEL_NETWORK_KEYWORDS);
        if network_status != 0 {
            // Stop the session before reporting the failure.
            // SAFETY: `handle` is the live session handle.
            unsafe {
                ControlTraceW(handle, ptr::null(), session.properties_ptr(), EVENT_TRACE_CONTROL_STOP);
            }
            return Err(CaptureError::Io(format!(
                "EnableTraceEx2(Kernel-Network) failed: Windows error {network_status}"
            )));
        }
        let dns_status = enable_provider(handle, &DNS_CLIENT_PROVIDER, DNS_CLIENT_KEYWORDS);
        if dns_status != 0 {
            // SAFETY: `handle` is the live session handle.
            unsafe {
                ControlTraceW(handle, ptr::null(), session.properties_ptr(), EVENT_TRACE_CONTROL_STOP);
            }
            return Err(CaptureError::Io(format!(
                "EnableTraceEx2(DNS-Client) failed: Windows error {dns_status}"
            )));
        }
        let mut context = Box::new(CallbackContext {
            sink,
            resolver: Mutex::new(ProcessResolver::default()),
            dns: Mutex::new(DnsMap::new()),
        });
        let context_ptr: *mut CallbackContext = &mut *context;
        // SAFETY: EVENT_TRACE_LOGFILEW is a plain C struct; zeroed is the
        // documented initial state, every used field is assigned below.
        let mut logfile: EVENT_TRACE_LOGFILEW = unsafe { std::mem::zeroed() };
        logfile.LoggerName = session.name_wide.as_mut_ptr();
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(event_record_callback);
        logfile.Context = context_ptr as *mut c_void;
        // SAFETY: `logfile` is fully initialised and only used for this call.
        let trace = unsafe { OpenTraceW(&mut logfile) };
        if trace.Value == 0 || trace.Value == u64::MAX {
            let code = win32_error();
            // SAFETY: `handle` is the live session handle; stop it on failure.
            unsafe {
                ControlTraceW(handle, ptr::null(), session.properties_ptr(), EVENT_TRACE_CONTROL_STOP);
            }
            return Err(CaptureError::Io(format!(
                "OpenTraceW failed: Windows error {code}"
            )));
        }
        let trace_for_thread = trace;
        let thread = thread::Builder::new()
            .name("duyarga-d-etw-trace".to_string())
            .spawn(move || {
                // Blocks until the session is stopped (ControlTrace STOP) or
                // the trace is closed. `context_ptr` stays valid because it is
                // owned by RunningSession until this thread has been joined.
                // SAFETY: `trace_for_thread` is the handle opened above.
                unsafe {
                    ProcessTrace(&trace_for_thread, 1, ptr::null(), ptr::null());
                    CloseTrace(trace_for_thread);
                }
                let _ = &stop;
            })
            .map_err(|e| {
                // SAFETY: `trace` is the handle opened above.
                unsafe {
                    CloseTrace(trace);
                    ControlTraceW(handle, ptr::null(), session.properties_ptr(), EVENT_TRACE_CONTROL_STOP);
                }
                CaptureError::Io(format!("cannot spawn ETW trace thread: {e}"))
            })?;
        Ok(RunningSession {
            session,
            trace,
            thread: Some(thread),
            _context: context,
        })
    }
}

impl CaptureBackend for EtwBackend {
    fn capture_backend(&self) -> DCaptureBackend {
        DCaptureBackend::WinEtwKernelNetwork
    }

    fn probe(&self) -> Result<(), CaptureError> {
        self.check_permission()
    }

    fn start(
        &mut self,
        sink: Box<dyn Fn(RawEvent) + Send + Sync>,
        stop: Arc<AtomicBool>,
    ) -> Result<(), CaptureError> {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if session.is_some() {
            return Err(CaptureError::Io("ETW capture is already running".to_string()));
        }
        let running = self.start_session(sink, stop)?;
        *session = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        // Dropping the RunningSession stops the ETW session, joins the trace
        // thread and then releases the callback context.
        drop(session.take());
    }
}

impl Drop for EtwBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_guids_match_the_published_identifiers() {
        assert_eq!(KERNEL_NETWORK_PROVIDER.data1, 0x7dd42a49);
        assert_eq!(DNS_CLIENT_PROVIDER.data1, 0x1c95126e);
        assert!(guid_eq(&KERNEL_NETWORK_PROVIDER, &KERNEL_NETWORK_PROVIDER));
        assert!(!guid_eq(&KERNEL_NETWORK_PROVIDER, &DNS_CLIENT_PROVIDER));
    }

    #[test]
    fn session_buffers_layout_holds_properties_and_session_name() {
        let mut buffers = SessionBuffers::new(ETW_SESSION_NAME);
        let capacity = buffers.words.len() * 8;
        let props_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
        let name_bytes = (ETW_SESSION_NAME.encode_utf16().count() + 1) * 2;
        // SAFETY: the buffer was initialised by SessionBuffers::new for the
        // duration of the test.
        unsafe {
            let props = &*buffers.properties_ptr();
            assert_eq!(props.Wnode.BufferSize as usize, props_size + name_bytes);
            assert!(props.Wnode.BufferSize as usize <= capacity);
            assert_eq!(props.Wnode.Flags, WNODE_FLAG_TRACED_GUID);
            assert_eq!(props.LogFileMode, EVENT_TRACE_REAL_TIME_MODE);
            assert_eq!(props.LoggerNameOffset as usize, props_size);
            let name_ptr = (buffers.words.as_mut_ptr() as *const u16).add(props_size / 2);
            let len = ETW_SESSION_NAME.encode_utf16().count();
            let name = std::slice::from_raw_parts(name_ptr, len);
            let decoded = String::from_utf16_lossy(name);
            assert_eq!(decoded, ETW_SESSION_NAME);
        }
    }

    #[test]
    fn elevated_check_returns_a_result_without_panicking() {
        // The test runner is usually not elevated: `Ok(false)` and
        // `Err(code)` are both valid outcomes, only an unexpected error shape
        // would fail here.
        match is_elevated() {
            Ok(value) => {
                let _ = value;
            }
            Err(code) => assert_ne!(code, 0),
        }
    }

    #[test]
    fn backend_probe_requires_elevation_or_reports_ok() {
        let backend = EtwBackend::new("0.1.0");
        match backend.probe() {
            Ok(()) => {}
            Err(CaptureError::PermissionRequired(msg)) => assert!(msg.contains("elevated")),
            other => panic!("unexpected probe result: {other:?}"),
        }
        assert_eq!(backend.capture_backend(), DCaptureBackend::WinEtwKernelNetwork);
    }

    #[test]
    fn start_reports_permission_required_when_not_elevated() {
        let mut backend = EtwBackend::new("0.1.0");
        if matches!(is_elevated(), Ok(false)) {
            let sink: Box<dyn Fn(RawEvent) + Send + Sync> = Box::new(|_| {});
            let stop = Arc::new(AtomicBool::new(false));
            match backend.start(sink, stop) {
                Err(CaptureError::PermissionRequired(msg)) => assert!(msg.contains("elevated")),
                other => panic!("expected PermissionRequired, got {other:?}"),
            }
            backend.stop();
        }
    }
}
