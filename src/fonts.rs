use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemFonts {
    pub all: Vec<String>,
    pub monospace: Vec<String>,
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use windows::core::{w, Interface};
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteFont1, IDWriteFontCollection,
        IDWriteLocalizedStrings, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
        DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    };

    unsafe fn extract_family_name(names: &IDWriteLocalizedStrings) -> Option<String> {
        let mut index = 0u32;
        let mut exists = windows::core::BOOL(0);
        if names
            .FindLocaleName(w!("en-us"), &mut index, &mut exists)
            .is_err()
            || !exists.as_bool()
        {
            index = 0;
        }
        let len = names.GetStringLength(index).ok()?;
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        names.GetString(index, &mut buf).ok()?;
        let trimmed_len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let name = String::from_utf16_lossy(&buf[..trimmed_len])
            .trim()
            .to_string();
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }

    pub fn list_system_fonts() -> SystemFonts {
        let mut all_map: BTreeMap<(String, String), String> = BTreeMap::new();
        let mut mono_map: BTreeMap<(String, String), String> = BTreeMap::new();

        unsafe {
            let Ok(factory): Result<IDWriteFactory, _> =
                DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
            else {
                return SystemFonts::default();
            };

            let mut collection: Option<IDWriteFontCollection> = None;
            if factory
                .GetSystemFontCollection(&mut collection, false)
                .is_err()
            {
                return SystemFonts::default();
            }
            let Some(collection) = collection else {
                return SystemFonts::default();
            };

            let count = collection.GetFontFamilyCount();
            for i in 0..count {
                let Ok(family) = collection.GetFontFamily(i) else {
                    continue;
                };
                let Ok(names) = family.GetFamilyNames() else {
                    continue;
                };
                let Some(name) = extract_family_name(&names) else {
                    continue;
                };

                let key = (name.to_ascii_lowercase(), name.clone());
                all_map.entry(key.clone()).or_insert_with(|| name.clone());

                if let Ok(font) = family.GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                ) {
                    if let Ok(font1) = font.cast::<IDWriteFont1>() {
                        if font1.IsMonospacedFont().as_bool() {
                            mono_map.entry(key).or_insert(name);
                        }
                    }
                }
            }
        }

        // Deduplicate case-insensitively while preserving sorted order
        let mut all = Vec::with_capacity(all_map.len());
        let mut last_lower = String::new();
        for ((lower, _), name) in all_map {
            if lower != last_lower {
                last_lower = lower;
                all.push(name);
            }
        }

        let mut monospace = Vec::with_capacity(mono_map.len());
        let mut last_mono_lower = String::new();
        for ((lower, _), name) in mono_map {
            if lower != last_mono_lower {
                last_mono_lower = lower;
                monospace.push(name);
            }
        }

        SystemFonts { all, monospace }
    }
}

#[cfg(any(not(target_os = "windows"), test))]
pub(crate) fn parse_fc_list_output(raw: &str) -> SystemFonts {
    let mut entries: BTreeMap<String, (String, bool)> = BTreeMap::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (families_part, attrs_part) = match trimmed.split_once(':') {
            Some((f, a)) => (f, a),
            None => (trimmed, ""),
        };
        let spacing_mono = attrs_part.split(':').any(|attr| {
            attr.split(',').any(|token| {
                let t = token.trim();
                matches!(t, "spacing=90" | "spacing=100" | "spacing=110")
            })
        });

        for raw_name in families_part.split(',') {
            let name = raw_name.trim();
            if name.is_empty() || name.starts_with('.') {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let is_mono = spacing_mono || lower.contains("mono");
            entries
                .entry(lower)
                .and_modify(|(_, existing_mono)| {
                    if is_mono {
                        *existing_mono = true;
                    }
                })
                .or_insert_with(|| (name.to_string(), is_mono));
        }
    }

    let mut all = Vec::with_capacity(entries.len());
    let mut monospace = Vec::new();
    for (_, (name, is_mono)) in entries {
        if is_mono {
            monospace.push(name.clone());
        }
        all.push(name);
    }

    SystemFonts { all, monospace }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use super::*;
    use std::process::Command;

    fn fallback_fonts() -> SystemFonts {
        SystemFonts {
            all: vec![
                "DejaVu Sans".into(),
                "DejaVu Sans Mono".into(),
                "DejaVu Serif".into(),
                "Liberation Mono".into(),
                "Liberation Sans".into(),
                "Noto Sans".into(),
            ],
            monospace: vec!["DejaVu Sans Mono".into(), "Liberation Mono".into()],
        }
    }

    pub fn list_system_fonts() -> SystemFonts {
        let Ok(output) = Command::new("fc-list")
            .args([":", "family", "spacing"])
            .output()
        else {
            return fallback_fonts();
        };
        if !output.status.success() {
            return fallback_fonts();
        }
        let parsed = parse_fc_list_output(&String::from_utf8_lossy(&output.stdout));
        if parsed.all.is_empty() {
            fallback_fonts()
        } else {
            parsed
        }
    }
}

pub fn list_system_fonts() -> SystemFonts {
    static CACHED_FONTS: std::sync::OnceLock<SystemFonts> = std::sync::OnceLock::new();
    CACHED_FONTS
        .get_or_init(platform::list_system_fonts)
        .clone()
}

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
        // Verify sorted and deduplicated case-insensitively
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
