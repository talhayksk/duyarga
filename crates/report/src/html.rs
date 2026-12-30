//! Self-contained HTML renderer for the evidence report (#10, §14.1): embedded
//! minimal CSS in the Duyarga brand palette (VS-07), Turkish labels, every
//! dynamic string HTML-escaped, deterministic for the same content model.
//! Section render order: items → tables → groups.

use crate::families::group_summary;
use duyarga_contract::commands::{
    ReportContent, ReportGroup, ReportItem, ReportSection, ReportTable,
};

const BRAND_SYMBOL_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="36" height="36" aria-hidden="true" focusable="false"><path fill="#0E1F26" fill-rule="evenodd" d="M128 73 A76 76 0 1 0 128 225 A76 76 0 1 0 128 73 Z M128 86 A42 42 0 1 1 128 170 A42 42 0 1 1 128 86 Z"/><rect x="170" y="72" width="34" height="152" fill="#0E1F26"/><circle cx="128" cy="149" r="18" fill="#CC641C"/></svg>"##;

// VS-07: brand palette (paper #f6f4ef, ink #0e1f26, card #ffffff, border
// #74868e = 3.45:1, decorative rule #dad5ca, table header #e9eeef, meta
// #52646c = 5.62:1), code 13 px, visible focus ring (#a8500f).
const CSS: &str = r#"body{margin:0;background:#f6f4ef;color:#0e1f26;font-family:Inter,"Segoe UI",Arial,sans-serif;line-height:1.5}
main{max-width:960px;margin:0 auto;padding:32px 24px 48px}
header{border-bottom:2px solid #0e1f26;padding-bottom:12px;margin-bottom:24px}
.brand{display:flex;align-items:center;gap:8px;font-size:18px;font-weight:600;color:#0e1f26;margin-bottom:8px}
.brand svg{width:36px;height:36px;flex:none}
h1{margin:0 0 4px;font-size:28px}
h2{margin:32px 0 8px;font-size:21px;border-bottom:1px solid #dad5ca;padding-bottom:4px}
h3{margin:18px 0 6px;font-size:16px}
h4{margin:14px 0 6px;font-size:14px}
.meta,.note{color:#52646c;font-size:13px}
nav ol{margin:8px 0 0;padding-left:20px;columns:2}
nav a{color:#0e1f26}
dl{display:grid;grid-template-columns:minmax(140px,220px) 1fr;gap:4px 16px;margin:0 0 8px}
dt{font-weight:600}
dd{margin:0;word-break:break-word}
article.item{border:1px solid #74868e;border-radius:6px;padding:12px 16px;margin:12px 0;background:#ffffff}
section.group{margin:20px 0 8px;padding-left:12px;border-left:3px solid #dad5ca}
pre{background:#0e1f26;color:#f6f4ef;padding:10px 12px;border-radius:4px;overflow-x:auto;font:13px/1.5 "JetBrains Mono",Consolas,monospace;white-space:pre-wrap;word-break:break-word}
.table-wrap{overflow-x:auto;margin:8px 0 16px}
table{border-collapse:collapse;width:100%;margin:0;font-size:13px;background:#ffffff}
caption{text-align:left;font-weight:600;padding:4px 0}
th,td{border:1px solid #74868e;padding:5px 8px;text-align:left;vertical-align:top;word-break:break-word}
th{background:#e9eeef}
:focus-visible{outline:2px solid #a8500f;outline-offset:2px}
footer{margin-top:36px;border-top:1px solid #dad5ca;padding-top:10px;color:#52646c;font-size:13px}
@media (max-width:600px){nav ol{columns:1}dl{grid-template-columns:1fr}}"#;

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Renders one item; `heading_level` is 3 on the plain path and 4 inside a
/// group (`h2` section → `h3` group → `h4` item).
fn render_item(item: &ReportItem, heading_level: u8) -> String {
    let mut out = String::from("<article class=\"item\">\n");
    out.push_str(&format!(
        "<h{heading_level}>{}</h{heading_level}>\n",
        escape_html(&item.title)
    ));
    if !item.fields.is_empty() {
        out.push_str("<dl>\n");
        for field in &item.fields {
            out.push_str(&format!(
                "<dt>{}</dt><dd>{}</dd>\n",
                escape_html(&field.label),
                escape_html(&field.value)
            ));
        }
        out.push_str("</dl>\n");
    }
    if let Some(body) = &item.body {
        out.push_str(&format!("<pre>{}</pre>\n", escape_html(body)));
    }
    out.push_str("</article>\n");
    out
}

fn render_table(table: &ReportTable) -> String {
    let mut out = String::from("<div class=\"table-wrap\">\n<table>\n");
    out.push_str(&format!("<caption>{}</caption>\n", escape_html(&table.title)));
    out.push_str("<thead><tr>");
    for column in &table.columns {
        out.push_str(&format!("<th scope=\"col\">{}</th>", escape_html(column)));
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    for row in &table.rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{}</td>", escape_html(cell)));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n</div>\n");
    out
}

/// Group element id scoped by section key so the same family key rendered in
/// two sections (`findings_decisions` and `active_test`) never produces a
/// duplicate HTML id (`grup-<section>-<group>`).
fn group_id(section_key: &str, group_key: &str) -> String {
    format!("grup-{}-{}", escape_html(section_key), escape_html(group_key))
}

fn render_group(section_key: &str, group: &ReportGroup) -> String {
    let id = group_id(section_key, &group.key);
    let heading_id = format!("grup-baslik-{}-{}", escape_html(section_key), escape_html(&group.key));
    let title = escape_html(&group.title);
    let summary = escape_html(&group_summary(group));
    let mut out = format!(
        "<section class=\"group\" id=\"{id}\" aria-labelledby=\"{heading_id}\">\n<h3 id=\"{heading_id}\">{title} — {} bulgu</h3>\n<p class=\"note\">{summary}</p>\n",
        group.count
    );
    for item in &group.items {
        out.push_str(&render_item(item, 4));
    }
    for table in &group.tables {
        out.push_str(&render_table(table));
    }
    out.push_str("</section>\n");
    out
}

fn render_section(section: &ReportSection) -> String {
    let mut out = format!(
        "<section id=\"bolum-{}\">\n<h2>{}</h2>\n",
        escape_html(&section.key),
        escape_html(&section.title)
    );
    for item in &section.items {
        out.push_str(&render_item(item, 3));
    }
    for table in &section.tables {
        out.push_str(&render_table(table));
    }
    for group in &section.groups {
        out.push_str(&render_group(&section.key, group));
    }
    out.push_str("</section>\n");
    out
}

/// Renders the complete self-contained HTML document (deterministic).
pub fn render_html(content: &ReportContent) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"tr\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    out.push_str(&format!(
        "<title>Kanıt Raporu - {}</title>\n",
        escape_html(&content.session_title)
    ));
    out.push_str("<style>\n");
    out.push_str(CSS);
    out.push_str("\n</style>\n</head>\n<body>\n<main>\n<header>\n");
    out.push_str(&format!(
        "<div class=\"brand\">{BRAND_SYMBOL_SVG}<span>Duyarga</span></div>\n"
    ));
    out.push_str("<h1>Kanıt Raporu</h1>\n");
    out.push_str(&format!(
        "<p class=\"meta\">{} • {} • {}</p>\n",
        escape_html(&content.session_title),
        escape_html(&content.workspace_name),
        escape_html(&content.generated_at)
    ));
    out.push_str("</header>\n<nav aria-label=\"İçindekiler\">\n<ol>\n");
    for section in &content.sections {
        if section.groups.is_empty() {
            out.push_str(&format!(
                "<li><a href=\"#bolum-{}\">{}</a></li>\n",
                escape_html(&section.key),
                escape_html(&section.title)
            ));
        } else {
            out.push_str(&format!(
                "<li><a href=\"#bolum-{}\">{}</a>\n<ol>\n",
                escape_html(&section.key),
                escape_html(&section.title)
            ));
            for group in &section.groups {
                let id = group_id(&section.key, &group.key);
                out.push_str(&format!(
                    "<li><a href=\"#{id}\">{} — {} bulgu</a></li>\n",
                    escape_html(&group.title),
                    group.count
                ));
            }
            out.push_str("</ol>\n</li>\n");
        }
    }
    out.push_str("</ol>\n</nav>\n");
    for section in &content.sections {
        out.push_str(&render_section(section));
    }
    out.push_str("<footer>\n<p>Bu rapor cihazınızda oluşturuldu; hiçbir yere otomatik gönderilmez. Sırlar maskelenmiştir; AI anahtarı raporda bulunmaz.</p>\n");
    out.push_str(&format!(
        "<p class=\"note\">Dosya: {}.html • Oluşturma: {}</p>\n",
        escape_html(&content.suggested_file_name),
        escape_html(&content.generated_at)
    ));
    out.push_str("</footer>\n</main>\n</body>\n</html>\n");
    out
}
