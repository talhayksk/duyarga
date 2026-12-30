//! Duyarga report - evidence report content model, masking, HTML/Markdown
//! renderers and export helpers (#10, architecture §6.1: depends on `contract`
//! and `store` only; no SQL, no network, no workspace access).

#![forbid(unsafe_code)]

pub mod error;
pub mod export;
pub mod families;
pub mod html;
pub mod markdown;
pub mod mask;
pub mod model;

pub use error::{ReportError, ReportErrorKind};
pub use export::{export_bytes, render, render_session, validate_target_path, write_report_bytes};
pub use families::{
    active_check_class_label, classify_family, group_summary, Family, FamilyInput,
};
pub use html::render_html;
pub use markdown::render_markdown;
pub use mask::{mask_secret, redact};
pub use model::{build_content, format_statuses, suggested_file_stem};
