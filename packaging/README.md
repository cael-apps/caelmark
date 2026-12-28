# Packaging & Release Checklist

Nothing in this repository is published automatically. When you are ready to release publicly:

1. **Tag and Publish Release**
   - Bump `version` in `Cargo.toml` (and mirrored versions in `assets/viewer.js` / `ui-test/`), promote `## [Unreleased]` to `## [X.Y.Z] - YYYY-MM-DD` in `CHANGELOG.md`, commit, and push `main` to both `origin` and `github`.
   - Create an annotated tag and push it to both remotes:
     ```powershell
     git tag -a vX.Y.Z -m "CaelMark vX.Y.Z"
     git push origin vX.Y.Z
     git push github vX.Y.Z
     ```
   - `.github/workflows/release.yml` verifies the tag matches `Cargo.toml`, builds Windows (`caelmark-windows-x64.exe`, `caelmark-windows-arm64.exe`) and Linux (`caelmark-linux-{x64,arm64}.tar.gz`, `.deb`, `.rpm`) artifacts (plus `.sha256` checksums) with build-provenance attestations, and publishes the GitHub Release automatically on tag pushes (manual `workflow_dispatch` runs create a draft release).

2. **Winget Publishing (`Cael.CaelMark` — manual only)**
   - Pushing `v*` release tags never submits Winget PRs automatically.
   - When ready to publish a stable release to `microsoft/winget-pkgs`, trigger `.github/workflows/winget.yml` manually via `workflow_dispatch` with the `vX.Y.Z` tag (requires the `WINGET_TOKEN` org/repo secret).
