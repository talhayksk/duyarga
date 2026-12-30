//! Extension spool tests (architecture 13.4): append/read round-trip, 8 KiB
//! line bound, 10 000 line bound with oldest dropped.

use duyarga_nm_host::spool::{
    append_spool_line, read_spool_lines, spool_path, truncate_spool, SpoolError,
    SPOOL_MAX_LINES, SPOOL_MAX_LINE_BYTES,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "duyarga-nm-spool-{}-{name}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn append_and_read_round_trip_preserves_order() {
    let dir = temp_dir("roundtrip");
    let path = spool_path(&dir);
    assert_eq!(path.file_name().unwrap(), "extension-spool.ndjson");
    assert!(read_spool_lines(&path).unwrap().is_empty(), "missing file is empty");

    append_spool_line(&dir, "{\"n\":1}").unwrap();
    append_spool_line(&dir, "{\"n\":2}").unwrap();
    let lines = read_spool_lines(&path).unwrap();
    assert_eq!(lines, vec!["{\"n\":1}".to_string(), "{\"n\":2}".to_string()]);
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.ends_with('\n'));
    assert_eq!(raw.lines().count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn line_over_8_kib_or_multiline_is_rejected() {
    let dir = temp_dir("bounds");
    let max_line = "x".repeat(SPOOL_MAX_LINE_BYTES);
    assert_eq!(max_line.len(), 8 * 1024);
    append_spool_line(&dir, &max_line).unwrap();

    let too_long = "x".repeat(SPOOL_MAX_LINE_BYTES + 1);
    let err = append_spool_line(&dir, &too_long).unwrap_err();
    assert_eq!(err, SpoolError::LineTooLarge { bytes: SPOOL_MAX_LINE_BYTES + 1 });
    assert_eq!(append_spool_line(&dir, "a\nb").unwrap_err(), SpoolError::InvalidLine);
    assert_eq!(append_spool_line(&dir, "").unwrap_err(), SpoolError::InvalidLine);

    // Rejected lines were not written.
    assert_eq!(read_spool_lines(&spool_path(&dir)).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ten_thousand_lines_drop_the_oldest_when_full() {
    let dir = temp_dir("overflow");
    let path = spool_path(&dir);
    let mut content = String::new();
    for index in 0..SPOOL_MAX_LINES {
        content.push_str(&format!("{{\"n\":{index}}}\n"));
    }
    std::fs::write(&path, content).unwrap();

    append_spool_line(&dir, "{\"n\":newest}").unwrap();
    let lines = read_spool_lines(&path).unwrap();
    assert_eq!(lines.len(), SPOOL_MAX_LINES, "total stays at the 10 000 line cap");
    assert_eq!(lines[0], "{\"n\":1}", "line 0 was the oldest and was dropped");
    assert_eq!(lines[SPOOL_MAX_LINES - 2], format!("{{\"n\":{}}}", SPOOL_MAX_LINES - 1));
    assert_eq!(lines[SPOOL_MAX_LINES - 1], "{\"n\":newest}");
    assert!(!path.with_extension("ndjson.tmp").exists(), "temp file is cleaned");

    // One under the cap appends without dropping anything.
    let dir2 = temp_dir("under-cap");
    let path2 = spool_path(&dir2);
    let mut content = String::new();
    for index in 0..(SPOOL_MAX_LINES - 1) {
        content.push_str(&format!("{{\"n\":{index}}}\n"));
    }
    std::fs::write(&path2, content).unwrap();
    append_spool_line(&dir2, "{\"n\":last}").unwrap();
    let lines = read_spool_lines(&path2).unwrap();
    assert_eq!(lines.len(), SPOOL_MAX_LINES);
    assert_eq!(lines[0], "{\"n\":0}", "no line dropped below the cap");
    assert_eq!(lines[SPOOL_MAX_LINES - 1], "{\"n\":last}");

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

#[cfg(unix)]
#[test]
fn symlinked_spool_is_refused_by_read_truncate_and_append() {
    use std::os::unix::fs::symlink;
    let dir = temp_dir("spool-symlink");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "{\"keep\":true}\n").unwrap();
    let link = spool_path(&dir);
    symlink(&victim, &link).unwrap();
    let err = read_spool_lines(&link).unwrap_err();
    assert!(err.contains("symbolic link"), "{err}");
    let err = truncate_spool(&link).unwrap_err();
    assert!(err.contains("symbolic link"), "{err}");
    let err = append_spool_line(&dir, "{\"n\":1}").unwrap_err();
    assert!(matches!(err, SpoolError::Io(_)));
    assert_eq!(
        std::fs::read_to_string(&victim).unwrap(),
        "{\"keep\":true}\n",
        "the symlink target is never read, truncated or appended to"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn truncate_empties_the_spool_and_tolerates_missing_files() {
    let dir = temp_dir("truncate");
    let path = spool_path(&dir);
    truncate_spool(&path).unwrap();
    append_spool_line(&dir, "{\"n\":1}").unwrap();
    truncate_spool(&path).unwrap();
    assert!(path.exists());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    assert!(read_spool_lines(&path).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
