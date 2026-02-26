//! Replace command: applies variable-driven JSON replacements to JSONC files,
//! preserving formatting and comments via the jsonc-parser CST.

use std::collections::HashMap;
use std::path::Path;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstContainerNode, CstInputValue, CstNode, CstRootNode};
use owo_colors::OwoColorize;
use serde::Deserialize;
use similar::{ChangeTag, TextDiff};

use crate::format_colors::{format_color, format_colors_in_jsonc};
use crate::queryable_cst::QueryableCstNode;
use jsonpath_rust::JsonPath;

// ─── Data model (deserialized from replacements.json) ────────────────────────

/// Top-level replacements file structure.
#[derive(Debug, Deserialize)]
pub struct ReplacementsFile {
    pub variables: HashMap<String, String>,
    pub files: Vec<FileReplacements>,
}

/// Per-file replacement specification.
#[derive(Debug, Deserialize)]
pub struct FileReplacements {
    pub path: String,
    /// Maps JSON-path expression → { json-key → variable-name }
    pub replacements: HashMap<String, HashMap<String, String>>,
}

/// A single resolved replacement: a JSON-path pointing at an object, and the
/// concrete key→value pairs (variable names already resolved to color strings).
#[derive(Debug)]
pub struct ResolvedFileReplacements {
    pub path: String,
    pub replacements: Vec<ResolvedReplacement>,
}

#[derive(Debug)]
pub struct ResolvedReplacement {
    pub json_path: String,
    pub changes: Vec<(String, String)>, // (json-key, resolved color value)
}

/// Parse and validate a replacements file, resolving all variable references.
pub fn parse_replacements_file(
    content: &str,
) -> Result<Vec<ResolvedFileReplacements>, Box<dyn std::error::Error>> {
    let file: ReplacementsFile = serde_json::from_str(content)?;
    resolve_replacements(&file)
}

fn resolve_replacements(
    file: &ReplacementsFile,
) -> Result<Vec<ResolvedFileReplacements>, Box<dyn std::error::Error>> {
    let mut result = Vec::new();

    for file_repl in &file.files {
        let mut resolved_replacements = Vec::new();

        for (json_path, changes) in &file_repl.replacements {
            let mut resolved_changes = Vec::new();

            for (key, var_name) in changes {
                let value = file.variables.get(var_name).ok_or_else(|| {
                    format!(
                        "Unknown variable '{}' referenced for key '{}' at path '{}'",
                        var_name, key, json_path
                    )
                })?;
                let new_value = format_color(&value).unwrap_or_else(|| value.clone());
                resolved_changes.push((key.clone(), new_value));
            }

            resolved_replacements.push(ResolvedReplacement {
                json_path: json_path.clone(),
                changes: resolved_changes,
            });
        }

        result.push(ResolvedFileReplacements {
            path: file_repl.path.clone(),
            replacements: resolved_replacements,
        });
    }

    Ok(result)
}

// ─── Applying replacements ────────────────────────────────────────────────────

/// Result of applying replacements to a single file.
#[derive(Debug)]
pub struct ApplyResult {
    pub original: String,
    pub modified: String,
    pub changes_count: usize,
}

impl ApplyResult {
    pub fn has_changes(&self) -> bool {
        self.changes_count > 0
    }
}

/// Apply the resolved replacements to the given JSONC source text.
pub fn apply_replacements_to_text(
    source: &str,
    replacements: &[ResolvedReplacement],
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    let root = CstRootNode::parse(source, &ParseOptions::default())
        .map_err(|e| format!("Failed to parse JSONC: {}", e))?;

    let value_node = root
        .value()
        .ok_or("JSONC file is empty or has no root value")?;

    let queryable_root = QueryableCstNode::new(value_node);
    let mut total_changes = 0usize;

    for replacement in replacements {
        let matched: Vec<&QueryableCstNode> = queryable_root
            .query(&replacement.json_path)
            .map_err(|e| format!("Invalid JSON path '{}': {}", replacement.json_path, e))?;

        for node_ref in matched {
            let obj = match node_ref.inner() {
                CstNode::Container(CstContainerNode::Object(o)) => o.clone(),
                _ => {
                    return Err(format!(
                        "JSON path '{}' matched a non-object node; \
                         replacements can only target objects",
                        replacement.json_path
                    )
                    .into());
                }
            };

            for (key, value) in &replacement.changes {
                let new_value = CstInputValue::String(value.clone());
                if let Some(prop) = obj.get(key) {
                    // Only count as a change if the value actually differs.
                    let current = prop.value().map(|v| v.to_string()).unwrap_or_default();
                    let quoted_new = format!("\"{}\"", value);
                    if current != quoted_new {
                        prop.set_value(new_value);
                        total_changes += 1;
                    }
                } else {
                    obj.append(key, new_value);
                    total_changes += 1;
                }
            }
        }
    }

    Ok(ApplyResult {
        original: source.to_string(),
        modified: root.to_string(),
        changes_count: total_changes,
    })
}

/// Read a JSONC file from disk and apply the resolved replacements to it.
pub fn apply_replacements_to_file(
    file_path: &Path,
    replacements: &[ResolvedReplacement],
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(file_path)
        .map_err(|e| format!("Failed to read '{}': {}", file_path.display(), e))?;
    apply_replacements_to_text(&source, replacements)
}

// ─── Diff output ─────────────────────────────────────────────────────────────

/// Print a colored unified-style diff to stdout.
pub fn print_diff(path: &str, result: &ApplyResult) {
    if !result.has_changes() {
        println!("{} — no changes", path);
        return;
    }

    println!("{} - changes:", path);

    let diff = TextDiff::from_lines(&result.original, &result.modified);
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Delete => print!("{}", format!("-{}", change).red()),
            ChangeTag::Insert => print!("{}", format!("+{}", change).green()),
            ChangeTag::Equal => print!(" {}", change),
        }
    }
}

// ─── High-level command entry point ──────────────────────────────────────────

/// Run the replace command.
///
/// `replacements_path` — path to the replacements JSON file.
/// `write` — if `true`, write changes to disk; otherwise only print a diff.
pub fn run_replace(
    replacements_path: &Path,
    write: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(replacements_path)
        .map_err(|e| format!("Failed to read '{}': {}", replacements_path.display(), e))?;

    let resolved_files = parse_replacements_file(&content)?;

    let base_dir = replacements_path.parent().unwrap_or_else(|| Path::new("."));

    for file_entry in &resolved_files {
        let file_path = base_dir.join(&file_entry.path);

        let result = apply_replacements_to_file(&file_path, &file_entry.replacements)?;

        if write {
            if result.has_changes() {
                std::fs::write(&file_path, &result.modified)
                    .map_err(|e| format!("Failed to write '{}': {}", file_path.display(), e))?;
                println!(
                    "  Wrote {} change(s) to {}",
                    result.changes_count,
                    file_path.display()
                );
            } else {
                println!("  {} — already up to date", file_path.display());
            }
        } else {
            print_diff(&file_path.to_string_lossy(), &result);
        }
    }

    Ok(())
}

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── Data model / deserialization ─────────────────────────────────────────

    #[test]
    fn test_parse_replacements_file_minimal() {
        let json = r##"{
            "variables": { "fg": "#FFFFFF" },
            "files": [
                {
                    "path": "some.json",
                    "replacements": {
                        "$.style": { "foreground": "fg" }
                    }
                }
            ]
        }"##;

        let resolved = parse_replacements_file(json).unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].path, "some.json");
        assert_eq!(resolved[0].replacements.len(), 1);
        assert_eq!(resolved[0].replacements[0].json_path, "$.style");
        assert_eq!(
            resolved[0].replacements[0].changes,
            vec![("foreground".to_string(), "#FFFFFF".to_string())]
        );
    }

    #[test]
    fn test_parse_replacements_unknown_variable() {
        let json = r##"{
            "variables": {},
            "files": [{
                "path": "x.json",
                "replacements": { "$.a": { "k": "no_such_var" } }
            }]
        }"##;
        let err = parse_replacements_file(json).unwrap_err();
        assert!(
            err.to_string().contains("no_such_var"),
            "error should mention the unknown variable name"
        );
    }

    // ── Applying replacements ────────────────────────────────────────────────

    #[test]
    fn test_apply_updates_existing_key() {
        let source = r##"{"style": {"color": "#OLD"}}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#NEW".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("\"#NEW\""),
            "value should be updated"
        );
        assert!(
            !result.modified.contains("\"#OLD\""),
            "old value should be gone"
        );
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_appends_new_key() {
        let source = r##"{"style": {"existing": "#EEE"}}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("newkey".to_string(), "#AAA".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("\"newkey\""),
            "new key should be present"
        );
        assert!(
            result.modified.contains("\"#AAA\""),
            "new value should be present"
        );
        assert!(
            result.modified.contains("\"existing\""),
            "existing key should be preserved"
        );
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_no_change_when_already_matching() {
        let source = r##"{"style": {"color": "#SAME"}}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#SAME".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert_eq!(
            result.changes_count, 0,
            "idempotent: no changes if value already matches"
        );
        assert_eq!(result.original, result.modified);
    }

    #[test]
    fn test_apply_preserves_comments() {
        let source = r##"{
  // This is a comment
  "style": {
    "color": "#OLD"
  }
}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#NEW".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("// This is a comment"),
            "comment must be preserved"
        );
        assert!(result.modified.contains("\"#NEW\""));
    }

    #[test]
    fn test_apply_filter_path() {
        let source = r##"{
  "themes": [
    {"appearance": "dark",  "style": {"fg": "#OLD"}},
    {"appearance": "light", "style": {"fg": "#LIGHT"}}
  ]
}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: r##"$.themes[?(@.appearance == "dark")].style"##.to_string(),
            changes: vec![("fg".to_string(), "#NEW".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("\"#NEW\""),
            "dark theme fg should be updated"
        );
        assert!(
            result.modified.contains("\"#LIGHT\""),
            "light theme fg should be untouched"
        );
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_array_index_path() {
        let source = r##"{"schemes": [{"bg": "#OLD", "fg": "#FG"}, {"bg": "#OTHER"}]}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.schemes[0]".to_string(),
            changes: vec![("bg".to_string(), "#NEW".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(result.modified.contains("\"#NEW\""));
        assert!(
            result.modified.contains("\"#OTHER\""),
            "second scheme should be untouched"
        );
    }

    #[test]
    fn test_apply_returns_error_for_non_object_match() {
        let source = r#"{"items": ["a", "b"]}"#;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.items[0]".to_string(),
            changes: vec![("key".to_string(), "val".to_string())],
        }];
        let err = apply_replacements_to_text(source, &replacements).unwrap_err();
        assert!(
            err.to_string().contains("non-object"),
            "should error on non-object match"
        );
    }

    // ── End-to-end round-trip ────────────────────────────────────────────────

    #[test]
    fn test_full_round_trip_with_filter_and_index() {
        let replacements_json = "{
            \"variables\": { \"fg\": \"#AABBCC\", \"bg\": \"#112233\" },
            \"files\": [{
                \"path\": \"IGNORED_IN_TEXT_MODE\",
                \"replacements\": {
                    \"$.themes[?(@.appearance == \\\"dark\\\")].style\": {
                        \"foreground\": \"fg\",
                        \"background\": \"bg\"
                    }
                }
            }]
        }";

        let resolved = parse_replacements_file(replacements_json).unwrap();
        let source = r##"{
  "themes": [
    {
      "appearance": "dark",
      "style": {
        "foreground": "#OLD_FG"
      }
    }
  ]
}"##;

        let result = apply_replacements_to_text(source, &resolved[0].replacements).unwrap();

        assert!(
            result.modified.contains("\"#AABBCC\""),
            "fg should be updated"
        );
        assert!(
            result.modified.contains("\"#112233\""),
            "bg should be appended"
        );
        assert!(!result.modified.contains("\"#OLD_FG\""), "old value gone");
        assert_eq!(result.changes_count, 2);
    }
}
