//! Report export (#10): format dispatch, target path validation and atomic
//! writes (temp file in the same directory + fsync + rename). Writes only to
//! the user-chosen path; nothing is ever sent anywhere.

use crate::error::ReportError;
use crate::html::render_html;
use crate::markdown::render_markdown;
use crate::model::build_content;
use duyarga_contract::commands::ReportContent;
use duyarga_contract::vocab::ReportFormat;
use duyarga_store::repos::reports::SessionReportData;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `pdf` is not supported by this build (architecture §2 S19 platform print
/// path is not shipped yet); HTML and Markdown are rendered from the same
/// content model.
/// The typed error returned for `format:"pdf"` in this build.
pub fn pdf_unsupported() -> ReportError {
    ReportError::format_unsupported(
        "PDF export is not supported in this build; export HTML or Markdown and print/save as PDF from a browser instead.",
    )
}

pub fn render(format: ReportFormat, content: &ReportContent) -> Result<String, ReportError> {
    match format {
        ReportFormat::Html => Ok(render_html(content)),
        ReportFormat::Markdown => Ok(render_markdown(content)),
        ReportFormat::Pdf => Err(pdf_unsupported()),
    }
}

/// Renders the export bytes for `format` from session data.
pub fn render_session(
    data: &SessionReportData,
    generated_at: &str,
    format: ReportFormat,
) -> Result<(String, ReportContent), ReportError> {
    let content = build_content(data, generated_at)?;
    let rendered = render(format, &content)?;
    Ok((rendered, content))
}

/// Validates the user-chosen target path: absolute, non-empty, no NUL, existing
/// parent directory, not an existing directory.
pub fn validate_target_path(target: &str) -> Result<PathBuf, ReportError> {
    if target.trim().is_empty() || target.contains('\0') {
        return Err(ReportError::target_invalid(
            "target_path must be a non-empty absolute file path",
        ));
    }
    let path = PathBuf::from(target);
    if !path.is_absolute() {
        return Err(ReportError::target_invalid(
            "target_path must be an absolute path",
        ));
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(ReportError::target_invalid(
            "target_path has no file name",
        ));
    };
    if file_name.trim().is_empty() {
        return Err(ReportError::target_invalid(
            "target_path has no file name",
        ));
    }
    let Some(parent) = path.parent() else {
        return Err(ReportError::target_invalid(
            "target_path has no parent directory",
        ));
    };
    match std::fs::metadata(parent) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(ReportError::target_invalid(
                "the parent of target_path is not a directory",
            ))
        }
        Err(e) => {
            return Err(ReportError::target_invalid(format!(
                "the parent directory of target_path is not accessible: {e}"
            )))
        }
    }
    if path.exists() && path.is_dir() {
        return Err(ReportError::target_invalid(
            "target_path points at a directory, not a file",
        ));
    }
    Ok(path)
}

/// Atomically writes `bytes` to `dest` (temp file + fsync + rename). When
/// `overwrite` is false an existing target yields `TargetExists` and is left
/// untouched.
pub fn write_report_bytes(dest: &Path, bytes: &[u8], overwrite: bool) -> Result<(), ReportError> {
    if !overwrite && dest.exists() {
        return Err(ReportError::target_exists(
            "target_path already exists and overwrite was not true",
        ));
    }
    let parent = dest
        .parent()
        .ok_or_else(|| ReportError::target_invalid("target_path has no parent directory"))?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| ReportError::target_invalid("target_path has no file name"))?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = parent.join(format!(".{name}.duyarga-report-tmp-{}-{seq}", std::process::id()));
    let write_result = (|| -> Result<(), ReportError> {
        let mut file = std::fs::File::create(&tmp).map_err(|e| {
            ReportError::write_failed(format!("cannot create the temporary report file: {e}"))
        })?;
        file.write_all(bytes)
            .map_err(|e| ReportError::write_failed(format!("cannot write the report file: {e}")))?;
        file.sync_all()
            .map_err(|e| ReportError::write_failed(format!("cannot sync the report file: {e}")))?;
        drop(file);
        std::fs::rename(&tmp, dest)
            .map_err(|e| ReportError::write_failed(format!("cannot move the report file into place: {e}")))?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// Validates the target path and writes the rendered report bytes atomically.
pub fn export_bytes(target: &str, bytes: &[u8], overwrite: bool) -> Result<PathBuf, ReportError> {
    let dest = validate_target_path(target)?;
    write_report_bytes(&dest, bytes, overwrite)?;
    Ok(dest)
}
