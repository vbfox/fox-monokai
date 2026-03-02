//! Parsing and resolution logic for the replacements file.
//!
//! Reads the raw JSON structure (see [`super::raw_types`]) and resolves all
//! variable references into concrete color strings, producing the in-memory
//! types defined in [`super::types`].

use std::collections::HashMap;

use serde_json;

use crate::colors::format_color;

use super::raw_types::{FileFormat, RawFileEntry, RawReplacementsFile};
use super::types::{
    FileReplacementKind, JsonReplacements, ResolvedFileReplacements, ResolvedReplacement,
    TextReplacements, TextRule,
};

// ─── Public entry point ───────────────────────────────────────────────────────

/// Parse and validate a replacements JSON file, resolving all variable
/// references to their concrete values.
pub fn parse_replacements_file(
    content: &str,
) -> Result<Vec<ResolvedFileReplacements>, Box<dyn std::error::Error>> {
    let raw: RawReplacementsFile = serde_json::from_str(content)?;
    resolve_replacements(&raw)
}

// ─── Internal resolution ──────────────────────────────────────────────────────

fn resolve_replacements(
    file: &RawReplacementsFile,
) -> Result<Vec<ResolvedFileReplacements>, Box<dyn std::error::Error>> {
    let mut result = Vec::new();

    for entry in &file.files {
        let kind = match entry.format {
            FileFormat::Json => {
                FileReplacementKind::Json(resolve_json_replacements(entry, &file.variables)?)
            }
            FileFormat::Text => {
                FileReplacementKind::Text(resolve_text_replacements(entry, &file.variables)?)
            }
        };

        result.push(ResolvedFileReplacements {
            path: entry.path.clone(),
            kind,
        });
    }

    Ok(result)
}

/// Resolve replacements for a JSON-format file entry.
///
/// Expected shape of `entry.replacements`:
/// ```json
/// {
///   "<json-path>": { "<key>": "<variable-name>", … },
///   …
/// }
/// ```
fn resolve_json_replacements(
    entry: &RawFileEntry,
    variables: &HashMap<String, String>,
) -> Result<JsonReplacements, Box<dyn std::error::Error>> {
    let path_map = entry
        .replacements
        .as_object()
        .ok_or("JSON-format replacements must be a JSON object")?;

    let mut entries = Vec::new();

    for (json_path, changes_value) in path_map {
        let changes_map = changes_value.as_object().ok_or_else(|| {
            format!(
                "Expected an object for JSON path '{}', got something else",
                json_path
            )
        })?;

        let mut resolved_changes = Vec::new();
        for (key, var_value) in changes_map {
            let var_name = var_value.as_str().ok_or_else(|| {
                format!(
                    "Variable reference for key '{}' at path '{}' must be a string",
                    key, json_path
                )
            })?;
            let value = variables.get(var_name).ok_or_else(|| {
                format!(
                    "Unknown variable '{}' referenced for key '{}' at path '{}'",
                    var_name, key, json_path
                )
            })?;
            let new_value = format_color(value).unwrap_or_else(|| value.clone());
            resolved_changes.push((key.clone(), new_value));
        }

        entries.push(ResolvedReplacement {
            json_path: json_path.clone(),
            changes: resolved_changes,
        });
    }

    Ok(JsonReplacements { entries })
}

/// Resolve replacements for a text-format file entry.
///
/// Expected shape of `entry.replacements`:
/// ```json
/// {
///   "<regex-with-one-capture-group>": "<variable-name>",
///   …
/// }
/// ```
fn resolve_text_replacements(
    entry: &RawFileEntry,
    variables: &HashMap<String, String>,
) -> Result<TextReplacements, Box<dyn std::error::Error>> {
    let rules_map = entry
        .replacements
        .as_object()
        .ok_or("Text-format replacements must be a JSON object")?;

    let mut rules = Vec::new();

    for (pattern_str, var_value) in rules_map {
        let var_name = var_value.as_str().ok_or_else(|| {
            format!(
                "Variable reference for pattern '{}' must be a string",
                pattern_str
            )
        })?;

        let value = variables.get(var_name).ok_or_else(|| {
            format!(
                "Unknown variable '{}' referenced for pattern '{}'",
                var_name, pattern_str
            )
        })?;

        let pattern = regex::Regex::new(pattern_str)
            .map_err(|e| format!("Invalid regex pattern '{}': {}", pattern_str, e))?;

        // Validate that the regex has at least one capture group.
        if pattern.captures_len() < 2 {
            return Err(format!(
                "Regex '{}' must have at least one capture group (the part to replace)",
                pattern_str
            )
            .into());
        }

        let new_value = format_color(value).unwrap_or_else(|| value.clone());
        rules.push(TextRule {
            pattern,
            value: new_value,
        });
    }

    Ok(TextReplacements { rules })
}

// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replacement::types::FileReplacementKind;

    #[test]
    fn test_parse_json_format_minimal() {
        let json = r##"{
            "variables": { "fg": "#FFFFFF" },
            "files": [
                {
                    "format": "json",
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

        let entries = match &resolved[0].kind {
            FileReplacementKind::Json(r) => &r.entries,
            FileReplacementKind::Text(_) => panic!("expected json kind"),
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].json_path, "$.style");
        assert_eq!(
            entries[0].changes,
            vec![("foreground".to_string(), "#FFFFFF".to_string())]
        );
    }

    #[test]
    fn test_parse_json_format_default_when_missing() {
        // No "format" key — should default to json.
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
        assert!(
            matches!(resolved[0].kind, FileReplacementKind::Json(_)),
            "missing format should default to json"
        );
    }

    #[test]
    fn test_parse_json_unknown_variable() {
        let json = r##"{
            "variables": {},
            "files": [{
                "format": "json",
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

    #[test]
    fn test_parse_text_format_minimal() {
        let json = r##"{
            "variables": { "bg": "#112233" },
            "files": [
                {
                    "format": "text",
                    "path": "config.txt",
                    "replacements": {
                        "^background = (.+)$": "bg"
                    }
                }
            ]
        }"##;

        let resolved = parse_replacements_file(json).unwrap();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].path, "config.txt");

        let rules = match &resolved[0].kind {
            FileReplacementKind::Text(r) => &r.rules,
            FileReplacementKind::Json(_) => panic!("expected text kind"),
        };
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].value, "#112233");
    }

    #[test]
    fn test_parse_text_unknown_variable() {
        let json = r##"{
            "variables": {},
            "files": [{
                "format": "text",
                "path": "config.txt",
                "replacements": { "^bg = (.+)$": "no_such_var" }
            }]
        }"##;
        let err = parse_replacements_file(json).unwrap_err();
        assert!(
            err.to_string().contains("no_such_var"),
            "error should mention the unknown variable name"
        );
    }

    #[test]
    fn test_parse_text_invalid_regex() {
        let json = r##"{
            "variables": { "bg": "#112233" },
            "files": [{
                "format": "text",
                "path": "config.txt",
                "replacements": { "[invalid(regex": "bg" }
            }]
        }"##;
        let err = parse_replacements_file(json).unwrap_err();
        assert!(
            err.to_string().contains("Invalid regex"),
            "error should mention invalid regex: {}",
            err
        );
    }

    #[test]
    fn test_parse_text_regex_without_capture_group_is_error() {
        let json = r##"{
            "variables": { "bg": "#112233" },
            "files": [{
                "format": "text",
                "path": "config.txt",
                "replacements": { "^background = .+$": "bg" }
            }]
        }"##;
        let err = parse_replacements_file(json).unwrap_err();
        assert!(
            err.to_string().contains("capture group"),
            "error should mention missing capture group: {}",
            err
        );
    }
}