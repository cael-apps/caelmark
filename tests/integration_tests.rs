use caelmark::assets;
use caelmark::config::{AppConfig, PrintMargins, ThemeMode};
use caelmark::markdown::{read_markdown_file, render_markdown, syntax_theme_css};
use caelmark::protocol::{
    classify_link, find_git_root, resolve_mdfile_request, LinkAction, ProtocolError,
};
use caelmark::template::{render_document_page, DocumentPageContext};
use tempfile::TempDir;

#[test]
fn test_end_to_end_realistic_readme_pipeline() {
    let repo = TempDir::new().unwrap();
    std::fs::create_dir(repo.path().join(".git")).unwrap();
    let docs = repo.path().join("docs");
    let imgs = docs.join("img");
    let root_assets = repo.path().join("assets");
    std::fs::create_dir_all(&imgs).unwrap();
    std::fs::create_dir_all(&root_assets).unwrap();

    let png_stub = b"\x89PNG\r\n\x1a\n";
    std::fs::write(imgs.join("arch diagram.png"), png_stub).unwrap();
    std::fs::write(root_assets.join("banner.webp"), b"RIFFWEBPVP8 ").unwrap();
    std::fs::write(repo.path().join("GUIDE.md"), "# Guide\n").unwrap();
    std::fs::write(docs.join("secret.txt"), "top secret").unwrap();
    std::fs::write(docs.join("payload.bat"), "@echo off").unwrap();

    let readme_path = docs.join("README.md");
    let raw_md = "\u{FEFF}---\ntitle: Integration Spec\nversion: 1.0\n---\n\n\
# Overview\n\n\
Welcome to **CaelMark** with </script><script>alert('xss')</script>.\n\n\
> [!IMPORTANT]\n> Read carefully.\n\n\
| Col A | Col B |\n| --- | --- |\n| 1 | 2 |\n\n\
- [x] Done\n- [ ] Todo\n\n\
Inline math $E = mc^2$\n\n\
```rust\nfn hello() {}\n```\n\n\
```mermaid\ngraph LR\nA-->B\n```\n\n\
![Arch](<img/arch diagram.png>)\n\
![Root](/assets/banner.webp)\n\
![UNC](\\\\fileserver\\share\\evil.png)\n\
<details><summary>Click</summary><kbd>Ctrl+P</kbd></details>\n\
<iframe src=\"https://evil.example\"></iframe>\n\
<img src=\"img/arch diagram.png\" onerror=\"alert(9)\">\n\
[Guide](../GUIDE.md#install)\n\
[Secret](secret.txt)\n";

    std::fs::write(&readme_path, raw_md).unwrap();

    let loaded = read_markdown_file(&readme_path).unwrap();
    let rendered = render_markdown(&loaded);
    assert!(rendered.has_math);
    assert!(rendered.has_mermaid);
    assert_eq!(rendered.frontmatter.len(), 2);
    assert_eq!(rendered.toc.len(), 1);
    assert_eq!(rendered.toc[0].id, "overview");
    assert!(rendered.html_body.contains("markdown-alert-important"));
    assert!(rendered.html_body.contains("<details>"));
    assert!(rendered.html_body.contains("<kbd>Ctrl+P</kbd>"));
    assert!(!rendered.html_body.contains("<script"));
    assert!(!rendered.html_body.contains("<iframe"));
    assert!(!rendered.html_body.contains("onerror"));
    assert!(!rendered.html_body.contains("evil.png"));

    let mut cfg = AppConfig {
        theme: ThemeMode::Dark,
        ..AppConfig::default()
    };
    cfg.print.force_light = true;
    cfg.print.margins = PrintMargins::Compact;

    let page = render_document_page(&DocumentPageContext {
        doc: &rendered,
        raw_markdown: &loaded,
        file_path: Some(&readme_path),
        file_name: "README.md",
        is_untitled: false,
        dirty: false,
        view_mode: caelmark::config::ViewMode::Read,
        external_conflict: false,
        allow_remote_images_once: false,
        line_ending: caelmark::storage::LineEnding::Lf,
        has_bom: false,
        editor_scroll_top: 0,
        editor_sel_start: 0,
        editor_sel_end: 0,
        config: &cfg,
        system_dark: true,
        can_back: false,
        can_forward: false,
        is_associated: false,
        tabs: &[],
        themes: &[],
    });

    assert!(page.html.contains("data-theme=\"dark\""));
    assert!(page.html.contains("data-print-force-light=\"true\""));
    assert!(page.html.contains("@page { margin: 8mm; }"));
    assert!(page.html.contains("katex.min.css"));
    assert!(page.html.contains("katex.min.js"));
    assert!(page.html.contains("mermaid.min.js"));
    assert!(page.html.contains("id=\"theme-css\""));
    assert!(page.html.contains("id=\"custom-css\""));
    assert!(page.html.contains("id=\"tab-bar\""));
    assert!(page.html.contains("id=\"about-modal\""));
    assert!(page.html.contains("id=\"prefs-modal\""));
    assert!(page.html.contains("id=\"app-dialog-modal\""));
    assert!(page.html.contains("id=\"link-preview\""));
    assert!(page.html.contains("id=\"drop-overlay\""));
    assert!(page.html.contains("id=\"lightbox\""));
    assert!(page.html.contains("id=\"context-menu\""));
    assert!(page.html.contains("id=\"status-bar\""));
    assert!(!page.html.contains("id=\"doc-stats\""));
    assert!(rendered.word_count > 0);
    assert!(rendered.reading_minutes >= 1);

    // Verify embedded #app-state cannot break out of script tag
    let marker = "<script id=\"app-state\" type=\"application/json\">";
    let start = page.html.find(marker).unwrap() + marker.len();
    let end = start + page.html[start..].find("</script>").unwrap();
    let json_slice = &page.html[start..end];
    assert!(!json_slice.contains("<script>"));

    // Verify mdfile resolution & blocking
    let git_root = find_git_root(&readme_path).unwrap();
    let img1 =
        resolve_mdfile_request("/rel/img/arch%20diagram.png", &docs, Some(&git_root)).unwrap();
    assert_eq!(img1.mime, "image/png");
    let img2 = resolve_mdfile_request("/root/assets/banner.webp", &docs, Some(&git_root)).unwrap();
    assert_eq!(img2.mime, "image/webp");
    assert_eq!(
        resolve_mdfile_request("/rel/secret.txt", &docs, Some(&git_root)),
        Err(ProtocolError::Forbidden)
    );

    // Verify link classification
    assert!(matches!(
        classify_link("../GUIDE.md#install", Some(&docs), Some(&git_root)),
        LinkAction::MarkdownFile { fragment: Some(ref f), .. } if f == "install"
    ));
    assert!(matches!(
        classify_link("secret.txt", Some(&docs), Some(&git_root)),
        LinkAction::OpenFile(_)
    ));
    assert!(matches!(
        classify_link("payload.bat", Some(&docs), Some(&git_root)),
        LinkAction::RevealInExplorer(_)
    ));

    // Verify offline static assets + syntax CSS
    assert!(assets::get_asset("/viewer.css").is_some());
    assert!(assets::get_asset("/viewer.js").is_some());
    assert!(syntax_theme_css().contains(".sy-"));
}

#[test]
fn test_parent_traversal_image_end_to_end_without_dot_segments() {
    let repo = TempDir::new().unwrap();
    std::fs::create_dir(repo.path().join(".git")).unwrap();
    let docs = repo.path().join("docs");
    let assets_dir = repo.path().join("assets");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::create_dir_all(&assets_dir).unwrap();

    let webp_bytes = b"RIFFWEBPVP8 ";
    std::fs::write(assets_dir.join("banner.webp"), webp_bytes).unwrap();

    let rendered = render_markdown("![Banner](../assets/banner.webp)");
    let marker = "src=\"";
    let start = rendered.html_body.find(marker).unwrap() + marker.len();
    let end = start + rendered.html_body[start..].find('"').unwrap();
    let src = &rendered.html_body[start..end];

    let origin = caelmark::protocol::MDFILE_ORIGIN;
    let uri_path = src
        .strip_prefix(origin)
        .expect("image src should use mdfile origin");
    assert!(
        !uri_path.split('/').any(|seg| seg == "." || seg == ".."),
        "emitted mdfile URL must not contain dot segments: {src}"
    );

    let git_root = find_git_root(&docs).unwrap();
    let resp = resolve_mdfile_request(uri_path, &docs, Some(&git_root)).unwrap();
    assert_eq!(resp.mime, "image/webp");
    assert_eq!(resp.bytes, webp_bytes);
}
