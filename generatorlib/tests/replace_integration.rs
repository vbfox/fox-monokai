//! Integration tests for the `replace` command.
//!
//! These tests exercise the full pipeline:
//!   1. Parse a `replacements_test.json` fixture file
//!   2. Apply the resolved replacements to `target_test.jsonc`
//!   3. Compare the output byte-for-byte with `target_test_expected.jsonc`
//!   4. Verify idempotency (applying again produces no further changes)

use std::path::PathBuf;

use generatorlib::replace::{apply_replacements_to_text, parse_replacements_file};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixtures_dir().join(name))
        .unwrap_or_else(|e| panic!("Failed to read fixture '{}': {}", name, e))
}

#[test]
fn test_integration_apply_matches_expected() {
    let replacements_json = read_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");
    let expected = read_fixture("target_test_expected.jsonc");

    let resolved_files = parse_replacements_file(&replacements_json)
        .expect("replacements_test.json should parse without error");

    assert_eq!(
        resolved_files.len(),
        1,
        "fixture has exactly one file entry"
    );

    let result = apply_replacements_to_text(&source, &resolved_files[0].replacements)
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
    let replacements_json = read_fixture("replacements_test.json");
    let expected = read_fixture("target_test_expected.jsonc");

    let resolved_files = parse_replacements_file(&replacements_json)
        .expect("replacements_test.json should parse without error");

    // Apply to the already-correct expected output: nothing should change.
    let result = apply_replacements_to_text(&expected, &resolved_files[0].replacements)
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
    let replacements_json = read_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let resolved_files =
        parse_replacements_file(&replacements_json).expect("replacements_test.json should parse");

    let result = apply_replacements_to_text(&source, &resolved_files[0].replacements)
        .expect("apply should succeed");

    // The light theme values must be preserved exactly as-is.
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
    let replacements_json = read_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let resolved_files =
        parse_replacements_file(&replacements_json).expect("replacements_test.json should parse");

    let result = apply_replacements_to_text(&source, &resolved_files[0].replacements)
        .expect("apply should succeed");

    // The second scheme (index 1) must not be touched.
    assert!(
        result.modified.contains(r#""name": "Other""#),
        "second scheme must still be present"
    );
    // The second scheme has red = #FF0000 — it must remain unchanged.
    // We verify by checking the full output still contains both the first
    // (updated) and second (unchanged) red values.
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
    let replacements_json = read_fixture("replacements_test.json");
    let source = read_fixture("target_test.jsonc");

    let resolved_files =
        parse_replacements_file(&replacements_json).expect("replacements_test.json should parse");

    let result = apply_replacements_to_text(&source, &resolved_files[0].replacements)
        .expect("apply should succeed");

    // Spot-check that comments from the original source survive in the output.
    assert!(
        result.modified.contains("// Fox Monokai test theme file"),
        "top-level comment must be preserved"
    );
    assert!(
        result.modified.contains("// Dark variant"),
        "dark variant comment must be preserved"
    );
    assert!(
        result
            .modified
            .contains("// foreground is intentionally wrong"),
        "inline comment above foreground must be preserved"
    );
    assert!(
        result
            .modified
            .contains("// accent_color is intentionally missing"),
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
