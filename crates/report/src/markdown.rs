//! Deterministic Markdown renderer for the evidence report (#10, §14.1): same
//! content model as the HTML renderer, no raw HTML. Section render order:
//! items → tables → groups.

use crate::families::group_summary;
use duyarga_contract::commands::{ReportContent, ReportGroup, ReportItem, ReportTable};

const DISCLAIMER: &str = "Bu rapor cihazınızda oluşturuldu; hiçbir yere otomatik gönderilmez. Sırlar maskelenmiştir; AI anahtarı raporda bulunmaz.";

fn escape_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '`' => out.push_str("\\`"),
            '*' => out.push_str("\\*"),
            '_' => out.push_str("\\_"),
            '[' => out.push_str("\\["),
            ']' => out.push_str("\\]"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

fn escape_cell(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace(['\r', '\n'], " ")
}

fn code_fence(body: &str) -> String {
    // Choose a fence longer than any backtick run inside the body.
    let mut longest = 0usize;
    let mut current = 0usize;
    for ch in body.chars() {
        if ch == '`' {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

fn render_table(table: &ReportTable) -> String {
    let mut out = String::new();
    out.push_str(&format!("#### {}\n\n", escape_inline(&table.title)));
    out.push_str("| ");
    out.push_str(
        &table
            .columns
            .iter()
            .map(|c| escape_cell(c))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out.push_str(" |\n| ");
    out.push_str(
        &table
            .columns
            .iter()
            .map(|_| "---")
            .collect::<Vec<_>>()
            .join(" | "),
    );
    out.push_str(" |\n");
    for row in &table.rows {
        out.push_str("| ");
        out.push_str(
            &row.iter()
                .map(|c| escape_cell(c))
                .collect::<Vec<_>>()
                .join(" | "),
        );
        out.push_str(" |\n");
    }
    out.push('\n');
    out
}

fn render_item(item: &ReportItem, heading_level: usize) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} {}\n\n",
        "#".repeat(heading_level),
        escape_inline(&item.title)
    ));
    for field in &item.fields {
        out.push_str(&format!(
            "- **{}:** {}\n",
            escape_inline(&field.label),
            escape_inline(&field.value)
        ));
    }
    if !item.fields.is_empty() {
        out.push('\n');
    }
    if let Some(body) = &item.body {
        let fence = code_fence(body);
        out.push_str(&format!("{fence}text\n{}\n{fence}\n\n", body.trim_end()));
    }
    out
}

fn render_group(group: &ReportGroup) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "### {} — {} bulgu\n\n",
        escape_inline(&group.title),
        group.count
    ));
    out.push_str(&format!("_{}_\n\n", escape_inline(&group_summary(group))));
    for item in &group.items {
        out.push_str(&render_item(item, 4));
    }
    for table in &group.tables {
        out.push_str(&render_table(table));
    }
    out
}

/// Renders the complete Markdown document (deterministic).
pub fn render_markdown(content: &ReportContent) -> String {
    let mut out = String::new();
    out.push_str("# Kanıt Raporu\n\n");
    out.push_str(&format!("- **Oturum:** {}\n", escape_inline(&content.session_title)));
    out.push_str(&format!("- **Çalışma klasörü:** {}\n", escape_inline(&content.workspace_name)));
    out.push_str(&format!("- **Oluşturma zamanı:** {}\n", escape_inline(&content.generated_at)));
    out.push_str(&format!("- **Dosya:** {}\n\n", escape_inline(&content.suggested_file_name)));

    for section in &content.sections {
        out.push_str(&format!("## {}\n\n", escape_inline(&section.title)));
        for item in &section.items {
            out.push_str(&render_item(item, 3));
        }
        for table in &section.tables {
            out.push_str(&render_table(table));
        }
        for group in &section.groups {
            out.push_str(&render_group(group));
        }
    }
    out.push_str("---\n\n");
    out.push_str(&format!("_{DISCLAIMER}_\n"));
    out
}
