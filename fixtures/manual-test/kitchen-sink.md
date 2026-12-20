---
title: CaelMark Kitchen Sink Test Fixture
author: CaelMark Team
date: 2026-12-15
status: Ready for Manual QA
tags:
  - markdown
  - gfm
  - katex
  - mermaid
---

# CaelMark Kitchen Sink Test Fixture

This document exercises **every Markdown, rendering, protocol, security, hover-preview, View Source, and Print feature** in CaelMark.

> [!NOTE]
> Verify the **Reading Stats ribbon** right above this document (showing filename, word count, and reading time), the `CaelMark - kitchen-sink.md` titlebar with the **MD** icon, the **Metadata** strip (YAML frontmatter plus filename/full path), and toggle **Outline** (`Ctrl+Shift+O`) to confirm `h1`–`h4` headings appear in the sidebar while `h5`/`h6` are omitted.

---

## Inline Formatting & Smart Punctuation Check

- **Bold**, *italic*, ***bold italic***, ~~strikethrough~~, `inline_code()`, and ==plain equality==.
- Chemical subscript H~2~O and mathematical superscript 2^10^ = 1024.
- Smart punctuation is **OFF** by default, so these must remain straight ASCII:
  - `"double quotes"` and `'single quotes'`
  - Double dash `--`, triple dash `---`, and three dots `...`
- Autolinks: https://www.rust-lang.org and <mailto:dev@example.com>
- Footnote reference right here[^1], plus a multi-paragraph footnote[^details].

## Headings Depth & Duplicate Slug Check

### Level 3 Heading (Included in TOC)

#### Level 4 Heading (Included in TOC)

##### Level 5 Heading (Omitted from TOC)

###### Level 6 Heading (Omitted from TOC)

## Notes

First `Notes` heading (`#notes`).

## Notes

Second `Notes` heading (`#notes-1`) to confirm duplicate heading IDs deduplicate cleanly between rendered anchors and the TOC sidebar.

---

## GitHub Alerts

> [!NOTE]
> Useful information that users should know, even when skimming content.

> [!TIP]
> Helpful advice for doing things better or more easily (`Ctrl+Shift+T` cycles themes).

> [!IMPORTANT]
> Key information users need to know to achieve their goal.

> [!WARNING]
> Urgent info that needs immediate user attention to avoid problems.

> [!CAUTION]
> Advises about risks or negative outcomes of certain actions.

> Standard blockquote with nested quote:
> > "Simplicity is prerequisite for reliability." — Edsger W. Dijkstra

---

## Tables, Lists & Task Lists

### GFM Alignment Table

| Feature | Status | Shortcut / Protocol | Alignment |
| :--- | :---: | :--- | ---: |
| View Source | Done | `Ctrl+U` | 100% |
| Find in Page | Done | `Ctrl+F` | 100% |
| Outline / TOC | Done | `Ctrl+Shift+O` | 100% |
| Print Preview | Done | `Ctrl+P` | 100% |

### Nested Lists & Read-Only Task Lists

1. First ordered item
   - Nested bullet
   - [x] Completed task (checkbox should be disabled / read-only)
   - [ ] Pending task
2. Second ordered item

### Description List

CaelMark
: Fast single-binary Windows Markdown viewer built with `tao`, `wry`, and `comrak`.

WebView2
: Built-in Edge runtime on Windows 10/11 used for rendering and Print Preview.

---

## Syntax Highlighting & Code Blocks

Hover any code block below to verify the **Copy** button appears in the top-right corner, and cycle **Light / Dark** (`Ctrl+Shift+T`) to confirm code colors update immediately without re-parsing.

```rust
use std::path::Path;

pub fn greet(path: &Path) -> String {
    format!("Viewing {}", path.display())
}
```

```typescript
interface ViewerOptions {
  theme: "system" | "light" | "dark";
  zoomPercent: number;
}

export const defaults: ViewerOptions = { theme: "system", zoomPercent: 100 };
```

```toml
[package]
name = "caelmark"
edition = "2021"
```

```powershell
Get-ChildItem -Filter *.md | Select-Object Name, Length
```

```sql
SELECT id, title, updated_at
FROM documents
WHERE status = 'published'
ORDER BY updated_at DESC;
```

### Long Unbroken Line (Screen Scroll vs. Print Wrap)

```text
https://example.com/very/long/unbroken/path/segment_01/segment_02/segment_03/segment_04/segment_05/segment_06/segment_07/segment_08/segment_09/segment_10/verify_horizontal_scroll_on_screen_and_wrapping_when_printing
```

### View Source JSON Escaping Check

```html
<!-- Raw Markdown containing closing script tags must not break View Source JSON -->
<div data-test="safe"></script><script>alert('should-not-run-from-json')</script></div>
```

---

## Offline LaTeX Math (KaTeX)

Inline math: $e^{i\pi} + 1 = 0$, quadratic formula $x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$, and matrix norm $\|A\|_F$.

Display math (`$$...$$`):

$$
\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}
$$

Fenced `math` block:

```math
\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}
```

---

## Mermaid Diagrams

Switch between Light and Dark mode (`Ctrl+Shift+T`) to confirm both diagrams re-theme automatically.

```mermaid
graph TD
    A[Explorer: Double-click .md] --> B[CaelMark Rust Backend]
    B --> C[comrak + syntect + ammonia]
    C --> D[CSP-Nonced HTML via mdapp://]
    D --> E[WebView2 Offline Render]
```

```mermaid
sequenceDiagram
    participant User
    participant WebView2
    participant Rust
    User->>WebView2: Hover relative link
    WebView2->>Rust: IPC preview_link
    Rust-->>WebView2: Resolved path + kind
    WebView2-->>User: Bottom-left preview pill
```

---

## Benign Raw HTML & SVG

<details open>
<summary>Expandable HTML &lt;details&gt; block (open by default)</summary>

<div align="center">
  Centered HTML block with <kbd>Ctrl</kbd> + <kbd>P</kbd>, <mark>highlighted text</mark>, and inline SVG:
</div>

<p align="center">
  <svg viewBox="0 0 180 36" width="180" height="36" xmlns="http://www.w3.org/2000/svg">
    <rect x="1" y="1" width="178" height="34" rx="6" fill="#0969da" stroke="#0550ae"/>
    <text x="90" y="23" text-anchor="middle" fill="#ffffff" font-family="Segoe UI, sans-serif" font-size="13" font-weight="600">Inline SVG Preserved</text>
  </svg>
</p>

<table style="width: 100%">
  <thead>
    <tr><th colspan="2">Raw HTML Table with Colspan</th></tr>
  </thead>
  <tbody>
    <tr><td>Row 1, Cell 1</td><td style="text-align: right; font-weight: bold">Right Bold</td></tr>
  </tbody>
</table>

</details>

---

## HTML Sanitization & Security Check

Everything dangerous immediately below is deliberately embedded to test `ammonia` + CSP sanitization. In Rendered mode:
- **No alert box may pop up.**
- The `<iframe>`, `<object>`, `<embed>`, `<style>`, and `<form>` must **not** appear or apply (`body` must NOT turn magenta).
- The `<img>` below must still render without an `onerror` attribute, and the `<a>` below must have its `javascript:` `href` and `onclick` stripped.

<script>alert('XSS FAILURE: script tag executed!');</script>
<style>body { background: magenta !important; }</style>
<iframe src="https://example.com" title="Should be stripped"></iframe>
<object data="data:text/html,fail"></object>
<embed src="data:text/html,fail">
<form action="https://example.com"><button>Stripped Form</button></form>

Sanitized image (should load `sample-diagram.svg` cleanly with no `onerror`):
<img src="sample-diagram.svg" alt="Sanitized relative SVG" onerror="alert('XSS FAILURE: onerror ran!')" width="260">

Sanitized anchor (should have no `javascript:` href or `onclick`):
<a href="javascript:alert('XSS FAILURE: javascript url ran!')" onclick="alert('XSS FAILURE: onclick ran!')">Sanitized unsafe link (inert)</a>

---

## Local & Remote Images (`mdfile://`)

1. **Relative SVG (`sample-diagram.svg`):**

   ![Relative SVG](sample-diagram.svg)

2. **Relative PNG with spaces in path (`<assets/sample badge.png>`):**

   ![PNG with spaces](<assets/sample badge.png>)

3. **Parent traversal (`../manual-test/sample-diagram.svg`):**

   ![Parent traversal SVG](../manual-test/sample-diagram.svg)

4. **`.git`-root relative path (`/fixtures/manual-test/sample-diagram.svg`):**

   ![Git-root SVG](/fixtures/manual-test/sample-diagram.svg)

5. **Adaptive `<picture>` with `<source media="(prefers-color-scheme: dark)">`:**

   <picture>
     <source media="(prefers-color-scheme: dark)" srcset="sample-diagram.svg">
     <img src="assets/sample badge.png" alt="Adaptive picture switching with theme">
   </picture>

6. **Blocked UNC image (`\\fileserver\share\blocked.png`) — should NOT load (broken/empty alt only):**

   ![Blocked UNC image](<\\fileserver\share\blocked.png>)

7. **Remote HTTPS image (loads when online; blocked immediately when _Preferences → Security → Strict Offline Mode_ is enabled):**

   ![Remote HTTPS badge](https://img.shields.io/badge/CaelMark-Remote%20HTTPS%20Image-0969da)

8. **Blocked plaintext HTTP image (always blocked by CSP):**

   ![Blocked HTTP image](http://example.com/blocked-http.png)

   > [!TIP]
   > Click any loaded local image or Mermaid diagram above to test the **full-screen Lightbox** (`Esc` or click backdrop to close).

---

## Links & Hover Preview Matrix

Hover each link below to verify the bottom-left preview pill (and hover near the bottom-left edge of the window to verify it flips to bottom-right). Test both **left-click** and **middle-click** (and **mouse Back/Forward thumb buttons** after navigating):

- **Section anchor (middle-click opens a new tab at that section without scrolling this tab):** [Jump to Mermaid Diagrams](#mermaid-diagrams)
- **Duplicate heading anchor (also tests mouse Back/Forward across anchor jumps):** [Jump to Second Notes](#notes-1)
- **Relative Markdown with fragment (middle-click opens a new tab; left-click tests Back/Forward & mouse thumb buttons):** [Open Linked Companion Page](linked-page.md#from-kitchen-sink)
- **Missing Markdown target (hover shows Missing + `(not found)`; middle-click warns without spawning an empty tab or window):** [Missing Target Test](does-not-exist.md)
- **External HTTPS (opens in default browser; prompts if _Confirm before opening external links_ is enabled):** [Rust Language Website](https://www.rust-lang.org)
- **External Mailto (prompts if _Confirm before opening external links_ is enabled):** [Email Example](mailto:example@example.com)
- **Allowlisted local file (opens in default handler by default; reveals in Explorer when disabled or removed in _Preferences → Security_):** [Open sample-notes.txt](sample-notes.txt)
- **Unlisted custom extension (reveals in Explorer by default; opens in default handler if `xyz` is added in _Preferences → Security_):** [Reveal sample-custom.xyz](sample-custom.xyz)
- **Hard-blocked dangerous extension (always reveals in Explorer; trying to add `ps1` in _Preferences → Security_ shows a blocked warning):** [Blocked script sample-blocked.ps1](sample-blocked.ps1)
- **Local folder (opens folder in Explorer):** [Open assets folder](assets)
- **Blocked UNC link (hover shows Blocked, click does nothing):** [Blocked UNC Share](<\\fileserver\share\secret.md>)

---

## Manual Verification Checklist

- [ ] **Titlebar, Icon & Top Reading Stats Ribbon:** Confirm `CaelMark - kitchen-sink.md` title order, refined cyan/obsidian **MD** icon, reading stats ribbon above the document, and **Metadata** strip showing YAML fields plus filename/full path.
- [ ] **Menu Bar (`File` / `Edit` / `View` / `About`) & Context Menu:** Test **Copy Path**, **Copy as HTML**, **Export Standalone HTML…**, **Reveal in Explorer**, **Open File…** (`Ctrl+O`), **Recent Files**, toolbar **Reload** button, **Always on Top** (`Ctrl+Shift+P`), right-click context menu, and **About → Check for Updates…**.
- [ ] **Tabs, Middle-Click & Mouse Navigation:** Test **New Tab** (`Ctrl+T`), **Close Tab** (`Ctrl+W`), **Always show tab bar**, middle-clicking `#anchor` / `.md` / missing links (plus foreground/background tab preference), and mouse Back/Forward thumb buttons across both `.md` links and `#anchor` jumps.
- [ ] **Preferences Modal (`File → Preferences…` / `Ctrl+,`):** Switch through all 6 tabs (**Appearance**, **Reading & Fonts**, **Behavior**, **Security**, **Print**, **Windows**) and confirm the dialog keeps a fixed size without jumping.
- [ ] **Themes, Mica & Scrollbars:** Switch **Theme Mode** (`System` / `Light` / `Dark`, `Ctrl+Shift+T`) and **Color Themes**, toggle **Match titlebar color** and **Windows 11 Mica**, and confirm scrollbars and Mermaid diagrams match the active theme.
- [ ] **Security Tab:** Toggle **Strict Offline Mode** (confirm remote HTTPS image blocks/restores live), toggle **Confirm before opening external links**, and test customizing/resetting **Allowed File Extensions** (`xyz`, rejecting `ps1`).
- [ ] **Outline Sidebar (`Ctrl+Shift+O`):** Confirm `h1`–`h4` headings scroll cleanly into view with scroll-spy highlight.
- [ ] **View Source (`Ctrl+U`):** Confirm line numbers, selected Code font, Word Wrap toggle, Copy Raw Markdown, and scroll % sync.
- [ ] **Find in Page (`Ctrl+F`):** Search `CaelMark` in both Rendered and Source views; test `Enter` / `Shift+Enter` / `Esc`.
- [ ] **Zoom (`Ctrl+=` / `Ctrl+-` / `Ctrl+0` / `Ctrl+Wheel`) & Lightbox:** Confirm `50%`–`300%` scaling and click-to-zoom lightbox on images and Mermaid diagrams.
- [ ] **Live Auto-Reload, Toolbar Toggle (`Ctrl+B`) & Fullscreen (`F11`):** Edit and save this file externally to verify scroll-preserving reload, and verify distraction-free toggle.
- [ ] **Print Preview (`File → Print…` / `Ctrl+P`):** Configure **Force Light Theme**, **Print Font Scale**, **Page Margins**, **Wrap Long Code Lines**, and **Include YAML Frontmatter** in Preferences → Print, then open Edge Print Preview.

[^1]: Footnotes render at the bottom with working back-reference links.
[^details]: Multi-line footnote content:

    Second paragraph inside a footnote works cleanly in GFM/Comrak.
