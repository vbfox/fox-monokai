//! Raw deserialization types for the replacements JSON file.

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum FileFormat {
    #[default]
    Json,
    Text,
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
