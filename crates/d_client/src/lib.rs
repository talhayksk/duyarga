//! Module D client — local IPC client for the privileged D service, platform
//! install/OS-state boundary and the nm-host helpers (architecture §13.4,
//! §13.5). No TCP/UDP sockets and no HTTP client anywhere in this crate: the
//! only transports are a Windows named pipe / Unix domain socket and stdio.

#![forbid(unsafe_code)]

pub mod install;
pub mod nm_install;
pub mod nm_listener;
pub mod service_client;

pub use service_client::{DServiceClient, IpcServiceClient, ServiceClientError, ServiceClientErrorKind};
