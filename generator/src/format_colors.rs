use std::path::Path;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstLeafNode, CstNode, CstRootNode};

/// Format a color string:
/// - If it looks like a CSS hex color (#RGB, #RGBA, #RRGGBB, #RRGGBBAA), normalize it.
/// - Strip FF opacity (i.e. #RRGGBBFF → #RRGGBB, #FA → #F with full opacity removed).
/// - Expand short 3-digit #RGB → #RRGGBB.
/// - Expand short 4-digit #RGBA → #RRGGBBAA.
/// - Uppercase all hex digits.
/// - Return None if the string does not look like a color.
fn format_color(value: &str) -> Option<String> {
    let hex = value.strip_prefix('#')?;

    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }

    let (r, g, b, a): (String, String, String, Option<String>) = match hex.len() {
        // #RGB
        3 => {
            let chars: Vec<char> = hex.chars().collect();
            (
                format!("{0}{0}", chars[0]),
                format!("{0}{0}", chars[1]),
                format!("{0}{0}", chars[2]),
                None,
            )
        }
        // #RGBA
        4 => {
            let chars: Vec<char> = hex.chars().collect();
            (
                format!("{0}{0}", chars[0]),
                format!("{0}{0}", chars[1]),
                format!("{0}{0}", chars[2]),
                Some(format!("{0}{0}", chars[3])),
            )
        }
        // #RRGGBB
        6 => (
            hex[0..2].to_string(),
            hex[2..4].to_string(),
            hex[4..6].to_string(),
            None,
        ),
        // #RRGGBBAA
        8 => (
            hex[0..2].to_string(),
            hex[2..4].to_string(),
            hex[4..6].to_string(),
            Some(hex[6..8].to_string()),
        ),
        _ => return None,
    };

    // Uppercase
    let r = r.to_uppercase();
    let g = g.to_uppercase();
    let b = b.to_uppercase();
    let a = a.map(|s| s.to_uppercase());

    // Strip FF opacity
    let result = match a {
        Some(ref alpha) if alpha == "FF" => format!("#{}{}{}", r, g, b),
        Some(alpha) => format!("#{}{}{}{}", r, g, b, alpha),
        None => format!("#{}{}{}", r, g, b),
    };

    Some(result)
}

/// Walk all nodes in the CST tree depth-first and collect all string literals.
fn collect_string_lits(node: &CstNode, out: &mut Vec<jsonc_parser::cst::CstStringLit>) {
    match node {
        CstNode::Leaf(CstLeafNode::StringLit(s)) => {
            out.push(s.clone());
        }
        CstNode::Container(_) => {
            for child in node.children() {
                collect_string_lits(&child, out);
            }
        }
        CstNode::Leaf(_) => {}
    }
}

/// Format all color strings in a JSONC file, writing the result to a new file.
///
/// - `input_path`: path to the source `.json` / `.jsonc` file.
/// - `output_path`: path where the formatted file will be written.
///
/// Returns the number of color values that were reformatted.
pub fn format_colors_in_file(
    input_path: &Path,
    output_path: &Path,
) -> Result<usize, Box<dyn std::error::Error>> {
    let source = std::fs::read_to_string(input_path)?;

    let root = CstRootNode::parse(&source, &ParseOptions::default())
        .map_err(|e| format!("Failed to parse {}: {}", input_path.display(), e))?;

    let count = format_colors_in_jsonc(&root);

    std::fs::write(output_path, root.to_string())?;
    Ok(count)
}

fn format_colors_in_jsonc(root: &CstRootNode) -> usize {
    // Collect all string literals first so we don't mutate while iterating.
    let mut string_lits = Vec::new();
    if let Some(root_value) = root.value() {
        collect_string_lits(&root_value, &mut string_lits);
    }

    let mut count = 0usize;
    for string_lit in string_lits {
        let raw = string_lit.decoded_value().unwrap_or_default();
        if let Some(formatted) = format_color(&raw) {
            if formatted != raw {
                // Re-encode as a quoted JSON string (no special chars in hex colors).
                string_lit.set_raw_value(format!("\"{}\"", formatted));
                count += 1;
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_color_uppercase() {
        assert_eq!(format_color("#AaBBcC"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#aabbcc"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#AABBCC"), Some("#AABBCC".to_string()));
    }

    #[test]
    fn test_format_color_alpha() {
        assert_eq!(format_color("#AABBCCFF"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#aabbccff"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#AABBCC80"), Some("#AABBCC80".to_string()));
        assert_eq!(format_color("#aabbcc14"), Some("#AABBCC14".to_string()));
    }

    #[test]
    fn test_format_color_expand_short() {
        assert_eq!(format_color("#abc"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#ABC"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#fff"), Some("#FFFFFF".to_string()));
        assert_eq!(format_color("#abcf"), Some("#AABBCC".to_string()));
        assert_eq!(format_color("#abc8"), Some("#AABBCC88".to_string()));
    }

    #[test]
    fn test_format_color_not_a_color() {
        assert_eq!(format_color("hello"), None);
        assert_eq!(format_color("#gghhii"), None);
        assert_eq!(format_color("#12345"), None); // 5 digits — invalid
        assert_eq!(format_color(""), None);
    }

    #[test]
    fn test_format_colors_in_memory() {
        // "#aabbccff"  → "#AABBCC"    (FF alpha stripped, uppercased)      → changed
        // "hello"      → not a color                                        → unchanged
        // "#11223344"  → "#11223344"  already uppercase, alpha 44 ≠ FF     → unchanged
        // "#abc"       → "#AABBCC"    short-form expanded, uppercased       → changed
        let json = r##"{"color": "#aabbccff", "other": "hello", "alpha": "#11223344", "short": "#abc"}"##;
        let root = CstRootNode::parse(json, &ParseOptions::default()).unwrap();

        let mut string_lits = Vec::new();
        if let Some(root_value) = root.value() {
            collect_string_lits(&root_value, &mut string_lits);
        }

        let mut count = 0;
        for string_lit in string_lits {
            let raw = string_lit.decoded_value().unwrap_or_default();
            if let Some(formatted) = format_color(&raw) {
                if formatted != raw {
                    string_lit.set_raw_value(format!("\"{}\"", formatted));
                    count += 1;
                }
            }
        }

        let result = root.to_string();
        assert_eq!(count, 2);
        assert!(result.contains("\"#AABBCC\""), "FF alpha not stripped / not uppercased");
        assert!(result.contains("\"#11223344\""), "non-FF alpha was incorrectly modified");
        assert!(result.contains("\"hello\""), "non-color string was modified");
    }
}
