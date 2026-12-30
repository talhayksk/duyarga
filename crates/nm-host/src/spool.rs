//! `{data_dir}/extension-spool.ndjson` helpers (architecture 13.4): while the
//! core `app_ipc` endpoint is unavailable the host appends validated
//! `page_submit` NDJSON lines here; the core validates and writes them into
//! `d_extension_events` at startup and truncates the file. Bounds: at most
//! 10 000 lines and 8 KiB per line; when full the oldest line is dropped.

use duyarga_contract::d_ipc::{D_NM_MAX_MESSAGE_BYTES, D_SPOOL_FILE, D_SPOOL_MAX_LINES};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

/// Max bytes of one spool line (same 8 KiB bound as the extension message).
pub const SPOOL_MAX_LINE_BYTES: usize = D_NM_MAX_MESSAGE_BYTES;
/// Max lines kept in the spool file.
pub const SPOOL_MAX_LINES: usize = D_SPOOL_MAX_LINES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpoolError {
    LineTooLarge { bytes: usize },
    InvalidLine,
    Io(String),
}

impl std::fmt::Display for SpoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpoolError::LineTooLarge { bytes } => write!(
                f,
                "spool line of {bytes} bytes exceeds the {SPOOL_MAX_LINE_BYTES} byte limit"
            ),
            SpoolError::InvalidLine => f.write_str("spool line must be one non-empty line"),
            SpoolError::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SpoolError {}

/// Path of the extension spool file inside `data_dir`.
pub fn spool_path(data_dir: &Path) -> PathBuf {
    data_dir.join(D_SPOOL_FILE)
}

/// Reads the spool lines (without the trailing newline); empty lines are
/// skipped and a missing file yields an empty list.
pub fn read_spool_lines(path: &Path) -> Result<Vec<String>, String> {
    // S3-03: a symbolic link / reparse point at the spool path is refused.
    reject_spool_symlink(path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("cannot open spool {}: {e}", path.display())),
    };
    let mut lines = Vec::new();
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| format!("cannot read spool {}: {e}", path.display()))?;
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        lines.push(line.to_string());
    }
    Ok(lines)
}

/// Truncates the spool file (used by the core after ingest); a missing file is
/// fine.
pub fn truncate_spool(path: &Path) -> Result<(), String> {
    reject_spool_symlink(path)?;
    if !path.exists() {
        return Ok(());
    }
    fs::write(path, b"").map_err(|e| format!("cannot truncate spool {}: {e}", path.display()))
}

/// Refuses a symbolic link / reparse point at the spool path (S3-03).
fn reject_spool_symlink(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!(
            "spool {} must not be a symbolic link or reparse point",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot inspect spool {}: {e}", path.display())),
    }
}

fn count_non_empty_lines(path: &Path) -> Result<usize, String> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(format!("cannot open spool {}: {e}", path.display())),
    };
    let mut count = 0usize;
    for line in BufReader::new(file).lines() {
        let line = line.map_err(|e| format!("cannot read spool {}: {e}", path.display()))?;
        if !line.trim_end_matches('\r').is_empty() {
            count += 1;
        }
    }
    Ok(count)
}

/// Appends one serialized `page_submit` line to the spool. When the file
/// already holds 10 000 lines the oldest line is dropped so the total stays at
/// 10 000 (newest kept).
pub fn append_spool_line(data_dir: &Path, line: &str) -> Result<(), SpoolError> {
    if line.is_empty() || line.contains('\n') || line.contains('\r') {
        return Err(SpoolError::InvalidLine);
    }
    if line.len() > SPOOL_MAX_LINE_BYTES {
        return Err(SpoolError::LineTooLarge { bytes: line.len() });
    }
    fs::create_dir_all(data_dir).map_err(|e| {
        SpoolError::Io(format!(
            "cannot create data directory {}: {e}",
            data_dir.display()
        ))
    })?;
    let path = spool_path(data_dir);
    reject_spool_symlink(&path).map_err(SpoolError::Io)?;
    let existing = count_non_empty_lines(&path).map_err(SpoolError::Io)?;
    if existing < SPOOL_MAX_LINES {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| SpoolError::Io(format!("cannot open spool {}: {e}", path.display())))?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .and_then(|_| file.flush())
            .map_err(|e| SpoolError::Io(format!("cannot append to spool {}: {e}", path.display())))?;
        return Ok(());
    }

    // Full: keep the newest (SPOOL_MAX_LINES - 1) lines plus the new one.
    let drop_count = existing + 1 - SPOOL_MAX_LINES;
    let tmp_path = path.with_extension("ndjson.tmp");
    let write_result = (|| -> Result<(), String> {
        let source = BufReader::new(
            File::open(&path).map_err(|e| format!("cannot open spool {}: {e}", path.display()))?,
        );
        let mut out = BufWriter::new(
            File::create(&tmp_path)
                .map_err(|e| format!("cannot create spool temp {}: {e}", tmp_path.display()))?,
        );
        let mut index = 0usize;
        for line in source.lines() {
            let line = line.map_err(|e| format!("cannot read spool {}: {e}", path.display()))?;
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if index >= drop_count {
                writeln!(out, "{line}").map_err(|e| format!("spool write failed: {e}"))?;
            }
            index += 1;
        }
        writeln!(out, "{line}").map_err(|e| format!("spool write failed: {e}"))?;
        out.flush().map_err(|e| format!("spool flush failed: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(SpoolError::Io(err));
    }
    fs::rename(&tmp_path, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        SpoolError::Io(format!("cannot replace spool {}: {e}", path.display()))
    })?;
    Ok(())
}
