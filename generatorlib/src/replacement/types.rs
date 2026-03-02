//! Types for the replacements JSON file.

use std::collections::HashMap;

use regex::Regex;

// ─── JSON replacement types ───────────────────────────────────────────────────

/// Parsed replacements for a JSON-format file.
///
/// Carries the full variables map so that values can be resolved and formatted
/// at apply time.
#[derive(Debug)]
pub struct JsonReplacements {
    /// The variable definitions from the top-level replacements file.
    pub variables: HashMap<String, String>,
    pub entries: Vec<JsonReplacement>,
}

/// A single parsed JSON replacement: a JSON-path pointing at an object, and
/// the key → variable-name pairs to apply there.
#[derive(Debug)]
pub struct JsonReplacement {
    pub json_path: String,
    /// `(json-key, variable-name)` — the variable name is resolved at apply
    /// time, not during parsing.
    pub changes: Vec<(String, String)>,
}

// ─── Text replacement types ───────────────────────────────────────────────────

/// Parsed replacements for a text-format file.
///
/// Carries the full variables map so that values can be resolved and formatted
/// at apply time.
#[derive(Debug)]
pub struct TextReplacements {
    /// The variable definitions from the top-level replacements file.
    pub variables: HashMap<String, String>,
    pub rules: Vec<TextRule>,
}

/// A single parsed text replacement rule.
#[derive(Debug)]
pub struct TextRule {
    /// The compiled regex.  The first capture group marks the span to replace.
    pub pattern: Regex,
    /// The variable *name* whose value will be looked up and formatted at
    /// apply time.
    pub variable: String,
}

// ─── Discriminated union ──────────────────────────────────────────────────────

/// Discriminated union over the two replacement kinds.
#[derive(Debug)]
pub enum FileReplacementKind {
    Json(JsonReplacements),
    Text(TextReplacements),
}

/// Parsed replacement specification for a single output file.
#[derive(Debug)]
pub struct ParsedFileReplacements {
    pub path: String,
    pub kind: FileReplacementKind,
}

// ─── Apply result ─────────────────────────────────────────────────────────────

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
