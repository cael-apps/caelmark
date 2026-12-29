#!/usr/bin/env python3
"""Tier 2 Playwright UI conformance harness for CaelMark."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.parse import parse_qs

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts" / "ci"))

import cael_ui_conformance as conf  # noqa: E402


def emit_shell(out_dir: Path) -> None:
    env = dict(os.environ)
    empty_cfg = out_dir.parent / f"{out_dir.name}-cfg"
    empty_cfg.mkdir(parents=True, exist_ok=True)
    env["APPDATA"] = str(empty_cfg)
    env["XDG_CONFIG_HOME"] = str(empty_cfg)
    subprocess.run(
        ["cargo", "run", "--quiet", "--example", "emit_ui_shell", "--", str(out_dir)],
        cwd=str(ROOT),
        env=env,
        check=True,
    )


def make_extra_routes(shell_dir: Path):
    def handle_theme(handler, parsed):
        qs = parse_qs(parsed.query)
        tid = (qs.get("id") or ["default"])[0]
        if not tid or not all(ch.isalnum() or ch in "-_" for ch in tid):
            handler._send_bytes(404, b"not found", "text/plain; charset=utf-8")
            return True
        f = shell_dir / "themes" / f"{tid}.css"
        if not f.is_file():
            f = shell_dir / "themes" / "default.css"
        handler._send_bytes(200, f.read_bytes(), "text/css; charset=utf-8")
        return True

    def handle_custom(handler, _parsed):
        handler._send_bytes(200, b"", "text/css; charset=utf-8")
        return True

    def handle_user_font(handler, _parsed):
        handler._send_bytes(404, b"missing font", "text/plain; charset=utf-8")
        return True

    return {
        "/theme.css": handle_theme,
        "/custom.css": handle_custom,
        "/cael/user-fonts/": handle_user_font,
    }


def run_suite(shell_dir: Path) -> int:
    all_locales = json.loads((shell_dir / "all_locales.json").read_text(encoding="utf-8"))
    themes = json.loads((shell_dir / "themes.json").read_text(encoding="utf-8"))
    fixtures = json.loads((shell_dir / "fixtures.json").read_text(encoding="utf-8"))
    csp = (shell_dir / "csp.txt").read_text(encoding="utf-8").strip()
    mock_js = (ROOT / "ui-test" / "mock.js").read_text(encoding="utf-8")

    init_data = (
        "window.__MOCK_LOCALES = " + json.dumps(all_locales, ensure_ascii=False) + ";\n"
        + "window.__MOCK_THEMES = " + json.dumps(themes, ensure_ascii=False) + ";\n"
        + "window.__MOCK_FIXTURE = " + json.dumps(fixtures, ensure_ascii=False) + ";\n"
    )

    with conf.LocalAssetServer(
        shell_dir,
        html_csp=csp,
        extra_routes=make_extra_routes(shell_dir),
    ) as srv:
        with conf.UiConformanceSession(
            "caelmark",
            srv.base_url,
            viewport=(1280, 800),
            init_scripts=[init_data, mock_js],
        ) as sess:
            page = sess.page
            page.goto(f"{srv.base_url}/")
            sess.wait_js(page, "() => Boolean(window.CaelI18n && window.__MOCK && document.getElementById('btn-menu-about'))")

            sess.step("boot document under strict CSP and verify Atkinson fonts")
            assert "Welcome to CaelMark" in page.locator("#doc-content h1").inner_text()
            conf.assert_standard_toolbar(
                page,
                expect_standard_actions=True,
                expect_secondary_ids=["btn-back", "btn-fwd"],
                expect_zoom=True,
                expect_save_absent=True,
            )
            conf.assert_atkinson_fonts_loaded(
                page,
                ui_selector="#toolbar",
                mono_selector="#doc-content pre code",
                expect_mono=True,
            )
            conf.assert_no_raw_i18n_leaks(page, extra_prefixes=("caelmark",))

            sess.step("GFM alerts preserve svg icons and Arabic preview gets dir=auto")
            assert page.locator(".markdown-alert-note .markdown-alert-title svg").count() >= 1
            assert page.locator(".markdown-alert-warning .markdown-alert-title svg").count() >= 1
            arabic_dir = page.evaluate(
                "() => { const p = [...document.querySelectorAll('#doc-content p')].find(el => /[\\u0600-\\u06FF]/.test(el.textContent || '')); return p ? (p.getAttribute('dir') || '') : ''; }"
            )
            assert arabic_dir == "auto", f"expected dir=auto on Arabic paragraph, got {arabic_dir!r}"

            sess.step("Preferences: alphabetical sort, globe icon, 66 locales, RTL/LTR isolation, plurals")
            page.keyboard.press("Control+,")
            sess.wait_js(page, "() => !document.getElementById('prefs-modal').classList.contains('hidden')")
            conf.assert_prefs_categories_sorted(page)
            page.click('[data-prefs-tab="language"]')
            sess.wait_js(page, "() => Boolean(document.getElementById('pref-language-select'))")
            conf.assert_66_locale_selector(page)
            page.locator("#pref-language-select").focus()
            page.select_option("#pref-language-select", "ar")
            sess.wait_js(page, "() => document.documentElement.lang === 'ar' && document.documentElement.dir === 'rtl'")
            assert page.evaluate("() => document.activeElement && document.activeElement.id === 'pref-language-select'")
            conf.assert_prefs_categories_sorted(page)
            conf.assert_66_locale_selector(page)
            conf.assert_rtl_chrome_and_ltr_isolates(
                page,
                ltr_selectors=["#doc-content pre", "#source-view"],
                expected_lang="ar",
            )
            page.select_option("#pref-language-select", "ur")
            sess.wait_js(page, "() => document.documentElement.lang === 'ur' && document.documentElement.dir === 'rtl'")
            conf.assert_prefs_categories_sorted(page)
            conf.assert_66_locale_selector(page)
            conf.assert_rtl_chrome_and_ltr_isolates(
                page,
                ltr_selectors=["#doc-content pre", "#source-view"],
                expected_lang="ur",
            )
            page.select_option("#pref-language-select", "ar")
            sess.wait_js(page, "() => document.documentElement.lang === 'ar' && document.documentElement.dir === 'rtl'")
            # Alert icon SVG preserved and title localized in Arabic.
            assert page.locator(".markdown-alert-note .markdown-alert-title svg").count() >= 1
            note_title_ar = page.locator(".markdown-alert-note .markdown-alert-title").inner_text().strip()
            assert note_title_ar and note_title_ar != "Note", note_title_ar

            def switch_locale(code: str) -> None:
                page.select_option("#pref-language-select", code)
                sess.wait_js(page, "(c) => document.documentElement.lang === c", arg=code)

            conf.assert_cldr_plurals(page, "caelmark.count.words", switch_locale)
            switch_locale("de-CH")
            conf.assert_prefs_categories_sorted(page)
            conf.assert_66_locale_selector(page)
            conf.assert_de_ch_zero_eszett(page, all_locales["de-CH"]["strings"])
            switch_locale("en-GB")
            assert page.evaluate("() => window.CaelI18n.t('caelmark.prefs.color_theme')") == "Colour Theme"
            page.select_option("#pref-language-select", "system")
            sess.wait_js(page, "() => document.documentElement.lang === 'en-US' && document.documentElement.dir === 'ltr'")

            sess.step("Appearance: 12 themes, BiDi warnings, forced-colors & reduced-motion")
            page.click('[data-prefs-tab="appearance"]')
            conf.assert_12_themes_and_localized_names(page, "#pref-color-theme", expect_localized_default_diff=False)
            page.evaluate("""() => {
                window.__MOCK.themeWarnings = [{ file: 'shared/bad\\u202E.css', message: 'Skipped.' }];
            }""")
            page.click("#btn-themes-reload")
            sess.wait_js(page, "() => document.getElementById('pref-themes-warnings').innerText.includes('shared/bad.css')")
            conf.assert_no_bidi_override_leaks(page)
            page.select_option("#pref-color-theme", "nord")
            sess.wait_js(page, "() => document.getElementById('theme-css').getAttribute('href').includes('id=nord')")
            conf.assert_forced_colors_and_reduced_motion(page)

            sess.step("Reading & Fonts regression test (makeFontCollator) + separate UI/content/code fonts")
            page.click('[data-prefs-tab="reading"]')
            sess.wait_js(page, "() => Boolean(document.getElementById('pref-ui-font'))")
            sess.wait_js(page, "() => Array.from(document.querySelectorAll('#pref-ui-font option')).some(o => o.value === 'Arial')")
            page.select_option("#pref-ui-font", "Arial")
            page.select_option("#pref-body-font", "Georgia")
            page.select_option("#pref-code-font", "Consolas")
            sess.wait_js(page, "() => document.documentElement.style.getPropertyValue('--ui-font').includes('Arial')")
            sess.wait_js(page, "() => document.documentElement.style.getPropertyValue('--body-font').includes('Georgia')")
            sess.wait_js(page, "() => document.documentElement.style.getPropertyValue('--code-font').includes('Consolas')")
            page.select_option("#pref-ui-font", "default")
            page.select_option("#pref-body-font", "default")
            page.select_option("#pref-code-font", "default")
            page.keyboard.press("Escape")
            sess.wait_js(page, "() => document.getElementById('prefs-modal').classList.contains('hidden')")

            sess.step("Outline TOC toggle, View Source (LTR), and Split View live preview")
            assert page.locator("#toc-sidebar .toc-item").count() >= 1
            page.click("#btn-source")
            sess.wait_js(page, "() => !document.getElementById('source-view').classList.contains('hidden')")
            assert page.locator("#source-view").get_attribute("dir") == "ltr"
            page.click("#btn-source")
            page.click("#btn-mode-split")
            sess.wait_js(page, "() => document.documentElement.getAttribute('data-view-mode') === 'split'")
            sess.wait_js(page, "() => Boolean(document.getElementById('editor-textarea'))")
            assert page.locator("#editor-pane").get_attribute("dir") == "ltr"
            assert page.evaluate("() => getComputedStyle(document.getElementById('editor-textarea')).direction") == "ltr"
            page.fill("#editor-textarea", "# Updated\n\nLive preview check.")
            sess.wait_js(page, "() => document.getElementById('doc-content').innerText.includes('Live preview check.')")
            page.click("#btn-mode-read")
            sess.wait_js(page, "() => document.documentElement.getAttribute('data-view-mode') === 'read'")

            sess.step("Compare Diff modal (Raw & Rendered Prose)")
            page.evaluate("() => window.__MOCK.calls.length")
            page.keyboard.press("Control+k")
            sess.wait_js(page, "() => !document.getElementById('palette-modal').classList.contains('hidden')")
            page.fill("#palette-input", ">Compare")
            sess.wait_js(page, "() => document.querySelectorAll('.palette-item').length >= 1")
            page.locator(".palette-item").first.click()
            sess.wait_js(page, "() => !document.getElementById('diff-modal').classList.contains('hidden')")
            assert "Old line" in page.locator("#diff-modal").inner_text()
            page.keyboard.press("Escape")
            sess.wait_js(page, "() => document.getElementById('diff-modal').classList.contains('hidden')")

            sess.step("About modal (v0.20.0) and Command Palette focus trap")
            page.click("#btn-menu-about")
            sess.wait_js(page, "() => !document.getElementById('about-modal').classList.contains('hidden')")
            assert "0.20.0" in page.locator("#about-modal").inner_text()
            page.keyboard.press("Escape")
            sess.wait_js(page, "() => document.getElementById('about-modal').classList.contains('hidden')")

            page.locator("#btn-menu-commands").focus()
            page.keyboard.press("Control+k")
            sess.wait_js(page, "() => !document.getElementById('palette-modal').classList.contains('hidden')")
            page.fill("#palette-input", "@dracula")
            assert "Dracula" in page.locator(".palette-item").first.inner_text()
            conf.assert_modal_a11y_and_focus_trap(
                page,
                "#palette-modal",
                "#workspace",
                trigger_selector="#btn-menu-commands",
                expected_role="dialog",
                press_escape_to_close=True,
            )

            conf.assert_no_raw_i18n_leaks(page, extra_prefixes=("caelmark",))
            conf.assert_no_bidi_override_leaks(page)
            conf.assert_zero_errors(sess, page)

    print("CAELMARK TIER 2 UI CHECKS PASSED", flush=True)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--shell-dir", type=Path, default=None)
    args = ap.parse_args()
    if args.shell_dir is not None:
        return run_suite(args.shell_dir)
    with tempfile.TemporaryDirectory(prefix="caelmark-ui-shell-") as td:
        out = Path(td)
        emit_shell(out)
        return run_suite(out)


if __name__ == "__main__":
    sys.exit(main())
