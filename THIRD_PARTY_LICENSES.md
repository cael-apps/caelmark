# Third-Party Licenses & Notices

CaelMark embeds the following offline frontend libraries inside the release binary and builds on open-source Rust crates.

## Embedded Offline Assets (`assets/vendor/`)

| Project | Version | License | Source |
| --- | --- | --- | --- |
| **KaTeX** (CSS, JS, WOFF2 fonts) | `0.16.21` | MIT License | https://github.com/KaTeX/KaTeX |
| **Mermaid** | `11.12.0` | MIT License | https://github.com/mermaid-js/mermaid |

## Rust Crates (`Cargo.toml`)

| Crate | License | Purpose |
| --- | --- | --- |
| `tao` | Apache-2.0 | Native Win32 windowing and event loop |
| `wry` | Apache-2.0 OR MIT | Edge WebView2 embedding and custom protocols |
| `comrak` | BSD-2-Clause | CommonMark + GFM parsing and HTML rendering |
| `syntect` | MIT | Syntax highlighting engine |
| `two-face` | MIT OR Apache-2.0 | Extended syntax definitions and themes |
| `ammonia` | MIT OR Apache-2.0 | HTML allowlist sanitization |
| `notify` | CC0-1.0 | Filesystem watcher for live reload |
| `windows` | MIT OR Apache-2.0 | Win32 Registry, DirectWrite, DWM, Shell APIs |
| `rfd` | MIT | Native Windows file and message dialogs |
| `serde` / `serde_json` / `toml` | MIT OR Apache-2.0 | Configuration and state serialization |
| `flate2` | MIT OR Apache-2.0 | Lazy decompression of embedded vendor JS |
| `percent-encoding` | MIT OR Apache-2.0 | Safe URL path encoding/decoding |
| `getrandom` | MIT OR Apache-2.0 | OS CSPRNG for per-render CSP nonces |
| `base64` | MIT OR Apache-2.0 | CSP nonce encoding |
| `dirs` | MIT OR Apache-2.0 | Windows `%APPDATA%` / `%LOCALAPPDATA%` discovery |
