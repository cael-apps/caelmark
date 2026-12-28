use cael_core::i18n::{
    build_boot_payload, build_localizer, detect_system_locale, export_merged_locale_json,
    load_dropin_dir, sanitize_config_language, I18nBootPayload, LocaleMeta, Localizer, RawCatalog,
    TextDir, BUILTIN_COMMON_LOCALES, DEFAULT_LOCALE,
};
use cael_core::AppMeta;
use std::collections::BTreeMap;

pub const CAELMARK_META: AppMeta = AppMeta {
    display_name: "CaelMark",
    slug: "caelmark",
    winget_id: "Cael.CaelMark",
    repo_owner: "cael-apps",
    repo_slug: "caelmark",
    description: "Fast, single-binary offline Markdown viewer and editor for Windows and Linux",
    prog_id: crate::windows_assoc::PROG_ID,
    file_type_name: "Markdown Document",
    file_extensions: &crate::windows_assoc::EXTENSIONS,
    mime_types: &["text/markdown", "text/x-markdown"],
    desktop_categories: "Utility;TextEditor;Viewer;",
};

include!(concat!(env!("OUT_DIR"), "/builtin_locales.rs"));

fn load_dropins() -> (
    BTreeMap<String, RawCatalog>,
    BTreeMap<String, RawCatalog>,
    Vec<cael_core::i18n::LoadWarning>,
) {
    let (app_dropins, mut warnings) = load_dropin_dir(&CAELMARK_META.locales_dir(), "app");
    let (shared_dropins, shared_warnings) =
        load_dropin_dir(&AppMeta::shared_locales_dir(), "shared");
    warnings.extend(shared_warnings);
    (app_dropins, shared_dropins, warnings)
}

pub fn load_builtin_localizer(code: &str) -> Localizer {
    let clean = sanitize_config_language(code);
    let system_locale = if clean == "system" {
        detect_system_locale()
    } else {
        DEFAULT_LOCALE.to_string()
    };
    let empty = BTreeMap::new();
    let (localizer, _warnings) = build_localizer(
        &clean,
        &system_locale,
        BUILTIN_APP_LOCALES,
        BUILTIN_COMMON_LOCALES,
        &empty,
        &empty,
    );
    localizer
}

pub fn load_runtime_i18n(config_language: &str) -> (Localizer, I18nBootPayload) {
    let clean_config = sanitize_config_language(config_language);
    let system_locale = detect_system_locale();
    let (app_dropins, shared_dropins, warnings) = load_dropins();
    let (localizer, _build_warnings) = build_localizer(
        &clean_config,
        &system_locale,
        BUILTIN_APP_LOCALES,
        BUILTIN_COMMON_LOCALES,
        &app_dropins,
        &shared_dropins,
    );
    let payload = build_boot_payload(
        &CAELMARK_META,
        &clean_config,
        &system_locale,
        BUILTIN_APP_LOCALES,
        BUILTIN_COMMON_LOCALES,
        &app_dropins,
        &shared_dropins,
        warnings,
    );
    (localizer, payload)
}

pub fn build_export_locale_json(
    mode: &str,
    config_language: &str,
) -> Result<(String, String), String> {
    match mode {
        "english" => {
            let empty = BTreeMap::new();
            let (localizer, _warnings) = build_localizer(
                DEFAULT_LOCALE,
                DEFAULT_LOCALE,
                BUILTIN_APP_LOCALES,
                BUILTIN_COMMON_LOCALES,
                &empty,
                &empty,
            );
            let meta = LocaleMeta {
                code: DEFAULT_LOCALE.to_string(),
                name: "English (US)".to_string(),
                native_name: "English (US)".to_string(),
                dir: TextDir::Ltr,
                fallback: None,
            };
            let json = export_merged_locale_json(&localizer, &meta)?;
            Ok((
                format!("{}-{DEFAULT_LOCALE}.json", CAELMARK_META.slug),
                json,
            ))
        }
        "current" => {
            let (localizer, payload) = load_runtime_i18n(config_language);
            let active = localizer.active_locale();
            let summary = payload.available_locales.iter().find(|s| s.code == active);
            let (name, native_name) = match summary {
                Some(s) => (s.name.clone(), s.native_name.clone()),
                None => (active.to_string(), active.to_string()),
            };
            let fallback = if active == DEFAULT_LOCALE {
                None
            } else {
                Some(DEFAULT_LOCALE.to_string())
            };
            let meta = LocaleMeta {
                code: active.to_string(),
                name,
                native_name,
                dir: localizer.dir(),
                fallback,
            };
            let json = export_merged_locale_json(&localizer, &meta)?;
            Ok((format!("{}-{active}.json", CAELMARK_META.slug), json))
        }
        _ => Err("Unsupported export mode.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cael_core::i18n::{
        decompress_catalog_gzip, parse_and_sanitize_catalog, MAX_DECOMPRESSED_BYTES,
    };
    use serde_json::Value;
    use std::path::Path;

    const EXPECTED_LOCALES: &[&str] = &[
        "en-US", "en-GB", "en-CA", "en-AU", "es-ES", "es-419", "fr-FR", "fr-CA", "de-DE", "de-CH",
        "pt-BR", "pt-PT", "ht", "nl", "it", "fi", "sv", "nb", "da", "ca", "uk", "pl", "cs", "sk",
        "hr", "sr", "sl", "ro", "lt", "lv", "hu", "tr", "el", "bg", "et", "sq", "is", "eu", "gl",
        "ar", "fa", "ka", "az", "sw", "af", "am", "ha", "yo", "ja", "ko", "zh-CN", "zh-TW", "hi",
        "bn", "ur", "ta", "te", "mr", "gu", "pa", "kk", "id", "ms", "fil", "vi", "th",
    ];
    const DELTA_LOCALES: &[(&str, &str)] = &[
        ("en-GB", "en-US"),
        ("en-CA", "en-US"),
        ("en-AU", "en-GB"),
        ("es-419", "es-ES"),
        ("fr-CA", "fr-FR"),
        ("de-CH", "de-DE"),
        ("pt-PT", "pt-BR"),
    ];

    fn is_forbidden_bidi(ch: char) -> bool {
        matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    }

    #[test]
    fn test_all_builtin_locales_present_and_decompress() {
        assert_eq!(EXPECTED_LOCALES.len(), 66);
        assert_eq!(BUILTIN_APP_LOCALES.first().map(|l| l.code), Some("en-US"));
        assert_eq!(BUILTIN_APP_LOCALES.len(), EXPECTED_LOCALES.len());
        assert!(
            !BUILTIN_APP_LOCALES
                .iter()
                .any(|l| matches!(l.code, "ru" | "he")),
            "ru and he must remain excluded from default roster"
        );

        for expected in EXPECTED_LOCALES {
            let entry = BUILTIN_APP_LOCALES
                .iter()
                .find(|l| l.code == *expected)
                .unwrap_or_else(|| panic!("missing built-in locale {expected}"));
            let decompressed = decompress_catalog_gzip(entry.gzip_json, MAX_DECOMPRESSED_BYTES)
                .unwrap_or_else(|e| panic!("decompress {expected}: {e}"));
            assert!(
                entry.gzip_json.len() < decompressed.len(),
                "{expected}: gzip ({}) should be smaller than raw ({})",
                entry.gzip_json.len(),
                decompressed.len()
            );
            let cat = parse_and_sanitize_catalog(&decompressed, entry.code)
                .unwrap_or_else(|e| panic!("parse {expected}: {e}"));
            assert_eq!(cat.meta.code, entry.code);
            assert!(
                cat.strings.keys().all(|k| !k.starts_with("common.")),
                "{expected}: must not duplicate common.* keys"
            );
        }
    }

    #[test]
    fn test_raw_locale_files_clean_of_bidi_and_html() {
        let locales_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("locales");
        for code in EXPECTED_LOCALES {
            let path = locales_dir.join(format!("{code}.json"));
            let raw = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            assert!(
                !raw.chars().any(is_forbidden_bidi),
                "{code}.json contains forbidden BiDi control character"
            );
            assert!(
                !raw.contains('<') && !raw.contains('>'),
                "{code}.json contains disallowed '<' or '>'"
            );
        }
    }

    #[test]
    fn test_en_gb_is_strict_non_duplicating_delta() {
        let en_us_entry = BUILTIN_APP_LOCALES
            .iter()
            .find(|l| l.code == "en-US")
            .unwrap();
        let en_gb_entry = BUILTIN_APP_LOCALES
            .iter()
            .find(|l| l.code == "en-GB")
            .unwrap();

        let en_us_raw =
            decompress_catalog_gzip(en_us_entry.gzip_json, MAX_DECOMPRESSED_BYTES).unwrap();
        let en_gb_raw =
            decompress_catalog_gzip(en_gb_entry.gzip_json, MAX_DECOMPRESSED_BYTES).unwrap();

        let en_us_val: Value = serde_json::from_slice(&en_us_raw).unwrap();
        let en_gb_val: Value = serde_json::from_slice(&en_gb_raw).unwrap();
        let en_us_strings = en_us_val["strings"].as_object().unwrap();
        let en_gb_strings = en_gb_val["strings"].as_object().unwrap();

        assert_eq!(en_gb_entry.fallback, Some("en-US"));
        assert!(
            !en_gb_strings.is_empty(),
            "en-GB should override UK strings"
        );
        for (k, v) in en_gb_strings {
            let base = en_us_strings
                .get(k)
                .unwrap_or_else(|| panic!("en-GB orphan key {k}"));
            assert_ne!(v, base, "en-GB must not duplicate identical value for {k}");
        }

        let empty = BTreeMap::new();
        let (loc, _) = build_localizer(
            "en-GB",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert_eq!(loc.active_locale(), "en-GB");
        assert_eq!(loc.t("caelmark.prefs.color_theme"), "Colour Theme");
        assert_eq!(loc.t("caelmark.prefs.behavior"), "Behaviour");
        // Inherits keys omitted from en-GB.
        assert_eq!(loc.t("caelmark.menu.save"), "Save");
    }

    #[test]
    fn test_ar_rtl_and_six_plural_forms() {
        let empty = BTreeMap::new();
        let (loc, _) = build_localizer(
            "ar",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert_eq!(loc.active_locale(), "ar");
        assert_eq!(loc.dir(), TextDir::Rtl);

        let mut templates = std::collections::HashSet::new();
        match loc.strings().get("caelmark.count.words") {
            Some(cael_core::i18n::CatalogValue::Plural(p)) => {
                for slot in [
                    p.zero.as_deref(),
                    p.one.as_deref(),
                    p.two.as_deref(),
                    p.few.as_deref(),
                    p.many.as_deref(),
                    Some(p.other.as_str()),
                ] {
                    let s = slot.expect("Arabic must define all 6 plural template slots");
                    templates.insert(s);
                }
            }
            other => panic!("expected plural object for ar words, got {other:?}"),
        }
        assert_eq!(
            templates.len(),
            6,
            "expected 6 distinct raw Arabic plural templates, got: {templates:?}"
        );

        let (ur, _) = build_localizer(
            "ur",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert_eq!(ur.active_locale(), "ur");
        assert_eq!(ur.dir(), TextDir::Rtl);
        assert!(!ur.t_plural("caelmark.count.words", 1, &[]).is_empty());
        assert!(!ur.t_plural("caelmark.count.words", 5, &[]).is_empty());
    }

    #[test]
    fn test_uk_four_plural_forms_and_ja() {
        let empty = BTreeMap::new();
        let (uk, _) = build_localizer(
            "uk",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert_eq!(uk.active_locale(), "uk");
        assert_eq!(uk.dir(), TextDir::Ltr);
        match uk.strings().get("caelmark.count.words") {
            Some(cael_core::i18n::CatalogValue::Plural(p)) => {
                let one = p.one.as_deref().expect("uk one");
                let few = p.few.as_deref().expect("uk few");
                let many = p.many.as_deref().expect("uk many");
                assert_ne!(one, few, "uk one vs few template");
                assert_ne!(few, many, "uk few vs many template");
                assert_ne!(one, many, "uk one vs many template");
                assert!(!p.other.is_empty(), "uk missing other template");
            }
            other => panic!("expected plural object for uk words, got {other:?}"),
        }

        let (ja, _) = build_localizer(
            "ja",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert_eq!(ja.active_locale(), "ja");
        assert_eq!(ja.dir(), TextDir::Ltr);
        assert!(!ja.t_plural("caelmark.count.words", 5, &[]).is_empty());
        assert_ne!(ja.t("caelmark.menu.file"), "File");
    }

    #[test]
    fn test_build_export_locale_json_roundtrips_and_rejects_unknown() {
        let (en_name, en_json) = build_export_locale_json("english", "ar").expect("export english");
        assert_eq!(en_name, "caelmark-en-US.json");
        let en_cat = parse_and_sanitize_catalog(en_json.as_bytes(), "en-US")
            .expect("round-trip english export");
        assert_eq!(en_cat.meta.code, "en-US");
        assert!(en_cat.strings.contains_key("caelmark.menu.file"));
        assert!(en_cat.strings.contains_key("common.prefs.title"));

        let (cur_name, cur_json) =
            build_export_locale_json("current", "ar").expect("export current ar");
        assert_eq!(cur_name, "caelmark-ar.json");
        let cur_cat = parse_and_sanitize_catalog(cur_json.as_bytes(), "ar")
            .expect("round-trip current export");
        assert_eq!(cur_cat.meta.code, "ar");
        assert_eq!(cur_cat.meta.dir, TextDir::Rtl);

        assert!(build_export_locale_json("bogus", "en-US").is_err());
    }

    #[test]
    fn test_wave5_deltas_rtl_de_ch_and_multi_plurals() {
        let empty = BTreeMap::new();
        let mut parsed = BTreeMap::new();
        for entry in BUILTIN_APP_LOCALES {
            let raw = decompress_catalog_gzip(entry.gzip_json, MAX_DECOMPRESSED_BYTES).unwrap();
            let val: Value = serde_json::from_slice(&raw).unwrap();
            parsed.insert(entry.code, (entry.fallback, val));
        }

        // All 7 sparse regional deltas must have expected fallback and zero parent duplicates.
        for (code, expected_fb) in DELTA_LOCALES {
            let (fb, val) = &parsed[code];
            assert_eq!(*fb, Some(*expected_fb), "{code} fallback mismatch");
            let strings = val["strings"].as_object().unwrap();
            for (k, v) in strings {
                let mut cur = *fb;
                let mut parent_val = None;
                while let Some(pcode) = cur {
                    let (pfb, pval) = parsed
                        .get(pcode)
                        .unwrap_or_else(|| panic!("{code} unknown fallback {pcode}"));
                    if let Some(pv) = pval["strings"].as_object().unwrap().get(k) {
                        parent_val = Some(pv);
                        break;
                    }
                    cur = *pfb;
                }
                assert!(parent_val.is_some(), "{code} contains orphan key {k}");
                assert_ne!(
                    parent_val,
                    Some(v),
                    "{code} duplicates identical parent value for {k}"
                );
            }
        }

        // Resolved de-CH Localizer must contain zero eszett ('ß').
        let (de_ch, de_ch_warn) = build_localizer(
            "de-CH",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(de_ch_warn.is_empty(), "de-CH warnings: {de_ch_warn:?}");
        assert_eq!(de_ch.active_locale(), "de-CH");
        for (k, v) in de_ch.strings() {
            match v {
                cael_core::i18n::CatalogValue::Text(s) => {
                    assert!(!s.contains('ß'), "resolved de-CH {k} contains ß")
                }
                cael_core::i18n::CatalogValue::Plural(p) => {
                    for s in [
                        p.zero.as_deref(),
                        p.one.as_deref(),
                        p.two.as_deref(),
                        p.few.as_deref(),
                        p.many.as_deref(),
                        Some(p.other.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        assert!(!s.contains('ß'), "resolved de-CH {k} contains ß");
                    }
                }
            }
        }

        // Persian RTL + concrete resolved string.
        let (fa, fa_warn) = build_localizer(
            "fa",
            "en-US",
            BUILTIN_APP_LOCALES,
            BUILTIN_COMMON_LOCALES,
            &empty,
            &empty,
        );
        assert!(fa_warn.is_empty(), "fa warnings: {fa_warn:?}");
        assert_eq!(fa.active_locale(), "fa");
        assert_eq!(fa.dir(), TextDir::Rtl);
        assert_eq!(fa.t("caelmark.a11y.skip_to_document"), "رفتن به محتوای سند");

        // Concrete resolved strings for regional fallbacks.
        for (tag, key, expected) in [
            ("en-AU", "caelmark.prefs.color_theme", "Colour Theme"),
            ("en-CA", "caelmark.prefs.color_theme", "Colour Theme"),
            (
                "es-419",
                "caelmark.menu.clear_recent_files",
                "Limpiar archivos recientes",
            ),
            (
                "fr-CA",
                "caelmark.menu.view_mode_split",
                "Mode fractionné (éditeur + aperçu)",
            ),
            (
                "de-CH",
                "caelmark.a11y.resize_sidebar",
                "Grösse der Seitenleiste ändern",
            ),
            (
                "pt-PT",
                "caelmark.a11y.skip_to_document",
                "Saltar para o conteúdo do documento",
            ),
        ] {
            let (loc, warns) = build_localizer(
                tag,
                "en-US",
                BUILTIN_APP_LOCALES,
                BUILTIN_COMMON_LOCALES,
                &empty,
                &empty,
            );
            assert!(warns.is_empty(), "{tag} warnings: {warns:?}");
            assert_eq!(loc.active_locale(), tag, "{tag} active_locale mismatch");
            assert_eq!(loc.t(key), expected, "{tag} {key} mismatch");
        }

        // Pairwise-distinct raw plural templates for 4-form (pl/cs/sk/lt) and 3-form (hr/ro).
        for (code, expected_frac) in [
            ("pl", cael_core::i18n::PluralCategory::Other),
            ("cs", cael_core::i18n::PluralCategory::Many),
            ("sk", cael_core::i18n::PluralCategory::Many),
            ("lt", cael_core::i18n::PluralCategory::Many),
        ] {
            let (loc, warns) = build_localizer(
                code,
                "en-US",
                BUILTIN_APP_LOCALES,
                BUILTIN_COMMON_LOCALES,
                &empty,
                &empty,
            );
            assert!(warns.is_empty(), "{code} warnings: {warns:?}");
            assert_eq!(loc.active_locale(), code);
            match loc.strings().get("caelmark.count.words") {
                Some(cael_core::i18n::CatalogValue::Plural(p)) => {
                    let one = p.one.as_deref().unwrap_or_else(|| panic!("{code} one"));
                    let few = p.few.as_deref().unwrap_or_else(|| panic!("{code} few"));
                    let many = p.many.as_deref().unwrap_or_else(|| panic!("{code} many"));
                    let other = p.other.as_str();
                    let third = if expected_frac == cael_core::i18n::PluralCategory::Other {
                        many
                    } else {
                        other
                    };
                    let fourth = if expected_frac == cael_core::i18n::PluralCategory::Other {
                        other
                    } else {
                        many
                    };
                    assert_ne!(one, few, "{code} raw one vs few");
                    assert_ne!(few, third, "{code} raw few vs third");
                    assert_ne!(one, third, "{code} raw one vs third");
                    assert!(!fourth.is_empty(), "{code} missing 4th plural form");
                }
                other => panic!("{code} expected plural object, got {other:?}"),
            }
        }
        // Use caelmark.count.lines for hr (redak/retka/redaka) and ro (linie/linii/de linii).
        for code in ["hr", "ro"] {
            let (loc, warns) = build_localizer(
                code,
                "en-US",
                BUILTIN_APP_LOCALES,
                BUILTIN_COMMON_LOCALES,
                &empty,
                &empty,
            );
            assert!(warns.is_empty(), "{code} warnings: {warns:?}");
            assert_eq!(loc.active_locale(), code);
            match loc.strings().get("caelmark.count.lines") {
                Some(cael_core::i18n::CatalogValue::Plural(p)) => {
                    let one = p.one.as_deref().unwrap_or_else(|| panic!("{code} one"));
                    let few = p.few.as_deref().unwrap_or_else(|| panic!("{code} few"));
                    let other = p.other.as_str();
                    assert_ne!(one, few, "{code} raw one vs few");
                    assert_ne!(few, other, "{code} raw few vs other");
                    assert_ne!(one, other, "{code} raw one vs other");
                }
                other => panic!("{code} expected plural object, got {other:?}"),
            }
        }
    }
}
