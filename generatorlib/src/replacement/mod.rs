//! Replacement module: applies variable-driven replacements to target files,
//! preserving formatting where possible.
//!
//! Two formats are supported:
//!
//! - **`json`**: applies replacements to JSONC files by walking a JSON-path to
//!   an object node and setting/appending key→value pairs.  Formatting and
//!   comments are preserved via the `jsonc-parser` CST.
//!
//! - **`text`**: applies replacements to plain-text files line by line.  Each
//!   replacement rule is a regex (key) whose **first capture group** is
//!   replaced with the resolved color value.
//!
//! # Module layout
//!
//! | Module          | Contents                                              |
//! |-----------------|-------------------------------------------------------|
//! | [`raw_types`]   | Raw serde deserialization types (internal)            |
//! | [`types`]       | In-memory parsed types and [`types::ApplyResult`]     |
//! | [`parse`]       | Parse raw JSON into in-memory types                   |
//! | [`apply`]       | Apply parsed replacements to text/files               |

pub mod raw_types;
pub mod apply;
pub mod parse;
pub mod types;

// Re-export the full public API so that callers can use a flat path,
// e.g. `replacement::parse_replacements_file` or
// `replacement::FileReplacementKind`.

// ── Raw types ─────────────────────────────────────────────────────────────────
pub use raw_types::RawReplacementsFile;

// ── In-memory types ───────────────────────────────────────────────────────────
pub use types::{
    ApplyResult, FileReplacementKind, JsonReplacement, JsonReplacements, ParsedFileReplacements,
    TextReplacements, TextRule,
};

// ── Parse ─────────────────────────────────────────────────────────────────────
pub use parse::parse_replacements_file;

// ── Apply ─────────────────────────────────────────────────────────────────────
pub use apply::{
    apply_replacements_to_file, apply_replacements_to_text, apply_text_replacements_to_file,
    apply_text_replacements_to_text, print_diff, run_replace,
};