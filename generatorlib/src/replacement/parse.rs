use std::collections::HashMap;

use super::raw_types::{FileFormat, RawFileEntry, RawReplacementsFile};
use super::types::{
    FileReplacementKind, JsonReplacement, JsonReplacements, ParsedFileReplacements,
    TextReplacements, TextRule,
};

pub fn parse_replacements_file(
    file: &RawReplacementsFile,
) -> Result<Vec<ParsedFileReplacements>, Box<dyn std::error::Error>> {
    file.files
        .iter()
        .map(|entry| {
            let kind = match entry.format {
                FileFormat::Json => {
                    FileReplacementKind::Json(parse_json_replacements(entry, &file.variables)?)
                }
                FileFormat::Text => {
                    FileReplacementKind::Text(parse_text_replacements(entry, &file.variables)?)
                }
            };
            Ok(ParsedFileReplacements {
                path: entry.path.clone(),
                kind,
            })
        })
        .collect()
}

/// Parse a JSON-format file entry.
///
/// Expected shape of `entry.replacements`:
/// ```json
/// {
///   "<json-path>": { "<key>": "<variable-name>", … },
///   …
/// }
/// ```
fn parse_json_replacements(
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

        let mut changes = Vec::new();
        for (key, var_value) in changes_map {
            let var_name = var_value.as_str().ok_or_else(|| {
                format!(
                    "Variable reference for key '{}' at path '{}' must be a string",
                    key, json_path
                )
            })?;
            if !variables.contains_key(var_name) {
                return Err(format!(
                    "Unknown variable '{}' referenced for key '{}' at path '{}'",
                    var_name, key, json_path
                )
                .into());
            }
            changes.push((key.clone(), var_name.to_string()));
        }

        entries.push(JsonReplacement {
            json_path: json_path.clone(),
            changes,
        });
    }

    Ok(JsonReplacements {
        variables: variables.clone(),
        entries,
    })
}

/// Parse a text-format file entry.
///
/// Expected shape of `entry.replacements`:
/// ```json
/// {
///   "<regex-with-one-capture-group>": "<variable-name>",
///   …
/// }
/// ```
fn parse_text_replacements(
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

        if !variables.contains_key(var_name) {
            return Err(format!(
                "Unknown variable '{}' referenced for pattern '{}'",
                var_name, pattern_str
            )
            .into());
        }

        let pattern = regex::Regex::new(pattern_str)
            .map_err(|e| format!("Invalid regex pattern '{}': {}", pattern_str, e))?;

        if pattern.captures_len() < 2 {
            return Err(format!(
                "Regex '{}' must have at least one capture group (the part to replace)",
                pattern_str
            )
            .into());
        }

        rules.push(TextRule {
            pattern,
            variable: var_name.to_string(),
        });
    }

    Ok(TextReplacements {
        variables: variables.clone(),
        rules,
    })
}

// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::replacement::raw_types::{FileFormat, RawFileEntry, RawReplacementsFile};
    use crate::replacement::types::FileReplacementKind;

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn raw_json_file(path: &str, replacements: serde_json::Value) -> RawFileEntry {
        RawFileEntry {
            format: FileFormat::Json,
            path: path.to_string(),
            replacements,
        }
    }

    fn raw_text_file(path: &str, replacements: serde_json::Value) -> RawFileEntry {
        RawFileEntry {
            format: FileFormat::Text,
            path: path.to_string(),
            replacements,
        }
    }

    fn raw_file(variables: &[(&str, &str)], files: Vec<RawFileEntry>) -> RawReplacementsFile {
        RawReplacementsFile {
            variables: variables
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            files,
        }
    }

    // ── JSON format ───────────────────────────────────────────────────────────

    #[test]
    fn test_parse_json_format_minimal() {
        let raw = raw_file(
            &[("fg", "#FFFFFF")],
            vec![raw_json_file(
                "some.json",
                json!({ "$.style": { "foreground": "fg" } }),
            )],
        );

        let parsed = parse_replacements_file(&raw).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].path, "some.json");

        let (variables, entries) = match &parsed[0].kind {
            FileReplacementKind::Json(r) => (&r.variables, &r.entries),
            FileReplacementKind::Text(_) => panic!("expected json kind"),
        };
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].json_path, "$.style");
        // The stored value is the variable *name*, not the resolved color.
        assert_eq!(
            entries[0].changes,
            vec![("foreground".to_string(), "fg".to_string())]
        );
        assert_eq!(variables.get("fg").map(String::as_str), Some("#FFFFFF"));
    }

    #[test]
    fn test_parse_json_format_default_when_missing() {
        // RawFileEntry with default format (Json) — no explicit format field.
        let raw = raw_file(
            &[("fg", "#FFFFFF")],
            vec![RawFileEntry {
                format: FileFormat::default(),
                path: "some.json".to_string(),
                replacements: json!({ "$.style": { "foreground": "fg" } }),
            }],
        );

        let parsed = parse_replacements_file(&raw).unwrap();
        assert!(
            matches!(parsed[0].kind, FileReplacementKind::Json(_)),
            "default format should be json"
        );
    }

    #[test]
    fn test_parse_json_unknown_variable() {
        let raw = raw_file(
            &[],
            vec![raw_json_file(
                "x.json",
                json!({ "$.a": { "k": "no_such_var" } }),
            )],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(
            err.to_string().contains("no_such_var"),
            "error should mention the unknown variable name"
        );
    }

    #[test]
    fn test_parse_json_non_object_replacements_is_error() {
        let raw = raw_file(
            &[("fg", "#FFFFFF")],
            vec![raw_json_file("x.json", json!("not an object"))],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(err.to_string().contains("JSON object"));
    }

    #[test]
    fn test_parse_json_non_object_path_value_is_error() {
        let raw = raw_file(
            &[("fg", "#FFFFFF")],
            vec![raw_json_file(
                "x.json",
                json!({ "$.style": "not an object" }),
            )],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(err.to_string().contains("$.style"));
    }

    // ── Text format ───────────────────────────────────────────────────────────

    #[test]
    fn test_parse_text_format_minimal() {
        let raw = raw_file(
            &[("bg", "#112233")],
            vec![raw_text_file(
                "config.txt",
                json!({ "^background = (.+)$": "bg" }),
            )],
        );

        let parsed = parse_replacements_file(&raw).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].path, "config.txt");

        let (variables, rules) = match &parsed[0].kind {
            FileReplacementKind::Text(r) => (&r.variables, &r.rules),
            FileReplacementKind::Json(_) => panic!("expected text kind"),
        };
        assert_eq!(rules.len(), 1);
        // The stored value is the variable *name*, not the resolved color.
        assert_eq!(rules[0].variable, "bg");
        assert_eq!(variables.get("bg").map(String::as_str), Some("#112233"));
    }

    #[test]
    fn test_parse_text_unknown_variable() {
        let raw = raw_file(
            &[],
            vec![raw_text_file(
                "config.txt",
                json!({ "^bg = (.+)$": "no_such_var" }),
            )],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(
            err.to_string().contains("no_such_var"),
            "error should mention the unknown variable name"
        );
    }

    #[test]
    fn test_parse_text_invalid_regex() {
        let raw = raw_file(
            &[("bg", "#112233")],
            vec![raw_text_file(
                "config.txt",
                json!({ "[invalid(regex": "bg" }),
            )],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(
            err.to_string().contains("Invalid regex"),
            "error should mention invalid regex: {}",
            err
        );
    }

    #[test]
    fn test_parse_text_regex_without_capture_group_is_error() {
        let raw = raw_file(
            &[("bg", "#112233")],
            vec![raw_text_file(
                "config.txt",
                json!({ "^background = .+$": "bg" }),
            )],
        );
        let err = parse_replacements_file(&raw).unwrap_err();
        assert!(
            err.to_string().contains("capture group"),
            "error should mention missing capture group: {}",
            err
        );
    }
}
