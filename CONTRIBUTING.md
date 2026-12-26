# Contributing to CaelMark

Thank you for contributing to CaelMark!

## Prerequisites

- **Rust:** Stable toolchain (`rustfmt` and `clippy` components installed)
- **Windows:** Windows 10/11 (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`), Visual Studio 2022 C++ Build Tools (including `rc.exe` from the Windows SDK), and Microsoft Edge WebView2 Runtime (preinstalled on Windows 10/11)
- **Linux:** `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libsoup-3.0-dev`, `pkg-config`, and `fontconfig` (or equivalent `gtk3` / `webkit2gtk-4.1` / `libsoup3` packages on Fedora/Arch)
- **Frontend Lint/Format (optional, zero Node.js):** Standalone [Biome](https://biomejs.dev/) CLI (`winget install biomejs.biome` on Windows, or official Linux release binary)

## Local Setup

Run the setup script once after cloning to enable the repository Git hooks and generate a gitignored `.cargo/config.toml` that strips local workstation paths from compiled binaries:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\setup-local.ps1
```

Or enable the Git hooks directly:

```powershell
git config core.hooksPath .githooks
```

## Development Checks

Run these before opening a pull request:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

If you installed the standalone Biome binary:

```powershell
biome lint assets/viewer.js assets/viewer.css themes
```

### Keeping `target/` Tidy

Run `scripts/tidy_builds.py` after the last commit of a ticket or task to keep only the newest 4 dev builds and incremental caches and the newest 1 release build per package (add `--look` to preview, or `--test` to run its self-tests):

```powershell
python scripts/tidy_builds.py --look
python scripts/tidy_builds.py
```

Do not run it while a build is active on Linux. Routine Linux verification runs in Forgejo CI (`.forgejo/workflows/ci.yml`) rather than local WSL2; keep WSL2 strictly as an opt-in debugging bench for Linux-only failures, and always set `CARGO_TARGET_DIR=$HOME/workspace/caelmark/target` so Linux artifacts never mix into the Windows `target/` folder.

## Pull Request Guidelines

- Keep changes focused and add unit or integration tests for new behavior and bug fixes.
- Never commit local user paths, credentials, or personal machine details.
- Verify `cargo build --release` succeeds cleanly.
