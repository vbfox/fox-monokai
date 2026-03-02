//! Raw deserialization types for the replacements JSON file.
//!
//! These types map 1-to-1 onto the on-disk JSON structure and are only used
//! during parsing.  After resolution they are discarded in favour of the
//! in-memory types in [`super::types`].

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FileFormat {
    Json,
    Text,
}

impl Default for FileFormat {
    fn default() -> Self {
        FileFormat::Json
    }
}

#[derive(Debug, Deserialize)]
pub struct RawFileEntry {
    #[serde(default)]
    pub format: FileFormat,
    pub path: String,
    pub replacements: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct RawReplacementsFile {
    pub variables: HashMap<String, String>,
    pub files: Vec<RawFileEntry>,
}
