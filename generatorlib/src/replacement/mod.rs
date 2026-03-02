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

 mod raw_types;
 mod apply;
 mod parse;
 mod types;

pub use raw_types::RawReplacementsFile;

pub use types::{
    ApplyResult, FileReplacementKind, JsonReplacement, JsonReplacements, ParsedFileReplacements,
    TextReplacements, TextRule,
};

pub use parse::parse_replacements_file;

pub use apply::{apply_replacements, apply_replacements_to_file, print_diff, run_replace};
