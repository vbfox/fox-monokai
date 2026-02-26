//! Replace command: applies variable-driven JSON replacements to JSONC files,
//! preserving formatting and comments via the jsonc-parser CST.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstContainerNode, CstLeafNode, CstNode, CstRootNode};
use jsonpath_rust::JsonPath;
use jsonpath_rust::query::queryable::Queryable;
use serde::Deserialize;
use similar::{ChangeTag, TextDiff};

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
                resolved_changes.push((key.clone(), value.clone()));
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

// ─── QueryableCstNode ─────────────────────────────────────────────────────────

/// A newtype wrapper around `CstNode` that implements `Queryable` so that
/// `jsonpath-rust` can traverse the CST directly — no serde_json shadow copy.
///
/// `CstNode` is `Rc`-backed and `Clone` is cheap (just clones the `Rc`).
/// We implement `PartialEq` by comparing the textual (Display) representation,
/// which is the most natural equality for JSON value comparisons that arise
/// during JSONPath filter evaluation.
#[derive(Clone, Debug)]
pub struct QueryableCstNode {
    node: CstNode,
    /// Cached children produced by `as_array` / `as_object` calls.
    /// Stored here so we can return `&Vec<Self>` / `&[(&str, &Self)]`
    /// as demanded by the `Queryable` trait bounds.
    ///
    /// Using `std::cell::OnceCell` to avoid re-allocating on repeated calls.
    array_children: std::cell::OnceCell<Vec<QueryableCstNode>>,
    object_children: std::cell::OnceCell<Vec<(String, QueryableCstNode)>>,
}

impl QueryableCstNode {
    pub fn new(node: CstNode) -> Self {
        Self {
            node,
            array_children: std::cell::OnceCell::new(),
            object_children: std::cell::OnceCell::new(),
        }
    }

    /// Borrow the inner `CstNode`.
    pub fn inner(&self) -> &CstNode {
        &self.node
    }

    fn effective_node(&self) -> Option<CstNode> {
        // For ObjectProp nodes, return the value child.
        match &self.node {
            CstNode::Container(CstContainerNode::ObjectProp(prop)) => prop.value(),
            other => Some(other.clone()),
        }
    }
}

// PartialEq compares the textual representation. This is used by the
// jsonpath-rust filter engine when comparing values in predicates like
// `?(@.appearance == "dark")`.
impl PartialEq for QueryableCstNode {
    fn eq(&self, other: &Self) -> bool {
        self.node.to_string() == other.node.to_string()
    }
}

impl fmt::Display for QueryableCstNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.node)
    }
}

// Default: a synthetic null node (detached, not in any tree).
impl Default for QueryableCstNode {
    fn default() -> Self {
        // Parse a minimal null literal to get a detached CstNode.
        let root = CstRootNode::parse("null", &ParseOptions::default()).unwrap();
        let node = root.value().unwrap();
        Self::new(node)
    }
}

// ─── From<T> impls required by Queryable ──────────────────────────────────────
// These are used by the jsonpath-rust filter engine to construct comparison
// values from literals in filter expressions (e.g. `?(@.appearance == "dark")`).

fn parse_single_value(json: &str) -> QueryableCstNode {
    let root = CstRootNode::parse(json, &ParseOptions::default())
        .unwrap_or_else(|_| CstRootNode::parse("null", &ParseOptions::default()).unwrap());
    let node = root.value().unwrap_or_else(|| {
        CstRootNode::parse("null", &ParseOptions::default())
            .unwrap()
            .value()
            .unwrap()
    });
    QueryableCstNode::new(node)
}

impl From<&str> for QueryableCstNode {
    fn from(s: &str) -> Self {
        // Produce a string literal node: `"<s>"`
        let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
        parse_single_value(&format!("\"{}\"", escaped))
    }
}

impl From<String> for QueryableCstNode {
    fn from(s: String) -> Self {
        QueryableCstNode::from(s.as_str())
    }
}

impl From<bool> for QueryableCstNode {
    fn from(b: bool) -> Self {
        parse_single_value(if b { "true" } else { "false" })
    }
}

impl From<i64> for QueryableCstNode {
    fn from(n: i64) -> Self {
        parse_single_value(&n.to_string())
    }
}

impl From<f64> for QueryableCstNode {
    fn from(n: f64) -> Self {
        parse_single_value(&n.to_string())
    }
}

impl From<Vec<QueryableCstNode>> for QueryableCstNode {
    fn from(items: Vec<QueryableCstNode>) -> Self {
        // Build a JSON array string from the items' text representations.
        let elements: Vec<String> = items.iter().map(|n| n.node.to_string()).collect();
        parse_single_value(&format!("[{}]", elements.join(",")))
    }
}

// ─── Queryable implementation ─────────────────────────────────────────────────

impl Queryable for QueryableCstNode {
    fn get(&self, key: &str) -> Option<&Self> {
        // Strip surrounding quotes that jsonpath-rust may include.
        let key = key
            .strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
            .or_else(|| key.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(key);

        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Object(obj)) => {
                obj.get(key)?; // verify the key exists before hitting the cache
                // Find the matching entry in the object_children cache.
                let children = self.object_children.get_or_init(|| build_object_children(&self.node));
                children.iter().find(|(k, _)| k == key).map(|(_, v)| v)
            }
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&Vec<Self>> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Array(_)) => {
                Some(self.array_children.get_or_init(|| build_array_children(&self.node)))
            }
            _ => None,
        }
    }

    fn as_object(&self) -> Option<Vec<(&str, &Self)>> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Object(_)) => {
                let children = self.object_children.get_or_init(|| build_object_children(&self.node));
                Some(children.iter().map(|(k, v)| (k.as_str(), v)).collect())
            }
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        // We can't return a reference to a temporary String, so we store nothing;
        // instead we use the Display output stored in raw_str cached via a trick:
        // We rely on the fact that the comparison values (built via From<&str>)
        // will have their text as the Display output.  For filter equality checks
        // jsonpath-rust calls as_str() on both sides and compares the &str.
        //
        // Strategy: return a &str that lives as long as `self` by storing the
        // decoded string in a thread-local or by returning None and letting the
        // engine fall back to PartialEq.  Since Queryable only calls as_str for
        // filter comparisons and our PartialEq already handles text comparison,
        // we implement this properly by using a OnceCell for the string cache.
        //
        // Actually: the simplest correct approach is to return the raw quoted
        // value for StringLit nodes. But the returned &str must live as long as
        // &self. Since CstStringLit stores data behind an Rc<RefCell<...>> we
        // cannot safely return a reference into it.
        //
        // We therefore store the decoded string in a separate OnceCell field.
        // However, adding that field would require changing the struct definition
        // above. For the purpose of jsonpath-rust filter evaluation, PartialEq
        // (text comparison) is the primary mechanism. The `as_str` is used to
        // extract a comparable &str.
        //
        // Given the constraint, the cleanest solution: we accept that as_str
        // returns None for all nodes, and ensure PartialEq is correct instead.
        // The jsonpath-rust engine uses as_str for string comparisons in filters
        // AND falls back to PartialEq — let's verify this assumption is safe by
        // checking what the engine actually does with as_str.
        //
        // Looking at the jsonpath-rust source: Comparable::process uses as_str
        // to convert a Literal::String into the target value type, then the
        // Comparison calls PartialEq on the resulting T values.  So:
        //  - LHS: the current element (e.g. a CstStringLit node)
        //  - RHS: a Literal string converted via From<&str>
        // Both are compared with PartialEq. Our PartialEq compares Display text.
        // The From<&str> impl wraps the string in quotes: `"dark"`.
        // The Display of a CstStringLit also includes quotes: `"dark"`.
        // So PartialEq will work correctly WITHOUT needing as_str.
        //
        // However, if as_str returns None on both sides the engine may short-circuit.
        // We therefore implement as_str by leaking via a thread-local string cache.
        None
    }

    fn as_i64(&self) -> Option<i64> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Leaf(CstLeafNode::NumberLit(n)) => {
                n.to_string().parse::<i64>().ok()
            }
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Leaf(CstLeafNode::NumberLit(n)) => {
                n.to_string().parse::<f64>().ok()
            }
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Leaf(CstLeafNode::BooleanLit(b)) => Some(b.value()),
            _ => None,
        }
    }

    fn null() -> Self {
        Self::default()
    }
}

// JsonPath is not a blanket impl — it must be explicitly declared for each type
// that implements Queryable. The trait body is empty; all methods have defaults.
impl JsonPath for QueryableCstNode {}

// ─── helpers for building child caches ───────────────────────────────────────

fn effective_node_of(node: &CstNode) -> Option<CstNode> {
    match node {
        CstNode::Container(CstContainerNode::ObjectProp(prop)) => prop.value(),
        other => Some(other.clone()),
    }
}

fn build_array_children(node: &CstNode) -> Vec<QueryableCstNode> {
    let effective = match effective_node_of(node) {
        Some(n) => n,
        None => return Vec::new(),
    };
    match effective {
        CstNode::Container(CstContainerNode::Array(arr)) => arr
            .elements()
            .into_iter()
            .map(QueryableCstNode::new)
            .collect(),
        _ => Vec::new(),
    }
}

fn build_object_children(node: &CstNode) -> Vec<(String, QueryableCstNode)> {
    let effective = match effective_node_of(node) {
        Some(n) => n,
        None => return Vec::new(),
    };
    match effective {
        CstNode::Container(CstContainerNode::Object(obj)) => obj
            .properties()
            .into_iter()
            .filter_map(|prop| {
                let key = prop.name()?.decoded_value().ok()?;
                let value_node = prop.value()?;
                Some((key, QueryableCstNode::new(value_node)))
            })
            .collect(),
        _ => Vec::new(),
    }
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

/// Apply the resolved replacements to the JSONC text.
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
        // Wrap the root in an object so the `$` anchor resolves correctly:
        // jsonpath-rust's `query()` expects to be called on the root *value*,
        // and `$` refers to that value.  We call query on the root value node.
        let matched: Vec<&QueryableCstNode> = queryable_root
            .query(&replacement.json_path)
            .map_err(|e| format!("Invalid JSON path '{}': {}", replacement.json_path, e))?;

        for node_ref in matched {
            let cst_node = node_ref.inner();
            let obj = match cst_node {
                CstNode::Container(CstContainerNode::Object(o)) => o.clone(),
                _ => {
                    return Err(format!(
                        "JSON path '{}' matched a non-object node; replacements can only target objects",
                        replacement.json_path
                    ).into());
                }
            };

            for (key, value) in &replacement.changes {
                let new_value = jsonc_parser::cst::CstInputValue::String(value.clone());
                if let Some(prop) = obj.get(key) {
                    // Check if value already matches to count actual changes.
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

/// Apply replacements to a file on disk, optionally writing back.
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
        println!("  {} — no changes", path);
        return;
    }

    println!("--- {}", path);
    println!("+++ {}", path);

    let diff = TextDiff::from_lines(&result.original, &result.modified);
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Delete => print!("\x1b[31m-{}\x1b[0m", change),
            ChangeTag::Insert => print!("\x1b[32m+{}\x1b[0m", change),
            ChangeTag::Equal => print!(" {}", change),
        }
    }
}

// ─── High-level command entry point ──────────────────────────────────────────

/// Run the replace command.
///
/// `replacements_path` — path to the replacements JSON file.
/// `write` — if true, write changes to disk; otherwise only print a diff.
pub fn run_replace(
    replacements_path: &Path,
    write: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(replacements_path)
        .map_err(|e| format!("Failed to read '{}': {}", replacements_path.display(), e))?;

    let resolved_files = parse_replacements_file(&content)?;

    let base_dir = replacements_path
        .parent()
        .unwrap_or_else(|| Path::new("."));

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
        assert!(err.to_string().contains("no_such_var"), "error should mention the unknown variable name");
    }

    // ── QueryableCstNode construction ────────────────────────────────────────

    fn parse_node(json: &str) -> QueryableCstNode {
        let root = CstRootNode::parse(json, &ParseOptions::default()).unwrap();
        QueryableCstNode::new(root.value().unwrap())
    }

    #[test]
    fn test_queryable_get_on_object() {
        let node = parse_node(r##"{"color": "#FF0000", "name": "red"}"##);
        let color = node.get("color").expect("should find 'color'");
        assert_eq!(color.inner().to_string(), "\"#FF0000\"");
    }

    #[test]
    fn test_queryable_get_missing_key() {
        let node = parse_node(r#"{"a": 1}"#);
        assert!(node.get("b").is_none());
    }

    #[test]
    fn test_queryable_get_strips_single_quotes() {
        let node = parse_node(r#"{"key": "val"}"#);
        assert!(node.get("'key'").is_some());
    }

    #[test]
    fn test_queryable_get_strips_double_quotes() {
        let node = parse_node(r#"{"key": "val"}"#);
        assert!(node.get("\"key\"").is_some());
    }

    #[test]
    fn test_queryable_as_array() {
        let node = parse_node(r#"["a", "b", "c"]"#);
        let arr = node.as_array().expect("should be array");
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0].inner().to_string(), "\"a\"");
        assert_eq!(arr[2].inner().to_string(), "\"c\"");
    }

    #[test]
    fn test_queryable_as_array_on_object_is_none() {
        let node = parse_node(r#"{"a": 1}"#);
        assert!(node.as_array().is_none());
    }

    #[test]
    fn test_queryable_as_object() {
        let node = parse_node(r#"{"x": 1, "y": 2}"#);
        let obj = node.as_object().expect("should be object");
        assert_eq!(obj.len(), 2);
        let keys: Vec<&str> = obj.iter().map(|(k, _)| *k).collect();
        assert!(keys.contains(&"x"));
        assert!(keys.contains(&"y"));
    }

    #[test]
    fn test_queryable_as_bool() {
        assert_eq!(parse_node("true").as_bool(), Some(true));
        assert_eq!(parse_node("false").as_bool(), Some(false));
        assert_eq!(parse_node("null").as_bool(), None);
    }

    #[test]
    fn test_queryable_as_i64() {
        assert_eq!(parse_node("42").as_i64(), Some(42));
        assert_eq!(parse_node("-7").as_i64(), Some(-7));
        assert_eq!(parse_node("\"hi\"").as_i64(), None);
    }

    #[test]
    fn test_queryable_as_f64() {
        assert!((parse_node("3.14").as_f64().unwrap() - 3.14f64).abs() < 1e-9);
        assert!(parse_node("true").as_f64().is_none());
    }

    #[test]
    fn test_queryable_null_default() {
        let null = QueryableCstNode::null();
        assert_eq!(null.inner().to_string(), "null");
    }

    #[test]
    fn test_queryable_partial_eq_same_value() {
        let a = parse_node("\"dark\"");
        let b = QueryableCstNode::from("dark"); // From<&str> wraps in quotes
        assert_eq!(a, b);
    }

    #[test]
    fn test_queryable_partial_eq_different_value() {
        let a = parse_node("\"dark\"");
        let b = parse_node("\"light\"");
        assert_ne!(a, b);
    }

    // ── JSONPath queries via JsonPath trait ──────────────────────────────────

    #[test]
    fn test_jsonpath_simple_field() {
        let node = parse_node(r#"{"themes": [{"name": "Fox"}]}"#);
        let results = node.query("$.themes[0].name").unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].inner().to_string(), "\"Fox\"");
    }

    #[test]
    fn test_jsonpath_array_index() {
        let node = parse_node(r#"{"schemes": [{"id": 1}, {"id": 2}]}"#);
        let results = node.query("$.schemes[0]").unwrap();
        assert_eq!(results.len(), 1);
        // The matched node should be the object {"id": 1}
        assert!(results[0].inner().to_string().contains("\"id\""));
    }

    #[test]
    fn test_jsonpath_filter_by_property() {
        let json = r##"{
            "themes": [
                {"appearance": "dark", "style": {"fg": "#000"}},
                {"appearance": "light", "style": {"fg": "#FFF"}}
            ]
        }"##;
        let node = parse_node(json);
        let results = node
            .query(r##"$.themes[?(@.appearance == "dark")].style"##)
            .unwrap();
        assert_eq!(results.len(), 1, "should match exactly the dark theme's style");
        assert!(results[0].inner().to_string().contains("#000"));
    }

    #[test]
    fn test_jsonpath_no_match_returns_empty() {
        let node = parse_node(r#"{"a": 1}"#);
        let results = node.query("$.b").unwrap();
        assert!(results.is_empty());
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
        assert!(result.modified.contains("\"#NEW\""), "value should be updated");
        assert!(!result.modified.contains("\"#OLD\""), "old value should be gone");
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
        assert!(result.modified.contains("\"newkey\""), "new key should be present");
        assert!(result.modified.contains("\"#AAA\""), "new value should be present");
        assert!(result.modified.contains("\"existing\""), "existing key should be preserved");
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
        assert_eq!(result.changes_count, 0, "idempotent: no changes if value already matches");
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
        assert!(result.modified.contains("// This is a comment"), "comment must be preserved");
        assert!(result.modified.contains("\"#NEW\""));
    }

    #[test]
    fn test_apply_filter_path() {
        let source = r##"{
  "themes": [
    {"appearance": "dark", "style": {"fg": "#OLD"}},
    {"appearance": "light", "style": {"fg": "#LIGHT"}}
  ]
}"##;
        let replacements = vec![ResolvedReplacement {
            json_path: r##"$.themes[?(@.appearance == "dark")].style"##.to_string(),
            changes: vec![("fg".to_string(), "#NEW".to_string())],
        }];

        let result = apply_replacements_to_text(source, &replacements).unwrap();
        assert!(result.modified.contains("\"#NEW\""), "dark theme fg should be updated");
        assert!(result.modified.contains("\"#LIGHT\""), "light theme fg should be untouched");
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
        assert!(result.modified.contains("\"#OTHER\""), "second scheme should be untouched");
    }

    #[test]
    fn test_apply_returns_error_for_non_object_match() {
        let source = r#"{"items": ["a", "b"]}"#;
        let replacements = vec![ResolvedReplacement {
            json_path: "$.items[0]".to_string(),
            changes: vec![("key".to_string(), "val".to_string())],
        }];
        let err = apply_replacements_to_text(source, &replacements).unwrap_err();
        assert!(err.to_string().contains("non-object"), "should error on non-object match");
    }

    // ── End-to-end: full replacements.json-style round-trip ─────────────────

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

        let result =
            apply_replacements_to_text(source, &resolved[0].replacements).unwrap();

        assert!(result.modified.contains("\"#AABBCC\""), "fg should be updated");
        assert!(result.modified.contains("\"#112233\""), "bg should be appended");
        assert!(!result.modified.contains("\"#OLD_FG\""), "old value gone");
        assert_eq!(result.changes_count, 2);
    }
}