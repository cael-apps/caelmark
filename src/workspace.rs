use crate::protocol;
use crate::util::strip_verbatim;
use serde::Serialize;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};

const MAX_DEPTH: usize = 6;
const MAX_FILES: usize = 500;
const MAX_DIRS_VISITED: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkspaceTree {
    pub root_name: String,
    pub root_path: String,
    pub is_git_root: bool,
    pub truncated: bool,
    pub total_files: usize,
    pub nodes: Vec<WorkspaceNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum WorkspaceNode {
    Dir {
        name: String,
        rel_path: String,
        children: Vec<WorkspaceNode>,
    },
    File {
        name: String,
        rel_path: String,
        path: String,
    },
}

fn empty_tree(root_name: String, root_path: String, is_git_root: bool) -> WorkspaceTree {
    WorkspaceTree {
        root_name,
        root_path,
        is_git_root,
        truncated: false,
        total_files: 0,
        nodes: Vec::new(),
    }
}

fn should_skip_dir_name(name: &str) -> bool {
    const SKIP_EXACT: &[&str] = &[
        ".git",
        "node_modules",
        "target",
        "dist",
        "build",
        ".next",
        ".nuxt",
        ".venv",
        "venv",
        "__pycache__",
        ".idea",
        ".vscode",
        "vendor",
        "out",
        "bin",
        "obj",
        ".cargo",
        ".cache",
    ];
    if SKIP_EXACT.iter().any(|s| name.eq_ignore_ascii_case(s)) {
        return true;
    }
    name.starts_with('.') && !name.eq_ignore_ascii_case(".github")
}

struct ScanState {
    files_found: usize,
    dirs_visited: usize,
    truncated: bool,
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn sort_nodes(nodes: &mut [WorkspaceNode]) {
    nodes.sort_by(|a, b| match (a, b) {
        (WorkspaceNode::Dir { name: na, .. }, WorkspaceNode::File { .. }) => {
            let _ = na;
            Ordering::Less
        }
        (WorkspaceNode::File { .. }, WorkspaceNode::Dir { .. }) => Ordering::Greater,
        (
            WorkspaceNode::Dir { name: na, .. } | WorkspaceNode::File { name: na, .. },
            WorkspaceNode::Dir { name: nb, .. } | WorkspaceNode::File { name: nb, .. },
        ) => na
            .to_ascii_lowercase()
            .cmp(&nb.to_ascii_lowercase())
            .then_with(|| na.cmp(nb)),
    });
}

fn scan_dir_recursive(
    dir: &Path,
    rel_prefix: &str,
    depth: usize,
    state: &mut ScanState,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<Vec<WorkspaceNode>> {
    if is_cancelled() {
        return None;
    }
    if state.files_found >= MAX_FILES || state.dirs_visited >= MAX_DIRS_VISITED {
        state.truncated = true;
        return Some(Vec::new());
    }
    state.dirs_visited += 1;

    let Ok(entries) = std::fs::read_dir(dir) else {
        return Some(Vec::new());
    };

    let mut nodes = Vec::new();
    for entry in entries.flatten() {
        if is_cancelled() {
            return None;
        }
        if state.files_found >= MAX_FILES {
            state.truncated = true;
            break;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() {
            continue;
        }
        let entry_path = entry.path();
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
            if let Ok(meta) = entry.metadata() {
                if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0
                    && crate::util::is_symlink_or_reparse_path(&entry_path, &meta)
                {
                    continue;
                }
            } else {
                continue;
            }
        }
        if ft.is_dir() {
            if should_skip_dir_name(&name) {
                continue;
            }
            if depth >= MAX_DEPTH {
                state.truncated = true;
                continue;
            }
            let rel = join_rel(rel_prefix, &name);
            let children = scan_dir_recursive(&entry_path, &rel, depth + 1, state, is_cancelled)?;
            if !children.is_empty() {
                nodes.push(WorkspaceNode::Dir {
                    name,
                    rel_path: rel,
                    children,
                });
            }
        } else if ft.is_file() && protocol::is_markdown_path(&entry_path) {
            let clean = strip_verbatim(&entry_path);
            let rel = join_rel(rel_prefix, &name);
            state.files_found += 1;
            nodes.push(WorkspaceNode::File {
                name,
                rel_path: rel,
                path: clean.to_string_lossy().into_owned(),
            });
        }
    }

    sort_nodes(&mut nodes);
    Some(nodes)
}

/// Scans the workspace folder (or enclosing `.git` repository root) for Markdown files.
/// Refuses UNC paths, filesystem roots, and symlinks; bounds depth, directories, and file count.
pub fn scan_workspace(doc_dir: &Path, git_root: Option<&Path>) -> WorkspaceTree {
    scan_workspace_cancellable(doc_dir, git_root, &|| false).unwrap_or_else(|| {
        let is_git_root = git_root.is_some();
        let root = strip_verbatim(git_root.unwrap_or(doc_dir));
        let root_str = root.to_string_lossy().into_owned();
        empty_tree(root_str.clone(), root_str, is_git_root)
    })
}

/// Cancellable variant of [`scan_workspace`] used by background search and backlink workers.
pub fn scan_workspace_cancellable(
    doc_dir: &Path,
    git_root: Option<&Path>,
    is_cancelled: &dyn Fn() -> bool,
) -> Option<WorkspaceTree> {
    if is_cancelled() {
        return None;
    }
    let is_git_root = git_root.is_some();
    let raw_root = git_root.unwrap_or(doc_dir);
    let root = strip_verbatim(raw_root);
    let root_str = root.to_string_lossy().into_owned();
    let root_name = root
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| root_str.clone());

    if protocol::is_unc_path_str(&root_str)
        || crate::util::symlink_targets_unc(&root)
        || root.parent().is_none()
        || !std::fs::symlink_metadata(&root).is_ok_and(|m| {
            !crate::util::is_symlink_or_reparse_path(&root, &m) && m.file_type().is_dir()
        })
    {
        return Some(empty_tree(root_name, root_str, is_git_root));
    }

    let mut state = ScanState {
        files_found: 0,
        dirs_visited: 0,
        truncated: false,
    };
    let nodes = scan_dir_recursive(&root, "", 0, &mut state, is_cancelled)?;

    Some(WorkspaceTree {
        root_name,
        root_path: root_str,
        is_git_root,
        truncated: state.truncated,
        total_files: state.files_found,
        nodes,
    })
}

fn find_first_markdown_node(nodes: &[WorkspaceNode]) -> Option<PathBuf> {
    for node in nodes {
        match node {
            WorkspaceNode::File { path, .. } => return Some(PathBuf::from(path)),
            WorkspaceNode::Dir { children, .. } => {
                if let Some(found) = find_first_markdown_node(children) {
                    return Some(found);
                }
            }
        }
    }
    None
}

/// Picks the default file to display when opening a workspace directory:
/// prefers top-level `README.md` (or `.markdown`/`.mkd`), otherwise the first Markdown file.
pub fn find_default_markdown_file(tree: &WorkspaceTree) -> Option<PathBuf> {
    for node in &tree.nodes {
        if let WorkspaceNode::File { name, path, .. } = node {
            if name.eq_ignore_ascii_case("README.md")
                || name.eq_ignore_ascii_case("README.markdown")
                || name.eq_ignore_ascii_case("README.mdown")
                || name.eq_ignore_ascii_case("README.mkd")
            {
                return Some(PathBuf::from(path));
            }
        }
    }
    find_first_markdown_node(&tree.nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_scan_workspace_git_root_prunes_and_skips_noise() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join(".github").join("ISSUE_TEMPLATE")).unwrap();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("node_modules").join("pkg")).unwrap();
        std::fs::create_dir_all(root.join("target").join("debug")).unwrap();
        std::fs::create_dir_all(root.join(".hidden")).unwrap();

        std::fs::write(root.join("README.md"), "# Root").unwrap();
        std::fs::write(root.join("docs").join("guide.markdown"), "# Guide").unwrap();
        std::fs::write(
            root.join(".github").join("ISSUE_TEMPLATE").join("bug.md"),
            "# Bug",
        )
        .unwrap();
        std::fs::write(root.join("src").join("main.rs"), "fn main() {}").unwrap();
        std::fs::write(
            root.join("node_modules").join("pkg").join("README.md"),
            "# Dep",
        )
        .unwrap();
        std::fs::write(
            root.join("target").join("debug").join("notes.md"),
            "# Target",
        )
        .unwrap();
        std::fs::write(root.join(".hidden").join("secret.md"), "# Hidden").unwrap();

        let tree = scan_workspace(&root.join("docs"), Some(root));
        assert!(tree.is_git_root);
        assert!(!tree.truncated);
        assert_eq!(tree.total_files, 3);

        // Top-level dirs first (.github, docs), then files (README.md); src/node_modules/target/.hidden excluded
        assert_eq!(tree.nodes.len(), 3);
        match &tree.nodes[0] {
            WorkspaceNode::Dir { name, rel_path, .. } => {
                assert_eq!(name, ".github");
                assert_eq!(rel_path, ".github");
            }
            other => panic!("expected .github dir, got {other:?}"),
        }
        match &tree.nodes[1] {
            WorkspaceNode::Dir {
                name,
                rel_path,
                children,
            } => {
                assert_eq!(name, "docs");
                assert_eq!(rel_path, "docs");
                assert_eq!(children.len(), 1);
                match &children[0] {
                    WorkspaceNode::File { name, rel_path, .. } => {
                        assert_eq!(name, "guide.markdown");
                        assert_eq!(rel_path, "docs/guide.markdown");
                    }
                    other => panic!("expected file in docs, got {other:?}"),
                }
            }
            other => panic!("expected docs dir, got {other:?}"),
        }
        match &tree.nodes[2] {
            WorkspaceNode::File { name, rel_path, .. } => {
                assert_eq!(name, "README.md");
                assert_eq!(rel_path, "README.md");
            }
            other => panic!("expected README.md, got {other:?}"),
        }
    }

    #[test]
    fn test_scan_workspace_without_git_uses_doc_dir() {
        let tmp = TempDir::new().unwrap();
        let sub = tmp.path().join("notes");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(tmp.path().join("outside.md"), "# Out").unwrap();
        std::fs::write(sub.join("inside.md"), "# In").unwrap();

        let tree = scan_workspace(&sub, None);
        assert!(!tree.is_git_root);
        assert_eq!(tree.total_files, 1);
        assert_eq!(tree.nodes.len(), 1);
        match &tree.nodes[0] {
            WorkspaceNode::File { name, .. } => assert_eq!(name, "inside.md"),
            other => panic!("expected inside.md, got {other:?}"),
        }
    }

    #[test]
    fn test_scan_workspace_refuses_unc_and_drive_root() {
        let unc = Path::new(r"\\fileserver\share\docs");
        let unc_tree = scan_workspace(unc, None);
        assert_eq!(unc_tree.total_files, 0);
        assert!(unc_tree.nodes.is_empty());

        let drive_root = if cfg!(windows) {
            Path::new(r"C:\")
        } else {
            Path::new("/")
        };
        let root_tree = scan_workspace(drive_root, None);
        assert_eq!(root_tree.total_files, 0);
        assert!(root_tree.nodes.is_empty());
    }

    #[test]
    fn test_scan_workspace_enforces_max_files_truncation() {
        let tmp = TempDir::new().unwrap();
        for i in 0..(MAX_FILES + 25) {
            std::fs::write(tmp.path().join(format!("doc_{i:04}.md")), "# Doc").unwrap();
        }
        let tree = scan_workspace(tmp.path(), None);
        assert_eq!(tree.total_files, MAX_FILES);
        assert!(tree.truncated);
    }

    #[test]
    fn test_find_default_markdown_file_prefers_top_level_readme() {
        let tmp = TempDir::new().unwrap();
        let sub = tmp.path().join("docs");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("README.md"), "# Sub README").unwrap();
        std::fs::write(tmp.path().join("alpha.md"), "# Alpha").unwrap();
        std::fs::write(tmp.path().join("readme.md"), "# Root README").unwrap();

        let tree = scan_workspace(tmp.path(), None);
        let picked = find_default_markdown_file(&tree).unwrap();
        assert_eq!(
            picked.file_name().unwrap().to_string_lossy().to_lowercase(),
            "readme.md"
        );
        assert_eq!(
            picked.parent().unwrap().canonicalize().unwrap(),
            tmp.path().canonicalize().unwrap()
        );
    }
}
