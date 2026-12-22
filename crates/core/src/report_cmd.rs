//! `reports.*` commands (#10): preview and export of the evidence report.
//! Reports are built on-device from session data, masked, and written only to
//! the user-chosen target path; nothing is ever sent anywhere.

use crate::engine::{new_id, now_utc, parse_params, session_not_found, sha256_hex, to_value, Engine};
use crate::mapping::{map_store_error, map_write_error};
use duyarga_contract::commands::*;
use duyarga_contract::error::{ApiError, ErrorCode};
use duyarga_contract::vocab::ReportFormat;
use duyarga_report::{ReportError, ReportErrorKind};
use duyarga_store::repos::reports as reports_repo;
use duyarga_store::rows::NewReportRow;
use serde_json::{json, Value};

fn map_report_error(err: ReportError, target_path: Option<&str>) -> ApiError {
    match err.kind {
        ReportErrorKind::FormatUnsupported => ApiError::with_details(
            ErrorCode::ReportFormatUnsupported,
            err.message,
            json!({
                "format": "pdf",
                "supported_formats": ["html", "markdown"],
                "reason": "pdf_not_supported_in_build",
            }),
        ),
        ReportErrorKind::TargetInvalid => {
            let mut details = json!({ "field": "target_path", "retryable": false });
            if let Some(path) = target_path {
                details["target_path"] = json!(path);
            }
            ApiError::with_details(ErrorCode::ReportTargetInvalid, err.message, details)
        }
        ReportErrorKind::TargetExists => {
            let mut details = json!({ "field": "target_path", "retryable": false });
            if let Some(path) = target_path {
                details["target_path"] = json!(path);
            }
            ApiError::with_details(ErrorCode::ReportTargetExists, err.message, details)
        }
        ReportErrorKind::WriteFailed => {
            let mut details = json!({ "field": "target_path", "retryable": false });
            if let Some(path) = target_path {
                details["target_path"] = json!(path);
            }
            ApiError::with_details(ErrorCode::ReportWriteFailed, err.message, details)
        }
        ReportErrorKind::InvalidData => ApiError::internal(err.message),
    }
}

impl Engine {
    pub(crate) fn cmd_reports_preview(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ReportsPreviewParams = parse_params(params)?;
        let session_id = p.session_id.trim();
        if session_id.is_empty() {
            return Err(ApiError::param("session_id", "session_id must not be empty"));
        }
        let data = {
            let conn = self.db.conn();
            reports_repo::load_session_report(&conn, session_id).map_err(map_store_error)?
        }
        .ok_or_else(|| session_not_found(session_id))?;
        let now = now_utc();
        let content = duyarga_report::build_content(&data, &now).map_err(|e| map_report_error(e, None))?;
        to_value(ReportPreviewResult {
            content,
            formats: duyarga_report::format_statuses(),
        })
    }

    pub(crate) fn cmd_reports_export(&self, params: Value) -> Result<Value, ApiError> {
        self.require_privacy_consent()?;
        let p: ReportsExportParams = parse_params(params)?;
        let session_id = p.session_id.trim();
        if session_id.is_empty() {
            return Err(ApiError::param("session_id", "session_id must not be empty"));
        }
        let data = {
            let conn = self.db.conn();
            reports_repo::load_session_report(&conn, session_id).map_err(map_store_error)?
        }
        .ok_or_else(|| session_not_found(session_id))?;
        if p.format == ReportFormat::Pdf {
            return Err(map_report_error(
                duyarga_report::export::pdf_unsupported(),
                Some(&p.target_path),
            ));
        }
        let now = now_utc();
        let (rendered, _content) = duyarga_report::render_session(&data, &now, p.format)
            .map_err(|e| map_report_error(e, Some(&p.target_path)))?;
        let bytes = rendered.into_bytes();
        let dest = duyarga_report::export_bytes(&p.target_path, &bytes, p.overwrite.unwrap_or(false))
            .map_err(|e| map_report_error(e, Some(&p.target_path)))?;
        let sha256 = sha256_hex(&bytes);
        let report_id = new_id();
        let file_name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let target_path = dest.to_string_lossy().to_string();
        {
            let conn = self.db.conn();
            reports_repo::insert(
                &conn,
                &NewReportRow {
                    id: &report_id,
                    session_id: &data.session.id,
                    format: p.format.as_str(),
                    target_path: &target_path,
                    bytes: bytes.len() as u64,
                    sha256: &sha256,
                    created_at: &now,
                },
            )
            .map_err(map_write_error)?;
        }
        to_value(ReportExportResult {
            report_id,
            session_id: data.session.id.clone(),
            format: p.format,
            file_name,
            target_path,
            bytes: bytes.len() as u64,
            sha256,
            created_at: now,
        })
    }
}
