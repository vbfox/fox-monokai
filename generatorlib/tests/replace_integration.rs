//! Integration tests for the `replace` command.
//!
//! These tests exercise the full pipeline:
//!   1. Deserialise a replacements fixture JSON file into a `RawReplacementsFile`
//!   2. Parse it into the in-memory representation
//!   3. Apply the resolved replacements to the target file
//!   4. Compare the output with the insta snapshot
//!   5. Verify idempotency (applying again produces no further changes)
//!
//! Fixture layout (one folder per test group):
//!   tests/fixtures/json_replace/
//!     replacements.json   – replacement rules
//!     source.jsonc        – file to transform
//!   tests/fixtures/text_replace/
//!     replacements.json   – replacement rules
//!     source.txt          – file to transform
//!
//! Snapshots are stored alongside the fixtures in each test folder and managed
//! by `insta`. To update them after an intentional change run:
//!   cargo insta review

use std::path::PathBuf;

use generatorlib::replacement::{RawReplacementsFile, apply_replacements, parse_replacements_file};

// ── Helpers ───────────────────────────────────────────────────────────────────

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn read_fixture(folder: &str, name: &str) -> String {
    let path = fixtures_dir().join(folder).join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Failed to read fixture '{}/{}': {}", folder, name, e))
}

fn load_replacements(folder: &str) -> RawReplacementsFile {
    let content = read_fixture(folder, "replacements.json");
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("Failed to deserialise '{}/replacements.json': {}", folder, e))
}

macro_rules! snap {
    ($folder:expr, $name:expr, $value:expr) => {
        insta::with_settings!({
            snapshot_path => fixtures_dir().join($folder),
        }, {
            insta::assert_snapshot!($name, $value);
        });
    };
}

// ── JSON format integration tests ─────────────────────────────────────────────

#[test]
fn json_apply_matches_expected() {
    let raw = load_replacements("json_replace");
    let source = read_fixture("json_replace", "source.jsonc");

    let parsed = parse_replacements_file(&raw)
        .expect("json_replace/replacements.json should parse without error");

    let result = apply_replacements(&source, &parsed[0].kind)
        .expect("apply_replacements should succeed");

    snap!("json_replace", "expected", result.modified);
}

#[test]
fn json_idempotent() {
    let raw = load_replacements("json_replace");
    let source = read_fixture("json_replace", "source.jsonc");

    let parsed = parse_replacements_file(&raw)
        .expect("json_replace/replacements.json should parse without error");

    let first = apply_replacements(&source, &parsed[0].kind)
        .expect("first apply should succeed");
    let second = apply_replacements(&first.modified, &parsed[0].kind)
        .expect("second apply should succeed");

    // The idempotent snapshot must equal the first-pass snapshot.
    snap!("json_replace", "expected_idempotent", second.modified);
}

// ── Text format integration tests ─────────────────────────────────────────────

#[test]
fn text_apply_matches_expected() {
    let raw = load_replacements("text_replace");
    let source = read_fixture("text_replace", "source.txt");

    let parsed = parse_replacements_file(&raw)
        .expect("text_replace/replacements.json should parse without error");

    let result = apply_replacements(&source, &parsed[0].kind)
        .expect("apply_replacements should succeed");

    snap!("text_replace", "expected", result.modified);
}

#[test]
fn text_idempotent() {
    let raw = load_replacements("text_replace");
    let source = read_fixture("text_replace", "source.txt");

    let parsed = parse_replacements_file(&raw)
        .expect("text_replace/replacements.json should parse without error");

    let first = apply_replacements(&source, &parsed[0].kind)
        .expect("first apply should succeed");
    let second = apply_replacements(&first.modified, &parsed[0].kind)
        .expect("second apply should succeed");

    // The idempotent snapshot must equal the first-pass snapshot.
    snap!("text_replace", "expected_idempotent", second.modified);
}