//! `QueryableCstNode` — a newtype around `CstNode` that implements the
//! `jsonpath_rust::query::queryable::Queryable` trait, allowing the
//! jsonpath-rust query engine to traverse the CST directly without needing
//! a parallel `serde_json::Value` representation.
//!
//! # Design notes
//!
//! * `CstNode` is backed by `Rc<RefCell<...>>`, so `Clone` is cheap (just an
//!   `Rc` clone) and the nodes remain live as long as the `CstRootNode` does.
//!
//! * `Queryable` requires `fn as_array(&self) -> Option<&Vec<Self>>` and a
//!   similar `as_object` return. Because `CstArray::elements()` /
//!   `CstObject::properties()` return freshly-allocated `Vec`s each time, we
//!   cache them in `OnceCell` fields so we can hand out references that live
//!   as long as `&self`.
//!
//! * `PartialEq` is implemented by comparing `Display` output (the raw text of
//!   the node, including surrounding quotes for strings). This is what the
//!   filter engine needs: when evaluating `?(@.appearance == "dark")` it
//!   converts the literal `"dark"` via `From<&str>` (which produces a
//!   `CstStringLit` that displays as `"dark"`) and then calls `PartialEq` on
//!   the current element — whose `Display` is also `"dark"`. Both sides match.
//!
//! * `as_str` returns `None`. The jsonpath-rust engine compares string values
//!   exclusively through `PartialEq` after converting literals via `From<&str>`,
//!   so returning `None` here is safe for all supported query patterns.

use std::cell::OnceCell;
use std::fmt;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstContainerNode, CstLeafNode, CstNode, CstRootNode};
use jsonpath_rust::JsonPath;
use jsonpath_rust::query::queryable::Queryable;

// ─── Newtype ──────────────────────────────────────────────────────────────────

#[derive(Clone, Debug)]
pub struct QueryableCstNode {
    node: CstNode,
    /// Lazily-populated cache for `as_array` — lets us return `&Vec<Self>`.
    array_children: OnceCell<Vec<QueryableCstNode>>,
    /// Lazily-populated cache for `as_object` / `get` — lets us return
    /// references into the owned key strings and child nodes.
    object_children: OnceCell<Vec<(String, QueryableCstNode)>>,
}

impl QueryableCstNode {
    /// Wrap a `CstNode` for JSONPath queries.
    pub fn new(node: CstNode) -> Self {
        Self {
            node,
            array_children: OnceCell::new(),
            object_children: OnceCell::new(),
        }
    }

    /// Borrow the inner `CstNode`.
    pub fn inner(&self) -> &CstNode {
        &self.node
    }

    /// If this node is an `ObjectProp`, resolve to the prop's value node;
    /// otherwise return the node itself.  Many `Queryable` methods need the
    /// *value* of a property rather than the property container.
    fn effective_node(&self) -> Option<CstNode> {
        match &self.node {
            CstNode::Container(CstContainerNode::ObjectProp(prop)) => prop.value(),
            other => Some(other.clone()),
        }
    }
}

// ─── Standard trait impls ─────────────────────────────────────────────────────

/// Equality by textual representation — the natural choice for JSON value
/// comparisons arising in JSONPath filter predicates.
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

/// Produces a detached `null` literal node — the identity element used by the
/// query engine when no meaningful value is available.
impl Default for QueryableCstNode {
    fn default() -> Self {
        let root = CstRootNode::parse("null", &ParseOptions::default()).unwrap();
        Self::new(root.value().unwrap())
    }
}

// ─── From<T> conversions required by Queryable ───────────────────────────────
//
// The jsonpath-rust filter engine constructs comparison values from literals
// in path expressions (e.g. the `"dark"` in `?(@.appearance == "dark")`).
// Each `From` impl parses a minimal JSON snippet to obtain a detached CstNode
// of the appropriate kind.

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
        let elements: Vec<String> = items.iter().map(|n| n.node.to_string()).collect();
        parse_single_value(&format!("[{}]", elements.join(",")))
    }
}

// ─── Queryable ────────────────────────────────────────────────────────────────

impl Queryable for QueryableCstNode {
    /// Look up an object property by key. Strips surrounding single or double
    /// quotes that jsonpath-rust may pass in for quoted key names.
    fn get(&self, key: &str) -> Option<&Self> {
        let key = key
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .or_else(|| key.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
            .unwrap_or(key);

        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Object(obj)) => {
                obj.get(key)?; // verify the key actually exists before touching the cache
                let children =
                    self.object_children
                        .get_or_init(|| build_object_children(&self.node));
                children.iter().find(|(k, _)| k == key).map(|(_, v)| v)
            }
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&Vec<Self>> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Array(_)) => Some(
                self.array_children
                    .get_or_init(|| build_array_children(&self.node)),
            ),
            _ => None,
        }
    }

    fn as_object(&self) -> Option<Vec<(&str, &Self)>> {
        let effective = self.effective_node()?;
        match effective {
            CstNode::Container(CstContainerNode::Object(_)) => {
                let children =
                    self.object_children
                        .get_or_init(|| build_object_children(&self.node));
                Some(children.iter().map(|(k, v)| (k.as_str(), v)).collect())
            }
            _ => None,
        }
    }

    /// Always returns `None`.
    ///
    /// The jsonpath-rust filter engine compares string values exclusively via
    /// `PartialEq` (after converting literals through `From<&str>`), so
    /// returning `None` here does not affect correctness of any supported query.
    fn as_str(&self) -> Option<&str> {
        None
    }

    fn as_i64(&self) -> Option<i64> {
        match self.effective_node()? {
            CstNode::Leaf(CstLeafNode::NumberLit(n)) => n.to_string().parse::<i64>().ok(),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self.effective_node()? {
            CstNode::Leaf(CstLeafNode::NumberLit(n)) => n.to_string().parse::<f64>().ok(),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self.effective_node()? {
            CstNode::Leaf(CstLeafNode::BooleanLit(b)) => Some(b.value()),
            _ => None,
        }
    }

    fn null() -> Self {
        Self::default()
    }
}

// `JsonPath` is not a blanket impl — it must be declared explicitly for every
// type that implements `Queryable`. All methods have default implementations.
impl JsonPath for QueryableCstNode {}

// ─── Child-cache builders ─────────────────────────────────────────────────────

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
        CstNode::Container(CstContainerNode::Array(arr)) => {
            arr.elements().into_iter().map(QueryableCstNode::new).collect()
        }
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

// ─── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_node(json: &str) -> QueryableCstNode {
        let root = CstRootNode::parse(json, &ParseOptions::default()).unwrap();
        QueryableCstNode::new(root.value().unwrap())
    }

    // ── Construction / inner access ──────────────────────────────────────────

    #[test]
    fn test_new_and_inner_roundtrip() {
        let node = parse_node("42");
        assert_eq!(node.inner().to_string(), "42");
    }

    // ── PartialEq ────────────────────────────────────────────────────────────

    #[test]
    fn test_partial_eq_same_value() {
        // From<&str> wraps in quotes: display is `"dark"`, same as the parsed node.
        let a = parse_node("\"dark\"");
        let b = QueryableCstNode::from("dark");
        assert_eq!(a, b);
    }

    #[test]
    fn test_partial_eq_different_value() {
        assert_ne!(parse_node("\"dark\""), parse_node("\"light\""));
    }

    // ── Default / null ───────────────────────────────────────────────────────

    #[test]
    fn test_null_default() {
        let null = QueryableCstNode::null();
        assert_eq!(null.inner().to_string(), "null");
    }

    // ── get ──────────────────────────────────────────────────────────────────

    #[test]
    fn test_get_existing_key() {
        let node = parse_node(r##"{"color": "#FF0000", "name": "red"}"##);
        let color = node.get("color").expect("should find 'color'");
        assert_eq!(color.inner().to_string(), "\"#FF0000\"");
    }

    #[test]
    fn test_get_missing_key_returns_none() {
        let node = parse_node(r#"{"a": 1}"#);
        assert!(node.get("b").is_none());
    }

    #[test]
    fn test_get_strips_single_quotes() {
        let node = parse_node(r#"{"key": "val"}"#);
        assert!(node.get("'key'").is_some());
    }

    #[test]
    fn test_get_strips_double_quotes() {
        let node = parse_node(r#"{"key": "val"}"#);
        assert!(node.get("\"key\"").is_some());
    }

    #[test]
    fn test_get_on_non_object_returns_none() {
        let node = parse_node(r#"["a", "b"]"#);
        assert!(node.get("0").is_none());
    }

    // ── as_array ─────────────────────────────────────────────────────────────

    #[test]
    fn test_as_array_returns_elements_in_order() {
        let node = parse_node(r#"["a", "b", "c"]"#);
        let arr = node.as_array().expect("should be array");
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0].inner().to_string(), "\"a\"");
        assert_eq!(arr[1].inner().to_string(), "\"b\"");
        assert_eq!(arr[2].inner().to_string(), "\"c\"");
    }

    #[test]
    fn test_as_array_on_object_is_none() {
        assert!(parse_node(r#"{"a": 1}"#).as_array().is_none());
    }

    #[test]
    fn test_as_array_on_scalar_is_none() {
        assert!(parse_node("42").as_array().is_none());
    }

    // ── as_object ────────────────────────────────────────────────────────────

    #[test]
    fn test_as_object_returns_key_value_pairs() {
        let node = parse_node(r#"{"x": 1, "y": 2}"#);
        let obj = node.as_object().expect("should be object");
        assert_eq!(obj.len(), 2);
        let keys: Vec<&str> = obj.iter().map(|(k, _)| *k).collect();
        assert!(keys.contains(&"x"));
        assert!(keys.contains(&"y"));
    }

    #[test]
    fn test_as_object_on_array_is_none() {
        assert!(parse_node(r#"[1, 2]"#).as_object().is_none());
    }

    // ── as_bool / as_i64 / as_f64 ────────────────────────────────────────────

    #[test]
    fn test_as_bool() {
        assert_eq!(parse_node("true").as_bool(), Some(true));
        assert_eq!(parse_node("false").as_bool(), Some(false));
        assert_eq!(parse_node("null").as_bool(), None);
        assert_eq!(parse_node("1").as_bool(), None);
    }

    #[test]
    fn test_as_i64() {
        assert_eq!(parse_node("42").as_i64(), Some(42));
        assert_eq!(parse_node("-7").as_i64(), Some(-7));
        assert_eq!(parse_node("\"hi\"").as_i64(), None);
        assert_eq!(parse_node("true").as_i64(), None);
    }

    #[test]
    fn test_as_f64() {
        let v = parse_node("3.14").as_f64().expect("should parse as f64");
        assert!((v - 3.14f64).abs() < 1e-9);
        assert!(parse_node("true").as_f64().is_none());
        assert!(parse_node("\"x\"").as_f64().is_none());
    }

    // ── as_str ───────────────────────────────────────────────────────────────

    #[test]
    fn test_as_str_returns_none() {
        // By design — see module-level doc comment.
        assert!(parse_node("\"hello\"").as_str().is_none());
    }

    // ── From<T> conversions ──────────────────────────────────────────────────

    #[test]
    fn test_from_str_wraps_in_quotes() {
        let node = QueryableCstNode::from("hello");
        assert_eq!(node.inner().to_string(), "\"hello\"");
    }

    #[test]
    fn test_from_str_escapes_quotes() {
        let node = QueryableCstNode::from("say \"hi\"");
        // The display should be a valid JSON string literal.
        assert!(node.inner().to_string().starts_with('"'));
        assert!(node.inner().to_string().ends_with('"'));
    }

    #[test]
    fn test_from_bool_true() {
        let node = QueryableCstNode::from(true);
        assert_eq!(node.inner().to_string(), "true");
    }

    #[test]
    fn test_from_bool_false() {
        let node = QueryableCstNode::from(false);
        assert_eq!(node.inner().to_string(), "false");
    }

    #[test]
    fn test_from_i64() {
        let node = QueryableCstNode::from(99i64);
        assert_eq!(node.inner().to_string(), "99");
    }

    #[test]
    fn test_from_f64() {
        let node = QueryableCstNode::from(1.5f64);
        assert_eq!(node.inner().to_string(), "1.5");
    }

    #[test]
    fn test_from_vec() {
        let items = vec![
            QueryableCstNode::from(1i64),
            QueryableCstNode::from(2i64),
        ];
        let node = QueryableCstNode::from(items);
        let text = node.inner().to_string();
        assert!(text.starts_with('[') && text.ends_with(']'));
        assert!(text.contains('1') && text.contains('2'));
    }

    // ── JsonPath query integration ────────────────────────────────────────────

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
        assert!(results[0].inner().to_string().contains("\"id\""));
    }

    #[test]
    fn test_jsonpath_filter_by_string_property() {
        let json = r##"{
            "themes": [
                {"appearance": "dark",  "style": {"fg": "#000"}},
                {"appearance": "light", "style": {"fg": "#FFF"}}
            ]
        }"##;
        let node = parse_node(json);
        let results = node
            .query(r##"$.themes[?(@.appearance == "dark")].style"##)
            .unwrap();
        assert_eq!(results.len(), 1, "only the dark theme's style should match");
        assert!(results[0].inner().to_string().contains("#000"));
    }

    #[test]
    fn test_jsonpath_no_match_returns_empty_vec() {
        let node = parse_node(r#"{"a": 1}"#);
        let results = node.query("$.b").unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn test_jsonpath_result_is_live_cst_node() {
        // Verify that the node returned by query() is the actual live CST node
        // (same Rc pointer) rather than a copy — mutations on it affect the tree.
        let root = CstRootNode::parse(
            r##"{"style": {"color": "#OLD"}}"##,
            &ParseOptions::default(),
        )
        .unwrap();
        let queryable = QueryableCstNode::new(root.value().unwrap());
        let results = queryable.query("$.style").unwrap();
        assert_eq!(results.len(), 1);

        // Mutate through the queried node.
        if let CstNode::Container(CstContainerNode::Object(obj)) = results[0].inner() {
            if let Some(prop) = obj.get("color") {
                prop.set_value(jsonc_parser::cst::CstInputValue::String("#NEW".into()));
            }
        }

        assert!(
            root.to_string().contains("\"#NEW\""),
            "mutation through queried node must be reflected in the root"
        );
    }
}