# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| Latest release | Yes |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately through GitHub Security Advisories:
https://github.com/cael-apps/caelmark/security/advisories/new

Include a clear description of the issue, reproduction steps (or a sample Markdown file), and the affected version.

## Security Architecture Summary

CaelMark treats opened Markdown files as untrusted input:
- HTML is sanitized in Rust via `ammonia`, stripping active content (`<script>`, `<iframe>`, event handlers, unsafe URLs) and prefixing user-supplied `id` attributes with `user-content-` to prevent DOM clobbering.
- Every render uses a strict per-render nonce Content Security Policy (`default-src 'none'; script-src 'nonce-...'`).
- Local media requests (`mdfile://`) are limited to allowlisted image MIME types, bounded in file size, confined to the `.git` repository root (or up to 2 non-root parent directories outside a repo), and served with `X-Content-Type-Options: nosniff`.
- UNC shares and raw device paths (`\\server\share\...`, `\\?\GLOBALROOT\...`, `\\.\...`) are blocked before filesystem canonicalization.
- Single-instance IPC restricts connections locally: Windows named pipes use `PIPE_REJECT_REMOTE_CLIENTS` and the current user's SID, while Linux Unix domain sockets are placed under `$XDG_RUNTIME_DIR` with `0600` permissions.
- Dangerous executable, script, shortcut, package, and web-archive extensions (`.exe`, `.ps1`, `.bat`, `.desktop`, `.appimage`, `.sh`, `.svg`, etc.) are permanently non-overridable and reveal safely in the file manager instead of launching.
- Offline Mermaid diagrams (`11.17.2`) run with `securityLevel: "strict"`, `secure` config keys locked, `htmlLabels: false`, nonce-locked `script-src`, `connect-src 'none'`, and `frame-src 'none'`, and the returned SVG is re-parsed fail-closed via XML `DOMParser`, passed through `sanitizeMermaidSvg`, and mounted in a Shadow DOM. **Known limitation:** Mermaid v11 temporarily attaches a scratch container (`#d<id>`) to the light DOM during layout measurement; once Mermaid v13's DOM-free core matures into a single-file offline bundle, diagram rendering is planned to move into a dedicated Web Worker without weakening `frame-src 'none'`.
