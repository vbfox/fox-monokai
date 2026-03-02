//! Integration tests for the `replace` command.
//!
//! These tests exercise the full pipeline:
//!   1. Deserialise a replacements fixture JSON file into a `RawReplacementsFile`
//!   2. Parse it into the in-memory representation
//!   3. Apply the resolved replacements to the target file
//!   4. Compare the output byte-for-byte with the expected fixture
//!   5. Verify idempotency (applying again produces no further changes)

use std::path::PathBuf;

use generatorlib::replacement::{
    FileReplacementKind, RawReplacementsFile, apply_replacements_to_text,
    apply_text_replacements_to_text, parse_replacements_file,
};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixtures_dir().join(name))
        .unwrap_or_else(|e| panic!("Failed to read fixture '{}': {}", name, e))
}

fn load_fixture(name: &str) -> RawReplacementsFile {
    let content = read_fixture(name);
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("Failed to deserialise fixture '{}': {}", name, e))
}

// ── JSON format integration tests ─────────────────────────────────────────────

#[test]
fn test_integration_apply_matches_expected() {
    let raw = load_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");
    let expected = read_fixture("target_test_expected.jsonc");

    let parsed = parse_replacements_file(&raw)
        .expect("replacements_test.json should parse without error");

    assert_eq!(parsed.len(), 1, "fixture has exactly one file entry");

    let json_replacements = match &parsed[0].kind {
        FileReplacementKind::Json(r) => r,
        FileReplacementKind::Text(_) => panic!("expected json kind for json fixture"),
    };

    let result = apply_replacements_to_text(&source, json_replacements)
        .expect("apply_replacements_to_text should succeed");

    assert!(
        result.has_changes(),
        "expected some changes to be applied (the source has intentionally wrong/missing values)"
    );
    assert_eq!(
        result.modified, expected,
        "modified output does not match expected fixture.\n\
         If the expected output changed intentionally, regenerate target_test_expected.jsonc."
    );
}

#[test]
fn test_integration_idempotent() {
    let raw = load_fixture("replacements_test.json");
    let expected = read_fixture("target_test_expected.jsonc");

    let parsed = parse_replacements_file(&raw)
        .expect("replacements_test.json should parse without error");

    let json_replacements = match &parsed[0].kind {
        FileReplacementKind::Json(r) => r,
        FileReplacementKind::Text(_) => panic!("expected json kind"),
    };

    // Apply to the already-correct expected output: nothing should change.
    let result = apply_replacements_to_text(&expected, json_replacements)
        .expect("second apply should succeed");

    assert_eq!(
        result.changes_count, 0,
        "applying replacements to an already-correct file should make zero changes"
    );
    assert_eq!(
        result.original, result.modified,
        "idempotent: output should equal input when already up to date"
    );
}

#[test]
fn test_integration_light_theme_untouched() {
    let raw = load_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_test.json should parse");

    let json_replacements = match &parsed[0].kind {
        FileReplacementKind::Json(r) => r,
        FileReplacementKind::Text(_) => panic!("expected json kind"),
    };

    let result =
        apply_replacements_to_text(&source, json_replacements).expect("apply should succeed");

    assert!(
        result.modified.contains(r#""appearance": "light""#),
        "light theme entry must still be present"
    );
    assert!(
        result.modified.contains(r##""foreground": "#FFFFFF""##),
        "light theme foreground must remain #FFFFFF"
    );
    assert!(
        result.modified.contains(r##""background": "#FFFFFF""##),
        "light theme background must remain #FFFFFF"
    );
}

#[test]
fn test_integration_second_scheme_untouched() {
    let raw = load_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_test.json should parse");

    let json_replacements = match &parsed[0].kind {
        FileReplacementKind::Json(r) => r,
        FileReplacementKind::Text(_) => panic!("expected json kind"),
    };

    let result =
        apply_replacements_to_text(&source, json_replacements).expect("apply should succeed");

    assert!(
        result.modified.contains(r#""name": "Other""#),
        "second scheme must still be present"
    );
    assert!(
        result.modified.contains(r##""red": "#FF0000""##),
        "second scheme's red (#FF0000) must be untouched"
    );
    assert!(
        result.modified.contains(r##""red": "#E06C75""##),
        "first scheme's red must be updated to #E06C75"
    );
}

#[test]
fn test_integration_comments_preserved() {
    let raw = load_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_test.json should parse");

    let json_replacements = match &parsed[0].kind {
        FileReplacementKind::Json(r) => r,
        FileReplacementKind::Text(_) => panic!("expected json kind"),
    };

    let result =
        apply_replacements_to_text(&source, json_replacements).expect("apply should succeed");

    assert!(
        result.modified.contains("// Fox Monokai test theme file"),
        "top-level comment must be preserved"
    );
    assert!(
        result.modified.contains("// Dark variant"),
        "dark variant comment must be preserved"
    );
    assert!(
        result.modified.contains("// foreground is intentionally wrong"),
        "inline comment above foreground must be preserved"
    );
    assert!(
        result.modified.contains("// accent_color is intentionally missing"),
        "comment above the appended key must be preserved"
    );
    assert!(
        result.modified.contains("// Light variant"),
        "light variant comment must be preserved"
    );
    assert!(
        result.modified.contains("// Terminal color scheme"),
        "terminal color scheme comment must be preserved"
    );
}

#[test]
fn test_integration_json_fixture_produces_json_kind() {
    let raw = load_fixture("replacements_test.json");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_test.json should parse");

    assert_eq!(parsed.len(), 1);
    match &parsed[0].kind {
        FileReplacementKind::Json(_) => {}
        FileReplacementKind::Text(_) => panic!("expected json kind for json fixture"),
    }
}

// ── Text format integration tests ─────────────────────────────────────────────

#[test]
fn test_text_integration_apply_matches_expected() {
    let raw = load_fixture("replacements_text_test.json");
    let source = read_fixture("target_text_test.txt");
    let expected = read_fixture("target_text_test_expected.txt");

    let parsed = parse_replacements_file(&raw)
        .expect("replacements_text_test.json should parse without error");

    assert_eq!(parsed.len(), 1, "fixture has exactly one file entry");

    let text_replacements = match &parsed[0].kind {
        FileReplacementKind::Text(r) => r,
        FileReplacementKind::Json(_) => panic!("expected text replacements, got json"),
    };

    let result = apply_text_replacements_to_text(&source, text_replacements)
        .expect("apply_text_replacements_to_text should succeed");

    assert!(
        result.has_changes(),
        "expected some changes (source has intentionally wrong values)"
    );
    assert_eq!(
        result.modified, expected,
        "modified output does not match expected fixture.\n\
         If the expected output changed intentionally, regenerate target_text_test_expected.txt."
    );
}

#[test]
fn test_text_integration_idempotent() {
    let raw = load_fixture("replacements_text_test.json");
    let expected = read_fixture("target_text_test_expected.txt");

    let parsed = parse_replacements_file(&raw)
        .expect("replacements_text_test.json should parse without error");

    let text_replacements = match &parsed[0].kind {
        FileReplacementKind::Text(r) => r,
        FileReplacementKind::Json(_) => panic!("expected text replacements, got json"),
    };

    let result = apply_text_replacements_to_text(&expected, text_replacements)
        .expect("second apply should succeed");

    assert_eq!(
        result.changes_count, 0,
        "applying replacements to an already-correct file should make zero changes"
    );
    assert_eq!(
        result.original, result.modified,
        "idempotent: output should equal input when already up to date"
    );
}

#[test]
fn test_text_integration_unmatched_lines_untouched() {
    let raw = load_fixture("replacements_text_test.json");
    let source = read_fixture("target_text_test.txt");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_text_test.json should parse");

    let text_replacements = match &parsed[0].kind {
        FileReplacementKind::Text(r) => r,
        FileReplacementKind::Json(_) => panic!("expected text replacements, got json"),
    };

    let result =
        apply_text_replacements_to_text(&source, text_replacements).expect("apply should succeed");

    assert!(
        result.modified.contains("# Fox Monokai ghostty test config"),
        "comment line must be preserved"
    );
    assert!(
        result.modified.contains("cursor-color = #000000"),
        "cursor-color line (no matching regex) must be untouched"
    );
    assert!(
        result.modified.contains("# palette entries"),
        "palette comment must be preserved"
    );
    assert!(
        result.modified.contains("palette = 0=#000000"),
        "palette lines (no matching regex) must be untouched"
    );
}

#[test]
fn test_text_integration_fixture_produces_text_kind() {
    let raw = load_fixture("replacements_text_test.json");

    let parsed =
        parse_replacements_file(&raw).expect("replacements_text_test.json should parse");

    assert_eq!(parsed.len(), 1);
    match &parsed[0].kind {
        FileReplacementKind::Text(_) => {}
        FileReplacementKind::Json(_) => panic!("expected text kind for text fixture"),
    }
}