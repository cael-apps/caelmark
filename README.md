# CaelMark

**A fast, single-binary offline Markdown viewer and editor for Windows and Linux written in Rust.**

Open `.md`, `.markdown`, `.mdown`, and `.mkd` files directly from your file manager with full offline CommonMark/GFM fidelity, syntax highlighting, LaTeX math, Mermaid diagrams, View Source, and clean print-to-PDF output—in a single **~7 MB** portable binary with zero Electron or Node.js runtime overhead.

## Screenshots

| Light Mode | Dark Mode |
| --- | --- |
| ![CaelMark Light](docs/screenshots/light.png) | ![CaelMark Dark](docs/screenshots/dark.png) |

## Highlights

- **Single Portable Binary (~7 MB):** Pure Rust backend (`tao`, `wry`, `comrak`, `syntect` + `two-face`, `ammonia`, `notify`, DirectWrite on Windows / Fontconfig on Linux) using WebView2 on Windows and WebKitGTK 4.1 on Linux. Supports x64 and ARM64 on both Windows and Linux.
- **100% Offline & Zero Telemetry:** KaTeX (`0.19.1`, including WOFF2 fonts) and Mermaid (`11.17.2`) are embedded in the binary and injected lazily only when a document uses math or diagrams. No background network calls.
- **Full Modern Markdown Fidelity:**
  - CommonMark + GFM tables, interactive task lists (`- [ ]` ↔ `- [x]` in Read and Split views), strikethrough, autolinks, footnotes, superscript/subscript, description lists, heading anchors, and YAML frontmatter (collapsible metadata strip).
  - Extended syntax highlighting via `syntect` + `two-face` (`OneHalfLight` / `OneHalfDark`) with instant theme recoloring and hover Copy buttons.
  - GitHub Alerts (`[!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`) with inline SVG icons.
  - Benign raw HTML (`<details>`, `<table>`, `<picture>`, `<kbd>`, `<sub>`, `<sup>`, inline `<svg>`) preserved; smart punctuation off by default.
- **Reader-First UX:**
  - True-black Dark mode, crisp Light mode, OS `System` theme syncing (titlebar/Mica on Windows, `gsettings`/GTK theme on Linux, CSS, syntax palette, Mermaid, and WebView), plus 12 built-in themes (`Default`, `Catppuccin`, `Dracula`, `GitHub`, `Gruvbox`, `High Contrast`, `Nord`, `One Dark`, `Paper`, `Sepia`, `Solarized`, `Tokyo Night`) with hardened dual-directory drop-in `.css` files (`%APPDATA%\Cael\CaelMark\themes\` and shared `%APPDATA%\Cael\themes\` on Windows; `~/.config/cael/caelmark/themes/` and shared `~/.config/cael/themes/` on Linux; **Open Themes Folder**, **Export Current Theme…**, **Reload Themes**), and offline bundled **Atkinson Hyperlegible Next** & **Atkinson Hyperlegible Mono** variable fonts (SIL OFL 1.1) plus drop-in `fonts/` with separate **UI Font**, **Content Font**, and **Monospace Font** pickers under **Preferences → Reading & Fonts**.
  - Optional **Tabbed View** (single-instance Named Pipe on Windows / `0600` Unix domain socket on Linux when **Open files in tabs** is enabled, toggleable back to separate windows, plus `--new-window`), with **drag-and-drop** / keyboard (`Alt+Shift+Left`/`Right`) tab reordering and **Session Restore & Per-File Scroll Memory** (both independently toggleable under **Preferences → Behavior**).
  - **Always-on-Top** window pin (`Ctrl+Shift+P`).
  - Drag-resizable **Sidebar** (persisted width `180`–`520` px) with **Outline / TOC** (`h1`–`h4`, independent `10`–`20` px font size, active-section scroll-spy, clickable `#` anchor links, **Backlinks**), filterable **Workspace Files** tree (`Ctrl+Shift+E`, scoped to `.git` root or current folder), **Workspace Full-Text Search** (`Ctrl+Shift+F`), and offline **Links Audit** (`Ctrl+Shift+L`) catching broken file links, missing `#anchors`, broken `[[wiki-links]]`, and missing local images without network requests.
  - Near-fullscreen **Compare** overlay (**View → Compare…**, Command Palette `> Compare…` / `> Diff vs. Git HEAD`, CLI `caelmark --diff a.md b.md`) comparing unsaved edits, Git `HEAD`, open tabs, or any two local files with both **Raw Line Diff** and sanitized **Rendered Prose Diff** (`<ins>`/`<del>` highlights with non-color-only badges) plus side swapping.
  - Zero-toolchain **Slide Deck Mode** (`Shift+F5`, **View → Present as Slides**) splitting on top-level `---` dividers with speaker notes (`<!-- notes: ... -->`), thumbnail grid overview (`G`), Mermaid/KaTeX/theme inheritance, and keyboard navigation.
  - Keyboard-first **Command Palette** (`Ctrl+K`) to jump to document headings (`#`), open workspace/recent files, switch color themes (`@`), or run commands (`>`).
  - Screen-reader and keyboard accessibility support (skip-to-content link, ARIA roles/menus/tabs/live announcements, modal focus trapping, visible `:focus-visible` indicators, **Boost UI Contrast**, Forced Colors support, and `prefers-reduced-motion` support).
  - Optional **Split-Pane Markdown Editor** (`Read` / `Split` / `Edit`, `Ctrl+E`): zero editor DOM/listener overhead in Read mode; pure vanilla JS/CSS monospace editor with synced line-number gutter, formatting toolbar, **Smart HTML-to-Markdown Paste** (`Ctrl+V` with `ammonia` sanitization, `Ctrl+Shift+V` for plain text, opt-out under **Preferences → Editor**), vault-free inline autocomplete (`](`, `![](`, `[[`, `#`), line ergonomics (`Alt+Up`/`Alt+Down`, `Ctrl+Shift+D`, `Ctrl+/`), GFM table cell navigation (`Tab`/`Shift+Tab`), row/column actions, **Format Markdown**, multi-line indent/outdent, smart list/task/blockquote continuation, inline **Find & Replace** (`Ctrl+H`), clipboard/drag-drop image saving, drag-/keyboard-resizable divider (`split_ratio`), bidirectional `data-sourcepos` scroll-sync, and live Rust-sanitized preview (`comrak` + `syntect` + `ammonia`) with atomic saves, `CRLF`/`LF` + UTF-8 BOM preservation, dirty indicators (`●`), untitled tabs (`Ctrl+N`), and external-change conflict protection.
  - Line-numbered **View Source** (`Ctrl+U`) with word-wrap toggle, Copy Raw Markdown, and scroll-position sync.
  - Floating **Find in Page** (`Ctrl+F`) across Rendered and Source views.
  - Browser-style **Link Hover Preview** pill (with missing-target detection), click-to-zoom/pan **Lightbox** for images and Mermaid diagrams (with **Save SVG…** / **Save PNG…** diagram export and **Save Image…** for local images, plus hover buttons on diagrams), **Ctrl+Click** / middle-click to open links in a new tab (or new window when tabs are disabled), and **Shift+Click** to open in a new window.
  - Live **auto-reload** on disk changes (including atomic editor temp-file renames) plus `Ctrl+R` / `F5` manual reload.
  - **Export Standalone / Portable HTML…** (self-contained `.html` with active theme & optional inlined images), **Copy as Rich Text (HTML)**, **Print / Save as PDF** (with Force Light mode, print font scale, `@page` margin presets, code-line wrapping, frontmatter cover header, and page-number footer toggles), and headless CLI commands (`--export-html`, `--export-pdf`, `--diff`).
  - Lightweight **About** dialog with an opt-in **Check for Updates…** button (zero background/startup network requests).
  - **Offline-First Localization:** 66 embedded locales (59 full base locales + 7 sparse regional deltas, excluding `ru` and `he`), RTL chrome layout mirroring (`ar`, `fa`, `ur`), live language switching under **Preferences → Language** (with localized `Default` / `High Contrast` theme names and locale-aware alphabetical ordering for **Preferences** categories and Language/Color Theme/Font pickers via `Intl.Collator`), and user drop-in `.json` catalogs.
- **No-Admin Desktop Integration:** Per-user `HKCU\Software\Classes` registration on Windows and XDG `.desktop` + `xdg-mime` registration (`~/.local/share/applications/caelmark.desktop`) on Linux for `.md`, `.markdown`, `.mdown`, and `.mkd`, plus `--register` / `--unregister` CLI flags.

---

## Security Model

Opening untrusted READMEs and downloaded `.md` files should be safe by default:

1. **HTML Sanitization:** Raw HTML is filtered in Rust via `ammonia`, stripping `<script>`, `<iframe>`, `<object>`, `<embed>`, `<style>`, `<form>`, all `on*=` event handlers, and `javascript:` / `vbscript:` / `data:` URLs, while prefixing untrusted HTML `id` attributes with `user-content-` to prevent DOM clobbering.
2. **Strict CSP with Per-Render Nonce:** Every document render generates a fresh 128-bit cryptographic nonce (`default-src 'none'; script-src 'nonce-<nonce>'; connect-src 'none'; frame-src 'none'; object-src 'none'`).
3. **Confined Local Media (`mdfile://`):** Only allowlisted image/media extensions (`png`, `jpg`, `jpeg`, `gif`, `webp`, `svg`, `bmp`, `ico`, `avif`, `tiff`) are served with `X-Content-Type-Options: nosniff`. Requests are confined to the `.git` repository root (or up to 2 non-root parent directories outside a repo).
4. **UNC & Device Path Blocking:** UNC network shares (`\\server\share\...`, `//server/share/...`) and raw device paths (`\\?\GLOBALROOT\...`, `\\.\...`) are blocked before filesystem canonicalization across embedded images, `<picture>` `srcset`, links, and file launches to prevent unintended SMB/NTLM leakage.
5. **Safe Non-Markdown Links & Hard Blocklist:** By default, allowlisted document/media/archive extensions open in their default Windows handler, while anything outside the allowlist—and all dangerous executable, script, shortcut, or macro formats (always blocked, non-overridable)—reveals safely in File Explorer (`explorer /select,...`) rather than launching. You can customize the allowlist or disable direct opening entirely under **Preferences → Security**.
6. **Strict Offline Mode (Optional):** Enable **Strict Offline Mode** in **Preferences → Security** to strip `https:` from the CSP `img-src` directive so remote images and tracking pixels cannot make network requests.
7. **External Link Confirmation (Optional):** Enable **Confirm before opening external links** in **Preferences → Security** to prompt with the exact destination URL before opening `http://`, `https://`, or `mailto:` links.
8. **Safe Atomic Saves & Local-Only Drafts:** Unsaved editor buffers stay strictly in memory (never written to external temp or cache folders). Saving verifies target paths against UNC, device, reserved-name, and symlink/reparse escapes, preserves `CRLF`/`LF` line endings and UTF-8 BOM, enforces size limits, and writes via a same-directory temp file + `sync_all` + atomic rename with automatic cleanup on failure.
9. **Mermaid Diagram Isolation (Future Worker Migration):** Mermaid (`11.17.2`) renders with `securityLevel: "strict"`, `htmlLabels: false`, nonce-locked CSP, and strict SVG re-sanitization inside a Shadow DOM. Because Mermaid v11 briefly mounts a scratch layout container in the light DOM, migrating diagram rendering into a dedicated offline Web Worker is planned once Mermaid v13's DOM-free core matures (keeping `frame-src 'none'` intact).

---

## Installation & Usage

### Portable Binary

#### Windows
1. Download `caelmark-windows-x64.exe` (or `caelmark-windows-arm64.exe` for Windows ARM64) from [GitHub Releases](https://github.com/cael-apps/caelmark/releases) (rename to `caelmark.exe` if desired).
2. Run it directly, drop any `.md` file or folder onto the window, or launch from a terminal:
   ```powershell
   caelmark.exe path\to\README.md
   caelmark.exe path\to\folder
   caelmark.exe --diff before.md after.md
   caelmark.exe --export-html input.md -o out.html --inline-images --offline
   caelmark.exe --export-pdf input.md -o out.pdf --force-light --margins normal
   ```
   *(On headless Linux without an active display server, wrap `--export-pdf` with `xvfb-run`: `xvfb-run caelmark --export-pdf input.md -o out.pdf`.)*
3. To register `.md` / `.markdown` / `.mdown` / `.mkd` per-user (no admin required), either toggle **Default Markdown App** under **File → Preferences… → Windows** (or on the start screen), or run:
   ```powershell
   caelmark.exe --register
   caelmark.exe --unregister
   ```

#### Linux
Download packages or portable archives for `x64` (`amd64` / `x86_64`) or `arm64` (`aarch64`) from [GitHub Releases](https://github.com/cael-apps/caelmark/releases) (built on Debian 12 `bookworm` for broad Debian 12+ / Ubuntu / Fedora `glibc` compatibility):

- **Debian / Ubuntu (`.deb`):** Automatically installs GTK 3 / WebKitGTK 4.1 dependencies, the desktop entry, and icon:
  ```bash
  sudo apt install ./caelmark-linux-x64.deb
  ```
- **Fedora / RHEL / openSUSE (`.rpm`):**
  ```bash
  sudo dnf install ./caelmark-linux-x64.rpm
  ```
- **Portable Archive (`.tar.gz`):**
  1. Ensure WebKitGTK 4.1, GTK 3, and Fontconfig are installed (e.g., on Debian/Ubuntu: `sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0 fontconfig`).
  2. Extract `caelmark-linux-x64.tar.gz` (or `caelmark-linux-arm64.tar.gz`) and place `caelmark` on your `PATH` (e.g., `~/.local/bin/caelmark`).
  3. To register per-user Markdown MIME types (`~/.local/share/applications/caelmark.desktop`), toggle **Default Markdown App** under **File → Preferences… → Desktop**, or run:
     ```bash
     caelmark --register
     caelmark --unregister
     ```

### Winget (Windows, once published)
```powershell
winget install Cael.CaelMark
```

### Localization

CaelMark embeds **66 built-in locales** completely offline (**59 full base locales + 7 sparse regional deltas**, explicitly excluding `ru` and `he`; gzip-compressed at build time), keeping code blocks, KaTeX math, Mermaid diagrams, View Source, the Markdown editor, and diff tables LTR-isolated even under RTL (`ar`, `fa`, `ur`):

- **Americas & English:** `en-US` (base), `en-GB` (delta → `en-US`), `en-CA` (delta → `en-US`), `en-AU` (delta → `en-GB`), `es-ES`, `es-419` (delta → `es-ES`), `fr-FR`, `fr-CA` (delta → `fr-FR`), `de-DE`, `de-CH` (delta → `de-DE`), `pt-BR`, `pt-PT` (delta → `pt-BR`), `ht`
- **Europe:** `uk`, `pl`, `nl`, `it`, `fi`, `sv`, `nb`, `da`, `cs`, `tr`, `el`, `hu`, `ro`, `ca`, `sk`, `bg`, `hr`, `sr`, `sl`, `lt`, `lv`, `et`, `sq`, `is`, `eu`, `gl`
- **Middle East & Caucasus (RTL noted):** `ar` (RTL), `fa` (RTL), `ka`, `az`
- **Africa:** `sw`, `af`, `am`, `ha`, `yo`
- **Asia (RTL noted):** `ja`, `ko`, `zh-CN`, `zh-TW`, `hi`, `bn`, `ur` (RTL), `ta`, `te`, `mr`, `gu`, `pa`, `kk`, `id`, `ms`, `fil`, `vi`, `th`

Open **Preferences → Language** (`Ctrl+,`, identified by a globe icon; preference categories are sorted alphabetically for the active locale) to switch languages immediately without restarting, keep **System default** active to follow your OS locale, inspect any catalog load warnings, reload drop-in files (**Reload Locales**), open your locales folder (**Open Locales Folder**), or export a JSON catalog (**Export Translation Template…** as `caelmark-en-US.json`, or **Export Current Locale…**). The built-in `Default` and `High Contrast` theme names are localized in Preferences and the Command Palette while named palette themes and custom user `.css` themes keep their names.

Place custom `<tag>.json` drop-in catalogs (named by canonical BCP 47 tag, e.g. `fr.json`) in either directory:

- **App-specific:** `%APPDATA%\Cael\CaelMark\locales\` (Windows) / `~/.config/cael/caelmark/locales/` (Linux)
- **Shared publisher (all CaelApps):** `%APPDATA%\Cael\locales\` (Windows) / `~/.config/cael/locales/` (Linux)

All non-English built-in catalogs were initially AI-translated — native-speaker corrections are welcome via issues, pull requests, or local drop-in overrides; see [`locales/README.md`](locales/README.md).

CLI `--help` (along with `--register` / `--unregister` messages and CLI argument error prompts) follows your configured or OS locale, while `--version` stays English and headless `--export-html` / `--export-pdf` produce deterministic English output regardless of UI language.

### Data Locations
- Settings & recent files: `%APPDATA%\Cael\CaelMark\config.toml` (Windows) / `~/.config/cael/caelmark/config.toml` (Linux)
- Custom themes & CSS overrides: `%APPDATA%\Cael\CaelMark\themes\*.css` (shared publisher: `%APPDATA%\Cael\themes\*.css`) and `custom.css` (Windows) / `~/.config/cael/caelmark/themes/*.css` (shared publisher: `~/.config/cael/themes/*.css`) and `custom.css` (Linux)
- Drop-in custom fonts (`.woff2`, `.ttf`, `.otf`): `%APPDATA%\Cael\CaelMark\fonts\` and shared `%APPDATA%\Cael\fonts\` (Windows) / `~/.config/cael/caelmark/fonts/` and shared `~/.config/cael/fonts/` (Linux)
- Drop-in locale catalogs: `%APPDATA%\Cael\CaelMark\locales\*.json` and shared `%APPDATA%\Cael\locales\*.json` (Windows) / `~/.config/cael/caelmark/locales/*.json` and shared `~/.config/cael/locales/*.json` (Linux)
- WebView profile cache: `%LOCALAPPDATA%\Cael\CaelMark\WebView2` (Windows) / `~/.local/share/cael/caelmark/WebKit` (Linux)

---

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+N` | New untitled Markdown document (opens in Split/Edit mode) |
| `Ctrl+O` | Open file dialog |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / Save As… (atomic write preserving `CRLF`/`LF` and UTF-8 BOM) |
| `Ctrl+E` | Cycle View Mode (`Read` ↔ `Split` ↔ `Edit`) |
| `Ctrl+H` | Find & Replace in editor |
| `Ctrl+,` | Open Preferences dialog |
| `Ctrl+T` / `Ctrl+W` | New tab / close active tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Switch between open tabs |
| `Alt+Shift+Left` / `Alt+Shift+Right` | Reorder the focused tab left / right |
| `Ctrl+U` | Toggle View Source |
| `Ctrl+F` | Find in page |
| `Ctrl+K` | Open Command Palette (headings, workspace/recent files, themes, commands) |
| `Ctrl+Shift+O` | Toggle Outline / TOC sidebar |
| `Ctrl+Shift+E` | Toggle Workspace Files sidebar |
| `Ctrl+Shift+F` | Open Workspace Full-Text Search sidebar |
| `Ctrl+Shift+L` | Open Offline Links Audit sidebar |
| `Shift+F5` | Present document as Slide Deck (`---` dividers) |
| `Ctrl+Alt+Z` | Toggle Focus / Zen Mode |
| `Ctrl+Shift+T` | Cycle Theme (`System` / `Light` / `Dark`) |
| `Ctrl+Shift+P` | Toggle Always on Top |
| `Ctrl+B` / `F11` | Toggle toolbar (or **Bold** when focused inside editor) / Fullscreen |
| `Ctrl+I` | *Italic* (when focused inside editor) |
| `Ctrl+Shift+C` / `Ctrl+Shift+K` | Inline or fenced code / Insert link (when focused inside editor) |
| `Ctrl+Shift+V` | Paste plain text (bypass Smart HTML-to-Markdown paste) |
| `Alt+Up` / `Alt+Down` | Move current line or selection up / down (editor) |
| `Ctrl+Shift+D` | Duplicate current line or selection (editor) |
| `Ctrl+/` | Toggle HTML comment (`<!-- ... -->`) on line or selection (editor) |
| `Alt+Shift+F` | Format GFM table at cursor (editor) |
| `Tab` / `Shift+Tab` | Next/prev table cell (inside GFM table) or indent/outdent lines (editor) |
| `Ctrl+M` | Toggle editor `Tab` key moves focus (accessibility) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom in / out / reset (`50%`–`300%`) |
| `Ctrl+Wheel` | Zoom in / out |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward |
| `Ctrl+Click` / Middle-click | Open link in a new tab (or new window if tabs disabled) |
| `Shift+Click` | Open link in a new window |
| `Ctrl+R` / `F5` | Reload file from disk |
| `Ctrl+P` | Print / Save as PDF |
| `Esc` | Close Command Palette, Preferences/About dialog, lightbox, menu, popover, or find bar |

---

## Building from Source

### Windows
**Requirements:** Windows 10/11 (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`), Rust toolchain, Visual Studio 2022 C++ Build Tools (including `rc.exe` from the Windows SDK), and Microsoft Edge WebView2 Runtime (preinstalled on Windows 10/11).

```powershell
Set-Location C:\path\to\caelmark
powershell -ExecutionPolicy Bypass -File scripts\setup-local.ps1
# Optional: refresh vendored KaTeX & Mermaid assets or regenerate assets/icon.ico
powershell -ExecutionPolicy Bypass -File scripts\fetch-vendor.ps1
powershell -ExecutionPolicy Bypass -File scripts\generate-icon.ps1

# Run tests and build release executable
cargo test
cargo build --release
```

The release binary is output to `target\release\caelmark.exe`.

### Linux
**Requirements:** Stable Rust toolchain plus GTK 3, WebKitGTK 4.1, libsoup 3, pkg-config, and Fontconfig:

```bash
cd /path/to/caelmark

# Debian / Ubuntu
sudo apt update && sudo apt install -y libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev pkg-config fontconfig

# Fedora
sudo dnf install -y gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkgconf-pkg-config fontconfig

# Arch
sudo pacman -S --needed gtk3 webkit2gtk-4.1 libsoup3 pkgconf fontconfig

cargo test
cargo build --release
```

The release binary is output to `target/release/caelmark`.

### Keeping `target/` Tidy

Run `python scripts/tidy_builds.py` after the last commit of a ticket or task to keep only the newest 4 dev builds and incremental caches and the newest 1 release build per package (`--look` previews, `--test` runs the self-tests). Do not run it while a build is active on Linux.

---

## Privacy Policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

- **Zero telemetry:** CaelMark collects no analytics, usage metrics, crash reports, or personal data. All preferences and local recent-file history remain on your device.
- **User-initiated network requests only:**
  - Opening a Markdown file that references remote `https://` images loads those images over HTTPS; you can disable this completely by enabling **Strict Offline Mode** under **Preferences → Security**.
  - Clicking **Check for Updates…** in the **About** dialog sends a single HTTPS request to the GitHub Releases API (`https://api.github.com/repos/cael-apps/caelmark/releases/latest`) to check the latest tag.

---

## Code Signing Policy

Official release binaries are built exclusively via GitHub Actions from [https://github.com/cael-apps/caelmark](https://github.com/cael-apps/caelmark) with SLSA build-provenance attestations.

### Team Roles
- **Committers and Reviewers:** Repository administrators of `cael-apps/caelmark` (`@vrabant`). All external pull requests are reviewed by a maintainer before merging.
- **Approvers:** Repository administrators of `cael-apps/caelmark` (`@vrabant`), responsible for approving release builds for signing.

All accounts with commit, review, or signing-approval privileges enforce two-factor authentication (2FA).

---

## License

MIT License — see [LICENSE](LICENSE) and [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
