use flate2::read::GzDecoder;
use std::borrow::Cow;
use std::io::Read;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Asset {
    pub bytes: Cow<'static, [u8]>,
    pub mime: &'static str,
}

static VIEWER_CSS: &[u8] = include_bytes!("../assets/viewer.css");
static VIEWER_JS: &[u8] = include_bytes!("../assets/viewer.js");
static ICON_128_PNG: &[u8] = include_bytes!("../assets/icon-128.png");
static KATEX_CSS: &[u8] = include_bytes!("../assets/vendor/katex/katex.min.css");
static KATEX_JS_GZ: &[u8] = include_bytes!("../assets/vendor/katex/katex.min.js.gz");
static MERMAID_JS_GZ: &[u8] = include_bytes!("../assets/vendor/mermaid/mermaid.min.js.gz");

fn gunzip_cached(cell: &'static OnceLock<Vec<u8>>, gz: &'static [u8]) -> &'static [u8] {
    cell.get_or_init(|| {
        let mut decoder = GzDecoder::new(gz);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .expect("embedded gzip asset must decompress");
        out
    })
    .as_slice()
}

fn katex_font(name: &str) -> Option<&'static [u8]> {
    match name {
        "KaTeX_AMS-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_AMS-Regular.woff2"
        )),
        "KaTeX_Caligraphic-Bold.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Caligraphic-Bold.woff2"
        )),
        "KaTeX_Caligraphic-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Caligraphic-Regular.woff2"
        )),
        "KaTeX_Fraktur-Bold.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Fraktur-Bold.woff2"
        )),
        "KaTeX_Fraktur-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Fraktur-Regular.woff2"
        )),
        "KaTeX_Main-Bold.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Main-Bold.woff2"
        )),
        "KaTeX_Main-BoldItalic.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Main-BoldItalic.woff2"
        )),
        "KaTeX_Main-Italic.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Main-Italic.woff2"
        )),
        "KaTeX_Main-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Main-Regular.woff2"
        )),
        "KaTeX_Math-BoldItalic.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Math-BoldItalic.woff2"
        )),
        "KaTeX_Math-Italic.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Math-Italic.woff2"
        )),
        "KaTeX_SansSerif-Bold.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_SansSerif-Bold.woff2"
        )),
        "KaTeX_SansSerif-Italic.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_SansSerif-Italic.woff2"
        )),
        "KaTeX_SansSerif-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_SansSerif-Regular.woff2"
        )),
        "KaTeX_Script-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Script-Regular.woff2"
        )),
        "KaTeX_Size1-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Size1-Regular.woff2"
        )),
        "KaTeX_Size2-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Size2-Regular.woff2"
        )),
        "KaTeX_Size3-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Size3-Regular.woff2"
        )),
        "KaTeX_Size4-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Size4-Regular.woff2"
        )),
        "KaTeX_Typewriter-Regular.woff2" => Some(include_bytes!(
            "../assets/vendor/katex/fonts/KaTeX_Typewriter-Regular.woff2"
        )),
        _ => None,
    }
}

pub fn get_asset(path: &str) -> Option<Asset> {
    static KATEX_JS: OnceLock<Vec<u8>> = OnceLock::new();
    static MERMAID_JS: OnceLock<Vec<u8>> = OnceLock::new();

    let clean = path.split('?').next().unwrap_or(path);
    match clean {
        "/viewer.css" => Some(Asset {
            bytes: Cow::Borrowed(VIEWER_CSS),
            mime: "text/css; charset=utf-8",
        }),
        "/viewer.js" => Some(Asset {
            bytes: Cow::Borrowed(VIEWER_JS),
            mime: "application/javascript; charset=utf-8",
        }),
        "/icon-128.png" => Some(Asset {
            bytes: Cow::Borrowed(ICON_128_PNG),
            mime: "image/png",
        }),
        "/vendor/katex/katex.min.css" => Some(Asset {
            bytes: Cow::Borrowed(KATEX_CSS),
            mime: "text/css; charset=utf-8",
        }),
        "/vendor/katex/katex.min.js" => Some(Asset {
            bytes: Cow::Borrowed(gunzip_cached(&KATEX_JS, KATEX_JS_GZ)),
            mime: "application/javascript; charset=utf-8",
        }),
        "/vendor/mermaid/mermaid.min.js" => Some(Asset {
            bytes: Cow::Borrowed(gunzip_cached(&MERMAID_JS, MERMAID_JS_GZ)),
            mime: "application/javascript; charset=utf-8",
        }),
        _ => {
            if let Some(font_name) = clean.strip_prefix("/vendor/katex/fonts/") {
                let bytes = katex_font(font_name)?;
                return Some(Asset {
                    bytes: Cow::Borrowed(bytes),
                    mime: "font/woff2",
                });
            }
            if let Some(asset) = cael_ui::get_asset(clean) {
                return Some(Asset {
                    bytes: Cow::Borrowed(asset.bytes),
                    mime: asset.mime,
                });
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_assets_serve_viewer_katex_and_mermaid() {
        let css = get_asset("/viewer.css").expect("viewer.css missing");
        assert_eq!(css.mime, "text/css; charset=utf-8");
        assert!(!css.bytes.is_empty());

        let js = get_asset("/viewer.js").expect("viewer.js missing");
        assert_eq!(js.mime, "application/javascript; charset=utf-8");
        assert!(!js.bytes.is_empty());

        let katex_css = get_asset("/vendor/katex/katex.min.css").expect("katex css missing");
        assert_eq!(katex_css.mime, "text/css; charset=utf-8");
        assert!(!katex_css.bytes.is_empty());
        let katex_css_text = std::str::from_utf8(&katex_css.bytes).unwrap();
        assert!(katex_css_text.contains("0.19.1"));
        // Verify every .woff2 font referenced by katex.min.css is embedded and served.
        let mut woff2_count = 0usize;
        let mut search_from = 0usize;
        while let Some(rel) = katex_css_text[search_from..].find("fonts/") {
            let start = search_from + rel + "fonts/".len();
            let Some(end_rel) = katex_css_text[start..].find(')') else {
                break;
            };
            let candidate = &katex_css_text[start..start + end_rel];
            if let Some(font_file) = candidate.strip_suffix(".woff2") {
                let full_name = format!("{font_file}.woff2");
                let asset_path = format!("/vendor/katex/fonts/{full_name}");
                let f = get_asset(&asset_path)
                    .unwrap_or_else(|| panic!("missing embedded font {asset_path}"));
                assert_eq!(f.mime, "font/woff2");
                assert!(!f.bytes.is_empty());
                woff2_count += 1;
            }
            search_from = start + end_rel + 1;
        }
        assert_eq!(woff2_count, 20);

        let katex_js = get_asset("/vendor/katex/katex.min.js").expect("katex js missing");
        assert_eq!(katex_js.mime, "application/javascript; charset=utf-8");
        let katex_text = std::str::from_utf8(&katex_js.bytes).unwrap();
        assert!(katex_text.contains("katex"));
        assert!(katex_text.contains("0.19.1"));

        let font = get_asset("/vendor/katex/fonts/KaTeX_Main-Regular.woff2").expect("font missing");
        assert_eq!(font.mime, "font/woff2");
        assert!(!font.bytes.is_empty());

        let mermaid_js = get_asset("/vendor/mermaid/mermaid.min.js").expect("mermaid js missing");
        assert_eq!(mermaid_js.mime, "application/javascript; charset=utf-8");
        let mermaid_text = std::str::from_utf8(&mermaid_js.bytes).unwrap();
        assert!(mermaid_text.contains("mermaid"));
        assert!(mermaid_text.contains("11.17.2"));

        let icon = get_asset("/icon-128.png").expect("icon-128.png missing");
        assert_eq!(icon.mime, "image/png");
        assert!(icon.bytes.starts_with(b"\x89PNG"));

        assert!(get_asset("/nonexistent.txt").is_none());
    }

    #[test]
    fn test_assets_serve_cael_ui_i18n_js() {
        let i18n = get_asset("/cael/i18n.js").expect("/cael/i18n.js missing");
        assert_eq!(i18n.mime, "application/javascript; charset=utf-8");
        assert_eq!(i18n.bytes.as_ref(), cael_ui::I18N_JS.as_bytes());

        let i18n_q = get_asset("/cael/i18n.js?v=1").expect("/cael/i18n.js?v=1 missing");
        assert_eq!(i18n_q.mime, "application/javascript; charset=utf-8");
        assert_eq!(i18n_q.bytes.as_ref(), cael_ui::I18N_JS.as_bytes());

        assert!(get_asset("/cael/unknown.js").is_none());
    }
}
