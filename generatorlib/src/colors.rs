/// Format a color string:
/// - If it looks like a CSS hex color (#RGB, #RGBA, #RRGGBB, #RRGGBBAA), normalize it.
/// - Strip FF opacity (i.e. #RRGGBBFF → #RRGGBB, #FA → #F with full opacity removed).
/// - Expand short 3-digit #RGB → #RRGGBB.
/// - Expand short 4-digit #RGBA → #RRGGBBAA.
/// - Uppercase all hex digits.
/// - Return None if the string does not look like a color.
pub fn format_color(value: &str) -> Option<String> {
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
}
