//! Windows named-pipe transport for the D service IPC channel (architecture
//! §13.4). Uses the Win32 named-pipe API directly because the pipe needs a
//! custom SDDL security descriptor (SYSTEM/Administrators full control,
//! Authenticated Users read/write) and overlapped ConnectNamedPipe so the
//! listener can stop cleanly. `std` offers neither.
//!
//! Every `unsafe` block carries a `// SAFETY:` comment explaining the
//! invariant it relies on.

#![allow(unsafe_code)]

use super::transport::{IpcListener, IpcStream, ReadOutcome};
use std::collections::VecDeque;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_OPERATION_ABORTED, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, OVERLAPPED, OVERLAPPED_0, OVERLAPPED_0_0,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Pipe security descriptor: SYSTEM and Administrators full control,
/// Authenticated Users read/write (architecture §13.4, D9 token gate on top).
pub const D_IPC_PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)";

/// Maximum concurrent pipe instances (S3-09): the IpcServer accepts at most
/// `MAX_CONCURRENT_CONNECTIONS` (8) connections, plus one pending listening
/// instance.
pub const PIPE_INSTANCE_LIMIT: u32 = 9;
const PIPE_BUFFER_BYTES: u32 = 64 * 1024;
const ACCEPT_POLL_MS: u32 = 100;
const READ_CHUNK_BYTES: usize = 8 * 1024;
const WRITE_CHUNK_BYTES: usize = 32 * 1024;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    // SAFETY: GetLastError has no preconditions and reads the per-thread slot.
    unsafe { GetLastError() }
}

fn zeroed_overlapped(event: HANDLE) -> Box<OVERLAPPED> {
    // SAFETY: OVERLAPPED is a plain C struct; an all-zero value is the
    // documented "no offsets/no event" initial state, then `hEvent` is set.
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    ov.Anonymous = OVERLAPPED_0 {
        Anonymous: OVERLAPPED_0_0 {
            Offset: 0,
            OffsetHigh: 0,
        },
    };
    ov.hEvent = event;
    Box::new(ov)
}

fn create_event() -> Result<HANDLE, String> {
    // SAFETY: creates an unnamed manual-reset event; no pointers dereferenced.
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() || event == INVALID_HANDLE_VALUE {
        return Err(format!("CreateEventW failed: error {}", last_error()));
    }
    Ok(event)
}

fn close_handle(handle: HANDLE) {
    if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
        // SAFETY: the handle was returned by Win32 and is owned by the caller,
        // which guarantees it is closed exactly once.
        unsafe {
            CloseHandle(handle);
        }
    }
}

/// Named-pipe listener creating one server instance per `accept` call.
///
/// S3-02: the first instance is created with `FILE_FLAG_FIRST_PIPE_INSTANCE`
/// during `open`, so a pre-existing pipe with the same name (a squatter) makes
/// the listener fail instead of silently sharing a name with an attacker. A
/// fresh pending instance is created as soon as one connection is accepted, so
/// the server keeps the name owned for its whole life. Instances are bounded
/// (`PIPE_INSTANCE_LIMIT`, S3-09) instead of `PIPE_UNLIMITED_INSTANCES`.
pub struct WindowsPipeListener {
    name_wide: Vec<u16>,
    /// SECURITY_DESCRIPTOR allocated by `ConvertStringSecurityDescriptor…`.
    security_descriptor: PSECURITY_DESCRIPTOR,
    /// Next unconnected pipe instance (bound with FIRST_PIPE_INSTANCE first).
    pending: Option<HANDLE>,
    instance_count: u32,
    closed: AtomicBool,
}

// SAFETY: the raw security descriptor is only read (never mutated) by
// `CreateNamedPipeW` on the owning thread; the listener is moved between
// threads and a security descriptor has no thread affinity.
unsafe impl Send for WindowsPipeListener {}

impl WindowsPipeListener {
    /// Builds a listener bound to `pipe_name` (`\\.\pipe\<name>`) with the SDDL
    /// security descriptor. Claims the pipe name atomically: fails when a pipe
    /// with this name already exists.
    pub fn open(pipe_name: &str, sddl: &str) -> Result<Self, String> {
        let sddl_wide = wide(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl_wide` is a valid null-terminated UTF-16 string and
        // `descriptor` points to a writable local; the resulting allocation is
        // owned by us and released with LocalFree in Drop.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 || descriptor.is_null() {
            return Err(format!(
                "invalid D IPC pipe security descriptor (error {})",
                last_error()
            ));
        }
        let name_wide = wide(pipe_name);
        let pending = match create_pipe_instance(&name_wide, descriptor, true) {
            Ok(handle) => handle,
            Err(err) => {
                // SAFETY: the descriptor came from ConvertStringSecurityDescriptor
                // (LocalAlloc) and is freed exactly once on this error path.
                unsafe {
                    LocalFree(descriptor as *mut core::ffi::c_void);
                }
                return Err(format!(
                    "cannot claim the D IPC pipe name '{pipe_name}' (another pipe with this name exists): {err}"
                ));
            }
        };
        Ok(Self {
            name_wide,
            security_descriptor: descriptor,
            pending: Some(pending),
            instance_count: 1,
            closed: AtomicBool::new(false),
        })
    }

    /// Creates the next instance while the listener still owns the name.
    fn create_next_pending(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let first = self.instance_count == 0;
        match create_pipe_instance(&self.name_wide, self.security_descriptor, first) {
            Ok(handle) => {
                self.pending = Some(handle);
                self.instance_count = self.instance_count.saturating_add(1);
            }
            Err(_) => {
                // Bounded instances exhausted or the name is gone: the next
                // accept retries. Nothing else to keep.
            }
        }
    }
}

fn create_pipe_instance(
    name_wide: &[u16],
    security_descriptor: PSECURITY_DESCRIPTOR,
    first: bool,
) -> Result<HANDLE, String> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: security_descriptor,
        bInheritHandle: 0,
    };
    let open_mode = if first {
        PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE
    } else {
        PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED
    };
    // SAFETY: `name_wide` is a valid null-terminated UTF-16 string, `sa`
    // references a live security descriptor for the duration of the call, and
    // the returned handle is checked below.
    let handle = unsafe {
        CreateNamedPipeW(
            name_wide.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_INSTANCE_LIMIT,
            PIPE_BUFFER_BYTES,
            PIPE_BUFFER_BYTES,
            0,
            &sa,
        )
    };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(format!("CreateNamedPipeW failed: error {}", last_error()));
    }
    Ok(handle)
}

impl Drop for WindowsPipeListener {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.take() {
            close_handle(pending);
        }
        if !self.security_descriptor.is_null() {
            // SAFETY: the pointer came from ConvertStringSecurityDescriptor…
            // (LocalAlloc) and is freed exactly once here.
            unsafe {
                LocalFree(self.security_descriptor as *mut core::ffi::c_void);
            }
            self.security_descriptor = ptr::null_mut();
        }
    }
}

impl IpcListener for WindowsPipeListener {
    fn accept(&mut self, stop: &AtomicBool) -> Result<Box<dyn IpcStream>, String> {
        if self.closed.load(Ordering::SeqCst) || stop.load(Ordering::SeqCst) {
            return Err("listener stopped".to_string());
        }
        let handle = match self.pending.take() {
            Some(handle) => handle,
            None => {
                self.create_next_pending();
                match self.pending.take() {
                    Some(handle) => handle,
                    None => {
                        return Err(format!(
                            "CreateNamedPipeW failed: no free pipe instance (limit {PIPE_INSTANCE_LIMIT}, error {})",
                            last_error()
                        ));
                    }
                }
            }
        };
        let connect_event = match create_event() {
            Ok(event) => event,
            Err(err) => {
                close_handle(handle);
                return Err(err);
            }
        };
        // The overlapped structure must stay alive until the pending connect
        // completes or is cancelled; it lives on this stack frame.
        let mut connect_ov = zeroed_overlapped(connect_event);
        // SAFETY: `handle` is a live pipe instance and `connect_ov` is a live
        // OVERLAPPED with a valid event handle.
        let started = unsafe { ConnectNamedPipe(handle, &mut *connect_ov) };
        let mut connected = started != 0;
        if !connected {
            let err = last_error();
            if err == ERROR_PIPE_CONNECTED {
                connected = true;
            } else if err == ERROR_IO_PENDING {
                loop {
                    if stop.load(Ordering::SeqCst) || self.closed.load(Ordering::SeqCst) {
                        // Cancel the pending connect, reap it, and give up.
                        // SAFETY: `connect_ov` is the OVERLAPPED of the pending
                        // connect on this handle; CancelIoEx only cancels it.
                        unsafe {
                            CancelIoEx(handle, &*connect_ov);
                            let mut ignored: u32 = 0;
                            GetOverlappedResult(handle, &*connect_ov, &mut ignored, 1);
                        }
                        close_handle(connect_event);
                        close_handle(handle);
                        return Err("listener stopped".to_string());
                    }
                    // SAFETY: waiting on the manual-reset event created above.
                    let waited = unsafe { WaitForSingleObject(connect_event, ACCEPT_POLL_MS) };
                    if waited == WAIT_OBJECT_0 {
                        let mut transferred: u32 = 0;
                        // SAFETY: the event signalled completion of `connect_ov`.
                        let ok =
                            unsafe { GetOverlappedResult(handle, &*connect_ov, &mut transferred, 0) };
                        if ok == 0 {
                            let err = last_error();
                            close_handle(connect_event);
                            close_handle(handle);
                            return Err(format!("ConnectNamedPipe failed: error {err}"));
                        }
                        connected = true;
                        break;
                    }
                    if waited != WAIT_TIMEOUT {
                        let err = last_error();
                        close_handle(connect_event);
                        close_handle(handle);
                        return Err(format!("ConnectNamedPipe wait failed: error {err}"));
                    }
                }
            } else {
                close_handle(connect_event);
                close_handle(handle);
                return Err(format!("ConnectNamedPipe failed: error {err}"));
            }
        }
        if !connected {
            close_handle(connect_event);
            close_handle(handle);
            return Err("ConnectNamedPipe did not connect".to_string());
        }
        // Keep the next instance pending so the server never releases the pipe
        // name between connections (anti-squatting).
        self.create_next_pending();
        Ok(Box::new(PipeStream {
            handle,
            read_event: connect_event,
            write_event: None,
            pending_read: None,
            ready: VecDeque::new(),
            eof: false,
            closed: false,
        }))
    }

    fn close(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// Expected production image of the privileged D service (S3-01): the
/// protected copy under `%ProgramFiles%\Duyarga\duyarga-d-service.exe`.
pub fn protected_service_image() -> Option<std::path::PathBuf> {
    let program_files = std::env::var("ProgramFiles")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            std::env::var("SystemDrive")
                .ok()
                .filter(|v| !v.trim().is_empty())
                .map(|drive| format!("{}\\Program Files", drive.trim_end_matches(['\\', '/'])))
        })?;
    Some(
        std::path::PathBuf::from(program_files)
            .join("Duyarga")
            .join("duyarga-d-service.exe"),
    )
}

/// Verifies the process at the other end of a connected named pipe (S3-02):
/// the server PID is resolved with `GetNamedPipeServerProcessId` and its full
/// image path with `QueryFullProcessImageNameW`; the path must be one of
/// `expected_images` (case-insensitive comparison via
/// [`crate::win_acl::image_path_is_allowed`]). Any failure rejects the
/// connection before the client sends the IPC token.
pub fn verify_pipe_server(
    file: &std::fs::File,
    expected_images: &[std::path::PathBuf],
) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    let handle = file.as_raw_handle() as HANDLE;
    let mut pid: u32 = 0;
    // SAFETY: `handle` is the live pipe handle owned by `file`; `pid` is a
    // valid writable local.
    let ok = unsafe { GetNamedPipeServerProcessId(handle, &mut pid) };
    if ok == 0 || pid == 0 {
        return Err(format!(
            "cannot resolve the named pipe server process (error {})",
            last_error()
        ));
    }
    // SAFETY: OpenProcess only returns a handle; privileges are requested.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(format!(
            "cannot open the named pipe server process {pid} to verify its image (error {})",
            last_error()
        ));
    }
    let mut buffer = [0u16; 32768];
    let mut size = buffer.len() as u32;
    // SAFETY: `process` is a live handle with PROCESS_QUERY_LIMITED_INFORMATION
    // and `buffer` is a valid writable UTF-16 buffer of `size` units.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) };
    let err = last_error();
    close_handle(process);
    if ok == 0 {
        return Err(format!(
            "cannot read the image path of the named pipe server process {pid} (error {err})"
        ));
    }
    let image = String::from_utf16_lossy(&buffer[..size as usize]);
    let expected: Vec<String> = expected_images
        .iter()
        .map(|p| p.as_os_str().to_string_lossy().to_string())
        .collect();
    if crate::win_acl::image_path_is_allowed(&image, &expected) {
        Ok(())
    } else {
        Err(format!(
            "the named pipe server image '{image}' (pid {pid}) is not an allowed server"
        ))
    }
}

struct PendingRead {
    ov: Box<OVERLAPPED>,
    buffer: Box<[u8; READ_CHUNK_BYTES]>,
}

/// One connected pipe instance (duplex byte stream).
struct PipeStream {
    handle: HANDLE,
    read_event: HANDLE,
    write_event: Option<HANDLE>,
    pending_read: Option<PendingRead>,
    ready: VecDeque<u8>,
    eof: bool,
    closed: bool,
}

// SAFETY: the raw Win32 handles are only used by the owning stream; a handle
// value may be moved to another thread (handles have no thread affinity).
unsafe impl Send for PipeStream {}

impl PipeStream {
    /// Waits up to `wait_ms` for the pending overlapped read. On completion
    /// moves the bytes into `self.ready` (or marks EOF).
    fn poll_pending_read(&mut self, wait_ms: u32) -> Result<(), String> {
        if self.pending_read.is_none() {
            return Ok(());
        }
        // SAFETY: waiting on the manual-reset read event owned by this stream.
        let waited = unsafe { WaitForSingleObject(self.read_event, wait_ms) };
        if waited == WAIT_TIMEOUT {
            return Ok(());
        }
        if waited != WAIT_OBJECT_0 {
            return Err(format!("ReadFile wait failed: error {}", last_error()));
        }
        let mut transferred: u32 = 0;
        let failing = {
            let pending = self.pending_read.as_ref().expect("pending read exists");
            // SAFETY: the event signalled completion of the pending OVERLAPPED
            // stored in `self.pending_read` on `self.handle`.
            let ok =
                unsafe { GetOverlappedResult(self.handle, &*pending.ov, &mut transferred, 0) };
            if ok == 0 {
                Some(last_error())
            } else {
                None
            }
        };
        // The transfer is complete: take the pending read before touching buffers.
        let pending = self.pending_read.take().expect("pending read exists");
        if let Some(err) = failing {
            if err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA || err == ERROR_OPERATION_ABORTED {
                self.eof = true;
                return Ok(());
            }
            return Err(format!("ReadFile failed: error {err}"));
        }
        if transferred == 0 {
            self.eof = true;
            return Ok(());
        }
        let n = (transferred as usize).min(READ_CHUNK_BYTES);
        self.ready.extend(&pending.buffer[..n]);
        Ok(())
    }

    /// Starts an overlapped read. Returns immediately when the read completed
    /// synchronously (bytes are in `self.ready` / `self.eof`).
    fn start_read(&mut self) -> Result<(), String> {
        let event = self.read_event;
        let mut ov = zeroed_overlapped(event);
        let buffer = Box::new([0u8; READ_CHUNK_BYTES]);
        let mut transferred: u32 = 0;
        // SAFETY: `self.handle` is a live pipe instance, `buffer` is a valid
        // writable buffer of READ_CHUNK_BYTES, `ov` is a live OVERLAPPED whose
        // event survives in `self.read_event`; the buffers are moved into
        // `self.pending_read` when the read stays pending so they outlive it.
        let ok = unsafe {
            ReadFile(
                self.handle,
                buffer.as_ptr() as *mut u8,
                READ_CHUNK_BYTES as u32,
                &mut transferred,
                &mut *ov,
            )
        };
        if ok != 0 {
            if transferred == 0 {
                self.eof = true;
            } else {
                let n = (transferred as usize).min(READ_CHUNK_BYTES);
                self.ready.extend(&buffer[..n]);
            }
            return Ok(());
        }
        let err = last_error();
        match err {
            ERROR_IO_PENDING => {
                self.pending_read = Some(PendingRead { ov, buffer });
                Ok(())
            }
            ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_OPERATION_ABORTED => {
                self.eof = true;
                Ok(())
            }
            other => Err(format!("ReadFile failed: error {other}")),
        }
    }

    fn drain_ready(&mut self, buf: &mut [u8]) -> Option<usize> {
        if self.ready.is_empty() {
            return None;
        }
        let n = buf.len().min(self.ready.len());
        for slot in buf.iter_mut().take(n) {
            *slot = self.ready.pop_front().expect("ready has n bytes");
        }
        Some(n)
    }
}

impl IpcStream for PipeStream {
    fn read_chunk(&mut self, buf: &mut [u8], timeout: Duration) -> Result<ReadOutcome, String> {
        if self.closed {
            return Ok(ReadOutcome::Eof);
        }
        if let Some(n) = self.drain_ready(buf) {
            return Ok(ReadOutcome::Data(n));
        }
        if self.eof {
            return Ok(ReadOutcome::Eof);
        }
        if self.pending_read.is_none() {
            self.start_read()?;
        }
        let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
        self.poll_pending_read(ms.max(1))?;
        if let Some(n) = self.drain_ready(buf) {
            return Ok(ReadOutcome::Data(n));
        }
        if self.eof {
            return Ok(ReadOutcome::Eof);
        }
        Ok(ReadOutcome::Timeout)
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), String> {
        if self.closed {
            return Err("pipe connection is closed".to_string());
        }
        if self.write_event.is_none() {
            self.write_event = Some(create_event()?);
        }
        let event = self.write_event.expect("write event created above");
        let mut offset = 0usize;
        while offset < data.len() {
            let end = (offset + WRITE_CHUNK_BYTES).min(data.len());
            let slice = &data[offset..end];
            let mut ov = zeroed_overlapped(event);
            let mut transferred: u32 = 0;
            // SAFETY: `self.handle` is a live pipe instance and `slice` stays
            // alive until the overlapped write below has completed.
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    slice.as_ptr(),
                    slice.len() as u32,
                    &mut transferred,
                    &mut *ov,
                )
            };
            if ok == 0 {
                let err = last_error();
                if err != ERROR_IO_PENDING {
                    return Err(format!("WriteFile failed: error {err}"));
                }
                // SAFETY: waiting on the manual-reset write event.
                let waited = unsafe { WaitForSingleObject(event, u32::MAX) };
                if waited != WAIT_OBJECT_0 {
                    return Err(format!("WriteFile wait failed: error {}", last_error()));
                }
                let mut done: u32 = 0;
                // SAFETY: the event signalled completion of `ov` on `self.handle`.
                let ok = unsafe { GetOverlappedResult(self.handle, &*ov, &mut done, 0) };
                if ok == 0 {
                    return Err(format!("WriteFile failed: error {}", last_error()));
                }
                transferred = done;
            }
            if transferred == 0 {
                return Err("pipe write made no progress".to_string());
            }
            offset += transferred as usize;
        }
        // Best-effort flush so clients see responses/pushes promptly.
        // SAFETY: `self.handle` is a live pipe instance.
        unsafe {
            FlushFileBuffers(self.handle);
        }
        Ok(())
    }

    fn shutdown(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(pending) = self.pending_read.take() {
            // SAFETY: cancels and reaps the pending read before handle close.
            unsafe {
                CancelIoEx(self.handle, &*pending.ov);
                let mut ignored: u32 = 0;
                GetOverlappedResult(self.handle, &*pending.ov, &mut ignored, 1);
            }
        }
        // SAFETY: `self.handle` is a live connected pipe instance owned here.
        unsafe {
            DisconnectNamedPipe(self.handle);
        }
        close_handle(self.handle);
        close_handle(self.read_event);
        if let Some(event) = self.write_event.take() {
            close_handle(event);
        }
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl std::fmt::Debug for PipeStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PipeStream")
            .field("closed", &self.closed)
            .field("pending_read", &self.pending_read.is_some())
            .finish()
    }
}
