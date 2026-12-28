//! Deterministic dependency-file edits for the approved update run (#19).
//!
//! * NuGet: `PackageReference`/`PackageVersion` Version attribute (or child
//!   `<Version>` element) of the element whose `Include`/`Update` matches the
//!   package name; the version is replaced textually so the rest of the file
//!   stays byte-identical.
//! * npm: the dependency value in `package.json` (`dependencies` or
//!   `devDependencies`) is replaced textually and pinned to the exact
//!   `to_version` (ranges are not preserved, architecture A7).
//!
//! Nothing is written here; the core writes the returned content atomically
//! through `wsops` after taking the rollback snapshot.

use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditErrorKind {
    ElementNotFound,
    InvalidFormat,
    NoChange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError {
    pub kind: EditErrorKind,
    pub message: String,
}

impl EditError {
    fn new(kind: EditErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// One package version change to apply to a manifest file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEdit {
    /// `nuget` | `npm`
    pub ecosystem: String,
    pub name: String,
    pub to_version: String,
}

fn element_re(tag: &str) -> Regex {
    Regex::new(&format!(
        r"(?s)<{tag}\b([^>]*?)(?:/>|>(.*?)</{tag}\s*>)"
    ))
    .expect("static regex")
}

fn include_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\b(?:Include|Update)\s*=\s*"([^"]+)""#).unwrap())
}

fn version_attr_value_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?P<pre>\bVersion\s*=\s*")(?P<val>[^"]*)(?P<post>")"#).unwrap())
}

fn version_elem_value_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)(<Version\s*>\s*)([^<]*?)(\s*</Version\s*>)").unwrap())
}

fn escape_regex(text: &str) -> String {
    regex::escape(text)
}

fn edit_xml_element(content: &str, tag: &str, name: &str, to_version: &str) -> Result<String, EditError> {
    let re = element_re(tag);
    for cap in re.captures_iter(content) {
        let whole = cap.get(0).expect("match");
        let attrs = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        let Some(inc) = include_re().captures(attrs) else { continue };
        if !inc[1].trim().eq_ignore_ascii_case(name) {
            continue;
        }
        let block = whole.as_str();
        let new_block = if let Some(v) = version_attr_value_re().captures(block) {
            let val = v.name("val").expect("val");
            format!("{}{}{}", &block[..val.start()], to_version, &block[val.end()..])
        } else if let Some(v) = version_elem_value_re().captures(block) {
            let val = v.get(2).expect("val");
            format!("{}{}{}", &block[..val.start()], to_version, &block[val.end()..])
        } else {
            return Err(EditError::new(
                EditErrorKind::ElementNotFound,
                format!("{tag} '{name}' has no Version attribute or element"),
            ));
        };
        if new_block == block {
            return Err(EditError::new(
                EditErrorKind::NoChange,
                format!("{tag} '{name}' already uses {to_version}"),
            ));
        }
        let mut out = String::with_capacity(content.len() + 16);
        out.push_str(&content[..whole.start()]);
        out.push_str(&new_block);
        out.push_str(&content[whole.end()..]);
        return Ok(out);
    }
    Err(EditError::new(
        EditErrorKind::ElementNotFound,
        format!("{tag} '{name}' was not found in the manifest"),
    ))
}

/// Finds the byte range (start of `{`, end after `}`) of the object value of a
/// top-level JSON key in raw text, respecting strings and escapes.
fn json_object_block(content: &str, key: &str) -> Option<(usize, usize)> {
    let key_pat = format!("\"{}\"", escape_regex(key));
    let re = Regex::new(&key_pat).ok()?;
    let bytes = content.as_bytes();
    let mut search_from = 0;
    while let Some(m) = re.find(&content[search_from..]) {
        let key_start = search_from + m.start();
        let key_end = search_from + m.end();
        // Ensure the match is a key (preceded by `{` or `,` after whitespace).
        let before = content[..key_start].trim_end();
        if !(before.ends_with('{') || before.ends_with(',')) {
            search_from = key_end;
            continue;
        }
        // Expect `:` then `{`.
        let mut idx = key_end;
        while idx < bytes.len() && (bytes[idx] as char).is_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() || bytes[idx] != b':' {
            search_from = key_end;
            continue;
        }
        idx += 1;
        while idx < bytes.len() && (bytes[idx] as char).is_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() || bytes[idx] != b'{' {
            search_from = key_end;
            continue;
        }
        // Scan to the matching closing brace with string/escape awareness.
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut i = idx;
        while i < bytes.len() {
            let c = bytes[i] as char;
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_string = false;
                }
            } else if c == '"' {
                in_string = true;
            } else if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some((idx, i + 1));
                }
            }
            i += 1;
        }
        return None;
    }
    None
}

fn edit_package_json(content: &str, name: &str, to_version: &str) -> Result<String, EditError> {
    let value_re = Regex::new(&format!(
        r#"(?P<pre>"{}"\s*:\s*")(?P<val>[^"]*)(")"#,
        escape_regex(name)
    ))
    .map_err(|e| EditError::new(EditErrorKind::InvalidFormat, e.to_string()))?;
    for section in ["dependencies", "devDependencies"] {
        let Some((start, end)) = json_object_block(content, section) else {
            continue;
        };
        let block = &content[start..end];
        if let Some(cap) = value_re.captures(block) {
            let val = cap.name("val").expect("val");
            if val.as_str() == to_version {
                return Err(EditError::new(
                    EditErrorKind::NoChange,
                    format!("{name} already uses {to_version}"),
                ));
            }
            let abs_start = start + val.start();
            let abs_end = start + val.end();
            let mut out = String::with_capacity(content.len() + 16);
            out.push_str(&content[..abs_start]);
            out.push_str(to_version);
            out.push_str(&content[abs_end..]);
            return Ok(out);
        }
    }
    Err(EditError::new(
        EditErrorKind::ElementNotFound,
        format!("npm package '{name}' was not found in dependencies/devDependencies"),
    ))
}

/// Applies all edits to one manifest file content and returns the new content.
/// `path` decides the NuGet element tag (`PackageVersion` for
/// `Directory.Packages.props`, otherwise `PackageReference`).
pub fn edit_manifest(path: &str, content: &str, edits: &[FileEdit]) -> Result<String, EditError> {
    if edits.is_empty() {
        return Err(EditError::new(EditErrorKind::NoChange, "no edits requested"));
    }
    let lower_path = path.replace('\\', "/").to_ascii_lowercase();
    let is_npm = lower_path.ends_with("package.json");
    let tag = if lower_path.ends_with("directory.packages.props") {
        "PackageVersion"
    } else {
        "PackageReference"
    };
    let mut current = content.to_string();
    for edit in edits {
        current = if is_npm || edit.ecosystem == "npm" {
            edit_package_json(&current, &edit.name, &edit.to_version)?
        } else {
            edit_xml_element(&current, tag, &edit.name, &edit.to_version)?
        };
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(ecosystem: &str, name: &str, to: &str) -> FileEdit {
        FileEdit {
            ecosystem: ecosystem.into(),
            name: name.into(),
            to_version: to.into(),
        }
    }

    #[test]
    fn csproj_version_attribute_is_replaced_preserving_formatting() {
        let src = "<Project Sdk=\"Microsoft.NET.Sdk\">\r\n  <ItemGroup>\r\n    <PackageReference Include=\"Newtonsoft.Json\" Version=\"12.0.3\" />\r\n  </ItemGroup>\r\n</Project>\r\n";
        let out = edit_manifest("src/Api/Api.csproj", src, &[edit("nuget", "Newtonsoft.Json", "13.0.3")]).unwrap();
        assert_eq!(
            out,
            "<Project Sdk=\"Microsoft.NET.Sdk\">\r\n  <ItemGroup>\r\n    <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />\r\n  </ItemGroup>\r\n</Project>\r\n"
        );
        // Only the targeted element changes.
        let two = "<Project>\n  <ItemGroup>\n    <PackageReference Version=\"1.0.0\" Include=\"A\" />\n    <PackageReference Include=\"B\" Version=\"2.0.0\" />\n  </ItemGroup>\n</Project>";
        let out = edit_manifest("App.csproj", two, &[edit("nuget", "B", "2.1.0")]).unwrap();
        assert!(out.contains("<PackageReference Version=\"1.0.0\" Include=\"A\" />"));
        assert!(out.contains("<PackageReference Include=\"B\" Version=\"2.1.0\" />"));
    }

    #[test]
    fn version_child_element_and_central_props_are_supported() {
        let src = "<Project>\n  <ItemGroup>\n    <PackageReference Include=\"Foo\">\n      <Version>1.2.3</Version>\n    </PackageReference>\n  </ItemGroup>\n</Project>";
        let out = edit_manifest("App.csproj", src, &[edit("nuget", "foo", "1.3.0")]).unwrap();
        assert!(out.contains("<Version>1.3.0</Version>"));
        assert!(out.contains("Include=\"Foo\""));

        let central = "<Project>\n  <ItemGroup>\n    <PackageVersion Include=\"Serilog\" Version=\"3.0.0\" />\n    <PackageReference Include=\"NotHere\" Version=\"1.0.0\" />\n  </ItemGroup>\n</Project>";
        let out = edit_manifest("Directory.Packages.props", central, &[edit("nuget", "Serilog", "3.1.2")]).unwrap();
        assert!(out.contains("<PackageVersion Include=\"Serilog\" Version=\"3.1.2\" />"));
        assert!(out.contains("<PackageReference Include=\"NotHere\" Version=\"1.0.0\" />"));
    }

    #[test]
    fn package_json_dependency_is_pinned_exact_preserving_layout() {
        let src = "{\n  \"name\": \"app\",\n  \"dependencies\": {\n    \"lodash\": \"4.17.15\",\n    \"@angular/core\": \"^22.1.0\"\n  },\n  \"devDependencies\": {\n    \"typescript\": \"~5.8.0\"\n  }\n}\n";
        let out = edit_manifest(
            "package.json",
            src,
            &[
                edit("npm", "lodash", "4.17.21"),
                edit("npm", "@angular/core", "22.2.0"),
                edit("npm", "typescript", "5.8.3"),
            ],
        )
        .unwrap();
        assert!(out.contains("\"lodash\": \"4.17.21\""));
        assert!(out.contains("\"@angular/core\": \"22.2.0\""));
        assert!(out.contains("\"typescript\": \"5.8.3\""));
        assert!(out.contains("\"name\": \"app\""));
        // Everything else stays byte-identical (no reformatting).
        assert_eq!(out.replacen("4.17.21", "4.17.15", 1).replacen("22.2.0", "^22.1.0", 1).replacen("5.8.3", "~5.8.0", 1), src);
    }

    #[test]
    fn missing_elements_and_no_change_are_typed_errors() {
        let src = "<Project>\n  <ItemGroup>\n    <PackageReference Include=\"A\" Version=\"1.0.0\" />\n  </ItemGroup>\n</Project>";
        let err = edit_manifest("App.csproj", src, &[edit("nuget", "Missing", "2.0.0")]).unwrap_err();
        assert_eq!(err.kind, EditErrorKind::ElementNotFound);
        let err = edit_manifest("App.csproj", src, &[edit("nuget", "A", "1.0.0")]).unwrap_err();
        assert_eq!(err.kind, EditErrorKind::NoChange);
        let json = "{\n  \"dependencies\": {\n    \"lodash\": \"4.17.15\"\n  }\n}\n";
        let err = edit_manifest("package.json", json, &[edit("npm", "left-pad", "1.3.0")]).unwrap_err();
        assert_eq!(err.kind, EditErrorKind::ElementNotFound);
        // The key "lodash" inside a string value is never touched.
        let tricky = "{\n  \"scripts\": { \"lodash\": \"echo lodash 4.17.15\" },\n  \"dependencies\": {\n    \"lodash\": \"4.17.15\"\n  }\n}\n";
        let out = edit_manifest("package.json", tricky, &[edit("npm", "lodash", "4.17.21")]).unwrap();
        assert!(out.contains("\"lodash\": \"echo lodash 4.17.15\""));
        assert!(out.contains("\"lodash\": \"4.17.21\""));
    }

    #[test]
    fn scoped_names_and_nested_dependency_blocks_work() {
        let src = "{\n  \"dependencies\": {\n    \"@scope/pkg\": \"^1.0.0\",\n    \"other\": \"2.0.0\"\n  }\n}\n";
        let out = edit_manifest("package.json", src, &[edit("npm", "@scope/pkg", "1.2.3")]).unwrap();
        assert!(out.contains("\"@scope/pkg\": \"1.2.3\""));
        assert!(out.contains("\"other\": \"2.0.0\""));
    }
}
