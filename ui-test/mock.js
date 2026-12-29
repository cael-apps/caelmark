(() => {
  "use strict";

  const ALL_LOCALES = window.__MOCK_LOCALES || {};
  const THEMES = Array.isArray(window.__MOCK_THEMES) ? window.__MOCK_THEMES : [];
  const FIXTURE = window.__MOCK_FIXTURE || {};

  const M = {
    calls: [],
    themes: THEMES.map((t) => ({ id: t.id, name: t.name, is_user: Boolean(t.is_user) })),
    themeWarnings: [],
    fonts: { all: ["Arial", "Georgia", "Segoe UI"], monospace: ["Consolas", "Courier New"] },
    userFonts: { generation: 1, families: [], faces: [], warnings: [] },
    systemDark: false,
    accentLight: "default",
    accentDark: "default",
  };
  window.__MOCK = M;

  function localePayloadFor(lang) {
    const code = !lang || lang === "system" ? "en-US" : lang;
    const base = ALL_LOCALES[code] || ALL_LOCALES["en-US"];
    if (!base) return null;
    return { ...base, config_language: lang || "system" };
  }

  function defer(fn) {
    setTimeout(fn, 0);
  }

  window.ipc = {
    postMessage: (raw) => {
      let msg = null;
      try {
        msg = JSON.parse(raw);
      } catch (_err) {
        return;
      }
      if (!msg || typeof msg.action !== "string") return;
      M.calls.push(msg);

      switch (msg.action) {
        case "set_language": {
          const payload = localePayloadFor(msg.language || "system");
          if (payload) {
            defer(() => {
              if (typeof window.__caelmarkI18nUpdated === "function") {
                window.__caelmarkI18nUpdated(payload);
              }
            });
          }
          break;
        }
        case "list_fonts": {
          defer(() => {
            if (typeof window.__caelmarkFonts === "function") {
              window.__caelmarkFonts(M.fonts);
            }
          });
          break;
        }
        case "reload_fonts": {
          defer(() => {
            if (typeof window.__caelmarkUserFonts === "function") {
              window.__caelmarkUserFonts(M.userFonts);
            }
          });
          break;
        }
        case "reload_themes": {
          defer(() => {
            if (typeof window.__caelmarkThemesReloaded === "function") {
              window.__caelmarkThemesReloaded({
                themes: M.themes.map((t) => ({ ...t })),
                warnings: M.themeWarnings.map((w) => ({ ...w })),
              });
            }
          });
          break;
        }
        case "get_raw_markdown": {
          defer(() => {
            if (typeof window.__caelmarkRawMarkdown === "function") {
              window.__caelmarkRawMarkdown({
                tab_id: Number(msg.tab_id || 1),
                seq: Number(msg.seq || 0),
                raw_markdown: String(FIXTURE.raw_markdown || ""),
                saved_baseline_lf: String(FIXTURE.raw_markdown || ""),
                dirty: false,
              });
            }
          });
          break;
        }
        case "render_preview": {
          const md = String(msg.markdown || "");
          const safe = md.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
          defer(() => {
            if (typeof window.__caelmarkPreviewPatched === "function") {
              window.__caelmarkPreviewPatched({
                tab_id: Number(msg.tab_id || 1),
                seq: Number(msg.seq || 0),
                html_body: `<p>${safe}</p>`,
                toc: FIXTURE.toc || [],
                frontmatter: FIXTURE.frontmatter || [],
                has_math: false,
                has_mermaid: false,
                word_count: md.trim() ? md.trim().split(/\s+/).length : 0,
                reading_minutes: 1,
                render_time_us: 120,
              });
            }
          });
          break;
        }
        case "compute_diff": {
          defer(() => {
            if (typeof window.__caelmarkDiffResult === "function") {
              window.__caelmarkDiffResult({
                mode: "compare",
                request_id: Number(msg.request_id || 1),
                baseline_kind: msg.baseline_kind || "unsaved",
                view_kind: msg.view_kind === "prose" ? "prose" : "raw",
                swap: Boolean(msg.swap),
                title: "conformance.md",
                left_label: "Saved",
                right_label: "Current",
                summary: {
                  added: 1,
                  removed: 1,
                  truncated: false,
                  lines: [
                    { kind: "context", old_line: 1, new_line: 1, text: "# Welcome to CaelMark" },
                    { kind: "remove", old_line: 2, new_line: null, text: "Old line" },
                    { kind: "add", old_line: null, new_line: 2, text: "New line" },
                  ],
                },
                prose: {
                  truncated: false,
                  blocks: [
                    {
                      kind: "change",
                      html: "<p><del>Old</del> <ins>New</ins> line</p>",
                    },
                  ],
                },
              });
            }
          });
          break;
        }
        case "update_config": {
          const patch = msg.patch && typeof msg.patch === "object" ? msg.patch : {};
          if (typeof patch.accent_light === "string" || typeof patch.accent_dark === "string") {
            if (typeof patch.accent_light === "string") M.accentLight = patch.accent_light;
            if (typeof patch.accent_dark === "string") M.accentDark = patch.accent_dark;
            defer(() => {
              if (
                typeof window.__caelmarkAccentCssUpdated === "function" &&
                window.CaelUI &&
                typeof window.CaelUI.renderAccentOverrideCss === "function"
              ) {
                const css = window.CaelUI.renderAccentOverrideCss(M.accentLight, M.accentDark);
                window.__caelmarkAccentCssUpdated(css);
              }
            });
          }
          break;
        }
        case "check_updates": {
          defer(() => {
            if (typeof window.__caelmarkUpdateResult === "function") {
              window.__caelmarkUpdateResult({
                status: "up_to_date",
                latest_version: "0.20.0",
                cooldown_secs: 0,
              });
            }
          });
          break;
        }
        default:
          break;
      }
    },
  };
})();
