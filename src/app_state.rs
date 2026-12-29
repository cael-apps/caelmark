use caelmark::audit;
use caelmark::config::{self, AppConfig, InactiveTabEviction, ThemeMode, TitleBarPath, ViewMode};
use caelmark::diff;
use caelmark::fonts;
use caelmark::html_to_md;
#[cfg(test)]
use caelmark::i18n;
use caelmark::markdown::{self, RenderOptions, RenderedDocument};
use caelmark::metrics;
use caelmark::protocol::{self, History, HistoryEntry};
use caelmark::search;
use caelmark::storage::{self, ContentFingerprint, LineEnding, LoadedFile};
use caelmark::template::{self, TabSummary};
use caelmark::themes;
use caelmark::updater::{self, UpdateCheckResult};
use caelmark::util;
use caelmark::watcher::FileWatcher;
use caelmark::windows_assoc;
use caelmark::workspace::{self, WorkspaceTree};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};
#[cfg(target_os = "windows")]
use wry::Theme as WryTheme;

#[derive(Debug)]
pub enum UserEvent {
    IpcMessage(String),
    FileChanged(PathBuf),
    FilesDropped(Vec<PathBuf>),
    FolderDropped(PathBuf),
    DragHover(bool),
    ExternalOpen(Option<PathBuf>),
    UpdateCheckDone(UpdateCheckResult),
    WorkspaceTreeReady(u64, WorkspaceTree),
    PreviewRendered {
        epoch: u64,
        seq: u64,
        tab_id: u64,
        doc: RenderedDocument,
    },
    ShowWindow,
    CloseFallback(u64),
    ActionFlushFallback(u64),
    FolderScanDone(PathBuf, Option<PathBuf>),
    WorkspaceSearchDone(u64, search::WorkspaceSearchResult),
    BacklinksReady(u64, Vec<search::BacklinkHit>),
    AuditReady {
        request_id: u64,
        doc_version: u64,
        report: audit::AuditReport,
    },
    HtmlPasteConverted {
        seq: u64,
        tab_id: u64,
        doc_version: u64,
        result: Result<String, String>,
    },
    CompletionTargetsReady(u64, workspace::WorkspaceCompletionTargets),
    FileHeadingsReady {
        seq: u64,
        doc_version: u64,
        target_path: String,
        headings: Vec<markdown::TocEntry>,
    },
    ImageFilesDropped(Vec<PathBuf>),
    MetricsReady(metrics::MemoryMetrics),
    DiffReady(u64, DiffReadyPayload),
    HtmlExportDone(Result<String, String>),
    ExportedFileSaved(Result<String, (String, PathBuf)>),
    FontsListed(fonts::SystemFonts),
    DiskReloadReady {
        path: PathBuf,
        force_full: bool,
        outcome: DiskReloadWorkerOutcome,
    },
    PastedImageSaved {
        tab_id: u64,
        doc_version: u64,
        result: Result<String, String>,
    },
    DroppedImagesSaved {
        tab_id: u64,
        doc_version: u64,
        saved: Vec<String>,
        skipped: usize,
        last_err: Option<String>,
    },
    MdfileImageSaved(Result<(), (String, PathBuf)>),
}

#[derive(Debug)]
pub enum DiskReloadWorkerOutcome {
    ReadFailed(String),
    Unchanged,
    Conflict,
    Rendered {
        loaded: LoadedFile,
        doc: RenderedDocument,
    },
}

#[derive(Debug)]
pub struct DiskReloadJob {
    pub path: PathBuf,
    pub force_full: bool,
    pub in_editor: bool,
    pub enable_wikilinks: bool,
    pub last_fp: Option<ContentFingerprint>,
    pub dirty: bool,
}

#[derive(Debug, Serialize)]
pub struct DiffReadyPayload {
    pub request_id: u64,
    pub tab_id: u64,
    pub mode: String,
    pub baseline_kind: String,
    pub view_kind: String,
    pub swap: bool,
    pub title: String,
    pub left_label: String,
    pub right_label: String,
    pub disk_missing: bool,
    pub in_git_repo: bool,
    pub error: Option<String>,
    pub summary: Option<diff::DiffSummary>,
    pub prose: Option<diff::ProseDiffResult>,
}

#[derive(Debug)]
pub struct PreviewJob {
    pub epoch: u64,
    pub seq: u64,
    pub tab_id: u64,
    pub markdown: String,
    pub enable_wikilinks: bool,
}

#[derive(Default)]
struct PreviewSlot {
    job: Option<PreviewJob>,
    shutdown: bool,
}

pub struct PreviewWorker {
    slot: Arc<(Mutex<PreviewSlot>, Condvar)>,
}

impl PreviewWorker {
    pub fn start(
        proxy: tao::event_loop::EventLoopProxy<UserEvent>,
        preview_epoch: Arc<AtomicU64>,
        latest_preview_seq: Arc<AtomicU64>,
    ) -> Self {
        let slot = Arc::new((Mutex::new(PreviewSlot::default()), Condvar::new()));
        let slot_bg = Arc::clone(&slot);
        let _ = std::thread::Builder::new()
            .name("caelmark-preview-worker".to_string())
            .spawn(move || loop {
                let job = {
                    let (lock, cv) = &*slot_bg;
                    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    while guard.job.is_none() && !guard.shutdown {
                        guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                    }
                    if guard.shutdown && guard.job.is_none() {
                        return;
                    }
                    guard.job.take()
                };
                if let Some(j) = job {
                    if preview_epoch.load(Ordering::Relaxed) != j.epoch
                        || latest_preview_seq.load(Ordering::Relaxed) != j.seq
                    {
                        continue;
                    }
                    let doc = markdown::render_markdown_with_options(
                        &j.markdown,
                        RenderOptions {
                            sourcepos: true,
                            enable_wikilinks: j.enable_wikilinks,
                        },
                    );
                    if preview_epoch.load(Ordering::Relaxed) != j.epoch
                        || latest_preview_seq.load(Ordering::Relaxed) != j.seq
                    {
                        continue;
                    }
                    let _ = proxy.send_event(UserEvent::PreviewRendered {
                        epoch: j.epoch,
                        seq: j.seq,
                        tab_id: j.tab_id,
                        doc,
                    });
                }
            });
        Self { slot }
    }

    pub fn submit(&self, job: PreviewJob) {
        let (lock, cv) = &*self.slot;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.job = Some(job);
        cv.notify_one();
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            cv.notify_all();
        }
    }
}

struct WorkerSlotState<J> {
    job: Option<J>,
    shutdown: bool,
}

/// Generic lazy-started single-slot latest-wins worker thread.
/// Spawns zero OS threads until the first job is submitted, and caps concurrency to 1 thread.
struct SingleSlotWorker<J: Send + 'static> {
    name: &'static str,
    slot: Arc<(Mutex<WorkerSlotState<J>>, Condvar)>,
    started: AtomicBool,
}

impl<J: Send + 'static> SingleSlotWorker<J> {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            slot: Arc::new((
                Mutex::new(WorkerSlotState {
                    job: None,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            started: AtomicBool::new(false),
        }
    }

    fn submit<F>(&self, job: J, handler: F)
    where
        F: Fn(J) + Send + 'static,
    {
        if !self.started.swap(true, Ordering::AcqRel) {
            let slot_bg = Arc::clone(&self.slot);
            let _ = std::thread::Builder::new()
                .name(self.name.to_string())
                .spawn(move || loop {
                    let next = {
                        let (lock, cv) = &*slot_bg;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.job.is_none() && !guard.shutdown {
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        if guard.shutdown && guard.job.is_none() {
                            return;
                        }
                        guard.job.take()
                    };
                    if let Some(j) = next {
                        handler(j);
                    }
                });
        }
        let (lock, cv) = &*self.slot;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.job = Some(job);
        cv.notify_one();
    }
}

impl<J: Send + 'static> Drop for SingleSlotWorker<J> {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            cv.notify_all();
        }
    }
}

pub struct SearchJob {
    pub seq: u64,
    pub doc_dir: PathBuf,
    pub git_root: Option<PathBuf>,
    pub query: String,
    pub case_sensitive: bool,
}

pub struct BacklinksJob {
    pub doc_version: u64,
    pub current_file: PathBuf,
    pub doc_dir: PathBuf,
    pub git_root: Option<PathBuf>,
}

pub struct AuditJob {
    pub request_id: u64,
    pub doc_version: u64,
    pub scope: String,
    pub file_path: Option<PathBuf>,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub active_markdown: String,
    pub enable_wikilinks: bool,
}

pub struct HtmlPasteJob {
    pub seq: u64,
    pub tab_id: u64,
    pub doc_version: u64,
    pub html: String,
}

pub struct CompletionTargetsJob {
    pub doc_version: u64,
    pub doc_dir: PathBuf,
    pub git_root: Option<PathBuf>,
}

pub struct FileHeadingsJob {
    pub seq: u64,
    pub doc_version: u64,
    pub target_path: String,
    pub resolved_path: PathBuf,
}

pub struct WorkspaceScanJob {
    pub doc_version: u64,
    pub doc_dir: PathBuf,
    pub git_root: Option<PathBuf>,
}

pub struct DiffJob {
    pub request_id: u64,
    pub tab_id: u64,
    pub doc_version: u64,
    pub mode: String,
    pub baseline_kind: String,
    pub view_kind: String,
    pub swap: bool,
    pub title: String,
    pub current_draft: String,
    pub saved_baseline: String,
    pub file_path: Option<PathBuf>,
    pub in_git_repo: bool,
    pub compare_tab_title: Option<String>,
    pub compare_tab_text: Option<String>,
    pub compare_file_path: Option<PathBuf>,
    pub enable_wikilinks: bool,
}

pub struct HtmlExportJob {
    pub save_path: PathBuf,
    pub inline_images: bool,
    pub title: String,
    pub eff_theme: &'static str,
    pub color_theme: String,
    pub accent_light: String,
    pub accent_dark: String,
    pub raw_markdown: Option<String>,
    pub cached_doc: Option<RenderedDocument>,
    pub enable_wikilinks: bool,
    pub include_frontmatter: bool,
    pub block_remote_images: bool,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
}

#[derive(Debug)]
pub enum ExportedFileKind {
    Svg(String),
    PngBase64(String),
}

enum MediaIoJob {
    PastedImage {
        tab_id: u64,
        doc_version: u64,
        doc_path: PathBuf,
        assets_folder: String,
        mime: String,
        b64: String,
    },
    DroppedImages {
        tab_id: u64,
        doc_version: u64,
        doc_path: PathBuf,
        assets_folder: String,
        img_paths: Vec<PathBuf>,
    },
    MdfileImage {
        uri_path: String,
        doc_dir: PathBuf,
        git_root: Option<PathBuf>,
        save_path: PathBuf,
    },
    ExportedFile {
        kind: ExportedFileKind,
        save_path: PathBuf,
    },
}

struct FifoQueueState<J> {
    queue: std::collections::VecDeque<J>,
    shutdown: bool,
}

type JobHandler<J> = Arc<dyn Fn(J) + Send + Sync + 'static>;

struct BoundedFifoWorker<J: Send + 'static> {
    name: &'static str,
    max_queue: usize,
    slot: Arc<(Mutex<FifoQueueState<J>>, Condvar)>,
    started: AtomicBool,
    handler: JobHandler<J>,
}

impl<J: Send + 'static> BoundedFifoWorker<J> {
    fn new<F>(name: &'static str, max_queue: usize, handler: F) -> Self
    where
        F: Fn(J) + Send + Sync + 'static,
    {
        Self {
            name,
            max_queue,
            slot: Arc::new((
                Mutex::new(FifoQueueState {
                    queue: std::collections::VecDeque::new(),
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            started: AtomicBool::new(false),
            handler: Arc::new(handler),
        }
    }

    fn try_submit(&self, job: J) -> bool {
        {
            let (lock, _) = &*self.slot;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            if guard.shutdown || guard.queue.len() >= self.max_queue {
                return false;
            }
            guard.queue.push_back(job);
        }
        if !self.started.swap(true, Ordering::AcqRel) {
            let slot_bg = Arc::clone(&self.slot);
            let handler_bg = Arc::clone(&self.handler);
            if std::thread::Builder::new()
                .name(self.name.to_string())
                .spawn(move || loop {
                    let next = {
                        let (lock, cv) = &*slot_bg;
                        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.queue.is_empty() && !guard.shutdown {
                            guard = cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        }
                        if guard.shutdown && guard.queue.is_empty() {
                            return;
                        }
                        guard.queue.pop_front()
                    };
                    if let Some(j) = next {
                        handler_bg(j);
                    }
                })
                .is_err()
            {
                self.started.store(false, Ordering::Release);
                let (lock, _) = &*self.slot;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                let _ = guard.queue.pop_back();
                return false;
            }
        }
        let (lock, cv) = &*self.slot;
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        cv.notify_one();
        true
    }
}

impl<J: Send + 'static> Drop for BoundedFifoWorker<J> {
    fn drop(&mut self) {
        let (lock, cv) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            cv.notify_all();
        }
    }
}

pub struct BackgroundWorkers {
    proxy: tao::event_loop::EventLoopProxy<UserEvent>,
    search: SingleSlotWorker<(u64, SearchJob)>,
    search_gen: Arc<AtomicU64>,
    backlinks: SingleSlotWorker<(u64, BacklinksJob)>,
    backlinks_gen: Arc<AtomicU64>,
    audit: SingleSlotWorker<(u64, AuditJob)>,
    audit_gen: Arc<AtomicU64>,
    html_paste: SingleSlotWorker<HtmlPasteJob>,
    completion_targets: SingleSlotWorker<CompletionTargetsJob>,
    file_headings: SingleSlotWorker<FileHeadingsJob>,
    workspace: SingleSlotWorker<WorkspaceScanJob>,
    metrics: SingleSlotWorker<()>,
    diff: SingleSlotWorker<DiffJob>,
    disk_reload: SingleSlotWorker<DiskReloadJob>,
    fonts: SingleSlotWorker<()>,
    html_export: BoundedFifoWorker<HtmlExportJob>,
    media_io: BoundedFifoWorker<MediaIoJob>,
    updates_inflight: Arc<AtomicBool>,
}

impl BackgroundWorkers {
    pub fn new(proxy: tao::event_loop::EventLoopProxy<UserEvent>) -> Self {
        let export_tx = proxy.clone();
        let media_tx = proxy.clone();
        Self {
            proxy,
            search: SingleSlotWorker::new("caelmark-search-worker"),
            search_gen: Arc::new(AtomicU64::new(0)),
            backlinks: SingleSlotWorker::new("caelmark-backlinks-worker"),
            backlinks_gen: Arc::new(AtomicU64::new(0)),
            audit: SingleSlotWorker::new("caelmark-audit-worker"),
            audit_gen: Arc::new(AtomicU64::new(0)),
            html_paste: SingleSlotWorker::new("caelmark-html-paste-worker"),
            completion_targets: SingleSlotWorker::new("caelmark-completion-worker"),
            file_headings: SingleSlotWorker::new("caelmark-headings-worker"),
            workspace: SingleSlotWorker::new("caelmark-workspace-worker"),
            metrics: SingleSlotWorker::new("caelmark-metrics-worker"),
            diff: SingleSlotWorker::new("caelmark-diff-worker"),
            disk_reload: SingleSlotWorker::new("caelmark-disk-reload-worker"),
            fonts: SingleSlotWorker::new("caelmark-fonts-worker"),
            html_export: BoundedFifoWorker::new("caelmark-export-worker", 8, move |j| {
                run_html_export_job(j, &export_tx);
            }),
            media_io: BoundedFifoWorker::new("caelmark-media-io-worker", 24, move |j| {
                run_media_io_job(j, &media_tx);
            }),
            updates_inflight: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Cancels any in-flight workspace search, backlinks, or link-audit disk scan immediately.
    pub fn cancel_workspace_queries(&self) {
        self.search_gen.fetch_add(1, Ordering::AcqRel);
        self.backlinks_gen.fetch_add(1, Ordering::AcqRel);
        self.audit_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub fn submit_list_fonts(&self) {
        let tx = self.proxy.clone();
        self.fonts.submit((), move |()| {
            let list = fonts::list_system_fonts();
            let _ = tx.send_event(UserEvent::FontsListed(list));
        });
    }

    pub fn submit_disk_reload(&self, job: DiskReloadJob) {
        let tx = self.proxy.clone();
        self.disk_reload.submit(job, move |j| {
            let outcome = match storage::read_markdown_file_detailed(
                &j.path,
                markdown::MAX_MARKDOWN_FILE_BYTES,
            ) {
                Err(e) => DiskReloadWorkerOutcome::ReadFailed(e.to_string()),
                Ok(loaded) => {
                    if !j.force_full && j.last_fp == Some(loaded.fingerprint) {
                        DiskReloadWorkerOutcome::Unchanged
                    } else if !j.force_full && j.dirty {
                        DiskReloadWorkerOutcome::Conflict
                    } else {
                        let doc = markdown::render_markdown_with_options(
                            &loaded.text,
                            RenderOptions {
                                sourcepos: j.in_editor,
                                enable_wikilinks: j.enable_wikilinks,
                            },
                        );
                        DiskReloadWorkerOutcome::Rendered { loaded, doc }
                    }
                }
            };
            let _ = tx.send_event(UserEvent::DiskReloadReady {
                path: j.path,
                force_full: j.force_full,
                outcome,
            });
        });
    }

    pub fn submit_save_pasted_image(
        &self,
        tab_id: u64,
        doc_version: u64,
        doc_path: PathBuf,
        assets_folder: String,
        mime: String,
        b64: String,
    ) {
        if !self.media_io.try_submit(MediaIoJob::PastedImage {
            tab_id,
            doc_version,
            doc_path,
            assets_folder,
            mime,
            b64,
        }) {
            let _ = self.proxy.send_event(UserEvent::PastedImageSaved {
                tab_id,
                doc_version,
                result: Err(
                    "Too many image or export operations in progress; please wait a moment."
                        .to_string(),
                ),
            });
        }
    }

    pub fn submit_save_dropped_images(
        &self,
        tab_id: u64,
        doc_version: u64,
        doc_path: PathBuf,
        assets_folder: String,
        img_paths: Vec<PathBuf>,
    ) {
        let skipped = img_paths.len();
        if !self.media_io.try_submit(MediaIoJob::DroppedImages {
            tab_id,
            doc_version,
            doc_path,
            assets_folder,
            img_paths,
        }) {
            let _ = self.proxy.send_event(UserEvent::DroppedImagesSaved {
                tab_id,
                doc_version,
                saved: Vec::new(),
                skipped,
                last_err: Some(
                    "Too many image or export operations in progress; please wait a moment."
                        .to_string(),
                ),
            });
        }
    }

    pub fn submit_save_mdfile_image(
        &self,
        uri_path: String,
        doc_dir: PathBuf,
        git_root: Option<PathBuf>,
        save_path: PathBuf,
    ) {
        let err_path = save_path.clone();
        if !self.media_io.try_submit(MediaIoJob::MdfileImage {
            uri_path,
            doc_dir,
            git_root,
            save_path,
        }) {
            let _ = self.proxy.send_event(UserEvent::MdfileImageSaved(Err((
                "Too many image or export operations in progress; please wait a moment."
                    .to_string(),
                err_path,
            ))));
        }
    }

    pub fn submit_save_exported_file(&self, kind: ExportedFileKind, save_path: PathBuf) {
        let err_path = save_path.clone();
        if !self
            .media_io
            .try_submit(MediaIoJob::ExportedFile { kind, save_path })
        {
            let _ = self.proxy.send_event(UserEvent::ExportedFileSaved(Err((
                "Too many exports in progress; please wait a moment.".to_string(),
                err_path,
            ))));
        }
    }

    pub fn submit_search(&self, job: SearchJob) {
        let gen = self.search_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_ref = Arc::clone(&self.search_gen);
        let tx = self.proxy.clone();
        self.search.submit((gen, job), move |(my_gen, j)| {
            let cancelled = || gen_ref.load(Ordering::Acquire) != my_gen;
            if let Some(res) = search::search_workspace_text_cancellable(
                &j.doc_dir,
                j.git_root.as_deref(),
                &j.query,
                j.case_sensitive,
                &cancelled,
            ) {
                if !cancelled() {
                    let _ = tx.send_event(UserEvent::WorkspaceSearchDone(j.seq, res));
                }
            }
        });
    }

    pub fn submit_backlinks(&self, job: BacklinksJob) {
        let gen = self.backlinks_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_ref = Arc::clone(&self.backlinks_gen);
        let tx = self.proxy.clone();
        self.backlinks.submit((gen, job), move |(my_gen, j)| {
            let cancelled = || gen_ref.load(Ordering::Acquire) != my_gen;
            if let Some(hits) = search::find_backlinks_cancellable(
                &j.current_file,
                &j.doc_dir,
                j.git_root.as_deref(),
                &cancelled,
            ) {
                if !cancelled() {
                    let _ = tx.send_event(UserEvent::BacklinksReady(j.doc_version, hits));
                }
            }
        });
    }

    pub fn submit_audit(&self, job: AuditJob) {
        let gen = self.audit_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_ref = Arc::clone(&self.audit_gen);
        let tx = self.proxy.clone();
        self.audit.submit((gen, job), move |(my_gen, j)| {
            let cancelled = || gen_ref.load(Ordering::Acquire) != my_gen;
            if cancelled() {
                return;
            }
            let report = if j.scope == "workspace" {
                if let Some(ref dir) = j.doc_dir {
                    let active_ref = j
                        .file_path
                        .as_deref()
                        .map(|p| (p, j.active_markdown.as_str()));
                    audit::audit_workspace_cancellable(
                        dir,
                        j.git_root.as_deref(),
                        active_ref,
                        j.enable_wikilinks,
                        &cancelled,
                    )
                } else {
                    Some(audit::audit_document_text(
                        &j.active_markdown,
                        j.file_path.as_deref(),
                        None,
                        None,
                        j.enable_wikilinks,
                    ))
                }
            } else {
                Some(audit::audit_document_text(
                    &j.active_markdown,
                    j.file_path.as_deref(),
                    j.doc_dir.as_deref(),
                    j.git_root.as_deref(),
                    j.enable_wikilinks,
                ))
            };
            if let Some(report) = report {
                if !cancelled() {
                    let _ = tx.send_event(UserEvent::AuditReady {
                        request_id: j.request_id,
                        doc_version: j.doc_version,
                        report,
                    });
                }
            }
        });
    }

    pub fn submit_html_paste(&self, job: HtmlPasteJob) {
        let tx = self.proxy.clone();
        self.html_paste.submit(job, move |j| {
            let result = html_to_md::html_to_markdown(&j.html);
            let _ = tx.send_event(UserEvent::HtmlPasteConverted {
                seq: j.seq,
                tab_id: j.tab_id,
                doc_version: j.doc_version,
                result,
            });
        });
    }

    pub fn submit_completion_targets(&self, job: CompletionTargetsJob) {
        let tx = self.proxy.clone();
        self.completion_targets.submit(job, move |j| {
            let targets =
                workspace::scan_workspace_completion_targets(&j.doc_dir, j.git_root.as_deref());
            let _ = tx.send_event(UserEvent::CompletionTargetsReady(j.doc_version, targets));
        });
    }

    pub fn submit_file_headings(&self, job: FileHeadingsJob) {
        let tx = self.proxy.clone();
        self.file_headings.submit(job, move |j| {
            let headings = (|| {
                let clean = util::canonical_local_regular_file(&j.resolved_path).ok()?;
                if !protocol::is_markdown_path(&clean) {
                    return None;
                }
                let loaded = storage::read_markdown_file_detailed(&clean, 2 * 1024 * 1024).ok()?;
                Some(audit::extract_heading_entries(&loaded.text))
            })()
            .unwrap_or_default();
            let _ = tx.send_event(UserEvent::FileHeadingsReady {
                seq: j.seq,
                doc_version: j.doc_version,
                target_path: j.target_path,
                headings,
            });
        });
    }

    pub fn submit_workspace_scan(&self, job: WorkspaceScanJob) {
        let tx = self.proxy.clone();
        self.workspace.submit(job, move |j| {
            let tree = workspace::scan_workspace(&j.doc_dir, j.git_root.as_deref());
            let _ = tx.send_event(UserEvent::WorkspaceTreeReady(j.doc_version, tree));
        });
    }

    pub fn submit_metrics(&self) {
        let tx = self.proxy.clone();
        self.metrics.submit((), move |()| {
            let m = metrics::sample_memory_metrics();
            let _ = tx.send_event(UserEvent::MetricsReady(m));
        });
    }

    pub fn submit_diff(&self, job: DiffJob) {
        let tx = self.proxy.clone();
        self.diff.submit(job, move |j| {
            run_diff_job(j, &tx);
        });
    }

    pub fn submit_html_export(&self, job: HtmlExportJob) {
        if !self.html_export.try_submit(job) {
            let _ = self.proxy.send_event(UserEvent::HtmlExportDone(Err(
                "Too many HTML exports in progress; please wait a moment.".to_string(),
            )));
        }
    }

    pub fn submit_update_check(&self) {
        if self.updates_inflight.swap(true, Ordering::AcqRel) {
            return;
        }
        let flag = Arc::clone(&self.updates_inflight);
        let tx = self.proxy.clone();
        let res = std::thread::Builder::new()
            .name("caelmark-update-check".to_string())
            .spawn(move || {
                let outcome = updater::check_for_updates();
                flag.store(false, Ordering::Release);
                let _ = tx.send_event(UserEvent::UpdateCheckDone(outcome));
            });
        if res.is_err() {
            self.updates_inflight.store(false, Ordering::Release);
        }
    }
}

fn run_media_io_job(job: MediaIoJob, tx: &tao::event_loop::EventLoopProxy<UserEvent>) {
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
    use base64::Engine;
    use std::io::Read;

    match job {
        MediaIoJob::PastedImage {
            tab_id,
            doc_version,
            doc_path,
            assets_folder,
            mime,
            b64,
        } => {
            let result = match BASE64_STANDARD.decode(&b64) {
                Ok(bytes) => storage::save_pasted_image(&doc_path, &assets_folder, &mime, &bytes)
                    .map_err(|e| format!("Image paste failed: {e}")),
                Err(_) => Err("Invalid clipboard image data.".to_string()),
            };
            let _ = tx.send_event(UserEvent::PastedImageSaved {
                tab_id,
                doc_version,
                result,
            });
        }
        MediaIoJob::DroppedImages {
            tab_id,
            doc_version,
            doc_path,
            assets_folder,
            img_paths,
        } => {
            let mut saved = Vec::new();
            let mut skipped = 0usize;
            let mut last_err: Option<String> = None;
            for img_path in img_paths {
                let read_res = (|| -> Option<Vec<u8>> {
                    if protocol::is_unc_path_str(&img_path.to_string_lossy())
                        || util::symlink_targets_unc(&img_path)
                    {
                        return None;
                    }
                    let orig_meta = std::fs::symlink_metadata(&img_path).ok()?;
                    if util::is_symlink_or_reparse_path(&img_path, &orig_meta)
                        || !orig_meta.file_type().is_file()
                    {
                        return None;
                    }
                    let clean = util::canonical_local_path(&img_path).ok()?;
                    let file = util::open_nofollow(&clean).ok()?;
                    let fmeta = file.metadata().ok()?;
                    if !fmeta.file_type().is_file() || fmeta.len() > 15 * 1024 * 1024 {
                        return None;
                    }
                    let mut bytes = Vec::with_capacity(fmeta.len().min(262_144) as usize);
                    file.take(15 * 1024 * 1024 + 1)
                        .read_to_end(&mut bytes)
                        .ok()?;
                    if bytes.len() > 15 * 1024 * 1024 {
                        return None;
                    }
                    Some(bytes)
                })();
                match read_res {
                    Some(bytes) => {
                        match storage::save_pasted_image(&doc_path, &assets_folder, "", &bytes) {
                            Ok(rel_path) => saved.push(rel_path),
                            Err(e) => {
                                skipped += 1;
                                last_err = Some(e.to_string());
                            }
                        }
                    }
                    None => skipped += 1,
                }
            }
            let _ = tx.send_event(UserEvent::DroppedImagesSaved {
                tab_id,
                doc_version,
                saved,
                skipped,
                last_err,
            });
        }
        MediaIoJob::MdfileImage {
            uri_path,
            doc_dir,
            git_root,
            save_path,
        } => {
            let res =
                match protocol::resolve_mdfile_request(&uri_path, &doc_dir, git_root.as_deref()) {
                    Ok(media) => storage::atomic_write_file(
                        &save_path,
                        None,
                        &media.bytes,
                        protocol::MAX_MDFILE_BYTES,
                    )
                    .map(|_| ())
                    .map_err(|e| (e.to_string(), save_path)),
                    Err(e) => Err((format!("Unable to read source image ({e:?})."), save_path)),
                };
            let _ = tx.send_event(UserEvent::MdfileImageSaved(res));
        }
        MediaIoJob::ExportedFile { kind, save_path } => {
            let bytes_res = match kind {
                ExportedFileKind::Svg(utf8) => themes::sanitize_svg_export_bytes(utf8.as_bytes())
                    .ok_or_else(|| "Invalid or unsafe SVG content.".to_string()),
                ExportedFileKind::PngBase64(b64) => BASE64_STANDARD
                    .decode(&b64)
                    .ok()
                    .filter(|bytes| {
                        bytes.len() <= 20 * 1024 * 1024 && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    })
                    .ok_or_else(|| "Invalid PNG export data.".to_string()),
            };
            let outcome = match bytes_res {
                Ok(bytes) => {
                    match storage::atomic_write_file(&save_path, None, &bytes, 25 * 1024 * 1024) {
                        Ok(_) => {
                            let name = save_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("file");
                            Ok(format!("Exported {name}"))
                        }
                        Err(e) => Err((e.to_string(), save_path)),
                    }
                }
                Err(msg) => Err((msg, save_path)),
            };
            let _ = tx.send_event(UserEvent::ExportedFileSaved(outcome));
        }
    }
}

fn run_diff_job(j: DiffJob, tx: &tao::event_loop::EventLoopProxy<UserEvent>) {
    let mut disk_missing = false;
    let mut error: Option<String> = None;
    let mut left_label;
    let mut right_label = format!("{} (current)", j.title);

    let baseline_text = match j.baseline_kind.as_str() {
        "conflict" => {
            left_label = "On disk".to_string();
            if let Some(ref p) = j.file_path {
                match storage::read_markdown_file_detailed(p, markdown::MAX_MARKDOWN_FILE_BYTES) {
                    Ok(loaded) => storage::normalize_line_endings_lf(&loaded.text),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        disk_missing = true;
                        String::new()
                    }
                    Err(e) => {
                        error = Some(format!("Failed to read file on disk: {e}"));
                        j.saved_baseline.clone()
                    }
                }
            } else {
                j.saved_baseline.clone()
            }
        }
        "git_head" => {
            left_label = "Git HEAD".to_string();
            if let Some(ref p) = j.file_path {
                match diff::read_git_head_for_file(p) {
                    Ok(text) => text,
                    Err(e) => {
                        error = Some(match e {
                            diff::GitHeadError::NotInRepo => {
                                "This file is not inside a Git repository.".to_string()
                            }
                            diff::GitHeadError::Untracked => {
                                "This file is not committed in Git HEAD yet.".to_string()
                            }
                            diff::GitHeadError::GitUnavailable => {
                                "Git is not installed or not available on PATH.".to_string()
                            }
                            diff::GitHeadError::Timeout => {
                                "Reading Git HEAD timed out after 5 seconds.".to_string()
                            }
                            diff::GitHeadError::TooLarge => {
                                "The Git HEAD version exceeds the 25 MB document limit.".to_string()
                            }
                            diff::GitHeadError::UnsafePath => {
                                "Blocked unsafe path (UNC, device, symlink, or reparse point)."
                                    .to_string()
                            }
                            diff::GitHeadError::CommandFailed(msg) => {
                                format!("Git failed: {msg}")
                            }
                        });
                        String::new()
                    }
                }
            } else {
                error = Some("Save this document inside a Git repository first.".to_string());
                String::new()
            }
        }
        "tab" => {
            left_label = j
                .compare_tab_title
                .clone()
                .unwrap_or_else(|| "Selected tab".to_string());
            if let Some(t) = j.compare_tab_text.clone() {
                storage::normalize_line_endings_lf(&t)
            } else if let Some(ref p) = j.compare_file_path {
                match diff::read_diff_file(p) {
                    Ok(t) => t,
                    Err(msg) => {
                        error = Some(msg);
                        String::new()
                    }
                }
            } else {
                error = Some("Selected tab is no longer available.".to_string());
                String::new()
            }
        }
        "file" => {
            if let Some(ref p) = j.compare_file_path {
                left_label = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(util::strip_bidi_controls)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Selected file".to_string());
                match diff::read_diff_file(p) {
                    Ok(t) => t,
                    Err(msg) => {
                        error = Some(msg);
                        String::new()
                    }
                }
            } else {
                left_label = "Select a file…".to_string();
                error = Some("Choose a Markdown file to compare against.".to_string());
                String::new()
            }
        }
        _ => {
            left_label = "Last saved".to_string();
            j.saved_baseline.clone()
        }
    };

    let current_lf = storage::normalize_line_endings_lf(&j.current_draft);
    let (old_text, new_text) = if j.swap {
        std::mem::swap(&mut left_label, &mut right_label);
        (&current_lf, &baseline_text)
    } else {
        (&baseline_text, &current_lf)
    };

    let (summary, prose) = if error.is_some() {
        (None, None)
    } else {
        let line_summary = diff::compute_line_diff(old_text, new_text, 3);
        let prose_res = if j.view_kind == "prose" {
            Some(diff::compute_prose_diff(
                old_text,
                new_text,
                j.enable_wikilinks,
            ))
        } else {
            None
        };
        (Some(line_summary), prose_res)
    };

    let _ = tx.send_event(UserEvent::DiffReady(
        j.doc_version,
        DiffReadyPayload {
            request_id: j.request_id,
            tab_id: j.tab_id,
            mode: j.mode,
            baseline_kind: j.baseline_kind,
            view_kind: j.view_kind,
            swap: j.swap,
            title: j.title,
            left_label,
            right_label,
            disk_missing,
            in_git_repo: j.in_git_repo,
            error,
            summary,
            prose,
        },
    ));
}

fn run_html_export_job(j: HtmlExportJob, tx: &tao::event_loop::EventLoopProxy<UserEvent>) {
    let doc = if let Some(raw) = j.raw_markdown {
        markdown::render_markdown_with_options(
            &raw,
            RenderOptions {
                sourcepos: false,
                enable_wikilinks: j.enable_wikilinks,
            },
        )
    } else if let Some(cached) = j.cached_doc {
        cached
    } else {
        return;
    };
    let base_theme_css = themes::resolve_theme_css(&j.color_theme);
    let theme_css =
        themes::compose_theme_with_accent_css(&base_theme_css, &j.accent_light, &j.accent_dark);
    let custom_css = themes::load_custom_css();
    let html = if j.inline_images {
        themes::export_portable_html(
            &j.title,
            j.eff_theme,
            &theme_css,
            &custom_css,
            &doc,
            j.include_frontmatter,
            j.block_remote_images,
            j.doc_dir.as_deref(),
            j.git_root.as_deref(),
        )
    } else {
        themes::export_standalone_html_with_options(
            &j.title,
            j.eff_theme,
            &theme_css,
            &custom_css,
            &doc,
            j.include_frontmatter,
            j.block_remote_images,
        )
    };
    let result = storage::atomic_write_file(&j.save_path, None, html.as_bytes(), 50 * 1024 * 1024)
        .map(|_| {
            let name = j
                .save_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("HTML file");
            format!("Exported {name}")
        })
        .map_err(|e| format!("{}\n\n{e}", j.save_path.display()));
    let _ = tx.send_event(UserEvent::HtmlExportDone(result));
}

#[cfg(target_os = "windows")]
fn is_windows_process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => {
            let mut exit_code = 0u32;
            let ok = unsafe { GetExitCodeProcess(handle, &mut exit_code) }.is_ok();
            let _ = unsafe { CloseHandle(handle) };
            // Fail safe (treat as alive) if GetExitCodeProcess fails.
            !ok || exit_code == STILL_ACTIVE
        }
        Err(e) => {
            // If access is denied, a process with this PID exists under another integrity/user.
            e.code() == ERROR_ACCESS_DENIED.to_hresult()
        }
    }
}

/// Cleans up orphaned per-process `WebView2*-ephemeral-<pid>` directories left behind by
/// previously crashed sessions (never touching the current process's active directory, any
/// concurrent live CaelMark process's directory, or any persistent non-ephemeral profile).
pub fn cleanup_stale_ephemeral_profiles() {
    #[cfg(target_os = "windows")]
    {
        let my_pid = std::process::id();
        if let Some(local) = dirs::data_local_dir() {
            let root = local.join("Cael").join("CaelMark");
            if let Ok(entries) = std::fs::read_dir(&root) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();
                    if !name_str.starts_with("WebView2") {
                        continue;
                    }
                    let Some((_, pid_str)) = name_str.rsplit_once("-ephemeral-") else {
                        continue;
                    };
                    let Ok(pid) = pid_str.parse::<u32>() else {
                        continue;
                    };
                    if pid == my_pid || is_windows_process_alive(pid) {
                        continue;
                    }
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
    }
}

pub enum PendingExternalAction {
    FilesDropped(Vec<PathBuf>),
    FolderDropped(PathBuf),
    ExternalOpen(Option<PathBuf>),
}

pub struct TabState {
    pub id: u64,
    pub current_file: Option<PathBuf>,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub raw_markdown: String,
    pub saved_markdown_lf: Option<String>,
    pub rendered: Option<RenderedDocument>,
    pub history: History,
    pub scroll_y: i32,
    pub pending_fragment: Option<String>,
    pub is_untitled: bool,
    pub untitled_label: Option<String>,
    pub dirty: bool,
    pub view_mode: ViewMode,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub had_invalid_utf8: bool,
    pub last_disk_fingerprint: Option<ContentFingerprint>,
    pub external_conflict: bool,
    pub allow_remote_images_once: bool,
    pub editor_scroll_top: i32,
    pub editor_sel_start: usize,
    pub editor_sel_end: usize,
    pub last_active_seq: u64,
}

impl TabState {
    pub fn empty(id: u64) -> Self {
        Self {
            id,
            current_file: None,
            doc_dir: None,
            git_root: None,
            raw_markdown: String::new(),
            saved_markdown_lf: None,
            rendered: None,
            history: History::new(),
            scroll_y: 0,
            pending_fragment: None,
            is_untitled: false,
            untitled_label: None,
            dirty: false,
            view_mode: ViewMode::Read,
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            last_disk_fingerprint: None,
            external_conflict: false,
            allow_remote_images_once: false,
            editor_scroll_top: 0,
            editor_sel_start: 0,
            editor_sel_end: 0,
            last_active_seq: 0,
        }
    }

    pub fn cached_memory_bytes(&self) -> usize {
        self.raw_markdown.len()
            + self.saved_markdown_lf.as_ref().map_or(0, String::len)
            + self.rendered.as_ref().map_or(0, |d| d.html_body.len())
    }

    /// Releases cached rendered HTML and raw Markdown for a clean file-backed tab so it can
    /// re-hydrate lazily from disk on return (never called on dirty or untitled tabs).
    pub fn evict_cached_render(&mut self) {
        if self.dirty || self.is_untitled || self.current_file.is_none() {
            return;
        }
        self.rendered = None;
        self.raw_markdown.clear();
        self.raw_markdown.shrink_to_fit();
        self.saved_markdown_lf = None;
    }

    pub fn display_title(&self) -> String {
        if let Some(ref label) = self.untitled_label {
            if self.current_file.is_none() && self.is_untitled {
                return label.clone();
            }
        }
        self.current_file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("New Tab")
            .to_string()
    }

    pub fn is_blank_start_tab(&self) -> bool {
        self.current_file.is_none() && !self.is_untitled && !self.dirty
    }

    pub fn ensure_saved_baseline(&mut self) -> &str {
        if self.saved_markdown_lf.is_none() {
            self.saved_markdown_lf = Some(storage::normalize_line_endings_lf(&self.raw_markdown));
        }
        self.saved_markdown_lf.as_deref().unwrap_or("")
    }

    pub fn apply_loaded_file(
        &mut self,
        path: PathBuf,
        doc_dir: Option<PathBuf>,
        git_root: Option<PathBuf>,
        loaded: LoadedFile,
        rendered: RenderedDocument,
        default_view_mode: ViewMode,
    ) {
        self.saved_markdown_lf = if default_view_mode != ViewMode::Read {
            Some(storage::normalize_line_endings_lf(&loaded.text))
        } else {
            None
        };
        self.raw_markdown = loaded.text;
        self.line_ending = loaded.line_ending;
        self.has_bom = loaded.has_bom;
        self.had_invalid_utf8 = loaded.had_invalid_utf8;
        self.last_disk_fingerprint = Some(loaded.fingerprint);
        self.dirty = false;
        self.external_conflict = false;
        self.allow_remote_images_once = false;
        self.is_untitled = false;
        self.untitled_label = None;
        self.current_file = Some(path);
        self.doc_dir = doc_dir;
        self.git_root = git_root;
        self.rendered = Some(rendered);
        self.view_mode = default_view_mode;
        self.editor_scroll_top = 0;
        self.editor_sel_start = 0;
        self.editor_sel_end = 0;
    }

    pub fn deferred_session(id: u64, path: PathBuf, scroll_y: i32, view_mode: ViewMode) -> Self {
        let mut tab = Self::empty(id);
        tab.doc_dir = path.parent().map(Path::to_path_buf);
        tab.current_file = Some(path.clone());
        tab.scroll_y = scroll_y;
        tab.view_mode = view_mode;
        tab.history.push(HistoryEntry::new(path, None));
        tab
    }
}

pub fn format_window_title(tab: &TabState, path_mode: TitleBarPath) -> String {
    if tab.is_blank_start_tab() {
        return "CaelMark".to_string();
    }
    let prefix = if tab.dirty { "● " } else { "" };
    match path_mode {
        TitleBarPath::Hidden => format!("{prefix}CaelMark"),
        TitleBarPath::FullPath => {
            let label = tab
                .current_file
                .as_ref()
                .map(|p| util::strip_verbatim_str(p))
                .unwrap_or_else(|| tab.display_title());
            format!("CaelMark - {prefix}{label}")
        }
        TitleBarPath::Filename => {
            let title = tab.display_title();
            format!("CaelMark - {prefix}{title}")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskChangeOutcome {
    Ignored,
    Conflict,
    Reloaded { needs_full_reload: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavePromptResult {
    Save,
    Discard,
    Cancel,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppDialogButton {
    pub id: String,
    pub label: String,
    pub variant: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppDialogSpec {
    pub id: u64,
    pub level: &'static str,
    pub title: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub buttons: Vec<AppDialogButton>,
    pub cancel_id: String,
    pub default_focus_id: String,
}

impl AppDialogSpec {
    pub fn notice(
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
        Self {
            id: 0,
            level,
            title: util::strip_bidi_controls(&title.into()),
            message: util::strip_bidi_controls(&message.into()),
            detail: detail.map(|d| util::strip_bidi_controls(&d)),
            buttons: vec![AppDialogButton {
                id: "ok".to_string(),
                label: "OK".to_string(),
                variant: "primary",
            }],
            cancel_id: "ok".to_string(),
            default_focus_id: "ok".to_string(),
        }
    }

    #[cfg(test)]
    pub fn unsaved_changes(id: u64, title: &str, closing: bool) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        let action_verb = if closing { "closing" } else { "continuing" };
        Self {
            id,
            level: "warning",
            title: "Unsaved Changes".to_string(),
            message: format!("Save changes to \"{safe_title}\" before {action_verb}?"),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "save".to_string(),
                    label: "Save".to_string(),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "discard".to_string(),
                    label: "Don't Save".to_string(),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: "Cancel".to_string(),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "save".to_string(),
        }
    }

    #[cfg(test)]
    pub fn confirm_discard_reload(id: u64, title: &str) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: "Unsaved Changes".to_string(),
            message: format!(
                "\"{safe_title}\" has unsaved edits.\n\nDiscard your edits and reload from disk?"
            ),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "discard".to_string(),
                    label: "Discard & Reload".to_string(),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: "Cancel".to_string(),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    #[cfg(test)]
    pub fn confirm_overwrite_conflict(id: u64, title: &str) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: "File Changed on Disk".to_string(),
            message: format!(
                "\"{safe_title}\" was modified externally on disk.\n\nOverwrite the file on disk with your edits?"
            ),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "overwrite".to_string(),
                    label: "Overwrite File".to_string(),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: "Cancel".to_string(),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    #[cfg(test)]
    pub fn confirm_lossy_utf8(id: u64, title: &str) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: "Encoding Warning".to_string(),
            message: format!(
                "\"{safe_title}\" contained invalid UTF-8 bytes when opened.\n\nSaving will replace invalid sequences with replacement characters (U+FFFD). Save anyway?"
            ),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "save".to_string(),
                    label: "Save Anyway".to_string(),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: "Cancel".to_string(),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    #[cfg(test)]
    pub fn confirm_external_link(id: u64, url: &str) -> Self {
        Self {
            id,
            level: "info",
            title: "Open External Link".to_string(),
            message: "Open this external link in your default application?".to_string(),
            detail: Some(util::strip_bidi_controls(url)),
            buttons: vec![
                AppDialogButton {
                    id: "open".to_string(),
                    label: "Open in Browser".to_string(),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "copy".to_string(),
                    label: "Copy Link".to_string(),
                    variant: "default",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: "Cancel".to_string(),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "open".to_string(),
        }
    }

    pub fn notice_i18n(
        localizer: &cael_core::i18n::Localizer,
        level: &'static str,
        title: impl Into<String>,
        message: impl Into<String>,
        detail: Option<String>,
    ) -> Self {
        Self {
            id: 0,
            level,
            title: cael_core::i18n::strip_unsafe_bidi_controls(&title.into()),
            message: cael_core::i18n::strip_unsafe_bidi_controls(&message.into()),
            detail: detail.map(|d| util::strip_bidi_controls(&d)),
            buttons: vec![AppDialogButton {
                id: "ok".to_string(),
                label: cael_core::i18n::strip_unsafe_bidi_controls(localizer.t("common.dialog.ok")),
                variant: "primary",
            }],
            cancel_id: "ok".to_string(),
            default_focus_id: "ok".to_string(),
        }
    }

    pub fn unsaved_changes_i18n(
        localizer: &cael_core::i18n::Localizer,
        id: u64,
        title: &str,
        closing: bool,
    ) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        let msg_key = if closing {
            "common.dialog.unsaved_message_closing"
        } else {
            "common.dialog.unsaved_message_continuing"
        };
        Self {
            id,
            level: "warning",
            title: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("common.dialog.unsaved_title"),
            ),
            message: cael_core::i18n::strip_unsafe_bidi_controls(
                &localizer.t_fmt(msg_key, &[("title", safe_title.as_str())]),
            ),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "save".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.save"),
                    ),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "discard".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.dont_save"),
                    ),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.cancel"),
                    ),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "save".to_string(),
        }
    }

    pub fn confirm_discard_reload_i18n(
        localizer: &cael_core::i18n::Localizer,
        id: u64,
        title: &str,
    ) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("common.dialog.unsaved_title"),
            ),
            message: cael_core::i18n::strip_unsafe_bidi_controls(&localizer.t_fmt(
                "caelmark.dialog.discard_reload_message",
                &[("name", safe_title.as_str())],
            )),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "discard".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("caelmark.dialog.discard_reload_btn"),
                    ),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.cancel"),
                    ),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    pub fn confirm_overwrite_conflict_i18n(
        localizer: &cael_core::i18n::Localizer,
        id: u64,
        title: &str,
    ) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("caelmark.dialog.file_changed_title"),
            ),
            message: cael_core::i18n::strip_unsafe_bidi_controls(&localizer.t_fmt(
                "caelmark.dialog.overwrite_conflict_message",
                &[("name", safe_title.as_str())],
            )),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "overwrite".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("caelmark.dialog.overwrite_conflict_btn"),
                    ),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.cancel"),
                    ),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    pub fn confirm_lossy_utf8_i18n(
        localizer: &cael_core::i18n::Localizer,
        id: u64,
        title: &str,
    ) -> Self {
        let safe_title = util::strip_bidi_controls(title);
        Self {
            id,
            level: "warning",
            title: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("caelmark.dialog.encoding_warning_title"),
            ),
            message: cael_core::i18n::strip_unsafe_bidi_controls(&localizer.t_fmt(
                "caelmark.dialog.lossy_utf8_message",
                &[("name", safe_title.as_str())],
            )),
            detail: None,
            buttons: vec![
                AppDialogButton {
                    id: "save".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("caelmark.dialog.lossy_utf8_btn"),
                    ),
                    variant: "danger",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.cancel"),
                    ),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "cancel".to_string(),
        }
    }

    pub fn confirm_external_link_i18n(
        localizer: &cael_core::i18n::Localizer,
        id: u64,
        url: &str,
    ) -> Self {
        Self {
            id,
            level: "info",
            title: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("common.dialog.external_link_title"),
            ),
            message: cael_core::i18n::strip_unsafe_bidi_controls(
                localizer.t("common.dialog.external_link_message"),
            ),
            detail: Some(util::strip_bidi_controls(url)),
            buttons: vec![
                AppDialogButton {
                    id: "open".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.external_link_open"),
                    ),
                    variant: "primary",
                },
                AppDialogButton {
                    id: "copy".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.external_link_copy"),
                    ),
                    variant: "default",
                },
                AppDialogButton {
                    id: "cancel".to_string(),
                    label: cael_core::i18n::strip_unsafe_bidi_controls(
                        localizer.t("common.dialog.cancel"),
                    ),
                    variant: "default",
                },
            ],
            cancel_id: "cancel".to_string(),
            default_focus_id: "open".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum AfterDirtyPrompt {
    CloseTab(u64),
    CloseWindow {
        remaining: Vec<(u64, String)>,
        scroll_y: Option<i32>,
    },
    OpenFileDialog,
    OpenPath {
        path: PathBuf,
        line: Option<usize>,
        find_query: Option<String>,
    },
    NavigateMarkdown {
        path: PathBuf,
        fragment: Option<String>,
        from_scroll: Option<i32>,
    },
    StepHistory {
        from_scroll_y: Option<i32>,
        back: bool,
    },
    FilesDropped(Vec<PathBuf>),
}

#[derive(Debug, Clone)]
pub struct PendingSaveContinuation {
    pub tab_id: u64,
    pub target_path: PathBuf,
    pub expected_parent: Option<PathBuf>,
    pub draft_seq: Option<u64>,
    pub skip_lossy_confirm: bool,
    pub skip_conflict_confirm: bool,
    pub after_save: Option<Box<AfterDirtyPrompt>>,
}

#[derive(Debug, Clone)]
pub enum PendingDialog {
    UnsavedChanges {
        tab_id: u64,
        after: AfterDirtyPrompt,
    },
    ConfirmDiscardReload {
        tab_id: u64,
        path: PathBuf,
    },
    ConfirmLossyUtf8(PendingSaveContinuation),
    ConfirmOverwriteConflict(PendingSaveContinuation),
    ConfirmExternalLink {
        url: String,
    },
}

#[derive(Debug, Clone)]
pub struct PendingDialogEntry {
    pub id: u64,
    pub nav_version: u64,
    pub tab_id: u64,
    pub kind: PendingDialog,
}

pub enum SaveTabOutcome {
    Saved,
    CanceledOrFailed,
    NeedsDialog(Box<(AppDialogSpec, PendingDialog)>),
}

pub struct SharedDocState {
    pub config: AppConfig,
    pub system_dark: bool,
    pub is_associated: bool,
    pub tabs: Vec<TabState>,
    pub active_tab_id: u64,
    pub next_tab_id: u64,
    pub next_untitled_num: u64,
    pub doc_version: u64,
    /// Monotonic counter bumped only on full document navigations / tab switches (never on
    /// in-place watcher DOM patches), so open interactive modals are not invalidated when a
    /// clean background file changes on disk while a dialog is visible.
    pub nav_version: u64,
    pub preview_epoch: Arc<AtomicU64>,
    pub latest_preview_seq: Arc<AtomicU64>,
    pub localizer: cael_core::i18n::Localizer,
    /// Monotonic counter incremented on every `set_language` and `reload_locales` commit so
    /// in-flight HTML renders can detect stale loads (including `A -> B -> A` transitions).
    pub i18n_generation: u64,
    pub user_fonts: Arc<cael_core::fonts::UserFontStore>,
}

impl SharedDocState {
    pub fn active_tab(&self) -> &TabState {
        self.tabs
            .iter()
            .find(|t| t.id == self.active_tab_id)
            .unwrap_or(&self.tabs[0])
    }

    pub fn active_tab_mut(&mut self) -> &mut TabState {
        let target = self.active_tab_id;
        if let Some(idx) = self.tabs.iter().position(|t| t.id == target) {
            &mut self.tabs[idx]
        } else {
            &mut self.tabs[0]
        }
    }

    pub fn tab_summaries(&self) -> Vec<TabSummary> {
        self.tabs
            .iter()
            .map(|t| TabSummary {
                id: t.id,
                title: t.display_title(),
                file_path: t
                    .current_file
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                active: t.id == self.active_tab_id,
                dirty: t.dirty,
                is_untitled: t.is_untitled,
            })
            .collect()
    }

    pub fn find_tab_by_path(&self, path: &Path) -> Option<u64> {
        self.tabs.iter().find_map(|t| {
            t.current_file
                .as_ref()
                .filter(|p| util::paths_equal(p, path))
                .map(|_| t.id)
        })
    }

    pub fn add_empty_tab(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::empty(id);
        tab.view_mode = self.config.view_mode;
        self.tabs.push(tab);
        self.active_tab_id = id;
        id
    }

    pub fn add_untitled_tab(&mut self) -> u64 {
        let label = format!("Untitled-{}.md", self.next_untitled_num);
        self.next_untitled_num += 1;
        let mode = match self.config.view_mode {
            ViewMode::Edit => ViewMode::Edit,
            _ => ViewMode::Split,
        };
        let empty_rendered = markdown::render_markdown_with_sourcepos("", true);

        let target_id = if self.active_tab().is_blank_start_tab() {
            self.active_tab_id
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(TabState::empty(id));
            self.active_tab_id = id;
            id
        };

        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == target_id) {
            tab.current_file = None;
            tab.doc_dir = None;
            tab.git_root = None;
            tab.raw_markdown.clear();
            tab.saved_markdown_lf = Some(String::new());
            tab.rendered = Some(empty_rendered);
            tab.is_untitled = true;
            tab.untitled_label = Some(label);
            tab.dirty = false;
            tab.external_conflict = false;
            tab.allow_remote_images_once = false;
            tab.view_mode = mode;
            tab.line_ending = LineEnding::Lf;
            tab.has_bom = false;
            tab.had_invalid_utf8 = false;
            tab.last_disk_fingerprint = None;
            tab.scroll_y = 0;
            tab.editor_scroll_top = 0;
            tab.editor_sel_start = 0;
            tab.editor_sel_end = 0;
        }
        target_id
    }

    pub fn apply_tab_draft(&mut self, tab_id: u64, markdown: &str) -> Result<bool, &'static str> {
        if markdown.len() as u64 > markdown::MAX_MARKDOWN_FILE_BYTES {
            return Err("Document exceeds maximum supported size (25 MB).");
        }
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return Ok(false);
        };
        tab.ensure_saved_baseline();
        let norm = storage::normalize_line_endings_lf(markdown);
        let is_dirty = norm != tab.saved_markdown_lf.as_deref().unwrap_or("");
        let changed = tab.dirty != is_dirty;
        tab.raw_markdown = norm;
        tab.dirty = is_dirty;
        Ok(changed)
    }

    pub fn set_tab_dirty_flag(&mut self, tab_id: u64, dirty: bool) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return false;
        };
        // Only allow setting dirty=true without full content verification;
        // clearing dirty requires apply_tab_draft matching baseline or save completion.
        if !dirty {
            return false;
        }
        let changed = !tab.dirty;
        tab.dirty = true;
        changed
    }

    pub fn mark_tab_saved(
        &mut self,
        tab_id: u64,
        saved_path: PathBuf,
        content_lf: String,
        fp: ContentFingerprint,
        line_ending: LineEnding,
        has_bom: bool,
    ) {
        let doc_dir = saved_path.parent().map(Path::to_path_buf);
        let git_root = protocol::find_git_root(&saved_path);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            let cur_lf = storage::normalize_line_endings_lf(&tab.raw_markdown);
            let still_dirty = cur_lf != content_lf;
            tab.current_file = Some(saved_path.clone());
            tab.doc_dir = doc_dir;
            tab.git_root = git_root;
            tab.is_untitled = false;
            tab.untitled_label = None;
            tab.dirty = still_dirty;
            tab.external_conflict = false;
            tab.had_invalid_utf8 = false;
            tab.line_ending = line_ending;
            tab.has_bom = has_bom;
            tab.saved_markdown_lf = if tab.view_mode != ViewMode::Read || still_dirty {
                Some(content_lf.clone())
            } else {
                None
            };
            if !still_dirty {
                tab.raw_markdown = content_lf;
            }
            tab.last_disk_fingerprint = Some(fp);
            if tab.history.current().is_none() {
                tab.history.push(HistoryEntry::new(saved_path, None));
            }
        }
    }

    pub fn dirty_tab_ids(&self) -> Vec<(u64, String)> {
        self.tabs
            .iter()
            .filter(|t| t.dirty)
            .map(|t| (t.id, t.display_title()))
            .collect()
    }

    pub fn apply_disk_change_to_active(
        &mut self,
        loaded: LoadedFile,
        new_doc: RenderedDocument,
        force_full: bool,
    ) -> DiskChangeOutcome {
        let block_remote = self.config.block_remote_images;
        let tab = self.active_tab_mut();
        if !force_full && tab.last_disk_fingerprint == Some(loaded.fingerprint) {
            return DiskChangeOutcome::Ignored;
        }
        if !force_full && tab.dirty {
            tab.external_conflict = true;
            return DiskChangeOutcome::Conflict;
        }
        let prev_math = tab.rendered.as_ref().is_some_and(|d| d.has_math);
        let prev_mermaid = tab.rendered.as_ref().is_some_and(|d| d.has_mermaid);
        // If `allow_remote_images_once` relaxed the page's CSP (`img-src ... https:`),
        // force a full reload so Strict Offline CSP is immediately re-applied on disk change.
        let needs_full_reload = force_full
            || (block_remote && tab.allow_remote_images_once)
            || (new_doc.has_math && !prev_math && tab.view_mode == ViewMode::Read)
            || (new_doc.has_mermaid && !prev_mermaid && tab.view_mode == ViewMode::Read);
        tab.saved_markdown_lf = if tab.view_mode != ViewMode::Read {
            Some(storage::normalize_line_endings_lf(&loaded.text))
        } else {
            None
        };
        tab.raw_markdown = loaded.text;
        tab.line_ending = loaded.line_ending;
        tab.has_bom = loaded.has_bom;
        tab.had_invalid_utf8 = loaded.had_invalid_utf8;
        tab.last_disk_fingerprint = Some(loaded.fingerprint);
        tab.dirty = false;
        tab.external_conflict = false;
        tab.allow_remote_images_once = false;
        tab.rendered = Some(new_doc);
        self.doc_version += 1;
        if needs_full_reload {
            self.nav_version += 1;
        }
        self.bump_preview_epoch();
        DiskChangeOutcome::Reloaded { needs_full_reload }
    }

    pub fn bump_nav(&mut self) -> u64 {
        self.doc_version += 1;
        self.nav_version += 1;
        self.touch_active_tab();
        self.evict_inactive_tab_renders();
        self.doc_version
    }

    pub fn touch_active_tab(&mut self) {
        let seq = self.nav_version.max(self.doc_version);
        self.active_tab_mut().last_active_seq = seq;
    }

    /// Reclaims Rust RAM from inactive clean file-backed tabs according to
    /// `config.inactive_tab_eviction` (`Off` / `Auto` / `Aggressive`). Never evicts the active
    /// tab, dirty tabs, or untitled tabs.
    pub fn evict_inactive_tab_renders(&mut self) {
        const AUTO_KEEP_RECENT_INACTIVE: usize = 4; // + 1 active = 5 tabs total
        const AUTO_MAX_INACTIVE_BYTES: usize = 64 * 1024 * 1024;

        let policy = self.config.inactive_tab_eviction;
        if policy == InactiveTabEviction::Off {
            return;
        }
        let active_id = self.active_tab_id;
        if policy == InactiveTabEviction::Aggressive {
            for tab in &mut self.tabs {
                if tab.id != active_id {
                    tab.evict_cached_render();
                }
            }
            return;
        }

        // Auto policy: keep the most recently active inactive tabs within count and byte budgets.
        let mut candidates: Vec<(usize, u64, usize)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t.id != active_id
                    && !t.dirty
                    && !t.is_untitled
                    && t.current_file.is_some()
                    && (t.rendered.is_some() || !t.raw_markdown.is_empty())
            })
            .map(|(idx, t)| (idx, t.last_active_seq, t.cached_memory_bytes()))
            .collect();
        // Most recently active first.
        candidates.sort_by_key(|a| std::cmp::Reverse(a.1));
        let mut kept_count = 0usize;
        let mut kept_bytes = 0usize;
        for (idx, _seq, bytes) in candidates {
            if kept_count < AUTO_KEEP_RECENT_INACTIVE
                && kept_bytes.saturating_add(bytes) <= AUTO_MAX_INACTIVE_BYTES
            {
                kept_count += 1;
                kept_bytes = kept_bytes.saturating_add(bytes);
            } else {
                self.tabs[idx].evict_cached_render();
            }
        }
    }

    pub fn clear_all_tab_histories(&mut self) {
        for tab in &mut self.tabs {
            let cur = tab.current_file.clone();
            tab.history = History::new();
            if let Some(path) = cur {
                tab.history.push(HistoryEntry::new(path, None));
            }
        }
    }

    pub fn bump_preview_epoch(&self) {
        self.preview_epoch.fetch_add(1, Ordering::Relaxed);
        self.latest_preview_seq.store(0, Ordering::Relaxed);
    }

    pub fn close_tab(&mut self, id: u64) {
        let Some(idx) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            let fresh_id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(TabState::empty(fresh_id));
            self.active_tab_id = fresh_id;
        } else if self.active_tab_id == id {
            let next_idx = idx.min(self.tabs.len() - 1);
            self.active_tab_id = self.tabs[next_idx].id;
        }
        self.bump_preview_epoch();
    }

    pub fn reorder_tab(&mut self, from_id: u64, to_id: u64) -> bool {
        if from_id == to_id {
            return false;
        }
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == from_id) else {
            return false;
        };
        let Some(to_idx) = self.tabs.iter().position(|t| t.id == to_id) else {
            return false;
        };
        let tab = self.tabs.remove(from_idx);
        self.tabs.insert(to_idx, tab);
        true
    }
}

pub fn read_state(shared: &Arc<RwLock<SharedDocState>>) -> RwLockReadGuard<'_, SharedDocState> {
    shared.read().unwrap_or_else(|e| e.into_inner())
}

pub fn write_state(shared: &Arc<RwLock<SharedDocState>>) -> RwLockWriteGuard<'_, SharedDocState> {
    shared.write().unwrap_or_else(|e| e.into_inner())
}

#[derive(Serialize)]
pub struct LiveReloadPayload<'a> {
    pub raw_markdown: Option<&'a str>,
    pub html_body: &'a str,
    pub toc: &'a [markdown::TocEntry],
    pub frontmatter: &'a [markdown::FrontmatterEntry],
    pub has_math: bool,
    pub has_mermaid: bool,
    pub remote_image_count: usize,
    pub word_count: usize,
    pub reading_minutes: u32,
    pub file_bytes: usize,
    pub render_time_us: u64,
    pub dirty: bool,
    pub external_conflict: bool,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub force_update_editor: bool,
}

#[derive(Serialize)]
pub struct PreviewPatchPayload<'a> {
    pub seq: u64,
    pub tab_id: u64,
    pub html_body: &'a str,
    pub toc: &'a [markdown::TocEntry],
    pub frontmatter: &'a [markdown::FrontmatterEntry],
    pub has_math: bool,
    pub has_mermaid: bool,
    pub remote_image_count: usize,
    pub word_count: usize,
    pub reading_minutes: u32,
    pub file_bytes: usize,
    pub render_time_us: u64,
}

#[derive(Serialize)]
pub struct SaveCompletePayload<'a> {
    pub tab_id: u64,
    pub saved_draft_seq: Option<u64>,
    pub file_path: &'a str,
    pub file_name: &'a str,
    pub dirty: bool,
    pub is_untitled: bool,
    pub external_conflict: bool,
    pub line_ending: LineEnding,
    pub has_bom: bool,
    pub tabs: &'a [TabSummary],
}

#[derive(Serialize)]
pub struct TabsTitlePayload<'a> {
    pub tabs: &'a [TabSummary],
    pub dirty: bool,
    pub file_name: &'a str,
}

#[derive(Serialize)]
pub struct LinkPreviewPayload<'a> {
    pub seq: u64,
    pub href: &'a str,
    pub kind: &'a str,
    pub label: &'a str,
}

#[derive(Serialize)]
pub struct HistoryStatePayload {
    pub can_back: bool,
    pub can_forward: bool,
}

#[derive(Serialize)]
struct HistoryJumpPayload<'a> {
    fragment: Option<&'a str>,
    scroll_y: Option<i32>,
    can_back: bool,
    can_forward: bool,
}

pub struct LoadDocOptions {
    pub fragment: Option<String>,
    pub scroll_y: Option<i32>,
    pub push_history: bool,
}

pub struct PreparedTabDoc {
    pub clean_path: PathBuf,
    pub doc_dir: Option<PathBuf>,
    pub git_root: Option<PathBuf>,
    pub loaded: LoadedFile,
    pub rendered: RenderedDocument,
}

pub fn effective_dark(theme: ThemeMode, system_dark: bool) -> bool {
    match theme {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_dark,
    }
}

pub fn effective_theme_str(theme: ThemeMode, system_dark: bool) -> &'static str {
    if effective_dark(theme, system_dark) {
        "dark"
    } else {
        "light"
    }
}

#[cfg(target_os = "windows")]
pub fn to_wry_theme(theme: ThemeMode) -> WryTheme {
    match theme {
        ThemeMode::Light => WryTheme::Light,
        ThemeMode::Dark => WryTheme::Dark,
        ThemeMode::System => WryTheme::Auto,
    }
}

pub fn make_unc_blocked_notice(path: &Path) -> AppDialogSpec {
    AppDialogSpec::notice(
        "warning",
        "Network Path Blocked",
        "For security, CaelMark blocks loading files over UNC or raw device paths.",
        Some(path.display().to_string()),
    )
}

pub fn show_app_dialog(webview: &wry::WebView, spec: &AppDialogSpec) {
    let json = template::safe_json_for_script_tag(spec);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkShowDialog && window.__caelmarkShowDialog({json});"
    ));
}

pub fn show_toast(webview: &wry::WebView, message: &str) {
    let safe = cael_core::i18n::strip_unsafe_bidi_controls(message);
    let json = template::safe_json_for_script_tag(&safe);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkToast && window.__caelmarkToast({json});"
    ));
}

pub fn show_app_notice(
    webview: &wry::WebView,
    level: &'static str,
    title: impl Into<String>,
    message: impl Into<String>,
    detail: Option<String>,
) {
    let spec = AppDialogSpec::notice(level, title, message, detail);
    show_app_dialog(webview, &spec);
}

pub fn show_unc_blocked_dialog(webview: &wry::WebView, path: &Path) {
    show_app_dialog(webview, &make_unc_blocked_notice(path));
}

/// Validates a path received from an external source (single-instance pipe or UI IPC).
/// Rejects UNC/device paths and symlinks before canonicalization, and rejects non-Markdown extensions.
pub fn validate_external_open_path(path: &Path) -> Option<PathBuf> {
    let clean = util::canonical_local_regular_file(path).ok()?;
    if !protocol::is_markdown_path(&clean) {
        return None;
    }
    Some(clean)
}

/// Resolves and validates a local regular document file without following symlinks or
/// disallowed reparse points, showing an appropriate themed notice on failure.
pub fn resolve_open_document_path(
    webview: &wry::WebView,
    path: &Path,
    require_markdown: bool,
) -> Option<PathBuf> {
    let clean = match util::canonical_local_regular_file(path) {
        Ok(p) => p,
        Err(util::LocalFileError::UncBlocked(blocked)) => {
            show_unc_blocked_dialog(webview, &blocked);
            return None;
        }
        Err(util::LocalFileError::SymlinkBlocked(p)) => {
            show_app_notice(
                webview,
                "warning",
                "Symbolic Link Blocked",
                "For security, opening symbolic links or disallowed reparse points is blocked.",
                Some(p.display().to_string()),
            );
            return None;
        }
        Err(util::LocalFileError::NotFound(p)) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                "File not found.",
                Some(p.display().to_string()),
            );
            return None;
        }
        Err(util::LocalFileError::NotAFile(p)) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                "Path is not a regular file.",
                Some(p.display().to_string()),
            );
            return None;
        }
        Err(util::LocalFileError::Io(msg)) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                msg,
                Some(path.display().to_string()),
            );
            return None;
        }
    };
    if require_markdown && !protocol::is_markdown_path(&clean) {
        show_app_notice(
            webview,
            "warning",
            "Unsupported File Type",
            "Only Markdown files can be opened.",
            Some(clean.display().to_string()),
        );
        return None;
    }
    Some(clean)
}

pub fn apply_window_appearance(hwnd: isize, cfg: &AppConfig, system_dark: bool) -> (u8, u8, u8) {
    let dark = effective_dark(cfg.theme, system_dark);
    windows_assoc::set_titlebar_dark_mode(hwnd, dark);
    windows_assoc::set_mica_backdrop(hwnd, cfg.mica_backdrop);
    let css = themes::resolve_theme_css(&cfg.color_theme);
    let bg_rgb = themes::extract_theme_bg_rgb(&css, dark);
    windows_assoc::set_window_background_brush(hwnd, bg_rgb.0, bg_rgb.1, bg_rgb.2);
    if cfg.match_titlebar_color {
        let (caption_bgr, text_bgr) = themes::extract_theme_titlebar_colors(&css, dark);
        windows_assoc::set_titlebar_colors(hwnd, caption_bgr, text_bgr);
    } else {
        windows_assoc::set_titlebar_colors(hwnd, None, None);
    }
    bg_rgb
}

/// Atomically writes session tabs, scroll positions, and window geometry in ONE synchronous
/// `config::update_at` call on window close, after flushing any pending debounced saves.
pub fn save_exit_state(
    config_path: &Path,
    shared: &Arc<RwLock<SharedDocState>>,
    window: &tao::window::Window,
    last_logical_size: Option<(u32, u32)>,
    last_phys_pos: Option<(i32, i32)>,
) {
    config::flush_pending_saves();
    let (restore_session, remember_scroll, tab_paths, active_idx, active_file_scroll) = {
        let st = read_state(shared);
        let mut paths = Vec::new();
        let mut active_index = 0usize;
        for tab in &st.tabs {
            if let Some(ref p) = tab.current_file {
                let s = util::strip_verbatim_str(p);
                if !s.trim().is_empty() && !protocol::is_unc_path_str(&s) {
                    if tab.id == st.active_tab_id {
                        active_index = paths.len();
                    }
                    paths.push(s);
                }
            }
        }
        let active_tab = st.active_tab();
        let active_scroll = active_tab
            .current_file
            .as_ref()
            .map(|p| (p.clone(), active_tab.scroll_y));
        (
            st.config.restore_session,
            st.config.remember_scroll_position,
            paths,
            active_index,
            active_scroll,
        )
    };
    let is_max = window.is_maximized();
    let _ = config::update_at(config_path, |cfg| {
        if restore_session {
            cfg.set_session(tab_paths, active_idx);
        } else {
            cfg.clear_session();
        }
        if remember_scroll {
            if let Some((ref file, scroll_y)) = active_file_scroll {
                cfg.set_scroll_position(file, scroll_y);
            }
        }
        cfg.window_maximized = is_max;
        if let Some((w, h)) = last_logical_size {
            cfg.window_width = Some(w);
            cfg.window_height = Some(h);
        }
        if let Some((x, y)) = last_phys_pos {
            cfg.window_x = Some(x);
            cfg.window_y = Some(y);
        }
    });
}

pub fn sync_window_for_active_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
) {
    let (current_file, title) = {
        let st = read_state(shared);
        let tab = st.active_tab();
        (
            tab.current_file.clone(),
            format_window_title(tab, st.config.title_bar_path),
        )
    };

    match current_file {
        Some(path) => {
            if let Some(w) = watcher.as_mut() {
                let _ = w.watch(&path);
            }
        }
        None => {
            if let Some(w) = watcher.as_mut() {
                w.clear();
            }
        }
    }
    window.set_title(&title);
}

fn prompt_unsaved_changes_native_fallback(title: &str) -> SavePromptResult {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Unsaved Changes")
        .set_description(format!(
            "Save changes to \"{title}\" before closing?\n\nYes: Save changes\nNo: Discard unsaved changes\nCancel: Stay in document"
        ))
        .set_buttons(rfd::MessageButtons::YesNoCancel)
        .show();
    match res {
        rfd::MessageDialogResult::Yes => SavePromptResult::Save,
        rfd::MessageDialogResult::No => SavePromptResult::Discard,
        _ => SavePromptResult::Cancel,
    }
}

fn prompt_confirm_overwrite_native_fallback(title: &str) -> bool {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — File Changed on Disk")
        .set_description(format!(
            "\"{title}\" was modified externally on disk.\n\nOverwrite the file on disk with your edits?"
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    res == rfd::MessageDialogResult::Yes
}

fn prompt_confirm_lossy_utf8_native_fallback(title: &str) -> bool {
    let res = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("CaelMark — Encoding Warning")
        .set_description(format!(
            "\"{title}\" contained invalid UTF-8 bytes when opened.\n\nSaving will replace invalid sequences with U+FFFD replacement characters. Save anyway?"
        ))
        .set_buttons(rfd::MessageButtons::YesNo)
        .show();
    res == rfd::MessageDialogResult::Yes
}

pub fn push_tabs_and_title(
    shared: &Arc<RwLock<SharedDocState>>,
    window: &tao::window::Window,
    webview: &wry::WebView,
) {
    let (tabs, dirty, file_name, win_title) = {
        let st = read_state(shared);
        let tab = st.active_tab();
        (
            st.tab_summaries(),
            tab.dirty,
            tab.display_title(),
            format_window_title(tab, st.config.title_bar_path),
        )
    };
    window.set_title(&win_title);
    let payload = TabsTitlePayload {
        tabs: &tabs,
        dirty,
        file_name: &file_name,
    };
    let json = template::safe_json_for_script_tag(&payload);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkDirtyState && window.__caelmarkDirtyState({json});"
    ));
}

#[allow(clippy::too_many_arguments)]
pub fn begin_save_tab_to_disk(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    tab_id: u64,
    force_save_as: bool,
    draft_override: Option<&str>,
    draft_seq: Option<u64>,
    after_save: Option<Box<AfterDirtyPrompt>>,
    next_dialog_id: &mut u64,
) -> SaveTabOutcome {
    if let Some(md) = draft_override {
        let res = write_state(shared).apply_tab_draft(tab_id, md);
        if let Err(msg) = res {
            show_app_notice(webview, "error", "Save Failed", msg, None);
            return SaveTabOutcome::CanceledOrFailed;
        }
    }

    let target_info = {
        let st = read_state(shared);
        st.tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.current_file.clone(), t.doc_dir.clone(), t.display_title()))
    };
    let Some((current_file, doc_dir, display_title)) = target_info else {
        return SaveTabOutcome::CanceledOrFailed;
    };

    let (target_path, expected_parent) = match (&current_file, force_save_as) {
        (Some(existing), false) => (existing.clone(), doc_dir),
        _ => {
            let default_name = if display_title.is_empty() {
                "Untitled.md".to_string()
            } else {
                display_title.clone()
            };
            let mut dlg = rfd::FileDialog::new()
                .set_title(format!("Save \"{default_name}\""))
                .add_filter("Markdown Files", &["md", "markdown", "mdown", "mkd"])
                .set_file_name(&default_name);
            if let Some(dir) = doc_dir.as_deref() {
                dlg = dlg.set_directory(dir);
            }
            let Some(picked) = dlg.save_file() else {
                return SaveTabOutcome::CanceledOrFailed;
            };
            match storage::normalize_save_as_path(&picked) {
                Ok(p) => (p, None),
                Err(e) => {
                    show_app_notice(
                        webview,
                        "warning",
                        "Invalid Save Location",
                        e.to_string(),
                        None,
                    );
                    return SaveTabOutcome::CanceledOrFailed;
                }
            }
        }
    };

    let cont = PendingSaveContinuation {
        tab_id,
        target_path,
        expected_parent,
        draft_seq,
        skip_lossy_confirm: false,
        skip_conflict_confirm: false,
        after_save,
    };
    continue_save_tab_to_disk(
        shared,
        config_path,
        watcher,
        window,
        webview,
        cont,
        next_dialog_id,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn continue_save_tab_to_disk(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    cont: PendingSaveContinuation,
    next_dialog_id: &mut u64,
) -> SaveTabOutcome {
    let snapshot = {
        let st = read_state(shared);
        st.tabs.iter().find(|t| t.id == cont.tab_id).map(|t| {
            (
                t.current_file.clone(),
                t.display_title(),
                t.raw_markdown.clone(),
                t.line_ending,
                t.has_bom,
                t.had_invalid_utf8,
                t.external_conflict,
                t.last_disk_fingerprint,
            )
        })
    };
    let Some((
        current_file,
        display_title,
        raw_markdown,
        line_ending,
        has_bom,
        had_invalid_utf8,
        external_conflict,
        last_disk_fingerprint,
    )) = snapshot
    else {
        return SaveTabOutcome::CanceledOrFailed;
    };

    let same_as_current = current_file.as_ref().is_some_and(|cur| {
        if cfg!(target_os = "windows") {
            util::strip_verbatim_str(&cont.target_path)
                .eq_ignore_ascii_case(&util::strip_verbatim_str(cur))
        } else {
            util::strip_verbatim(&cont.target_path) == util::strip_verbatim(cur)
        }
    });

    if had_invalid_utf8 && same_as_current && !cont.skip_lossy_confirm {
        let id = *next_dialog_id;
        *next_dialog_id += 1;
        let loc = read_state(shared).localizer.clone();
        return SaveTabOutcome::NeedsDialog(Box::new((
            AppDialogSpec::confirm_lossy_utf8_i18n(&loc, id, &display_title),
            PendingDialog::ConfirmLossyUtf8(cont),
        )));
    }

    if same_as_current && !cont.skip_conflict_confirm {
        let disk_changed = external_conflict
            || last_disk_fingerprint.is_some_and(|last_fp| {
                storage::fingerprint_file(&cont.target_path, markdown::MAX_MARKDOWN_FILE_BYTES)
                    .ok()
                    .is_some_and(|disk_fp| disk_fp != last_fp)
            });
        if disk_changed {
            let id = *next_dialog_id;
            *next_dialog_id += 1;
            let loc = read_state(shared).localizer.clone();
            return SaveTabOutcome::NeedsDialog(Box::new((
                AppDialogSpec::confirm_overwrite_conflict_i18n(&loc, id, &display_title),
                PendingDialog::ConfirmOverwriteConflict(cont),
            )));
        }
    }

    let content_lf = storage::normalize_line_endings_lf(&raw_markdown);
    let (written_path, fp) = match storage::atomic_write_markdown(
        &cont.target_path,
        cont.expected_parent.as_deref(),
        &content_lf,
        line_ending,
        has_bom,
    ) {
        Ok(res) => res,
        Err(e) => {
            show_app_notice(
                webview,
                "error",
                "Save Failed",
                e.to_string(),
                Some(cont.target_path.display().to_string()),
            );
            return SaveTabOutcome::CanceledOrFailed;
        }
    };

    let (is_active, still_dirty, tabs_summary, file_name, win_title) = {
        let mut st = write_state(shared);
        st.mark_tab_saved(
            cont.tab_id,
            written_path.clone(),
            content_lf,
            fp,
            line_ending,
            has_bom,
        );
        let active = st.active_tab();
        let tab_ref = st.tabs.iter().find(|t| t.id == cont.tab_id);
        (
            st.active_tab_id == cont.tab_id,
            tab_ref.is_some_and(|t| t.dirty),
            st.tab_summaries(),
            tab_ref
                .map(TabState::display_title)
                .unwrap_or_else(|| "Document".to_string()),
            format_window_title(active, st.config.title_bar_path),
        )
    };

    save_session_state_with(config_path, shared, Some(&written_path), None);
    if is_active {
        sync_window_for_active_tab(shared, watcher, window);
    } else {
        window.set_title(&win_title);
    }

    let path_str = written_path.to_string_lossy();
    let payload = SaveCompletePayload {
        tab_id: cont.tab_id,
        saved_draft_seq: cont.draft_seq,
        file_path: &path_str,
        file_name: &file_name,
        dirty: still_dirty,
        is_untitled: false,
        external_conflict: false,
        line_ending,
        has_bom,
        tabs: &tabs_summary,
    };
    let json = template::safe_json_for_script_tag(&payload);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkSaveComplete && window.__caelmarkSaveComplete({json});"
    ));
    SaveTabOutcome::Saved
}

fn save_tab_to_disk_native_fallback(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    tab_id: u64,
) -> bool {
    let snapshot = {
        let st = read_state(shared);
        st.tabs.iter().find(|t| t.id == tab_id).map(|t| {
            (
                t.current_file.clone(),
                t.doc_dir.clone(),
                t.display_title(),
                t.raw_markdown.clone(),
                t.line_ending,
                t.has_bom,
                t.had_invalid_utf8,
                t.external_conflict,
                t.last_disk_fingerprint,
            )
        })
    };
    let Some((
        current_file,
        doc_dir,
        display_title,
        raw_markdown,
        line_ending,
        has_bom,
        had_invalid_utf8,
        external_conflict,
        last_disk_fingerprint,
    )) = snapshot
    else {
        return false;
    };

    let (target_path, expected_parent) = match &current_file {
        Some(existing) => (existing.clone(), doc_dir),
        None => {
            let default_name = if display_title.is_empty() {
                "Untitled.md".to_string()
            } else {
                display_title.clone()
            };
            let mut dlg = rfd::FileDialog::new()
                .set_title(format!("Save \"{default_name}\""))
                .add_filter("Markdown Files", &["md", "markdown", "mdown", "mkd"])
                .set_file_name(&default_name);
            if let Some(dir) = doc_dir.as_deref() {
                dlg = dlg.set_directory(dir);
            }
            let Some(picked) = dlg.save_file() else {
                return false;
            };
            match storage::normalize_save_as_path(&picked) {
                Ok(p) => (p, None),
                Err(e) => {
                    rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Warning)
                        .set_title("CaelMark — Invalid Save Location")
                        .set_description(e.to_string())
                        .show();
                    return false;
                }
            }
        }
    };

    let same_as_current = current_file.as_ref().is_some_and(|cur| {
        if cfg!(target_os = "windows") {
            util::strip_verbatim_str(&target_path)
                .eq_ignore_ascii_case(&util::strip_verbatim_str(cur))
        } else {
            util::strip_verbatim(&target_path) == util::strip_verbatim(cur)
        }
    });

    if had_invalid_utf8
        && same_as_current
        && !prompt_confirm_lossy_utf8_native_fallback(&display_title)
    {
        return false;
    }

    if same_as_current {
        let disk_changed = external_conflict
            || last_disk_fingerprint.is_some_and(|last_fp| {
                storage::fingerprint_file(&target_path, markdown::MAX_MARKDOWN_FILE_BYTES)
                    .ok()
                    .is_some_and(|disk_fp| disk_fp != last_fp)
            });
        if disk_changed && !prompt_confirm_overwrite_native_fallback(&display_title) {
            return false;
        }
    }

    let content_lf = storage::normalize_line_endings_lf(&raw_markdown);
    let (written_path, fp) = match storage::atomic_write_markdown(
        &target_path,
        expected_parent.as_deref(),
        &content_lf,
        line_ending,
        has_bom,
    ) {
        Ok(res) => res,
        Err(e) => {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("CaelMark — Save Failed")
                .set_description(format!("{}\n\n{e}", target_path.display()))
                .show();
            return false;
        }
    };

    let updated_cfg = config::update_at(config_path, |cfg| {
        cfg.push_recent_file(&written_path);
    })
    .ok();

    {
        let mut st = write_state(shared);
        if let Some(cfg) = updated_cfg {
            st.config = cfg;
        }
        st.mark_tab_saved(tab_id, written_path, content_lf, fp, line_ending, has_bom);
    }
    save_session_state(config_path, shared);
    sync_window_for_active_tab(shared, watcher, window);
    true
}

/// Emergency fallback only invoked if the WebView does not reply to a close-flush within 600 ms.
pub fn confirm_all_dirty_tabs_for_close_fallback(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
) -> bool {
    let dirty_tabs = read_state(shared).dirty_tab_ids();
    for (tab_id, title) in dirty_tabs {
        match prompt_unsaved_changes_native_fallback(&title) {
            SavePromptResult::Save => {
                if !save_tab_to_disk_native_fallback(shared, config_path, watcher, window, tab_id) {
                    return false;
                }
            }
            SavePromptResult::Discard => {}
            SavePromptResult::Cancel => return false,
        }
    }
    true
}

pub fn load_document_into_state(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    opts: LoadDocOptions,
) -> Option<String> {
    let clean_path = resolve_open_document_path(webview, path, true)?;

    let loaded = match storage::read_markdown_file_detailed(
        &clean_path,
        markdown::MAX_MARKDOWN_FILE_BYTES,
    ) {
        Ok(s) => s,
        Err(e) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                e.to_string(),
                Some(clean_path.display().to_string()),
            );
            return None;
        }
    };

    let (default_mode, enable_wikilinks) = {
        let st = read_state(shared);
        (st.config.view_mode, st.config.enable_wikilinks)
    };
    let rendered = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: default_mode != ViewMode::Read,
            enable_wikilinks,
        },
    );
    let doc_dir = clean_path.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&clean_path);

    let resolved_scroll = opts.scroll_y;
    let effective_scroll = {
        let mut st = write_state(shared);
        let has_fragment = opts.fragment.as_deref().is_some_and(|f| !f.is_empty());
        let saved_scroll = if has_fragment {
            None
        } else {
            resolved_scroll.or_else(|| st.config.get_scroll_position(&clean_path))
        };
        let cfg_mode = st.config.view_mode;
        {
            let tab = st.active_tab_mut();
            tab.apply_loaded_file(
                clean_path.clone(),
                doc_dir,
                git_root,
                loaded,
                rendered,
                cfg_mode,
            );
            tab.scroll_y = saved_scroll.unwrap_or(0);
            if opts.push_history {
                tab.history
                    .push(HistoryEntry::new(clean_path.clone(), opts.fragment.clone()));
            }
        }
        let version = st.bump_nav();
        st.bump_preview_epoch();
        (version, saved_scroll)
    };
    let (version, saved_scroll) = effective_scroll;

    save_session_state_with(config_path, shared, Some(&clean_path), None);
    sync_window_for_active_tab(shared, watcher, window);

    let mdapp = protocol::MDAPP_ORIGIN;
    let url = match opts.fragment.filter(|f| !f.is_empty()) {
        Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
        None => match saved_scroll.filter(|&y| y > 0) {
            Some(y) => format!("{mdapp}/doc?v={version}&scroll={y}"),
            None => format!("{mdapp}/doc?v={version}"),
        },
    };
    Some(url)
}

pub fn save_session_state(config_path: &Path, shared: &Arc<RwLock<SharedDocState>>) {
    save_session_state_with(config_path, shared, None, None);
}

/// Updates in-memory session/scroll/recent state immediately and schedules an off-thread
/// debounced atomic `config.toml` write so tab switches and opens never stall the UI thread.
pub fn save_session_state_with(
    config_path: &Path,
    shared: &Arc<RwLock<SharedDocState>>,
    push_recent: Option<&Path>,
    extra_scroll: Option<(&Path, i32)>,
) {
    let recent_owned = push_recent.map(Path::to_path_buf);
    let extra_owned = extra_scroll.map(|(p, y)| (p.to_path_buf(), y));
    let (restore_session, remember_scroll, tab_paths, active_idx, active_file_scroll) = {
        let mut st = write_state(shared);
        let mut paths = Vec::new();
        let mut active_index = 0usize;
        for tab in &st.tabs {
            if let Some(ref p) = tab.current_file {
                let s = util::strip_verbatim_str(p);
                if !s.trim().is_empty() && !protocol::is_unc_path_str(&s) {
                    if tab.id == st.active_tab_id {
                        active_index = paths.len();
                    }
                    paths.push(s);
                }
            }
        }
        let active_tab = st.active_tab();
        let active_scroll = active_tab
            .current_file
            .as_ref()
            .map(|p| (p.clone(), active_tab.scroll_y));
        let restore_session = st.config.restore_session;
        let remember_scroll = st.config.remember_scroll_position;
        if let Some(ref recent) = recent_owned {
            st.config.push_recent_file(recent);
        }
        if restore_session {
            st.config.set_session(paths.clone(), active_index);
        } else {
            st.config.clear_session();
        }
        if remember_scroll {
            if let Some((ref file, scroll_y)) = extra_owned {
                st.config.set_scroll_position(file, scroll_y);
            }
            if let Some((ref file, scroll_y)) = active_scroll {
                st.config.set_scroll_position(file, scroll_y);
            }
        }
        (
            restore_session,
            remember_scroll,
            paths,
            active_index,
            active_scroll,
        )
    };

    config::schedule_update_at(config_path, move |cfg| {
        if let Some(ref recent) = recent_owned {
            cfg.push_recent_file(recent);
        }
        if restore_session {
            cfg.set_session(tab_paths, active_idx);
        } else {
            cfg.clear_session();
        }
        if remember_scroll {
            if let Some((ref file, scroll_y)) = extra_owned {
                cfg.set_scroll_position(file, scroll_y);
            }
            if let Some((ref file, scroll_y)) = active_file_scroll {
                cfg.set_scroll_position(file, scroll_y);
            }
        }
    });
}

pub fn hydrate_active_tab_if_needed(shared: &Arc<RwLock<SharedDocState>>) -> bool {
    let pending = {
        let st = read_state(shared);
        let tab = st.active_tab();
        if tab.rendered.is_none() && !tab.is_untitled {
            tab.current_file
                .clone()
                .map(|p| (tab.id, p, tab.view_mode, st.config.enable_wikilinks))
        } else {
            None
        }
    };
    let Some((tab_id, path, view_mode, enable_wikilinks)) = pending else {
        return true;
    };
    let Ok(loaded) = storage::read_markdown_file_detailed(&path, markdown::MAX_MARKDOWN_FILE_BYTES)
    else {
        return false;
    };
    let rendered = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: view_mode != ViewMode::Read,
            enable_wikilinks,
        },
    );
    let doc_dir = path.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&path);

    let mut st = write_state(shared);
    if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
        if tab.rendered.is_none() && !tab.is_untitled {
            let keep_scroll = tab.scroll_y;
            tab.apply_loaded_file(path, doc_dir, git_root, loaded, rendered, view_mode);
            tab.scroll_y = keep_scroll;
        }
    }
    true
}

pub fn save_scroll_for_active_tab(
    _config_path: &Path,
    shared: &Arc<RwLock<SharedDocState>>,
    scroll_y: i32,
) {
    let clamped = scroll_y.clamp(0, 5_000_000);
    let mut st = write_state(shared);
    let remember = st.config.remember_scroll_position;
    let file = {
        let tab = st.active_tab_mut();
        tab.scroll_y = clamped;
        if remember {
            tab.current_file.clone()
        } else {
            None
        }
    };
    if let Some(file) = file {
        st.config.set_scroll_position(&file, clamped);
    }
}

/// Returns `Some(true)` if stepping history crosses to a different file while the active tab
/// has unsaved edits, `Some(false)` if stepping can proceed immediately, or `None` if there is
/// no history entry in that direction.
pub fn history_step_needs_dirty_confirm(
    shared: &Arc<RwLock<SharedDocState>>,
    back: bool,
) -> Option<bool> {
    let st = read_state(shared);
    let tab = st.active_tab();
    let target = if back {
        tab.history.peek_back()
    } else {
        tab.history.peek_forward()
    }?;
    let same_file = tab
        .current_file
        .as_ref()
        .is_some_and(|cur| util::paths_equal(cur, &target.path));
    Some(!same_file && tab.dirty)
}

pub fn commit_history_step(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    from_scroll_y: Option<i32>,
    back: bool,
) {
    let stepped = {
        let mut st = write_state(shared);
        let tab = st.active_tab_mut();
        tab.history.set_current_scroll_y(from_scroll_y);
        let entry = if back {
            tab.history.go_back().cloned()
        } else {
            tab.history.go_forward().cloned()
        };
        entry.map(|e| {
            let same_file = tab
                .current_file
                .as_ref()
                .is_some_and(|cur| util::paths_equal(cur, &e.path));
            let can_back = tab.history.can_back();
            let can_forward = tab.history.can_forward();
            (e, same_file, can_back, can_forward)
        })
    };

    if let Some((e, same_file, can_back, can_forward)) = stepped {
        if same_file {
            let payload = HistoryJumpPayload {
                fragment: e.fragment.as_deref(),
                scroll_y: e.scroll_y,
                can_back,
                can_forward,
            };
            let json = template::safe_json_for_script_tag(&payload);
            let _ = webview.evaluate_script(&format!(
                "window.__caelmarkHistoryJump && window.__caelmarkHistoryJump({json});"
            ));
        } else if let Some(url) = load_document_into_state(
            shared,
            config_path,
            watcher,
            window,
            webview,
            &e.path,
            LoadDocOptions {
                fragment: e.fragment,
                scroll_y: e.scroll_y,
                push_history: false,
            },
        ) {
            let _ = webview.load_url(&url);
        }
    }
}

pub fn open_path_in_new_or_existing_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    fragment: Option<String>,
) {
    let Some(clean_path) = resolve_open_document_path(webview, path, true) else {
        return;
    };
    let existing = {
        let mut st = write_state(shared);
        if let Some(tab_id) = st.find_tab_by_path(&clean_path) {
            st.active_tab_id = tab_id;
            let version = st.bump_nav();
            st.bump_preview_epoch();
            let scroll = st.active_tab().scroll_y;
            Some((version, scroll))
        } else {
            None
        }
    };

    if let Some((version, scroll)) = existing {
        let _ = hydrate_active_tab_if_needed(shared);
        save_session_state(config_path, shared);
        sync_window_for_active_tab(shared, watcher, window);
        let mdapp = protocol::MDAPP_ORIGIN;
        let url = match fragment.filter(|f| !f.is_empty()) {
            Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
            None if scroll > 0 => format!("{mdapp}/doc?v={version}&scroll={scroll}"),
            None => format!("{mdapp}/doc?v={version}"),
        };
        let _ = webview.load_url(&url);
        return;
    }

    let created_new_tab = {
        let mut st = write_state(shared);
        if st.active_tab().current_file.is_some() || st.active_tab().is_untitled {
            let prev_id = st.active_tab_id;
            let new_id = st.add_empty_tab();
            Some((prev_id, new_id))
        } else {
            None
        }
    };

    if let Some(url) = load_document_into_state(
        shared,
        config_path,
        watcher,
        window,
        webview,
        &clean_path,
        LoadDocOptions {
            fragment,
            scroll_y: None,
            push_history: true,
        },
    ) {
        let _ = webview.load_url(&url);
    } else if let Some((prev_id, new_id)) = created_new_tab {
        let mut st = write_state(shared);
        st.close_tab(new_id);
        st.active_tab_id = prev_id;
    }
}

pub fn prepare_tab_document(
    webview: &wry::WebView,
    path: &Path,
    default_view_mode: ViewMode,
    enable_wikilinks: bool,
) -> Option<PreparedTabDoc> {
    let clean_path = resolve_open_document_path(webview, path, true)?;

    let loaded = match storage::read_markdown_file_detailed(
        &clean_path,
        markdown::MAX_MARKDOWN_FILE_BYTES,
    ) {
        Ok(s) => s,
        Err(e) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                e.to_string(),
                Some(clean_path.display().to_string()),
            );
            return None;
        }
    };

    let rendered = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: default_view_mode != ViewMode::Read,
            enable_wikilinks,
        },
    );
    let doc_dir = clean_path.parent().map(Path::to_path_buf);
    let git_root = protocol::find_git_root(&clean_path);

    Some(PreparedTabDoc {
        clean_path,
        doc_dir,
        git_root,
        loaded,
        rendered,
    })
}

pub fn open_path_in_new_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    opts: LoadDocOptions,
) {
    let (default_mode, enable_wikilinks) = {
        let st = read_state(shared);
        (st.config.view_mode, st.config.enable_wikilinks)
    };
    let Some(doc) = prepare_tab_document(webview, path, default_mode, enable_wikilinks) else {
        return;
    };

    let clean_path_for_recent = doc.clean_path.clone();
    let (version, saved_scroll) = {
        let mut st = write_state(shared);
        if let Some(y) = opts.scroll_y {
            st.active_tab_mut().scroll_y = y;
        }
        let has_fragment = opts.fragment.as_deref().is_some_and(|f| !f.is_empty());
        // `opts.scroll_y` is the departing tab's scroll position (saved above); look up the
        // *new* tab's saved scroll position by its own path instead of copying the departing scroll.
        let saved_scroll = if has_fragment {
            None
        } else {
            st.config.get_scroll_position(&doc.clean_path)
        };
        let id = st.add_empty_tab();
        let cfg_mode = st.config.view_mode;
        let tab = st.tabs.iter_mut().find(|t| t.id == id).unwrap();
        let clean_path = doc.clean_path.clone();
        tab.apply_loaded_file(
            clean_path.clone(),
            doc.doc_dir,
            doc.git_root,
            doc.loaded,
            doc.rendered,
            cfg_mode,
        );
        tab.scroll_y = saved_scroll.unwrap_or(0);
        tab.pending_fragment = None;
        tab.history
            .push(HistoryEntry::new(clean_path, opts.fragment.clone()));
        let version = st.bump_nav();
        st.bump_preview_epoch();
        (version, saved_scroll)
    };

    save_session_state_with(config_path, shared, Some(&clean_path_for_recent), None);
    sync_window_for_active_tab(shared, watcher, window);
    let mdapp = protocol::MDAPP_ORIGIN;
    let url = match opts.fragment.filter(|f| !f.is_empty()) {
        Some(f) => format!("{mdapp}/doc?v={version}#{f}"),
        None => match saved_scroll.filter(|&y| y > 0) {
            Some(y) => format!("{mdapp}/doc?v={version}&scroll={y}"),
            None => format!("{mdapp}/doc?v={version}"),
        },
    };
    let _ = webview.load_url(&url);
}

pub fn spawn_workspace_folder_scan(
    proxy: &tao::event_loop::EventLoopProxy<UserEvent>,
    webview: &wry::WebView,
    dir_path: &Path,
) {
    if protocol::is_unc_path_str(&dir_path.to_string_lossy()) || util::symlink_targets_unc(dir_path)
    {
        show_unc_blocked_dialog(webview, dir_path);
        return;
    }
    if std::fs::symlink_metadata(dir_path)
        .is_ok_and(|m| util::is_symlink_or_reparse_path(dir_path, &m))
    {
        show_app_notice(
            webview,
            "warning",
            "Symbolic Link Blocked",
            "For security, opening symbolic links or disallowed reparse points is blocked.",
            Some(dir_path.display().to_string()),
        );
        return;
    }
    let clean_dir = match util::canonical_local_path(dir_path) {
        Ok(p) => p,
        Err(blocked) => {
            show_unc_blocked_dialog(webview, &blocked);
            return;
        }
    };
    if clean_dir.parent().is_none() || !clean_dir.is_dir() {
        show_app_notice(
            webview,
            "warning",
            "Unable to Open Folder",
            "Cannot open filesystem root or non-directory.",
            Some(clean_dir.display().to_string()),
        );
        return;
    }
    let tx = proxy.clone();
    let _ = std::thread::Builder::new()
        .name("caelmark-folder-scan".to_string())
        .spawn(move || {
            let tree = workspace::scan_workspace(&clean_dir, None);
            let entry = workspace::find_default_markdown_file(&tree);
            let _ = tx.send_event(UserEvent::FolderScanDone(clean_dir, entry));
        });
}

pub fn finish_open_workspace_folder(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    watcher: &mut Option<FileWatcher>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    clean_dir: PathBuf,
    entry_file: Option<PathBuf>,
) {
    let Some(entry_file) = entry_file else {
        show_app_notice(
            webview,
            "info",
            "No Markdown Files",
            "No Markdown files were found in this folder.",
            Some(clean_dir.display().to_string()),
        );
        return;
    };

    {
        let mut st = write_state(shared);
        st.config.toc_open = true;
        st.config.sidebar_tab = config::SidebarTab::Files;
    }
    config::schedule_update_at(config_path, |cfg| {
        cfg.toc_open = true;
        cfg.sidebar_tab = config::SidebarTab::Files;
    });

    open_path_in_new_or_existing_tab(
        shared,
        config_path,
        watcher,
        window,
        webview,
        &entry_file,
        None,
    );

    {
        let mut st = write_state(shared);
        let tab = st.active_tab_mut();
        if tab.git_root.is_none() {
            tab.git_root = Some(clean_dir);
        }
    }
}

pub fn open_path_in_background_tab(
    shared: &Arc<RwLock<SharedDocState>>,
    config_path: &Path,
    webview: &wry::WebView,
    path: &Path,
    fragment: Option<String>,
) {
    let Some(clean_path) = resolve_open_document_path(webview, path, true) else {
        return;
    };
    match std::fs::metadata(&clean_path) {
        Ok(meta) if meta.len() > markdown::MAX_MARKDOWN_FILE_BYTES => {
            show_app_notice(
                webview,
                "error",
                "File Too Large",
                "This file exceeds the 25 MB limit and cannot be opened.",
                Some(clean_path.display().to_string()),
            );
            return;
        }
        Err(e) => {
            show_app_notice(
                webview,
                "error",
                "Unable to Open File",
                "Could not read file metadata.",
                Some(format!("{}\n\n{e}", clean_path.display())),
            );
            return;
        }
        Ok(_) => {}
    }

    // Create background tab lazily (zero synchronous Comrak/Syntect/Ammonia render on the UI
    // thread); full parsing/rendering hydrates when the user switches to this tab.
    let tabs_summary = {
        let mut st = write_state(shared);
        let id = st.next_tab_id;
        st.next_tab_id += 1;
        let cfg_mode = st.config.view_mode;
        let has_fragment = fragment.as_deref().is_some_and(|f| !f.is_empty());
        let saved_scroll = if has_fragment {
            0
        } else {
            st.config.get_scroll_position(&clean_path).unwrap_or(0)
        };
        let mut new_tab =
            TabState::deferred_session(id, clean_path.clone(), saved_scroll, cfg_mode);
        new_tab.pending_fragment = fragment.clone().filter(|f| !f.is_empty());
        new_tab.history = History::new();
        new_tab
            .history
            .push(HistoryEntry::new(clean_path.clone(), fragment));
        st.tabs.push(new_tab);
        st.tab_summaries()
    };

    save_session_state_with(config_path, shared, Some(&clean_path), None);
    let json = template::safe_json_for_script_tag(&tabs_summary);
    let _ = webview.evaluate_script(&format!(
        "window.__caelmarkTabsUpdated && window.__caelmarkTabsUpdated({json});"
    ));
}

pub fn commit_disk_reload(
    shared: &Arc<RwLock<SharedDocState>>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    force_full: bool,
    loaded: LoadedFile,
    new_doc: RenderedDocument,
) {
    let (outcome, version, win_title) = {
        let mut st = write_state(shared);
        let still_matches = st
            .active_tab()
            .current_file
            .as_ref()
            .is_some_and(|cur| util::paths_equal(cur, path));
        if !still_matches {
            return;
        }
        let outcome = st.apply_disk_change_to_active(loaded, new_doc, force_full);
        let win_title = format_window_title(st.active_tab(), st.config.title_bar_path);
        (outcome, st.doc_version, win_title)
    };

    match outcome {
        DiskChangeOutcome::Ignored => {}
        DiskChangeOutcome::Conflict => {
            let _ = webview.evaluate_script(
                "window.__caelmarkExternalConflict && window.__caelmarkExternalConflict(true);",
            );
        }
        DiskChangeOutcome::Reloaded { needs_full_reload } => {
            window.set_title(&win_title);
            if needs_full_reload {
                let reloaded_param = if force_full { "&reloaded=1" } else { "" };
                let mdapp = protocol::MDAPP_ORIGIN;
                let _ = webview.load_url(&format!(
                    "{mdapp}/doc?v={version}&preserve=1{reloaded_param}"
                ));
            } else {
                // Omit `raw_markdown` in Read mode (matching lazy initial boot) to avoid
                // serializing/evaluating multi-MB raw text through WebView JS unnecessarily.
                let json = {
                    let st = read_state(shared);
                    let tab = st.active_tab();
                    tab.rendered.as_ref().map(|doc| {
                        let raw_opt =
                            (tab.view_mode != ViewMode::Read).then_some(tab.raw_markdown.as_str());
                        let payload = LiveReloadPayload {
                            raw_markdown: raw_opt,
                            html_body: &doc.html_body,
                            toc: &doc.toc,
                            frontmatter: &doc.frontmatter,
                            has_math: doc.has_math,
                            has_mermaid: doc.has_mermaid,
                            remote_image_count: doc.remote_image_count,
                            word_count: doc.word_count,
                            reading_minutes: doc.reading_minutes,
                            file_bytes: tab.raw_markdown.len(),
                            render_time_us: doc.render_time_us,
                            dirty: tab.dirty,
                            external_conflict: tab.external_conflict,
                            line_ending: tab.line_ending,
                            has_bom: tab.has_bom,
                            force_update_editor: tab.view_mode != ViewMode::Read,
                        };
                        template::safe_json_for_script_tag(&payload)
                    })
                };
                if let Some(json) = json {
                    let _ = webview.evaluate_script(&format!(
                        "window.__caelmarkLiveReload && window.__caelmarkLiveReload({json});"
                    ));
                }
            }
        }
    }
}

pub fn reload_current_file(
    shared: &Arc<RwLock<SharedDocState>>,
    window: &tao::window::Window,
    webview: &wry::WebView,
    path: &Path,
    force_full: bool,
) {
    let loaded = match storage::read_markdown_file_detailed(path, markdown::MAX_MARKDOWN_FILE_BYTES)
    {
        Ok(l) => l,
        Err(e) => {
            if force_full {
                show_app_notice(
                    webview,
                    "error",
                    "Unable to Reload File",
                    e.to_string(),
                    Some(path.display().to_string()),
                );
            }
            return;
        }
    };

    // Cheap early-out BEFORE expensive Comrak + Syntect + Ammonia rendering: verify target still
    // matches the active tab, skip unchanged self-saves, and flag dirty conflicts immediately.
    let (in_editor, enable_wikilinks) = {
        let mut st = write_state(shared);
        let enable_wikilinks = st.config.enable_wikilinks;
        let tab = st.active_tab_mut();
        let matches_active = tab
            .current_file
            .as_ref()
            .is_some_and(|cur| util::paths_equal(cur, path));
        if !matches_active {
            return;
        }
        if !force_full && tab.last_disk_fingerprint == Some(loaded.fingerprint) {
            return;
        }
        if !force_full && tab.dirty {
            tab.external_conflict = true;
            drop(st);
            let _ = webview.evaluate_script(
                "window.__caelmarkExternalConflict && window.__caelmarkExternalConflict(true);",
            );
            return;
        }
        (tab.view_mode != ViewMode::Read, enable_wikilinks)
    };

    let new_doc = markdown::render_markdown_with_options(
        &loaded.text,
        RenderOptions {
            sourcepos: in_editor,
            enable_wikilinks,
        },
    );

    commit_disk_reload(shared, window, webview, path, force_full, loaded, new_doc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_validate_external_open_path_filters_unc_device_and_non_markdown() {
        assert!(validate_external_open_path(Path::new(r"\\server\share\readme.md")).is_none());
        assert!(validate_external_open_path(Path::new(r"\\?\GLOBALROOT\Device\a.md")).is_none());
        assert!(validate_external_open_path(Path::new(r"\\.\PhysicalDrive0")).is_none());

        let dir = TempDir::new().unwrap();
        let md = dir.path().join("notes.md");
        let exe = dir.path().join("tool.exe");
        let txt = dir.path().join("plain.txt");
        std::fs::write(&md, "# Hello").unwrap();
        std::fs::write(&exe, "MZ").unwrap();
        std::fs::write(&txt, "text").unwrap();

        assert!(validate_external_open_path(&exe).is_none());
        assert!(validate_external_open_path(&txt).is_none());
        let ok = validate_external_open_path(&md).expect("markdown path should be accepted");
        assert!(ok.ends_with("notes.md"));
    }

    #[test]
    fn test_shared_doc_state_tab_lifecycle() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };

        let t2 = st.add_empty_tab();
        assert_eq!(t2, 2);
        assert_eq!(st.active_tab_id, 2);
        assert_eq!(st.tabs.len(), 2);

        st.close_tab(2);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_id, 1);

        st.close_tab(1);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.active_tab_id, 3);
    }

    #[test]
    fn test_shared_doc_state_reorder_tab() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1), TabState::empty(2), TabState::empty(3)],
            active_tab_id: 1,
            next_tab_id: 4,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };

        assert!(!st.reorder_tab(1, 1));
        assert!(!st.reorder_tab(1, 99));
        assert!(st.reorder_tab(3, 1));
        let ids: Vec<u64> = st.tabs.iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }

    #[test]
    fn test_untitled_tab_dirty_and_saved_transitions() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };

        let id = st.add_untitled_tab();
        assert_eq!(id, 1, "reuses blank start tab");
        assert!(st.active_tab().is_untitled);
        assert_eq!(st.active_tab().view_mode, ViewMode::Split);
        assert_eq!(st.active_tab().display_title(), "Untitled-1.md");
        assert!(!st.active_tab().dirty);
        assert_eq!(
            format_window_title(st.active_tab(), TitleBarPath::Filename),
            "CaelMark - Untitled-1.md"
        );

        let changed = st.apply_tab_draft(id, "# Draft").unwrap();
        assert!(changed);
        assert!(st.active_tab().dirty);
        assert_eq!(
            format_window_title(st.active_tab(), TitleBarPath::Filename),
            "CaelMark - ● Untitled-1.md"
        );
        assert_eq!(st.dirty_tab_ids().len(), 1);

        // Reverting back to saved baseline clears dirty flag cleanly.
        assert!(st.apply_tab_draft(id, "").unwrap());
        assert!(!st.active_tab().dirty);

        // Opening a second untitled tab pushes a new tab because tab 1 is untitled.
        let id2 = st.add_untitled_tab();
        assert_eq!(id2, 2);
        assert_eq!(st.active_tab().display_title(), "Untitled-2.md");

        let fp = storage::compute_fingerprint(b"# Saved\r\n");
        let saved_path = if cfg!(windows) {
            PathBuf::from(r"C:\docs\saved.md")
        } else {
            PathBuf::from("/docs/saved.md")
        };
        let _ = st.apply_tab_draft(id2, "# Saved\n").unwrap();
        st.mark_tab_saved(
            id2,
            saved_path,
            "# Saved\n".to_string(),
            fp,
            LineEnding::CrLf,
            false,
        );
        assert!(!st.active_tab().is_untitled);
        assert!(!st.active_tab().dirty);
        assert_eq!(st.active_tab().display_title(), "saved.md");
        assert_eq!(st.active_tab().line_ending, LineEnding::CrLf);
        assert_eq!(st.active_tab().last_disk_fingerprint, Some(fp));
    }

    #[test]
    fn test_self_save_suppression_and_dirty_external_conflict() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };

        let initial_bytes = b"# Hello\r\n";
        let initial_file = LoadedFile {
            text: "# Hello\r\n".to_string(),
            line_ending: LineEnding::CrLf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(initial_bytes),
        };
        st.active_tab_mut().apply_loaded_file(
            PathBuf::from(r"C:\docs\note.md"),
            Some(PathBuf::from(r"C:\docs")),
            None,
            initial_file.clone(),
            markdown::render_markdown(&initial_file.text),
            ViewMode::Split,
        );

        // Self-save event with identical fingerprint is ignored.
        let outcome_self = st.apply_disk_change_to_active(
            initial_file.clone(),
            markdown::render_markdown("# Hello\r\n"),
            false,
        );
        assert_eq!(outcome_self, DiskChangeOutcome::Ignored);

        // CRLF -> LF textarea normalization must not falsely mark dirty.
        assert!(!st.apply_tab_draft(1, "# Hello\n").unwrap());
        assert!(!st.active_tab().dirty);

        // Dirty edits + external disk change triggers conflict without clobbering edits.
        assert!(st.apply_tab_draft(1, "# My Local Edit\n").unwrap());
        let ext_file = LoadedFile {
            text: "# External Change\r\n".to_string(),
            line_ending: LineEnding::CrLf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# External Change\r\n"),
        };
        let outcome_conflict = st.apply_disk_change_to_active(
            ext_file.clone(),
            markdown::render_markdown_with_sourcepos(&ext_file.text, true),
            false,
        );
        assert_eq!(outcome_conflict, DiskChangeOutcome::Conflict);
        assert!(st.active_tab().external_conflict);
        assert_eq!(st.active_tab().raw_markdown, "# My Local Edit\n");

        // Force manual reload replaces buffer, clears conflict + dirty, and bumps nav_version.
        let nav_before_in_place = st.nav_version;
        let outcome_force = st.apply_disk_change_to_active(
            ext_file.clone(),
            markdown::render_markdown_with_sourcepos(&ext_file.text, true),
            true,
        );
        assert!(matches!(
            outcome_force,
            DiskChangeOutcome::Reloaded {
                needs_full_reload: true
            }
        ));
        assert!(st.nav_version > nav_before_in_place);
        assert!(!st.active_tab().dirty);
        assert!(!st.active_tab().external_conflict);
        assert_eq!(st.active_tab().raw_markdown, "# External Change\r\n");

        // In-place clean reload in Read mode must bump doc_version without bumping nav_version
        // so open modals (e.g. CloseWindow or ConfirmExternalLink) remain clickable.
        st.active_tab_mut().view_mode = ViewMode::Read;
        let doc_before = st.doc_version;
        let nav_before = st.nav_version;
        let ext2 = LoadedFile {
            text: "# External Change 2\r\n".to_string(),
            line_ending: LineEnding::CrLf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# External Change 2\r\n"),
        };
        let outcome_inplace = st.apply_disk_change_to_active(
            ext2.clone(),
            markdown::render_markdown(&ext2.text),
            false,
        );
        assert_eq!(
            outcome_inplace,
            DiskChangeOutcome::Reloaded {
                needs_full_reload: false
            }
        );
        assert!(st.doc_version > doc_before);
        assert_eq!(st.nav_version, nav_before);
    }

    #[test]
    fn test_mark_tab_saved_preserves_dirty_when_buffer_changed_during_save() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };
        let id = st.add_untitled_tab();
        assert!(st.apply_tab_draft(id, "# Edited while saving").unwrap());
        let fp = storage::compute_fingerprint(b"# Snapshot");
        st.mark_tab_saved(
            id,
            PathBuf::from(r"C:\docs\race.md"),
            "# Snapshot".to_string(),
            fp,
            LineEnding::Lf,
            false,
        );
        assert!(
            st.active_tab().dirty,
            "newer edits must stay dirty after earlier snapshot finishes saving"
        );
        assert_eq!(st.active_tab().raw_markdown, "# Edited while saving");
        assert_eq!(
            st.active_tab().saved_markdown_lf.as_deref(),
            Some("# Snapshot")
        );
    }

    #[test]
    fn test_set_dirty_cannot_clear_flag_and_reload_bumps_preview_epoch() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };
        let id = st.add_untitled_tab();
        assert!(st.set_tab_dirty_flag(id, true));
        assert!(st.active_tab().dirty);
        assert!(!st.set_tab_dirty_flag(id, false));
        assert!(st.active_tab().dirty);

        st.latest_preview_seq.store(42, Ordering::Relaxed);
        let prev_epoch = st.preview_epoch.load(Ordering::Relaxed);
        let ext = LoadedFile {
            text: "# Fresh".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# Fresh"),
        };
        let _ = st.apply_disk_change_to_active(ext, markdown::render_markdown("# Fresh"), true);
        assert!(st.preview_epoch.load(Ordering::Relaxed) > prev_epoch);
        assert_eq!(st.latest_preview_seq.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn test_read_mode_does_not_allocate_saved_baseline_and_double_bom_clears_dirty() {
        let mut st = SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };
        let loaded = LoadedFile {
            text: "\u{FEFF}# Double BOM".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: true,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"\xEF\xBB\xBF\xEF\xBB\xBF# Double BOM"),
        };
        st.active_tab_mut().apply_loaded_file(
            PathBuf::from(r"C:\docs\dbom.md"),
            Some(PathBuf::from(r"C:\docs")),
            None,
            loaded,
            markdown::render_markdown("# Double BOM"),
            ViewMode::Read,
        );
        assert!(st.active_tab().saved_markdown_lf.is_none());

        assert!(st.apply_tab_draft(1, "\u{FEFF}# Changed").unwrap());
        assert!(st.active_tab().dirty);
        assert!(st.apply_tab_draft(1, "\u{FEFF}# Double BOM").unwrap());
        assert!(!st.active_tab().dirty);
    }

    #[test]
    fn test_deferred_session_tab_hydrates_lazily() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("lazy.md");
        std::fs::write(&file, "# Lazy Heading\n\nBody text.").unwrap();

        let tab = TabState::deferred_session(1, file.clone(), 345, ViewMode::Read);
        assert!(tab.rendered.is_none());
        assert!(tab.raw_markdown.is_empty());
        assert_eq!(tab.scroll_y, 345);

        let shared = Arc::new(RwLock::new(SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![tab],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        }));

        assert!(hydrate_active_tab_if_needed(&shared));
        let st = read_state(&shared);
        let hydrated = st.active_tab();
        assert!(hydrated.rendered.is_some());
        assert_eq!(hydrated.raw_markdown, "# Lazy Heading\n\nBody text.");
        assert_eq!(hydrated.scroll_y, 345);
        assert!(hydrated.saved_markdown_lf.is_none());
    }

    #[test]
    fn test_format_window_title_modes() {
        let mut tab = TabState::empty(1);
        assert_eq!(
            format_window_title(&tab, TitleBarPath::Filename),
            "CaelMark"
        );
        assert_eq!(
            format_window_title(&tab, TitleBarPath::FullPath),
            "CaelMark"
        );
        assert_eq!(format_window_title(&tab, TitleBarPath::Hidden), "CaelMark");

        let sample_path = if cfg!(windows) {
            r"C:\docs\guide.md"
        } else {
            "/docs/guide.md"
        };
        tab.current_file = Some(PathBuf::from(sample_path));
        assert_eq!(
            format_window_title(&tab, TitleBarPath::Filename),
            "CaelMark - guide.md"
        );
        assert_eq!(
            format_window_title(&tab, TitleBarPath::FullPath),
            format!("CaelMark - {sample_path}")
        );
        assert_eq!(format_window_title(&tab, TitleBarPath::Hidden), "CaelMark");

        tab.dirty = true;
        assert_eq!(
            format_window_title(&tab, TitleBarPath::Filename),
            "CaelMark - ● guide.md"
        );
        assert_eq!(
            format_window_title(&tab, TitleBarPath::FullPath),
            format!("CaelMark - ● {sample_path}")
        );
        assert_eq!(
            format_window_title(&tab, TitleBarPath::Hidden),
            "● CaelMark"
        );
    }

    #[test]
    fn test_app_dialog_specs_and_history_peek_without_mutation() {
        let unsaved = AppDialogSpec::unsaved_changes(7, "notes.md", true);
        assert_eq!(unsaved.id, 7);
        assert_eq!(unsaved.level, "warning");
        assert_eq!(unsaved.cancel_id, "cancel");
        assert_eq!(unsaved.default_focus_id, "save");
        assert_eq!(unsaved.buttons.len(), 3);
        assert_eq!(unsaved.buttons[0].id, "save");
        assert_eq!(unsaved.buttons[1].id, "discard");
        assert_eq!(unsaved.buttons[1].variant, "danger");
        assert_eq!(unsaved.buttons[2].id, "cancel");

        let reload = AppDialogSpec::confirm_discard_reload(8, "notes.md");
        assert_eq!(reload.default_focus_id, "cancel");
        assert_eq!(reload.buttons[0].id, "discard");

        let conflict = AppDialogSpec::confirm_overwrite_conflict(9, "notes.md");
        assert_eq!(conflict.default_focus_id, "cancel");
        assert_eq!(conflict.buttons[0].id, "overwrite");

        let lossy = AppDialogSpec::confirm_lossy_utf8(10, "notes.md");
        assert_eq!(lossy.default_focus_id, "cancel");
        assert_eq!(lossy.buttons[0].id, "save");

        let ext = AppDialogSpec::confirm_external_link(11, "https://example.com");
        assert_eq!(ext.level, "info");
        assert_eq!(ext.detail.as_deref(), Some("https://example.com"));
        assert_eq!(ext.buttons.len(), 3);
        assert_eq!(ext.buttons[0].id, "open");
        assert_eq!(ext.buttons[0].label, "Open in Browser");
        assert_eq!(ext.buttons[1].id, "copy");
        assert_eq!(ext.buttons[1].label, "Copy Link");
        assert_eq!(ext.buttons[2].id, "cancel");

        let ar_loc = i18n::load_builtin_localizer("ar");
        let en_loc = i18n::load_builtin_localizer("en-US");
        let unsaved_ar =
            AppDialogSpec::unsaved_changes_i18n(&ar_loc, 12, "file\u{202E}name.md", true);
        let unsaved_en = AppDialogSpec::unsaved_changes_i18n(&en_loc, 12, "filename.md", true);
        assert_ne!(unsaved_ar.title, unsaved_en.title);
        assert!(!unsaved_ar.message.contains('\u{202E}'));
        assert_eq!(unsaved_ar.buttons.len(), 3);
        let ext_ar = AppDialogSpec::confirm_external_link_i18n(&ar_loc, 13, "https://example.com");
        assert_ne!(ext_ar.title, ext.title);
        assert_eq!(ext_ar.buttons.len(), 3);
        assert_ne!(ext_ar.buttons[0].label, "Open in Browser");
        assert_ne!(ext_ar.buttons[1].label, "Copy Link");

        let reload_ar =
            AppDialogSpec::confirm_discard_reload_i18n(&ar_loc, 14, "file\u{202E}name.md");
        let reload_en = AppDialogSpec::confirm_discard_reload_i18n(&en_loc, 14, "filename.md");
        assert_ne!(reload_ar.message, reload_en.message);
        assert_ne!(reload_ar.buttons[0].label, reload_en.buttons[0].label);
        assert!(!reload_ar.message.contains('\u{202E}'));
        assert!(reload_ar.message.contains("filename.md"));

        let conflict_ar =
            AppDialogSpec::confirm_overwrite_conflict_i18n(&ar_loc, 15, "file\u{202E}name.md");
        let conflict_en =
            AppDialogSpec::confirm_overwrite_conflict_i18n(&en_loc, 15, "filename.md");
        assert_ne!(conflict_ar.message, conflict_en.message);
        assert_ne!(conflict_ar.buttons[0].label, conflict_en.buttons[0].label);
        assert!(!conflict_ar.message.contains('\u{202E}'));
        assert!(conflict_ar.message.contains("filename.md"));

        let lossy_ar = AppDialogSpec::confirm_lossy_utf8_i18n(&ar_loc, 16, "file\u{202E}name.md");
        let lossy_en = AppDialogSpec::confirm_lossy_utf8_i18n(&en_loc, 16, "filename.md");
        assert_ne!(lossy_ar.message, lossy_en.message);
        assert_ne!(lossy_ar.buttons[0].label, lossy_en.buttons[0].label);
        assert!(!lossy_ar.message.contains('\u{202E}'));
        assert!(lossy_ar.message.contains("filename.md"));
        assert!(lossy_ar.message.contains("U+FFFD"));
        assert!(lossy_ar.message.contains("UTF-8"));

        let unc = make_unc_blocked_notice(Path::new(r"\\server\share\a.md"));
        assert_eq!(unc.id, 0);
        assert_eq!(unc.level, "warning");
        assert_eq!(unc.detail.as_deref(), Some(r"\\server\share\a.md"));

        // Verify history_step_needs_dirty_confirm checks without mutating History index.
        let mut tab = TabState::empty(1);
        tab.current_file = Some(PathBuf::from(r"C:\docs\b.md"));
        tab.dirty = true;
        tab.history
            .push(HistoryEntry::new(PathBuf::from(r"C:\docs\a.md"), None));
        tab.history
            .push(HistoryEntry::new(PathBuf::from(r"C:\docs\b.md"), None));
        let shared = Arc::new(RwLock::new(SharedDocState {
            config: AppConfig::default(),
            system_dark: false,
            is_associated: false,
            tabs: vec![tab],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        }));
        assert_eq!(history_step_needs_dirty_confirm(&shared, true), Some(true));
        assert_eq!(history_step_needs_dirty_confirm(&shared, false), None);
        // History pointer must remain on b.md until confirmed.
        assert_eq!(
            read_state(&shared)
                .active_tab()
                .history
                .current()
                .map(|e| e.path.clone()),
            Some(PathBuf::from(r"C:\docs\b.md"))
        );
    }

    #[test]
    fn test_evict_inactive_tab_renders_policies_protect_active_dirty_untitled() {
        let make_file_tab = |id: u64, seq: u64, dirty: bool| {
            let mut t = TabState::empty(id);
            t.current_file = Some(PathBuf::from(format!(r"C:\docs\f{id}.md")));
            t.raw_markdown = format!("# File {id}");
            t.rendered = Some(markdown::render_markdown(&t.raw_markdown));
            t.last_active_seq = seq;
            t.dirty = dirty;
            t
        };

        // 7 clean file-backed tabs + 1 dirty tab + 1 untitled tab; active is tab 1.
        let mut untitled = TabState::empty(9);
        untitled.is_untitled = true;
        untitled.untitled_label = Some("Untitled-1.md".to_string());
        untitled.raw_markdown = "# Draft".to_string();
        untitled.rendered = Some(markdown::render_markdown("# Draft"));
        untitled.last_active_seq = 1;

        let mut st = SharedDocState {
            config: AppConfig {
                inactive_tab_eviction: InactiveTabEviction::Off,
                ..AppConfig::default()
            },
            system_dark: false,
            is_associated: false,
            tabs: vec![
                make_file_tab(1, 100, false), // active
                make_file_tab(2, 10, false),  // oldest inactive clean
                make_file_tab(3, 20, false),  // second oldest inactive clean
                make_file_tab(4, 30, false),
                make_file_tab(5, 40, false),
                make_file_tab(6, 50, false),
                make_file_tab(7, 60, false),
                make_file_tab(8, 5, true), // oldest but DIRTY -> protected
                untitled,                  // untitled -> protected
            ],
            active_tab_id: 1,
            next_tab_id: 10,
            next_untitled_num: 2,
            doc_version: 100,
            nav_version: 100,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };

        // Off: nothing evicted.
        st.evict_inactive_tab_renders();
        assert!(st.tabs.iter().all(|t| t.rendered.is_some()));

        // Auto: keeps 4 most-recent inactive clean tabs (4,5,6,7) + active (1) + dirty (8) + untitled (9);
        // evicts the 2 oldest inactive clean tabs (2, 3).
        st.config.inactive_tab_eviction = InactiveTabEviction::Auto;
        st.evict_inactive_tab_renders();
        for id in [1u64, 4, 5, 6, 7, 8, 9] {
            let tab = st.tabs.iter().find(|t| t.id == id).unwrap();
            assert!(
                tab.rendered.is_some(),
                "tab {id} should remain hydrated under Auto"
            );
        }
        for id in [2u64, 3] {
            let tab = st.tabs.iter().find(|t| t.id == id).unwrap();
            assert!(
                tab.rendered.is_none(),
                "tab {id} should be evicted under Auto"
            );
            assert!(tab.raw_markdown.is_empty());
        }

        // Aggressive: evicts all remaining inactive clean tabs (4,5,6,7) while still keeping active, dirty, untitled.
        st.config.inactive_tab_eviction = InactiveTabEviction::Aggressive;
        st.evict_inactive_tab_renders();
        for id in [1u64, 8, 9] {
            let tab = st.tabs.iter().find(|t| t.id == id).unwrap();
            assert!(tab.rendered.is_some(), "tab {id} must never be evicted");
        }
        for id in [2u64, 3, 4, 5, 6, 7] {
            let tab = st.tabs.iter().find(|t| t.id == id).unwrap();
            assert!(
                tab.rendered.is_none(),
                "tab {id} should be evicted under Aggressive"
            );
        }
    }

    #[test]
    fn test_apply_disk_change_forces_full_reload_when_remote_images_once_active() {
        let mut st = SharedDocState {
            config: AppConfig {
                block_remote_images: true,
                ..AppConfig::default()
            },
            system_dark: false,
            is_associated: false,
            tabs: vec![TabState::empty(1)],
            active_tab_id: 1,
            next_tab_id: 2,
            next_untitled_num: 1,
            doc_version: 1,
            nav_version: 1,
            preview_epoch: Arc::new(AtomicU64::new(0)),
            latest_preview_seq: Arc::new(AtomicU64::new(0)),
            localizer: i18n::load_builtin_localizer("en-US"),
            i18n_generation: 0,
            user_fonts: Arc::new(cael_core::fonts::UserFontStore::new()),
        };
        let initial = LoadedFile {
            text: "# Initial".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(b"# Initial"),
        };
        st.active_tab_mut().apply_loaded_file(
            PathBuf::from(r"C:\docs\remote.md"),
            Some(PathBuf::from(r"C:\docs")),
            None,
            initial,
            markdown::render_markdown("# Initial"),
            ViewMode::Read,
        );
        st.active_tab_mut().allow_remote_images_once = true;

        let updated = LoadedFile {
            text: "# Updated\n![img](https://tracker.example/a.png)".to_string(),
            line_ending: LineEnding::Lf,
            has_bom: false,
            had_invalid_utf8: false,
            fingerprint: storage::compute_fingerprint(
                b"# Updated\n![img](https://tracker.example/a.png)",
            ),
        };
        let outcome = st.apply_disk_change_to_active(
            updated.clone(),
            markdown::render_markdown(&updated.text),
            false,
        );
        assert_eq!(
            outcome,
            DiskChangeOutcome::Reloaded {
                needs_full_reload: true
            }
        );
        assert!(!st.active_tab().allow_remote_images_once);
    }

    #[test]
    fn test_bounded_fifo_worker_order_and_backpressure() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let first_started = Arc::new((Mutex::new(false), Condvar::new()));
        let results = Arc::new((Mutex::new(Vec::<usize>::new()), Condvar::new()));

        let gate_w = Arc::clone(&gate);
        let started_w = Arc::clone(&first_started);
        let results_w = Arc::clone(&results);
        let worker = BoundedFifoWorker::new("caelmark-test-fifo", 2, move |id: usize| {
            if id == 1 {
                let (lock, cv) = &*started_w;
                *lock.lock().unwrap() = true;
                cv.notify_all();
                let (glock, gcv) = &*gate_w;
                let mut open = glock.lock().unwrap();
                while !*open {
                    open = gcv.wait(open).unwrap();
                }
            }
            let (rlock, rcv) = &*results_w;
            rlock.lock().unwrap().push(id);
            rcv.notify_all();
        });

        assert!(worker.try_submit(1));
        {
            let (lock, cv) = &*first_started;
            let mut started = lock.lock().unwrap();
            while !*started {
                started = cv.wait(started).unwrap();
            }
        }
        // Worker is blocked on job 1, so max_queue=2 permits exactly jobs 2 and 3.
        assert!(worker.try_submit(2));
        assert!(worker.try_submit(3));
        assert!(!worker.try_submit(4), "queue cap should reject overflow");

        {
            let (glock, gcv) = &*gate;
            *glock.lock().unwrap() = true;
            gcv.notify_all();
        }
        drop(worker);

        let (rlock, rcv) = &*results;
        let done = rlock.lock().unwrap();
        let (done, _) = rcv
            .wait_timeout_while(done, std::time::Duration::from_secs(5), |v| v.len() < 3)
            .unwrap();
        assert_eq!(*done, vec![1, 2, 3]);
    }
}
