//! Native-messaging bridge state machine (architecture 5.8, 13.4).
//!
//! Extension messages:
//! - `hello` -> connect to the core `app_ipc` endpoint, send `auth`
//!   (`{browser, ext_id, ext_version}` + token), forward the core `config` to
//!   the extension. When the core is not reachable the last cached config for
//!   that browser is returned (fail-closed `{d_enabled:false, collect:false}`
//!   when nothing is cached);
//! - `page_submit` -> validate (shared [`crate::validate::validate_page_submit`]),
//!   forward to the core and relay its `ack`; when the core endpoint is not
//!   available append the validated `page_submit` line to
//!   `{data_dir}/extension-spool.ndjson` and answer `ack {ok:true}`.
//!
//! Invalid input is answered with `ack {ok:false, error_code:"INVALID_PARAMS"}`
//! and is neither forwarded nor spooled.

use crate::core_client::{
    auth_line, read_ipc_token, CoreConnector, CoreEvent, CoreSession, ACK_TIMEOUT,
    HANDSHAKE_TIMEOUT,
};
use crate::spool::{append_spool_line, SpoolError};
use crate::validate::{
    parse_nm_page_submit_json, validate_hello, validate_page_submit, ValidationError,
};
use duyarga_contract::d_event::DBrowser;
use duyarga_contract::d_ipc::{
    AppIpcConfig, AppIpcPageSubmit, DMsgAck, DMsgConfig, DMsgPageSubmit, NmHello, NmAck, NmConfig,
    D_IPC_PROTOCOL_VERSION,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

/// Error code for rejected or invalid extension messages.
pub const ERROR_INVALID_PARAMS: &str = "INVALID_PARAMS";
/// Error code when the host could not persist a spooled submission.
pub const ERROR_HOST_UNAVAILABLE: &str = "HOST_UNAVAILABLE";
/// File under `{data_dir}` holding the last config pushed by the core per
/// browser; used only when the core endpoint is unreachable so the extension
/// keeps collecting what the user already enabled (both booleans, no data).
pub const CONFIG_CACHE_FILE: &str = "extension-config.json";

/// Builds the extension `ack` payload.
pub fn nm_ack(ok: bool, error_code: Option<&str>) -> NmAck {
    NmAck {
        v: D_IPC_PROTOCOL_VERSION,
        kind: DMsgAck::Tag,
        ok,
        error_code: error_code.map(str::to_string),
    }
}

/// Host bridge: one instance per host process.
pub struct Bridge {
    data_dir: PathBuf,
    connector: Box<dyn CoreConnector>,
    hello: Option<NmHello>,
    session: Option<Box<dyn CoreSession>>,
    handshake_timeout: Duration,
    ack_timeout: Duration,
}

impl Bridge {
    /// Production bridge connected to the platform default `app_ipc` endpoint.
    pub fn production(data_dir: impl Into<PathBuf>) -> Self {
        Self::new(
            data_dir,
            Box::new(crate::core_client::AppIpcConnector::production()),
        )
    }

    pub fn new(data_dir: impl Into<PathBuf>, connector: Box<dyn CoreConnector>) -> Self {
        Self {
            data_dir: data_dir.into(),
            connector,
            hello: None,
            session: None,
            handshake_timeout: HANDSHAKE_TIMEOUT,
            ack_timeout: ACK_TIMEOUT,
        }
    }

    pub fn with_timeouts(mut self, handshake_timeout: Duration, ack_timeout: Duration) -> Self {
        self.handshake_timeout = handshake_timeout;
        self.ack_timeout = ack_timeout;
        self
    }

    /// Handles one extension message payload and returns the native-messaging
    /// payloads to write back to the extension, in order.
    pub fn handle_payload(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        let value: Value = match serde_json::from_slice(payload) {
            Ok(value) => value,
            Err(_) => {
                return vec![Self::encode_ack(nm_ack(false, Some(ERROR_INVALID_PARAMS)))];
            }
        };
        match value.get("type").and_then(|v| v.as_str()).unwrap_or("") {
            "hello" => self.handle_hello(payload),
            "page_submit" => self.handle_page_submit(payload),
            _ => vec![Self::encode_ack(nm_ack(false, Some(ERROR_INVALID_PARAMS)))],
        }
    }

    fn handle_hello(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        let hello: NmHello = match serde_json::from_slice(payload) {
            Ok(hello) => hello,
            Err(_) => return Vec::new(),
        };
        if validate_hello(&hello).is_err() {
            return Vec::new();
        }
        self.close_session();
        let browser = hello.browser;
        self.hello = Some(hello);
        match self.establish_session() {
            Ok(config) => {
                self.remember_config(browser, &config);
                vec![Self::encode_config(&config)]
            }
            Err(err) => {
                self.log(format!("core app_ipc is not available on hello: {err}"));
                let cached = self.cached_config(browser);
                vec![Self::encode_config(&cached)]
            }
        }
    }

    fn handle_page_submit(&mut self, payload: &[u8]) -> Vec<Vec<u8>> {
        let rejected = || vec![Self::encode_ack(nm_ack(false, Some(ERROR_INVALID_PARAMS)))];
        let nm_submit = match parse_nm_page_submit_json(payload) {
            Ok(submit) => submit,
            Err(_) => return rejected(),
        };
        let Some(hello) = self.hello.clone() else {
            return rejected();
        };
        if nm_submit.browser != hello.browser {
            return rejected();
        }
        let submit = AppIpcPageSubmit {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgPageSubmit::Tag,
            observed_at: nm_submit.observed_at,
            browser: nm_submit.browser,
            extension_version: hello.ext_version.clone(),
            site_host: nm_submit.site_host,
            submission_kind: nm_submit.submission_kind,
            field_types: nm_submit.field_types,
            files: nm_submit.files,
        };
        if validate_page_submit(&submit).is_err() {
            return rejected();
        }

        let mut out: Vec<Vec<u8>> = Vec::new();
        if self.session.is_none() {
            match self.establish_session() {
                Ok(config) => {
                    out.push(Self::encode_config(&config));
                    self.remember_config(hello.browser, &config);
                }
                Err(err) => {
                    self.log(format!("core app_ipc is not available on page_submit: {err}"));
                }
            }
        }
        if self.session.is_some() {
            {
                let line = match serde_json::to_string(&submit) {
                    Ok(line) => line,
                    Err(_) => return rejected(),
                };
                let sent = match self.session.as_mut() {
                    Some(session) => session.send_line(&line).is_ok(),
                    None => false,
                };
                if sent {
                    loop {
                        let event = match self.session.as_mut() {
                            Some(session) => session.next_event(self.ack_timeout),
                            None => None,
                        };
                        match event {
                            Some(CoreEvent::Ack(ack)) => {
                                out.push(Self::encode_ack(nm_ack(
                                    ack.ok,
                                    ack.error_code.as_deref(),
                                )));
                                return out;
                            }
                            Some(CoreEvent::Config(config)) => {
                                out.push(Self::encode_config(&config));
                                self.remember_config(hello.browser, &config);
                            }
                            Some(CoreEvent::Closed) | None => {
                                self.close_session();
                                break;
                            }
                        }
                    }
                } else {
                    self.close_session();
                }
            }
        }

        // Core unavailable: spool the validated line and acknowledge ok.
        let spool_line = match serde_json::to_string(&submit) {
            Ok(line) => line,
            Err(_) => return rejected(),
        };
        match append_spool_line(&self.data_dir, &spool_line) {
            Ok(()) => out.push(Self::encode_ack(nm_ack(true, None))),
            Err(SpoolError::LineTooLarge { .. }) | Err(SpoolError::InvalidLine) => {
                out.push(Self::encode_ack(nm_ack(false, Some(ERROR_INVALID_PARAMS))));
            }
            Err(SpoolError::Io(message)) => {
                self.log(format!("cannot write extension spool: {message}"));
                out.push(Self::encode_ack(nm_ack(false, Some(ERROR_HOST_UNAVAILABLE))));
            }
        }
        out
    }

    fn establish_session(&mut self) -> Result<AppIpcConfig, String> {
        let hello = self
            .hello
            .clone()
            .ok_or_else(|| "no hello received yet".to_string())?;
        let token = read_ipc_token(&self.data_dir)?;
        let mut session = self.connector.connect(&self.data_dir)?;
        let line = auth_line(&token, hello.browser, &hello.ext_id, &hello.ext_version)?;
        session.send_line(&line)?;
        match session.next_event(self.handshake_timeout) {
            Some(CoreEvent::Config(config)) => {
                self.session = Some(session);
                Ok(config)
            }
            Some(_) | None => Err("core did not answer auth with config".to_string()),
        }
    }

    fn close_session(&mut self) {
        self.session = None;
    }

    fn encode_config(config: &AppIpcConfig) -> Vec<u8> {
        let message = NmConfig {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgConfig::Tag,
            d_enabled: config.d_enabled,
            collect: config.collect && config.d_enabled,
        };
        serde_json::to_vec(&message).unwrap_or_default()
    }

    fn encode_ack(ack: NmAck) -> Vec<u8> {
        serde_json::to_vec(&ack).unwrap_or_default()
    }

    fn config_cache_path(&self) -> PathBuf {
        self.data_dir.join(CONFIG_CACHE_FILE)
    }

    fn remember_config(&self, browser: DBrowser, config: &AppIpcConfig) {
        let path = self.config_cache_path();
        let mut root = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .filter(|value| value.get("browsers").is_some_and(|b| b.is_object()))
            .unwrap_or_else(|| json!({ "v": 1, "browsers": {} }));
        root["browsers"][browser.as_str()] = json!({
            "d_enabled": config.d_enabled,
            "collect": config.collect && config.d_enabled,
        });
        if std::fs::create_dir_all(&self.data_dir).is_err() {
            return;
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, root.to_string()).is_ok() {
            if std::fs::rename(&tmp, &path).is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }

    fn cached_config(&self, browser: DBrowser) -> AppIpcConfig {
        let fallback = AppIpcConfig {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgConfig::Tag,
            d_enabled: false,
            collect: false,
        };
        let Ok(raw) = std::fs::read_to_string(self.config_cache_path()) else {
            return fallback;
        };
        let Ok(root) = serde_json::from_str::<Value>(&raw) else {
            return fallback;
        };
        let Some(entry) = root.get("browsers").and_then(|b| b.get(browser.as_str())) else {
            return fallback;
        };
        let d_enabled = entry
            .get("d_enabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let collect = entry
            .get("collect")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        AppIpcConfig {
            v: D_IPC_PROTOCOL_VERSION,
            kind: DMsgConfig::Tag,
            d_enabled,
            collect: collect && d_enabled,
        }
    }

    fn log(&self, message: impl AsRef<str>) {
        // Diagnostics never go to stdout (protocol frames only).
        eprintln!("duyarga-nm-host: {}", message.as_ref());
    }
}

/// Convenience: parse + validate an extension `page_submit` payload and return
/// the validation error (used by the d_client listener tests/helpers).
pub fn validate_nm_payload(raw: &[u8]) -> Result<(), ValidationError> {
    parse_nm_page_submit_json(raw).map(|_| ())
}
