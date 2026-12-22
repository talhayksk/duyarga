//! Self-contained HTML renderer for the evidence report (#10): embedded
//! minimal CSS, Turkish labels, every dynamic string HTML-escaped. Deterministic
//! for the same content model.

use duyarga_contract::commands::{ReportContent, ReportItem, ReportSection, ReportTable};

const CSS: &str = r#"body{margin:0;background:#f6f4ef;color:#0e1f26;font-family:Inter,"Segoe UI",Arial,sans-serif;line-height:1.5}
main{max-width:960px;margin:0 auto;padding:32px 24px 48px}
header{border-bottom:2px solid #0e1f26;padding-bottom:12px;margin-bottom:24px}
h1{margin:0 0 4px;font-size:28px}
h2{margin:32px 0 8px;font-size:21px;border-bottom:1px solid #c9c4b8;padding-bottom:4px}
h3{margin:18px 0 6px;font-size:16px}
.meta,.note{color:#4a5a60;font-size:13px}
nav ol{margin:8px 0 0;padding-left:20px;columns:2}
nav a{color:#0e1f26}
dl{display:grid;grid-template-columns:minmax(140px,220px) 1fr;gap:4px 16px;margin:0 0 8px}
dt{font-weight:600}
dd{margin:0;word-break:break-word}
article.item{border:1px solid #d6d1c4;border-radius:6px;padding:12px 16px;margin:12px 0;background:#fffdf9}
pre{background:#0e1f26;color:#f6f4ef;padding:10px 12px;border-radius:4px;overflow-x:auto;font:12px/1.45 "JetBrains Mono",Consolas,monospace;white-space:pre-wrap;word-break:break-word}
table{border-collapse:collapse;width:100%;margin:8px 0 16px;font-size:13px;background:#fffdf9}
caption{text-align:left;font-weight:600;padding:4px 0}
th,td{border:1px solid #c9c4b8;padding:5px 8px;text-align:left;vertical-align:top;word-break:break-word}
th{background:#ece7db}
footer{margin-top:36px;border-top:1px solid #c9c4b8;padding-top:10px;color:#4a5a60;font-size:13px}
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

fn render_item(item: &ReportItem) -> String {
    let mut out = String::from("<article class=\"item\">\n");
    out.push_str(&format!("<h3>{}</h3>\n", escape_html(&item.title)));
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
    let mut out = String::from("<table>\n");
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
    out.push_str("</tbody>\n</table>\n");
    out
}

fn render_section(section: &ReportSection) -> String {
    let mut out = format!(
        "<section id=\"bolum-{}\">\n<h2>{}</h2>\n",
        escape_html(&section.key),
        escape_html(&section.title)
    );
    for item in &section.items {
        out.push_str(&render_item(item));
    }
    for table in &section.tables {
        out.push_str(&render_table(table));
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
        "<title>Kanıt Raporu — {}</title>\n",
        escape_html(&content.session_title)
    ));
    out.push_str("<style>\n");
    out.push_str(CSS);
    out.push_str("\n</style>\n</head>\n<body>\n<main>\n<header>\n<h1>Kanıt Raporu</h1>\n");
    out.push_str(&format!(
        "<p class=\"meta\">{} · {} · {}</p>\n",
        escape_html(&content.session_title),
        escape_html(&content.workspace_name),
        escape_html(&content.generated_at)
    ));
    out.push_str("</header>\n<nav aria-label=\"İçindekiler\">\n<ol>\n");
    for section in &content.sections {
        out.push_str(&format!(
            "<li><a href=\"#bolum-{}\">{}</a></li>\n",
            escape_html(&section.key),
            escape_html(&section.title)
        ));
    }
    out.push_str("</ol>\n</nav>\n");
    for section in &content.sections {
        out.push_str(&render_section(section));
    }
    out.push_str("<footer>\n<p>Bu rapor cihazınızda oluşturuldu; hiçbir yere otomatik gönderilmez. Sırlar maskelenmiştir; AI anahtarı raporda bulunmaz.</p>\n");
    out.push_str(&format!(
        "<p class=\"note\">Dosya: {}.html · Oluşturma: {}</p>\n",
        escape_html(&content.suggested_file_name),
        escape_html(&content.generated_at)
    ));
    out.push_str("</footer>\n</main>\n</body>\n</html>\n");
    out
}
