//! In-memory representation types for resolved replacements.
//!
//! These types are produced by the parsing/resolution step (see [`super::parse`])
//! and consumed by the apply step (see [`super::apply`]).  They are all public
//! so that callers can inspect or construct them directly in tests.

use regex::Regex;

// ─── JSON replacement types ───────────────────────────────────────────────────

/// Resolved replacements for a JSON-format file.
///
/// Each entry targets a JSON-path expression and carries the concrete
/// key→value pairs (variable names already resolved to color strings).
#[derive(Debug)]
pub struct JsonReplacements {
    pub entries: Vec<ResolvedReplacement>,
}

/// A single resolved JSON replacement: a JSON-path pointing at an object, and
/// the concrete key→value pairs (variable names already resolved to color
/// strings).
#[derive(Debug)]
pub struct ResolvedReplacement {
    pub json_path: String,
    pub changes: Vec<(String, String)>, // (json-key, resolved color value)
}

// ─── Text replacement types ───────────────────────────────────────────────────

/// Resolved replacements for a text-format file.
///
/// Each rule is a compiled regex whose first capture group is replaced with
/// the resolved color value.
#[derive(Debug)]
pub struct TextReplacements {
    pub rules: Vec<TextRule>,
}

/// A single resolved text replacement rule.
#[derive(Debug)]
pub struct TextRule {
    /// The compiled regex.  The first capture group marks the span to replace.
    pub pattern: Regex,
    /// The resolved replacement value (e.g. a normalized color string).
    pub value: String,
}

// ─── Discriminated union ──────────────────────────────────────────────────────

/// Discriminated union over the two replacement kinds.
#[derive(Debug)]
pub enum FileReplacementKind {
    Json(JsonReplacements),
    Text(TextReplacements),
}

/// Fully resolved replacement specification for a single output file.
#[derive(Debug)]
pub struct ResolvedFileReplacements {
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