//! Logic for applying resolved replacements to files.
//!
//! Two apply paths are provided, one for each format:
//!
//! - [`apply_replacements_to_text`] / [`apply_replacements_to_file`]: JSONC
//!   files, edited surgically via the CST so that whitespace and comments are
//!   fully preserved.
//!
//! - [`apply_text_replacements_to_text`] / [`apply_text_replacements_to_file`]:
//!   plain-text files, processed line-by-line with regex capture-group
//!   replacement.
//!
//! The high-level [`run_replace`] entry point ties everything together: it
//! reads the replacements file, resolves it, and either writes the results to
//! disk or prints a diff.

use std::path::Path;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstContainerNode, CstInputValue, CstNode, CstRootNode};
use owo_colors::OwoColorize;
use similar::{ChangeTag, TextDiff};

use crate::queryable_cst::QueryableCstNode;
use jsonpath_rust::JsonPath;

use super::parse::parse_replacements_file;
use super::types::{ApplyResult, FileReplacementKind, JsonReplacements, TextReplacements};

// ─── Applying JSON replacements ───────────────────────────────────────────────

/// Apply resolved JSON replacements to the given JSONC source text.
///
/// The JSONC CST is used to make surgical edits while preserving all
/// whitespace, comments, and formatting.
pub fn apply_replacements_to_text(
    source: &str,
    replacements: &JsonReplacements,
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    let root = CstRootNode::parse(source, &ParseOptions::default())
        .map_err(|e| format!("Failed to parse JSONC: {}", e))?;

    let value_node = root
        .value()
        .ok_or("JSONC file is empty or has no root value")?;

    let queryable_root = QueryableCstNode::new(value_node);
    let mut total_changes = 0usize;

    for replacement in &replacements.entries {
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

/// Read a JSONC file from disk and apply the resolved JSON replacements to it.
pub fn apply_replacements_to_file(
    file_path: &Path,
    replacements: &JsonReplacements,
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(file_path)
        .map_err(|e| format!("Failed to read '{}': {}", file_path.display(), e))?;
    apply_replacements_to_text(&source, replacements)
}

// ─── Applying text replacements ───────────────────────────────────────────────

/// Apply resolved text replacements to the given plain-text source.
///
/// Each line is tested against every rule in order.  When a rule's regex
/// matches a line the **first capture group** span inside that line is
/// replaced with the rule's value; the rest of the line (including anything
/// outside the first capture group) is left unchanged.  Each line is only
/// ever modified by the first matching rule.
pub fn apply_text_replacements_to_text(
    source: &str,
    replacements: &TextReplacements,
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    // Preserve the original trailing-newline behaviour: `lines()` strips it,
    // so we track whether the source ended with a newline and restore it.
    let ends_with_newline = source.ends_with('\n');

    let mut total_changes = 0usize;
    let mut output_lines: Vec<String> = Vec::new();

    for line in source.lines() {
        let mut replaced = false;

        for rule in &replacements.rules {
            if let Some(caps) = rule.pattern.captures(line) {
                // caps.get(1) is the first (and required) capture group.
                let group = caps.get(1).ok_or_else(|| {
                    format!(
                        "Regex '{}' matched but has no capture group 1",
                        rule.pattern
                    )
                })?;

                let current_value = group.as_str();
                if current_value != rule.value {
                    // Replace only the capture-group span.
                    let start = group.start();
                    let end = group.end();
                    let new_line = format!("{}{}{}", &line[..start], rule.value, &line[end..]);
                    output_lines.push(new_line);
                    total_changes += 1;
                } else {
                    // Already correct — keep line verbatim, no change counted.
                    output_lines.push(line.to_string());
                }
                replaced = true;
                break; // first matching rule wins
            }
        }

        if !replaced {
            output_lines.push(line.to_string());
        }
    }

    let mut modified = output_lines.join("\n");
    if ends_with_newline {
        modified.push('\n');
    }

    Ok(ApplyResult {
        original: source.to_string(),
        modified,
        changes_count: total_changes,
    })
}

/// Read a plain-text file from disk and apply the resolved text replacements.
pub fn apply_text_replacements_to_file(
    file_path: &Path,
    replacements: &TextReplacements,
) -> Result<ApplyResult, Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(file_path)
        .map_err(|e| format!("Failed to read '{}': {}", file_path.display(), e))?;
    apply_text_replacements_to_text(&source, replacements)
}

// ─── Diff output ──────────────────────────────────────────────────────────────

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

        let result = match &file_entry.kind {
            FileReplacementKind::Json(replacements) => {
                apply_replacements_to_file(&file_path, replacements)?
            }
            FileReplacementKind::Text(replacements) => {
                apply_text_replacements_to_file(&file_path, replacements)?
            }
        };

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

// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replacement::types::{ResolvedReplacement, TextRule};
    use regex::Regex;

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn make_json_replacements(entries: Vec<ResolvedReplacement>) -> JsonReplacements {
        JsonReplacements { entries }
    }

    fn make_text_replacements(rules: Vec<(&str, &str)>) -> TextReplacements {
        TextReplacements {
            rules: rules
                .into_iter()
                .map(|(pattern, value)| TextRule {
                    pattern: Regex::new(pattern).unwrap(),
                    value: value.to_string(),
                })
                .collect(),
        }
    }

    // ── Applying JSON replacements ─────────────────────────────────────────────

    #[test]
    fn test_apply_json_updates_existing_key() {
        let source = r##"{"style": {"color": "#OLD"}}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#NEW".to_string())],
        }]);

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
    fn test_apply_json_appends_new_key() {
        let source = r##"{"style": {"existing": "#EEE"}}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("newkey".to_string(), "#AAA".to_string())],
        }]);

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
    fn test_apply_json_no_change_when_already_matching() {
        let source = r##"{"style": {"color": "#SAME"}}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#SAME".to_string())],
        }]);

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert_eq!(
            result.changes_count, 0,
            "idempotent: no changes if value already matches"
        );
        assert_eq!(result.original, result.modified);
    }

    #[test]
    fn test_apply_json_preserves_comments() {
        let source = r##"{
  // This is a comment
  "style": {
    "color": "#OLD"
  }
}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.style".to_string(),
            changes: vec![("color".to_string(), "#NEW".to_string())],
        }]);

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("// This is a comment"),
            "comment must be preserved"
        );
        assert!(result.modified.contains("\"#NEW\""));
    }

    #[test]
    fn test_apply_json_filter_path() {
        let source = r##"{
  "themes": [
    {"appearance": "dark",  "style": {"fg": "#OLD"}},
    {"appearance": "light", "style": {"fg": "#LIGHT"}}
  ]
}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: r##"$.themes[?(@.appearance == "dark")].style"##.to_string(),
            changes: vec![("fg".to_string(), "#NEW".to_string())],
        }]);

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
    fn test_apply_json_array_index_path() {
        let source = r##"{"schemes": [{"bg": "#OLD", "fg": "#FG"}, {"bg": "#OTHER"}]}"##;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.schemes[0]".to_string(),
            changes: vec![("bg".to_string(), "#NEW".to_string())],
        }]);

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(result.modified.contains("\"#NEW\""));
        assert!(
            result.modified.contains("\"#OTHER\""),
            "second scheme should be untouched"
        );
    }

    #[test]
    fn test_apply_json_returns_error_for_non_object_match() {
        let source = r#"{"items": ["a", "b"]}"#;
        let replacements = make_json_replacements(vec![ResolvedReplacement {
            json_path: "$.items[0]".to_string(),
            changes: vec![("key".to_string(), "val".to_string())],
        }]);
        let err = apply_replacements_to_text(source, &replacements).unwrap_err();
        assert!(
            err.to_string().contains("non-object"),
            "should error on non-object match"
        );
    }

    // ── Applying text replacements ─────────────────────────────────────────────

    #[test]
    fn test_apply_text_replaces_capture_group() {
        let source = "background = #000000\n";
        let replacements = make_text_replacements(vec![("^background = (.+)$", "#112233")]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert_eq!(result.modified, "background = #112233\n");
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_text_multiple_rules() {
        let source = "background = #000000\nforeground = #000000\n";
        let replacements = make_text_replacements(vec![
            ("^background = (.+)$", "#112233"),
            ("^foreground = (.+)$", "#AABBCC"),
        ]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert!(result.modified.contains("background = #112233"));
        assert!(result.modified.contains("foreground = #AABBCC"));
        assert_eq!(result.changes_count, 2);
    }

    #[test]
    fn test_apply_text_unmatched_lines_preserved() {
        let source = "# comment\nbackground = #000000\ncursor-color = #999999\n";
        let replacements = make_text_replacements(vec![("^background = (.+)$", "#112233")]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("# comment"),
            "comment must be preserved"
        );
        assert!(
            result.modified.contains("background = #112233"),
            "bg must be updated"
        );
        assert!(
            result.modified.contains("cursor-color = #999999"),
            "unmatched line must be untouched"
        );
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_text_idempotent() {
        let source = "background = #112233\n";
        let replacements = make_text_replacements(vec![("^background = (.+)$", "#112233")]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert_eq!(result.changes_count, 0, "no changes when already correct");
        assert_eq!(result.original, result.modified);
    }

    #[test]
    fn test_apply_text_first_rule_wins() {
        // Both rules would match "background = #000000", but only the first
        // should be applied.
        let source = "background = #000000\n";
        let replacements = make_text_replacements(vec![
            ("^background = (.+)$", "#FIRST"),
            ("^background = (.+)$", "#SECOND"),
        ]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert!(
            result.modified.contains("background = #FIRST"),
            "first rule must win"
        );
        assert!(
            !result.modified.contains("#SECOND"),
            "second rule must not apply"
        );
        assert_eq!(result.changes_count, 1);
    }

    #[test]
    fn test_apply_text_preserves_trailing_newline() {
        let with_newline = "key = val\n";
        let without_newline = "key = val";

        let rules = make_text_replacements(vec![("^key = (.+)$", "new")]);

        let r1 = apply_text_replacements_to_text(with_newline, &rules).unwrap();
        assert!(
            r1.modified.ends_with('\n'),
            "trailing newline must be preserved"
        );

        let r2 = apply_text_replacements_to_text(without_newline, &rules).unwrap();
        assert!(
            !r2.modified.ends_with('\n'),
            "no trailing newline must be preserved"
        );
    }

    #[test]
    fn test_apply_text_only_capture_group_replaced_not_whole_match() {
        // The regex matches "key = <value>" but only the capture group
        // (the value part) should be replaced — "key = " must survive.
        let source = "key = old_value\n";
        let replacements = make_text_replacements(vec![("^key = (.+)$", "new_value")]);

        let result = apply_text_replacements_to_text(source, &replacements).unwrap();
        assert_eq!(result.modified, "key = new_value\n");
    }

    // ── End-to-end round-trips ─────────────────────────────────────────────────

    #[test]
    fn test_full_json_round_trip_with_filter_and_index() {
        use crate::replacement::parse::parse_replacements_file;

        let replacements_json = "{
            \"variables\": { \"fg\": \"#AABBCC\", \"bg\": \"#112233\" },
            \"files\": [{
                \"format\": \"json\",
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
        let json_replacements = match &resolved[0].kind {
            FileReplacementKind::Json(r) => r,
            FileReplacementKind::Text(_) => panic!("expected json kind"),
        };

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

        let result = apply_replacements_to_text(source, json_replacements).unwrap();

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

    #[test]
    fn test_full_text_round_trip() {
        use crate::replacement::parse::parse_replacements_file;

        let replacements_json = r##"{
            "variables": { "bg": "#303446", "fg": "#C6D0F5" },
            "files": [{
                "format": "text",
                "path": "IGNORED",
                "replacements": {
                    "^background = (.+)$": "bg",
                    "^foreground = (.+)$": "fg"
                }
            }]
        }"##;

        let resolved = parse_replacements_file(replacements_json).unwrap();
        let text_replacements = match &resolved[0].kind {
            FileReplacementKind::Text(r) => r,
            FileReplacementKind::Json(_) => panic!("expected text kind"),
        };

        let source = "# ghostty config\nbackground = #000000\nforeground = #000000\ncursor-color = #F2D5CF\n";
        let result = apply_text_replacements_to_text(source, text_replacements).unwrap();

        assert!(
            result.modified.contains("background = #303446"),
            "bg updated"
        );
        assert!(
            result.modified.contains("foreground = #C6D0F5"),
            "fg updated"
        );
        assert!(
            result.modified.contains("cursor-color = #F2D5CF"),
            "cursor untouched"
        );
        assert!(
            result.modified.contains("# ghostty config"),
            "comment preserved"
        );
        assert_eq!(result.changes_count, 2);
    }
}