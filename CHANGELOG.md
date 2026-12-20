# Changelog

All notable changes to CaelMark will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Split-Pane Markdown Editor (First Pass):** Lazy-initialized **Read** / **Split** / **Edit** modes (`Ctrl+E`, toolbar mode switcher, **View** menu, and Command Palette) with zero editor DOM/listener overhead in Read mode, plus a configurable **Default View Mode** (`read` / `split` / `edit`) under **Preferences → Behavior** and drag-/keyboard-resizable split divider (`split_ratio`, `20%`–`80%`).
- **Vanilla JS/CSS Editor & Safe Live Preview:** Monospace `<textarea>` honoring your selected Code Font and font size, synced line-number gutter, cursor line/column and encoding/EOL status bar, word-wrap toggle, formatting toolbar, undo-preserving edits (`Ctrl+B` bold, `Ctrl+I` italic, `Ctrl+Shift+C` code, `Ctrl+Shift+K` link, multi-line `Tab`/`Shift+Tab`, smart `Enter` list/task/blockquote continuation), and inline **Find & Replace** (`Ctrl+H`). Live preview runs through debounced Rust IPC (`comrak` with validated `data-sourcepos`, `syntect`, and `ammonia`) with monotonic sequence guards, bidirectional scroll-sync, and lazy CSP-nonce-preserving KaTeX/Mermaid loading.
- **Untitled Documents, Atomic Saves & Conflict Protection:** Create new untitled tabs (`Ctrl+N`), save (`Ctrl+S`) or **Save As…** (`Ctrl+Shift+S`) via native dialog, preserve original `CRLF`/`LF` line endings and UTF-8 BOM, reject UNC/device/reserved/symlink targets, write via same-directory temp file + `sync_all` + atomic rename with cleanup guard, track per-tab dirty indicators (`●`) across tab switches, confirm before discarding unsaved edits on close/reload/exit, suppress self-save file-watcher events via content fingerprinting, and show a non-destructive external-change conflict banner (*Reload from disk* / *Keep my edits*).
- **Session Restore & Per-File Scroll Memory:** Reopens previous tabs and the active tab on startup when launched without arguments (`restore_session`), and remembers per-file scroll positions across tabs and restarts (`remember_scroll_position`, LRU up to 100 files). Both have independent toggles under **Preferences → Behavior** (disabling clears saved entries).
- **Mermaid & Image Export:** Hover/focus **Save SVG** / **Save PNG** buttons on Mermaid diagrams, lightbox **Save SVG…** / **Save PNG…** and **Save Image…** (for local `mdfile://` images), plus matching right-click context-menu actions.
- **Tab Reordering & Folder Drop:** Drag-and-drop tabs on the tab bar or move the focused tab with `Alt+Shift+Left` / `Alt+Shift+Right`; drop a folder onto the window or pass a directory on the command line to open its **Workspace Files** tree and default Markdown file (`README.md` / `index.md` / first `.md`).
- **Broader Linux Compatibility:** Linux release builds now compile on Debian 12 (`bookworm`, `glibc 2.36`) for compatibility with Debian 12+, Ubuntu 24.04+, Linux Mint 22+, and Fedora.

### Fixed
- **Parent-Relative Local Images:** Local image paths using `..` or `.` (e.g., `../path/to/image.svg`) are now lexically normalized into `/up/<n>/` or `/rel/` `mdfile://` URLs so browser URL normalization no longer strips `/rel/` and triggers `403 Forbidden`.

## [0.1.0] - 2026-12-16

### Added
- Initial CaelMark release for Windows (`x64` / `ARM64` portable `.exe` using WebView2) and Linux (`x64` / `ARM64` `.tar.gz`, `.deb`, and `.rpm` using WebKitGTK 4.1): CommonMark + GFM tables/task lists/alerts/footnotes/frontmatter, syntax highlighting (`syntect` + `two-face`), offline KaTeX math, Mermaid diagrams, 12 built-in themes + custom CSS support, tabbed browsing, View Source, Find in Page, Link Hover Preview, Lightbox, Standalone HTML export, Print/PDF options, and per-user Windows (`HKCU`) / Linux (`.desktop` + `xdg-mime`) integration.
- Drag-resizable sidebar (`toc_width`, `180`–`520` px, persisted in `config.toml`, keyboard-resizable via `role="separator"`).
- **Workspace Files** sidebar tab (`Ctrl+Shift+E`, `sidebar_tab` persisted) showing a filterable, collapsible Markdown file tree scoped safely to the enclosing `.git` root or document folder.
- Keyboard-first **Command Palette** (`Ctrl+K`) for searching headings (`#`), workspace/recent files (`Ctrl+Enter` opens in new tab), color themes (`@`), and commands (`>`).
- Independent **Outline / TOC Font Size** setting (`toc_font_size`, `10`–`20` px, default `13` px) under **Preferences → Reading & Fonts**, with proportional sidebar width scaling.
- Screen-reader and keyboard accessibility enhancements: skip-to-content link, `<main>` landmarks (including standalone HTML export), nested ARIA TOC lists with `aria-current="location"`, ARIA menus/tabs with arrow-key navigation, modal focus trapping with `inert` background handling and focus restoration, `aria-live="polite"` status announcements, labeled preference controls, visible `:focus-visible` indicators, and `prefers-reduced-motion` support.

### Security
- Sanitize Markdown HTML via `ammonia` and prefix untrusted HTML `id` attributes with `user-content-` to prevent DOM clobbering of `#app-state` and UI modals (`<script id="app-state">` placed inside `<head>`).
- Enforce a strict per-render CSP nonce and neutralize `</style` breakouts in exported standalone HTML.
- Block UNC and raw device paths (`\\server\share`, `\\?\GLOBALROOT\...`, `\\.\...`) before `std::fs::canonicalize` to prevent outbound SMB/NTLM handshakes, and enforce file read caps (25 MB Markdown, 50 MB `mdfile://` media) and repo/folder traversal bounds.
- Harden single-instance IPC (Windows named pipe `PIPE_REJECT_REMOTE_CLIENTS` + owner-only SID; Linux `$XDG_RUNTIME_DIR` Unix socket with `0600` permissions) and keep dangerous executable/script/shortcut/package extensions permanently non-overridable.
- All 12 built-in themes meet WCAG 2.1 AA (`>= 4.5:1`) contrast in both Light and Dark modes, enforced by automated integrity tests.
