use std::path::Path;

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstLeafNode, CstNode, CstRootNode};

use crate::colors::format_color;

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

fn format_colors_in_jsonc(root: &CstRootNode) -> usize {
    let mut string_lits = Vec::new();
    if let Some(root_value) = root.value() {
        collect_string_lits(&root_value, &mut string_lits);
    }

    let mut count = 0usize;
    for string_lit in string_lits {
        let raw = string_lit.decoded_value().unwrap_or_default();
        if let Some(formatted) = format_color(&raw)
            && formatted != raw
        {
            string_lit.set_raw_value(format!("\"{}\"", formatted));
            count += 1;
        }
    }
    count
}

/// Format all color strings in a JSONC file
///
/// Returns the number of color values that were reformatted.
pub fn format_colors_in_jsonc_file(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_colors_in_jsonc() {
        let json =
            r##"{"color": "#aabbccff", "other": "hello", "alpha": "#11223344", "short": "#abc"}"##;
        let root = CstRootNode::parse(json, &ParseOptions::default()).unwrap();

        let count = format_colors_in_jsonc(&root);

        let result = root.to_string();
        assert_eq!(count, 2);
        assert!(
            result.contains("\"#AABBCC\""),
            "FF alpha not stripped / not uppercased"
        );
        assert!(
            result.contains("\"#11223344\""),
            "non-FF alpha was incorrectly modified"
        );
        assert!(
            result.contains("\"hello\""),
            "non-color string was modified"
        );
    }
}
