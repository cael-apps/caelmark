pub use cael_core::fonts::{list_system_fonts, parse_fc_list_output, SystemFonts};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_list_system_fonts_returns_installed_fonts() {
        let fonts = list_system_fonts();
        assert!(!fonts.all.is_empty(), "expected installed system fonts");
        assert!(
            !fonts.monospace.is_empty(),
            "expected installed monospace fonts"
        );
        for w in fonts.all.windows(2) {
            assert!(
                w[0].to_ascii_lowercase() < w[1].to_ascii_lowercase()
                    || (w[0].eq_ignore_ascii_case(&w[1]) && w[0] < w[1]),
                "not strictly sorted/deduped: {:?} vs {:?}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn test_parse_fc_list_output_dedupes_sorts_and_detects_monospace() {
        let sample = "\
Noto Sans,Noto Sans Regular:
DejaVu Sans Mono:spacing=100
liberation sans:
Liberation Mono:spacing=110
DejaVu Sans Mono:
.Hidden System Font:
JetBrains Mono NL:spacing=100
";
        let parsed = parse_fc_list_output(sample);
        assert_eq!(
            parsed.all,
            vec![
                "DejaVu Sans Mono",
                "JetBrains Mono NL",
                "Liberation Mono",
                "liberation sans",
                "Noto Sans",
                "Noto Sans Regular",
            ]
        );
        assert_eq!(
            parsed.monospace,
            vec!["DejaVu Sans Mono", "JetBrains Mono NL", "Liberation Mono"]
        );
    }
}
