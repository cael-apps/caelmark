(() => {
  "use strict";

  const scriptNonce = document.currentScript ? document.currentScript.nonce || "" : "";
  const stateEl =
    document.querySelector("head > #app-state") || document.getElementById("app-state");
  if (!stateEl) return;

  const state = JSON.parse(stateEl.textContent || "{}");
  const isWindows = (state.platform || "windows") === "windows";
  const fileManagerLabel = isWindows ? "Explorer" : "File Manager";
  const mdappOrigin =
    state.mdapp_origin === "mdapp://localhost"
      ? "mdapp://localhost"
      : "http://mdapp.localhost";
  const mdfileOrigin =
    state.mdfile_origin === "mdfile://localhost"
      ? "mdfile://localhost"
      : "http://mdfile.localhost";
  const mdfileBaseUrl = new URL(mdfileOrigin);
  let sourceMode = false;
  let viewMode =
    !state.is_empty && (state.view_mode === "split" || state.view_mode === "edit")
      ? state.view_mode
      : "read";
  let savedBaselineLf = null;
  let editorInitialized = false;
  let editorDraftSeq = 0;
  let cachedEditorLineCount = -1;
  let editorFindTimer = 0;
  let editorScrollSyncPending = false;
  let previewScrollSyncPending = false;
  let editorResizeObserver = null;
  let pendingPrintAfterPreview = false;
  let pendingPrintTimer = 0;
  let katexRenderPending = false;
  let mermaidRenderPending = false;
  let editorPaneEl = null;
  let editorResizerEl = null;
  let editorTextarea = null;
  let editorGutter = null;
  let edStatusLeftEl = null;
  let edStatusWrapBtn = null;
  let edStatusEolEl = null;
  let edStatusStateEl = null;
  let editorFindBar = null;
  let editorFindMatches = [];
  let editorFindIndex = -1;
  let editorFindCase = false;
  let editorMirrorEl = null;
  let editorWrapMeasureTimer = 0;
  let editorLineOffsets = null;
  let previewDebounceTimer = 0;
  let previewReqSeq = 0;
  let sourceposCache = null;
  let scrollSyncSource = null;
  let scrollSyncTimer = 0;
  let katexLoadPromise = null;
  let mermaidLoadPromise = null;
  let activePopover = null;
  let popoverReturnAnchorId = null;
  let popoverReturnFocus = null;
  let contextMenuReturnFocus = null;
  let findReturnFocus = null;
  let modalReturnFocus = null;
  let activeModalEl = null;
  let activeModalKeyHandler = null;
  let cachedFonts = null;
  let findMatches = [];
  let findIndex = -1;
  let linkPreviewSeq = 0;
  let hoveredHref = null;
  let hoveredAnchorEl = null;
  let announceTimer = 0;
  let workspaceTree = null;
  let workspaceLoaded = false;
  let workspaceLoading = false;
  const wsExpandedDirs = new Set();
  let wsFilterQuery = "";
  const linkPreviewCache = new Map();

  const MODAL_BACKGROUND_IDS = [
    "skip-link",
    "toolbar",
    "tab-bar",
    "find-bar",
    "workspace",
    "empty-state",
    "popover-root",
  ];
  const MODAL_IDS = ["lightbox", "about-modal", "prefs-modal", "palette-modal"];

  function prefersReducedMotion() {
    return (
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    );
  }

  function announce(message) {
    const el = document.getElementById("sr-announcer");
    if (!el || !message) return;
    if (announceTimer) {
      clearTimeout(announceTimer);
      announceTimer = 0;
    }
    el.textContent = "";
    announceTimer = setTimeout(() => {
      announceTimer = 0;
      el.textContent = String(message);
    }, 30);
  }

  function getFocusableElements(root) {
    if (!root) return [];
    const selector =
      'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    return Array.from(root.querySelectorAll(selector)).filter((el) => {
      if (el.closest(".hidden")) return false;
      return el.getClientRects().length > 0;
    });
  }

  function syncModalBackgroundInert() {
    const anyModalOpen = MODAL_IDS.some((id) => {
      const m = document.getElementById(id);
      return m && !m.classList.contains("hidden");
    });
    MODAL_BACKGROUND_IDS.forEach((id) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.inert = anyModalOpen;
      if (anyModalOpen) {
        el.setAttribute("aria-hidden", "true");
      } else {
        el.removeAttribute("aria-hidden");
      }
    });
  }

  function activateModal(modalEl, initialFocusSelector) {
    if (!modalEl) return;
    if (!activeModalEl && document.activeElement instanceof HTMLElement) {
      modalReturnFocus = document.activeElement;
    }
    if (activeModalKeyHandler) {
      document.removeEventListener("keydown", activeModalKeyHandler, true);
      activeModalKeyHandler = null;
    }
    activeModalEl = modalEl;
    syncModalBackgroundInert();

    activeModalKeyHandler = (e) => {
      if (e.key !== "Tab" || !activeModalEl || activeModalEl.classList.contains("hidden")) return;
      const focusables = getFocusableElements(activeModalEl);
      if (focusables.length === 0) {
        e.preventDefault();
        return;
      }
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const cur = document.activeElement;
      if (!activeModalEl.contains(cur)) {
        e.preventDefault();
        first.focus();
        return;
      }
      if (e.shiftKey && cur === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && cur === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", activeModalKeyHandler, true);

    requestAnimationFrame(() => {
      if (!activeModalEl || activeModalEl !== modalEl || modalEl.classList.contains("hidden")) {
        return;
      }
      const preferred = initialFocusSelector ? modalEl.querySelector(initialFocusSelector) : null;
      const target = preferred || getFocusableElements(modalEl)[0];
      if (target && typeof target.focus === "function") {
        target.focus();
      } else {
        modalEl.setAttribute("tabindex", "-1");
        modalEl.focus();
      }
    });
  }

  function safeFocusFallback() {
    return (
      document.getElementById("reader-pane") ||
      document.getElementById("empty-state") ||
      document.body
    );
  }

  function restoreFocusTarget(target) {
    const resolved =
      target && target.isConnected && target !== document.body ? target : safeFocusFallback();
    if (resolved && typeof resolved.focus === "function") {
      resolved.focus({ preventScroll: true });
    }
  }

  function deactivateModal(modalEl, restoreFocus = true) {
    if (activeModalEl === modalEl) {
      if (activeModalKeyHandler) {
        document.removeEventListener("keydown", activeModalKeyHandler, true);
        activeModalKeyHandler = null;
      }
      activeModalEl = null;
    }
    syncModalBackgroundInert();
    const stillOpen = MODAL_IDS.some((id) => {
      const m = document.getElementById(id);
      return m && !m.classList.contains("hidden");
    });
    if (!stillOpen && modalReturnFocus) {
      const target = modalReturnFocus;
      modalReturnFocus = null;
      if (restoreFocus) {
        restoreFocusTarget(target);
      }
    }
  }

  const ICONS = {
    back: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M7.78 12.53a.75.75 0 0 1-1.06 0L2.47 8.28a.75.75 0 0 1 0-1.06l4.25-4.25a.751.751 0 0 1 1.042.018.751.751 0 0 1 .018 1.042L4.81 7h7.44a.75.75 0 0 1 0 1.5H4.81l2.97 2.97a.75.75 0 0 1 0 1.06Z"/></svg>',
    fwd: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M8.22 2.97a.75.75 0 0 1 1.06 0l4.25 4.25a.75.75 0 0 1 0 1.06l-4.25 4.25a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042l2.97-2.97H3.75a.75.75 0 0 1 0-1.5h7.44L8.22 4.03a.75.75 0 0 1 0-1.06Z"/></svg>',
    reload: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M1.705 8.005a.75.75 0 0 1 .834.656 5.5 5.5 0 0 0 9.592 2.97l-1.204-1.204a.25.25 0 0 1 .177-.427h3.646a.25.25 0 0 1 .25.25v3.646a.25.25 0 0 1-.427.177l-1.38-1.38A7.002 7.002 0 0 1 1.05 8.84a.75.75 0 0 1 .656-.834ZM8 2.5a5.487 5.487 0 0 0-4.131 1.869l1.204 1.204A.25.25 0 0 1 4.896 6H1.25A.25.25 0 0 1 1 5.75V2.104a.25.25 0 0 1 .427-.177l1.38 1.38A7.002 7.002 0 0 1 14.95 7.16a.75.75 0 0 1-1.49.178A5.5 5.5 0 0 0 8 2.5Z"/></svg>',
    toc: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M2 4a1 1 0 1 0 0-2 1 1 0 0 0 0 2Zm3.75-1.5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5Zm0 5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5Zm0 5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5ZM3 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0Zm-1 6a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z"/></svg>',
    code: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="m11.28 3.22 4.25 4.25a.75.75 0 0 1 0 1.06l-4.25 4.25a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734L13.94 8l-3.72-3.72a.749.749 0 0 1 .326-1.275.749.749 0 0 1 .734.215Zm-6.56 0a.751.751 0 0 1 1.042.018.751.751 0 0 1 .018 1.042L2.06 8l3.72 3.72a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215L.47 8.53a.75.75 0 0 1 0-1.06Z"/></svg>',
    sun: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M8 12a4 4 0 1 1 0-8 4 4 0 0 1 0 8Zm0-1.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Zm5.657-8.157a.75.75 0 0 1 0 1.061l-1.061 1.06a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734l1.06-1.06a.75.75 0 0 1 1.061 0Zm-9.193 9.193a.75.75 0 0 1 0 1.06l-1.06 1.061a.75.75 0 1 1-1.061-1.06l1.06-1.061a.75.75 0 0 1 1.061 0ZM8 0a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0V.75A.75.75 0 0 1 8 0ZM3 8a.75.75 0 0 1-.75.75H.75a.75.75 0 0 1 0-1.5h1.5A.75.75 0 0 1 3 8Zm13 0a.75.75 0 0 1-.75.75h-1.5a.75.75 0 0 1 0-1.5h1.5A.75.75 0 0 1 16 8Zm-8 5a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0v-1.5A.75.75 0 0 1 8 13Z"/></svg>',
    pin: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M4.456.734a1.75 1.75 0 0 1 2.826.504l.613 1.327a3.081 3.081 0 0 0 2.084 1.707l2.454.584c1.332.317 1.8 1.972.832 2.94L11.06 10l3.72 3.72a.75.75 0 1 1-1.06 1.06L10 11.06l-2.204 2.205c-.968.968-2.623.5-2.94-.832l-.584-2.454a3.081 3.081 0 0 0-1.707-2.084l-1.327-.613a1.75 1.75 0 0 1-.504-2.826L4.456.734ZM5.92 1.866a.25.25 0 0 0-.404-.072L1.794 5.516a.25.25 0 0 0 .072.404l1.327.613A4.582 4.582 0 0 1 5.73 9.63l.584 2.454a.25.25 0 0 0 .42.119L9.47 9.47l.53-.53 2.203-2.204a.25.25 0 0 0-.119-.42l-2.454-.584a4.582 4.582 0 0 1-3.098-2.539L5.92 1.866Z"/></svg>',
  };

  function postIpc(action, payload = {}) {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage(JSON.stringify({ action, ...payload }));
    }
  }

  function activeTabId() {
    const active = (state.tabs || []).find((t) => t.active);
    return active ? safeInt(active.id, 0) : 0;
  }

  function normalizeLf(text) {
    const s = String(text || "");
    return s.includes("\r") ? s.replace(/\r\n?/g, "\n") : s;
  }

  function editorPayloadFields() {
    if (!editorInitialized || !editorTextarea) return {};
    return {
      draft_markdown: editorTextarea.value,
      editor_scroll_top: Math.max(0, Math.round(editorTextarea.scrollTop || 0)),
      editor_sel_start: Math.max(0, Math.trunc(editorTextarea.selectionStart || 0)),
      editor_sel_end: Math.max(0, Math.trunc(editorTextarea.selectionEnd || 0)),
    };
  }

  function currentTitleText() {
    if (state.is_empty) return "CaelMark";
    const prefix = state.dirty ? "● " : "";
    return `CaelMark - ${prefix}${state.file_name || "Document"}`;
  }

  function updateDocumentTitle() {
    document.title = currentTitleText();
  }

  function previewDebounceMs(length) {
    if (length > 1000000) return 600;
    if (length > 250000) return 300;
    return 100;
  }

  function loadVendorAsset(kind) {
    if (kind === "katex") {
      if (window.katex) return Promise.resolve();
      if (katexLoadPromise) return katexLoadPromise;
      if (!document.querySelector('link[data-vendor="katex-css"]')) {
        const link = document.createElement("link");
        link.rel = "stylesheet";
        link.href = `${mdappOrigin}/vendor/katex/katex.min.css`;
        link.setAttribute("data-vendor", "katex-css");
        document.head.appendChild(link);
      }
      katexLoadPromise = new Promise((resolve, reject) => {
        const s = document.createElement("script");
        s.src = `${mdappOrigin}/vendor/katex/katex.min.js`;
        if (scriptNonce) s.nonce = scriptNonce;
        s.async = true;
        s.onload = () => resolve();
        s.onerror = () => {
          katexLoadPromise = null;
          reject(new Error("Failed to load KaTeX"));
        };
        document.head.appendChild(s);
      });
      return katexLoadPromise;
    }
    if (kind === "mermaid") {
      if (window.mermaid) return Promise.resolve();
      if (mermaidLoadPromise) return mermaidLoadPromise;
      mermaidLoadPromise = new Promise((resolve, reject) => {
        const s = document.createElement("script");
        s.src = `${mdappOrigin}/vendor/mermaid/mermaid.min.js`;
        if (scriptNonce) s.nonce = scriptNonce;
        s.async = true;
        s.onload = () => resolve();
        s.onerror = () => {
          mermaidLoadPromise = null;
          reject(new Error("Failed to load Mermaid"));
        };
        document.head.appendChild(s);
      });
      return mermaidLoadPromise;
    }
    return Promise.resolve();
  }

  function renderConflictBanner() {
    let banner = document.getElementById("conflict-banner");
    if (!state.external_conflict || state.is_empty) {
      if (banner) banner.remove();
      return;
    }
    if (!banner) {
      banner = document.createElement("div");
      banner.id = "conflict-banner";
      banner.setAttribute("role", "alert");
      const ws = document.getElementById("workspace");
      if (ws && ws.parentNode) {
        ws.parentNode.insertBefore(banner, ws);
      } else {
        return;
      }
    }
    banner.innerHTML = `
      <span class="conflict-text">This file changed on disk while you have unsaved edits.</span>
      <div class="conflict-actions">
        <button class="tb-btn conflict-btn-reload" id="conflict-reload-btn" type="button">Reload from disk</button>
        <button class="tb-btn" id="conflict-keep-btn" type="button">Keep my edits</button>
      </div>
    `;
    banner.querySelector("#conflict-reload-btn")?.addEventListener("click", () => {
      postIpc("resolve_conflict", { resolution: "reload" });
    });
    banner.querySelector("#conflict-keep-btn")?.addEventListener("click", () => {
      postIpc("resolve_conflict", { resolution: "keep" });
    });
  }

  function saveCurrentDocument(saveAs = false) {
    if (state.is_empty) return;
    postIpc(saveAs ? "save_file_as" : "save_file", {
      draft_seq: editorDraftSeq,
      ...editorPayloadFields(),
    });
  }

  function openNewUntitledDocument() {
    postIpc("new_untitled_tab", {
      from_scroll_y: currentScrollY(),
      ...editorPayloadFields(),
    });
  }

  function applySplitRatioStyle(ratio) {
    const clamped = Math.max(20, Math.min(80, Math.round(Number(ratio) || 50)));
    document.documentElement.style.setProperty("--split-ratio", `${clamped}%`);
    if (editorResizerEl) {
      editorResizerEl.setAttribute("aria-valuenow", String(clamped));
    }
    return clamped;
  }

  function computeLineCol(text, offset) {
    const end = Math.max(0, Math.min(text.length, offset));
    let line = 1;
    let lastNewline = -1;
    for (let i = 0; i < end; i++) {
      if (text.charCodeAt(i) === 10) {
        line++;
        lastNewline = i;
      }
    }
    return { line, col: end - lastNewline };
  }

  function editorWrapEnabled() {
    return state.config.source_wrap !== false;
  }

  function updateEditorStatus() {
    if (!edStatusLeftEl || !editorTextarea) return;
    const text = editorTextarea.value;
    const { line, col } = computeLineCol(text, editorTextarea.selectionStart || 0);
    let totalLines = 1;
    for (let i = 0; i < text.length; i++) {
      if (text.charCodeAt(i) === 10) totalLines++;
    }
    const eol = state.line_ending === "crlf" ? "CRLF" : "LF";
    const bom = state.has_bom ? " · UTF-8 BOM" : "";
    const statusLabel = state.dirty ? "Unsaved" : state.is_untitled ? "Draft" : "Saved";
    const statusClass = state.dirty ? "ed-status-dirty" : "ed-status-clean";
    const wrap = editorWrapEnabled();

    edStatusLeftEl.textContent = `Ln ${safeInt(line, 1)}, Col ${safeInt(col, 1)} · ${safeInt(totalLines, 1)} lines`;
    if (edStatusWrapBtn) {
      edStatusWrapBtn.classList.toggle("active", wrap);
      edStatusWrapBtn.setAttribute("aria-pressed", wrap ? "true" : "false");
      edStatusWrapBtn.textContent = `Wrap: ${wrap ? "On" : "Off"}`;
    }
    if (edStatusEolEl) edStatusEolEl.textContent = `${eol}${bom}`;
    if (edStatusStateEl) {
      edStatusStateEl.className = `ed-status-state ${statusClass}`;
      edStatusStateEl.textContent = statusLabel;
    }
  }

  function updateEditorGutterFast() {
    if (!editorGutter || !editorTextarea) return;
    const text = editorTextarea.value;
    let lineCount = 1;
    for (let i = 0; i < text.length; i++) {
      if (text.charCodeAt(i) === 10) lineCount++;
    }
    const wrap = editorWrapEnabled();
    if (!wrap || text.length > 80000 || lineCount > 1500) {
      editorLineOffsets = null;
      if (cachedEditorLineCount !== lineCount || editorGutter.classList.contains("wrapped")) {
        cachedEditorLineCount = lineCount;
        let buf = "";
        for (let i = 1; i <= lineCount; i++) {
          buf += i === lineCount ? String(i) : `${i}\n`;
        }
        editorGutter.classList.remove("wrapped");
        editorGutter.textContent = buf;
      }
      editorGutter.scrollTop = editorTextarea.scrollTop;
      return;
    }
    cachedEditorLineCount = lineCount;
    if (editorWrapMeasureTimer) clearTimeout(editorWrapMeasureTimer);
    editorWrapMeasureTimer = setTimeout(() => {
      editorWrapMeasureTimer = 0;
      measureWrappedGutter();
    }, 60);
  }

  function measureWrappedGutter() {
    if (!editorGutter || !editorTextarea || viewMode === "read") return;
    const wrap = editorWrapEnabled();
    const text = editorTextarea.value;
    const lines = text.split("\n");
    if (!wrap || text.length > 80000 || lines.length > 1500) {
      updateEditorGutterFast();
      return;
    }
    if (!editorMirrorEl) {
      editorMirrorEl = document.createElement("div");
      editorMirrorEl.className = "editor-mirror";
      editorMirrorEl.setAttribute("aria-hidden", "true");
      editorPaneEl?.appendChild(editorMirrorEl);
    }
    const taStyle = getComputedStyle(editorTextarea);
    const contentWidth = Math.max(
      40,
      editorTextarea.clientWidth -
        (parseFloat(taStyle.paddingLeft) || 0) -
        (parseFloat(taStyle.paddingRight) || 0)
    );
    editorMirrorEl.style.width = `${contentWidth}px`;
    editorMirrorEl.style.fontFamily = taStyle.fontFamily;
    editorMirrorEl.style.fontSize = taStyle.fontSize;
    editorMirrorEl.style.lineHeight = taStyle.lineHeight;
    editorMirrorEl.style.tabSize = taStyle.tabSize || "2";

    const fragMirror = document.createDocumentFragment();
    const rowEls = [];
    for (let i = 0; i < lines.length; i++) {
      const div = document.createElement("div");
      div.textContent = lines[i] || " ";
      fragMirror.appendChild(div);
      rowEls.push(div);
    }
    editorMirrorEl.innerHTML = "";
    editorMirrorEl.appendChild(fragMirror);

    const offsets = [0];
    const fragGutter = document.createDocumentFragment();
    let acc = 0;
    for (let i = 0; i < rowEls.length; i++) {
      const h = rowEls[i].getBoundingClientRect().height;
      const num = document.createElement("div");
      num.className = "editor-gutter-ln";
      num.style.height = `${h}px`;
      num.textContent = String(i + 1);
      fragGutter.appendChild(num);
      acc += h;
      offsets.push(acc);
    }
    editorLineOffsets = offsets;
    editorGutter.classList.add("wrapped");
    editorGutter.innerHTML = "";
    editorGutter.appendChild(fragGutter);
    editorGutter.scrollTop = editorTextarea.scrollTop;
  }

  function invalidateSourceposCache() {
    sourceposCache = null;
  }

  function getSourceposBlocks() {
    if (sourceposCache) return sourceposCache;
    const content = document.getElementById("doc-content");
    if (!content) return [];
    const nodes = content.querySelectorAll("[data-sourcepos]");
    const list = [];
    nodes.forEach((el) => {
      // Keep leaf-most sourcepos blocks so nested containers don't cause coarse jumps.
      if (el.querySelector("[data-sourcepos]")) return;
      const raw = el.getAttribute("data-sourcepos");
      if (!raw) return;
      const m = /^(\d+):(\d+)-(\d+):(\d+)$/.exec(raw);
      if (!m) return;
      const startLine = Number(m[1]);
      const endLine = Number(m[3]);
      if (startLine > 0 && endLine >= startLine) {
        list.push({ el, startLine, endLine });
      }
    });
    list.sort((a, b) => a.startLine - b.startLine || a.endLine - b.endLine);
    sourceposCache = list;
    return list;
  }

  function lockScrollSync(source) {
    scrollSyncSource = source;
    if (scrollSyncTimer) clearTimeout(scrollSyncTimer);
    scrollSyncTimer = setTimeout(() => {
      scrollSyncTimer = 0;
      scrollSyncSource = null;
    }, 100);
  }

  function editorTopLine() {
    if (!editorTextarea) return 1;
    const style = getComputedStyle(editorTextarea);
    const padTop = parseFloat(style.paddingTop) || 0;
    const top = Math.max(0, editorTextarea.scrollTop - padTop);
    if (editorTextarea.scrollTop <= 2) return 1;
    if (editorLineOffsets && editorLineOffsets.length > 1) {
      let lo = 0;
      let hi = editorLineOffsets.length - 2;
      while (lo < hi) {
        const mid = (lo + hi) >> 1;
        if (editorLineOffsets[mid + 1] <= top) lo = mid + 1;
        else hi = mid;
      }
      const startY = editorLineOffsets[lo];
      const endY = editorLineOffsets[lo + 1];
      const frac = endY > startY ? (top - startY) / (endY - startY) : 0;
      return lo + 1 + Math.max(0, Math.min(1, frac));
    }
    const lh = parseFloat(style.lineHeight) || 22;
    return 1 + top / lh;
  }

  function scrollEditorToLine(targetLine) {
    if (!editorTextarea) return;
    const style = getComputedStyle(editorTextarea);
    const padTop = parseFloat(style.paddingTop) || 0;
    const lineIdx = Math.max(0, targetLine - 1);
    const whole = Math.floor(lineIdx);
    const frac = lineIdx - whole;
    let targetTop = 0;
    if (editorLineOffsets && whole + 1 < editorLineOffsets.length) {
      const y0 = editorLineOffsets[whole];
      const y1 = editorLineOffsets[whole + 1];
      targetTop = padTop + y0 + (y1 - y0) * frac;
    } else {
      const lh = parseFloat(style.lineHeight) || 22;
      targetTop = lineIdx === 0 ? 0 : padTop + lineIdx * lh;
    }
    const maxScroll = Math.max(0, editorTextarea.scrollHeight - editorTextarea.clientHeight);
    editorTextarea.scrollTop = Math.max(0, Math.min(maxScroll, targetTop));
    if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
  }

  function syncPreviewFromEditorScroll() {
    if (viewMode !== "split" || scrollSyncSource === "preview" || !editorTextarea) return;
    const pane = document.getElementById("reader-pane");
    if (!pane) return;
    const maxEd = Math.max(0, editorTextarea.scrollHeight - editorTextarea.clientHeight);
    const maxPr = Math.max(0, pane.scrollHeight - pane.clientHeight);
    if (editorTextarea.scrollTop <= 2) {
      lockScrollSync("editor");
      pane.scrollTop = 0;
      return;
    }
    if (maxEd > 0 && editorTextarea.scrollTop >= maxEd - 2) {
      lockScrollSync("editor");
      pane.scrollTop = maxPr;
      return;
    }
    const blocks = getSourceposBlocks();
    if (blocks.length === 0) {
      lockScrollSync("editor");
      pane.scrollTop = maxEd > 0 ? (editorTextarea.scrollTop / maxEd) * maxPr : 0;
      return;
    }
    const line = editorTopLine();
    let chosen = blocks[0];
    for (let i = 0; i < blocks.length; i++) {
      if (blocks[i].startLine <= line) chosen = blocks[i];
      else break;
    }
    const paneRect = pane.getBoundingClientRect();
    const elRect = chosen.el.getBoundingClientRect();
    const elTopInPane = pane.scrollTop + (elRect.top - paneRect.top);
    const span = Math.max(1, chosen.endLine - chosen.startLine + 1);
    const frac = Math.max(0, Math.min(1, (line - chosen.startLine) / span));
    lockScrollSync("editor");
    pane.scrollTop = Math.max(0, Math.min(maxPr, elTopInPane + elRect.height * frac));
  }

  function syncEditorFromPreviewScroll() {
    if (viewMode !== "split" || scrollSyncSource === "editor" || !editorTextarea) return;
    const pane = document.getElementById("reader-pane");
    if (!pane) return;
    const maxPr = Math.max(0, pane.scrollHeight - pane.clientHeight);
    const maxEd = Math.max(0, editorTextarea.scrollHeight - editorTextarea.clientHeight);
    if (pane.scrollTop <= 2) {
      lockScrollSync("preview");
      scrollEditorToLine(1);
      return;
    }
    if (maxPr > 0 && pane.scrollTop >= maxPr - 2) {
      lockScrollSync("preview");
      editorTextarea.scrollTop = maxEd;
      if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
      return;
    }
    const blocks = getSourceposBlocks();
    if (blocks.length === 0) {
      lockScrollSync("preview");
      editorTextarea.scrollTop = maxPr > 0 ? (pane.scrollTop / maxPr) * maxEd : 0;
      if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
      return;
    }
    const paneTop = pane.getBoundingClientRect().top + 16;
    let chosen = blocks[0];
    let bestDelta = Infinity;
    for (let i = 0; i < blocks.length; i++) {
      const r = blocks[i].el.getBoundingClientRect();
      if (r.top <= paneTop) {
        const delta = paneTop - r.top;
        if (delta < bestDelta) {
          bestDelta = delta;
          chosen = blocks[i];
        }
      }
    }
    const r = chosen.el.getBoundingClientRect();
    const frac = r.height > 0 ? Math.max(0, Math.min(1, (paneTop - r.top) / r.height)) : 0;
    const span = Math.max(1, chosen.endLine - chosen.startLine + 1);
    lockScrollSync("preview");
    scrollEditorToLine(chosen.startLine + span * frac);
  }

  function schedulePreviewRender(immediate = false) {
    if (!editorTextarea) return;
    if (previewDebounceTimer) {
      clearTimeout(previewDebounceTimer);
      previewDebounceTimer = 0;
    }
    const text = editorTextarea.value;
    const send = () => {
      previewDebounceTimer = 0;
      const seq = ++previewReqSeq;
      postIpc("render_preview", {
        seq,
        tab_id: activeTabId(),
        markdown: editorTextarea ? editorTextarea.value : text,
      });
    };
    if (immediate) {
      send();
    } else {
      previewDebounceTimer = setTimeout(send, previewDebounceMs(text.length));
    }
  }

  function onEditorInput() {
    if (!editorTextarea) return;
    editorDraftSeq++;
    const val = editorTextarea.value;
    state.raw_markdown = val;
    const baseline = savedBaselineLf ?? "";
    const nextDirty = (val.includes("\r") ? normalizeLf(val) : val) !== baseline;
    if (nextDirty !== !!state.dirty) {
      state.dirty = nextDirty;
      updateDocumentTitle();
      if (nextDirty) {
        postIpc("set_dirty", { tab_id: activeTabId(), dirty: true });
      }
    }
    updateEditorGutterFast();
    updateEditorStatus();
    if (editorFindBar && !editorFindBar.classList.contains("hidden")) {
      if (editorFindTimer) clearTimeout(editorFindTimer);
      const q = document.getElementById("ed-find-input")?.value || "";
      const delay = val.length > 100000 ? 80 : 0;
      if (delay > 0) {
        editorFindTimer = setTimeout(() => {
          editorFindTimer = 0;
          runEditorFind(q, false);
        }, delay);
      } else {
        runEditorFind(q, false);
      }
    }
    schedulePreviewRender(false);
  }

  function replaceEditorRange(start, end, replacement, selStart, selEnd, opts = {}) {
    if (!editorTextarea) return;
    const restoreFocusEl = opts.restoreFocusEl || null;
    editorTextarea.focus({ preventScroll: true });
    editorTextarea.setSelectionRange(start, end);
    let usedExec = false;
    try {
      usedExec =
        replacement === ""
          ? document.execCommand("delete", false)
          : document.execCommand("insertText", false, replacement);
    } catch (_) {
      usedExec = false;
    }
    if (!usedExec) {
      editorTextarea.setRangeText(replacement, start, end, "end");
      onEditorInput();
    }
    if (typeof selStart === "number" && typeof selEnd === "number") {
      editorTextarea.setSelectionRange(selStart, selEnd);
    }
    if (restoreFocusEl && restoreFocusEl !== editorTextarea && restoreFocusEl.isConnected) {
      restoreFocusEl.focus({ preventScroll: true });
    }
    updateEditorStatus();
  }

  function wrapEditorSelection(before, after, placeholder) {
    if (!editorTextarea) return;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const text = editorTextarea.value;
    const selected = text.slice(start, end);
    if (selected) {
      const rep = `${before}${selected}${after}`;
      replaceEditorRange(start, end, rep, start + before.length, start + before.length + selected.length);
    } else {
      const rep = `${before}${placeholder}${after}`;
      replaceEditorRange(
        start,
        end,
        rep,
        start + before.length,
        start + before.length + placeholder.length
      );
    }
  }

  function toggleEditorCode() {
    if (!editorTextarea) return;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const selected = editorTextarea.value.slice(start, end);
    if (selected.includes("\n")) {
      const rep = `\`\`\`\n${selected}\n\`\`\``;
      replaceEditorRange(start, end, rep, start + 4, start + 4 + selected.length);
    } else {
      wrapEditorSelection("`", "`", "code");
    }
  }

  function insertEditorLink() {
    if (!editorTextarea) return;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const selected = editorTextarea.value.slice(start, end) || "text";
    const rep = `[${selected}](url)`;
    const urlStart = start + selected.length + 3;
    replaceEditorRange(start, end, rep, urlStart, urlStart + 3);
  }

  function prefixEditorLines(prefix) {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const lineStart = text.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
    let lineEnd = text.indexOf("\n", end);
    if (lineEnd === -1) lineEnd = text.length;
    const block = text.slice(lineStart, lineEnd);
    const lines = block.split("\n");
    const updated = lines
      .map((ln, idx) => {
        if (prefix === "1. ") return `${idx + 1}. ${ln}`;
        return `${prefix}${ln}`;
      })
      .join("\n");
    replaceEditorRange(lineStart, lineEnd, updated, lineStart, lineStart + updated.length);
  }

  function insertEditorBlock(snippet) {
    if (!editorTextarea) return;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const text = editorTextarea.value;
    const before = start > 0 && text[start - 1] !== "\n" ? "\n\n" : "";
    const after = end < text.length && text[end] !== "\n" ? "\n\n" : "\n";
    const rep = `${before}${snippet}${after}`;
    replaceEditorRange(start, end, rep, start + rep.length, start + rep.length);
  }

  function handleEditorIndent(outdent) {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const indent = "  ";
    if (!outdent && start === end) {
      replaceEditorRange(start, end, indent, start + indent.length, start + indent.length);
      return;
    }
    const lineStart = text.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
    const effEnd = end > start && text[end - 1] === "\n" ? end - 1 : end;
    let lineEnd = text.indexOf("\n", effEnd);
    if (lineEnd === -1) lineEnd = text.length;
    const block = text.slice(lineStart, lineEnd);
    const lines = block.split("\n");
    let firstDelta = 0;
    let totalDelta = 0;
    const nextLines = lines.map((ln, idx) => {
      if (outdent) {
        let removed = 0;
        if (ln.startsWith(indent)) removed = 2;
        else if (ln.startsWith("\t") || ln.startsWith(" ")) removed = 1;
        if (idx === 0) firstDelta = -removed;
        totalDelta -= removed;
        return ln.slice(removed);
      }
      if (idx === 0) firstDelta = indent.length;
      totalDelta += indent.length;
      return indent + ln;
    });
    const replaced = nextLines.join("\n");
    const newStart = Math.max(lineStart, start + firstDelta);
    const newEnd = Math.max(newStart, end + totalDelta);
    replaceEditorRange(lineStart, lineEnd, replaced, newStart, newEnd);
  }

  function handleEditorSmartEnter() {
    if (!editorTextarea) return false;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    if (start !== end) return false;
    const lineStart = text.lastIndexOf("\n", Math.max(0, start - 1)) + 1;
    const lineBeforeCursor = text.slice(lineStart, start);
    const lineEndIdx = text.indexOf("\n", start);
    const restOfLine = lineEndIdx === -1 ? text.slice(start) : text.slice(start, lineEndIdx);

    const taskMatch = /^(\s*)([-*+])\s+\[([ xX])\]\s+(.*)$/.exec(lineBeforeCursor);
    if (taskMatch) {
      if (!taskMatch[4] && !restOfLine.trim()) {
        replaceEditorRange(lineStart, start, "", lineStart, lineStart);
      } else {
        const ins = `\n${taskMatch[1]}${taskMatch[2]} [ ] `;
        replaceEditorRange(start, end, ins, start + ins.length, start + ins.length);
      }
      return true;
    }

    const ulMatch = /^(\s*)([-*+])\s+(.*)$/.exec(lineBeforeCursor);
    if (ulMatch) {
      if (!ulMatch[3] && !restOfLine.trim()) {
        replaceEditorRange(lineStart, start, "", lineStart, lineStart);
      } else {
        const ins = `\n${ulMatch[1]}${ulMatch[2]} `;
        replaceEditorRange(start, end, ins, start + ins.length, start + ins.length);
      }
      return true;
    }

    const olMatch = /^(\s*)(\d+)([.)])\s+(.*)$/.exec(lineBeforeCursor);
    if (olMatch) {
      if (!olMatch[4] && !restOfLine.trim()) {
        replaceEditorRange(lineStart, start, "", lineStart, lineStart);
      } else {
        const nextNum = Number(olMatch[2]) + 1;
        const ins = `\n${olMatch[1]}${nextNum}${olMatch[3]} `;
        replaceEditorRange(start, end, ins, start + ins.length, start + ins.length);
      }
      return true;
    }

    const bqMatch = /^(\s*(?:>\s?)+)(.*)$/.exec(lineBeforeCursor);
    if (bqMatch) {
      if (!bqMatch[2].trim() && !restOfLine.trim()) {
        replaceEditorRange(lineStart, start, "", lineStart, lineStart);
      } else {
        const prefix = bqMatch[1].endsWith(" ") ? bqMatch[1] : `${bqMatch[1]} `;
        const ins = `\n${prefix}`;
        replaceEditorRange(start, end, ins, start + ins.length, start + ins.length);
      }
      return true;
    }

    return false;
  }

  function toggleEditorWrap() {
    if (!editorTextarea) return;
    const nextWrap = !editorWrapEnabled();
    updateConfig({ source_wrap: nextWrap });
    editorTextarea.classList.toggle("nowrap", !nextWrap);
    updateEditorGutterFast();
    updateEditorStatus();
    const wrapBtn = document.getElementById("ed-btn-wrap");
    if (wrapBtn) {
      wrapBtn.classList.toggle("active", nextWrap);
      wrapBtn.setAttribute("aria-pressed", nextWrap ? "true" : "false");
    }
    announce(nextWrap ? "Editor word wrap enabled" : "Editor word wrap disabled");
  }

  function updateEditorFindCount() {
    const el = document.getElementById("ed-find-count");
    if (!el) return;
    const q = document.getElementById("ed-find-input")?.value || "";
    if (editorFindMatches.length === 0) {
      el.textContent = q ? "No matches" : "0 / 0";
    } else {
      el.textContent = `${editorFindIndex + 1} / ${editorFindMatches.length}`;
    }
  }

  function selectEditorMatch(idx) {
    if (!editorTextarea || editorFindMatches.length === 0) return;
    editorFindIndex = ((idx % editorFindMatches.length) + editorFindMatches.length) % editorFindMatches.length;
    const m = editorFindMatches[editorFindIndex];
    editorTextarea.setSelectionRange(m.start, m.end);
    const { line } = computeLineCol(editorTextarea.value, m.start);
    scrollEditorToLine(Math.max(1, line - 3));
    updateEditorFindCount();
    updateEditorStatus();
  }

  function runEditorFind(query, jump = true, minStart = null) {
    editorFindMatches = [];
    editorFindIndex = -1;
    if (!editorTextarea || !query) {
      updateEditorFindCount();
      return;
    }
    const text = editorTextarea.value;
    const hay = editorFindCase ? text : text.toLowerCase();
    const needle = editorFindCase ? query : query.toLowerCase();
    let pos = 0;
    let idx = hay.indexOf(needle, pos);
    while (idx !== -1 && editorFindMatches.length < 20000) {
      editorFindMatches.push({ start: idx, end: idx + query.length });
      pos = idx + query.length;
      idx = hay.indexOf(needle, pos);
    }
    if (jump && editorFindMatches.length > 0) {
      const curPos = minStart !== null ? minStart : editorTextarea.selectionStart || 0;
      const nextIdx = editorFindMatches.findIndex((m) => m.start >= curPos);
      selectEditorMatch(Math.max(nextIdx, 0));
    } else {
      updateEditorFindCount();
    }
  }

  function openEditorFindBar(showReplace = true) {
    ensureEditorInitialized();
    if (!editorFindBar) return;
    editorFindBar.classList.remove("hidden");
    const repRow = editorFindBar.querySelector(".ed-replace-row");
    if (repRow) repRow.classList.toggle("hidden", !showReplace);
    const input = document.getElementById("ed-find-input");
    if (input) {
      if (editorTextarea) {
        const sel = editorTextarea.value.slice(
          editorTextarea.selectionStart,
          editorTextarea.selectionEnd
        );
        if (sel && !sel.includes("\n") && sel.length <= 120) {
          input.value = sel;
        }
      }
      input.focus();
      input.select();
      if (input.value) runEditorFind(input.value, false);
    }
  }

  function closeEditorFindBar(restoreFocus = true) {
    if (!editorFindBar) return;
    editorFindBar.classList.add("hidden");
    editorFindMatches = [];
    editorFindIndex = -1;
    if (restoreFocus && editorTextarea) {
      editorTextarea.focus({ preventScroll: true });
    }
  }

  function replaceCurrentEditorMatch() {
    if (!editorTextarea) return;
    const query = document.getElementById("ed-find-input")?.value || "";
    const rep = document.getElementById("ed-replace-input")?.value || "";
    if (!query || editorFindMatches.length === 0) return;
    const callerFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (editorFindIndex < 0) selectEditorMatch(0);
    const m = editorFindMatches[editorFindIndex];
    if (!m) return;
    replaceEditorRange(m.start, m.end, rep, m.start, m.start + rep.length, {
      restoreFocusEl: callerFocus,
    });
    runEditorFind(query, true, m.start + rep.length);
  }

  function replaceAllEditorMatches() {
    if (!editorTextarea) return;
    const query = document.getElementById("ed-find-input")?.value || "";
    const rep = document.getElementById("ed-replace-input")?.value || "";
    if (!query) return;
    const text = editorTextarea.value;
    const hay = editorFindCase ? text : text.toLowerCase();
    const needle = editorFindCase ? query : query.toLowerCase();
    let pos = 0;
    let idx = hay.indexOf(needle, pos);
    if (idx === -1) return;
    const prevScroll = editorTextarea.scrollTop;
    const prevSel = Math.max(0, editorTextarea.selectionStart || 0);
    const callerFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    let out = "";
    let count = 0;
    while (idx !== -1) {
      out += text.slice(pos, idx) + rep;
      pos = idx + query.length;
      count++;
      idx = hay.indexOf(needle, pos);
    }
    out += text.slice(pos);
    const clampedSel = Math.min(prevSel, out.length);
    replaceEditorRange(0, text.length, out, clampedSel, clampedSel, {
      restoreFocusEl: callerFocus,
    });
    editorTextarea.scrollTop = prevScroll;
    if (editorGutter) editorGutter.scrollTop = prevScroll;
    runEditorFind(query, false);
    announce(`Replaced ${count} ${count === 1 ? "occurrence" : "occurrences"}`);
  }

  function wireEditorResizer() {
    if (!editorResizerEl) return;
    const ws = document.getElementById("workspace");
    const computeMaxContainerWidth = () => {
      if (!ws) return window.innerWidth;
      const sidebar = document.getElementById("toc-sidebar");
      const sbWidth =
        sidebar && !sidebar.classList.contains("closed")
          ? sidebar.getBoundingClientRect().width + 5
          : 0;
      return Math.max(200, ws.getBoundingClientRect().width - sbWidth);
    };

    editorResizerEl.addEventListener("mousedown", (e) => {
      if (e.button !== 0 || viewMode !== "split") return;
      e.preventDefault();
      const startX = e.clientX;
      const startRatio = state.config.split_ratio || 50;
      const avail = computeMaxContainerWidth();
      let latestRatio = startRatio;
      editorResizerEl.classList.add("dragging");
      document.body.classList.add("split-resizing");

      const onMove = (ev) => {
        const deltaPct = ((ev.clientX - startX) / avail) * 100;
        latestRatio = applySplitRatioStyle(startRatio + deltaPct);
      };
      const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        editorResizerEl.classList.remove("dragging");
        document.body.classList.remove("split-resizing");
        updateConfig({ split_ratio: latestRatio });
        if (editorWrapEnabled()) measureWrappedGutter();
        announce(`Split divider ${latestRatio}%`);
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    });

    editorResizerEl.addEventListener("dblclick", () => {
      applySplitRatioStyle(50);
      updateConfig({ split_ratio: 50 });
      if (editorWrapEnabled()) measureWrappedGutter();
      announce("Split divider reset to 50%");
    });

    editorResizerEl.addEventListener("keydown", (e) => {
      if (viewMode !== "split") return;
      const cur = state.config.split_ratio || 50;
      let next = null;
      if (e.key === "ArrowLeft") next = Math.max(20, cur - 2);
      else if (e.key === "ArrowRight") next = Math.min(80, cur + 2);
      else if (e.key === "Home") next = 20;
      else if (e.key === "End") next = 80;
      else if (e.key === "Enter") next = 50;
      if (next !== null) {
        e.preventDefault();
        applySplitRatioStyle(next);
        updateConfig({ split_ratio: next });
        if (editorWrapEnabled()) measureWrappedGutter();
        announce(`Split divider ${next}%`);
      }
    });
  }

  function ensureEditorInitialized() {
    if (editorInitialized || state.is_empty) return;
    const ws = document.getElementById("workspace");
    const readerPane = document.getElementById("reader-pane");
    if (!ws || !readerPane) return;

    editorPaneEl = document.createElement("section");
    editorPaneEl.id = "editor-pane";
    editorPaneEl.setAttribute("aria-label", "Markdown editor");
    editorPaneEl.innerHTML = `
      <div id="editor-toolbar" role="toolbar" aria-label="Markdown formatting">
        <div class="ed-tb-group">
          <button class="ed-btn" id="ed-btn-bold" type="button" title="Bold (Ctrl+B)" aria-label="Bold"><strong>B</strong></button>
          <button class="ed-btn" id="ed-btn-italic" type="button" title="Italic (Ctrl+I)" aria-label="Italic"><em>I</em></button>
          <button class="ed-btn" id="ed-btn-strike" type="button" title="Strikethrough" aria-label="Strikethrough"><del>S</del></button>
          <button class="ed-btn" id="ed-btn-code" type="button" title="Code (Ctrl+Shift+C)" aria-label="Inline or fenced code">&lt;/&gt;</button>
          <button class="ed-btn" id="ed-btn-heading" type="button" title="Heading" aria-label="Heading">H</button>
          <button class="ed-btn" id="ed-btn-link" type="button" title="Link (Ctrl+Shift+K)" aria-label="Insert link">Link</button>
          <button class="ed-btn" id="ed-btn-ul" type="button" title="Bullet list" aria-label="Bullet list">• List</button>
          <button class="ed-btn" id="ed-btn-ol" type="button" title="Numbered list" aria-label="Numbered list">1. List</button>
          <button class="ed-btn" id="ed-btn-task" type="button" title="Task list" aria-label="Task list">☐ Task</button>
          <button class="ed-btn" id="ed-btn-quote" type="button" title="Blockquote" aria-label="Blockquote">&gt; Quote</button>
          <button class="ed-btn" id="ed-btn-hr" type="button" title="Horizontal rule" aria-label="Horizontal rule">—</button>
        </div>
        <div class="ed-tb-group">
          <button class="ed-btn ${editorWrapEnabled() ? "active" : ""}" id="ed-btn-wrap" type="button" title="Toggle word wrap" aria-pressed="${editorWrapEnabled() ? "true" : "false"}">Wrap</button>
          <button class="ed-btn" id="ed-btn-find" type="button" title="Find and Replace (Ctrl+H)">Find</button>
        </div>
      </div>
      <div id="editor-find-bar" class="hidden" role="search" aria-label="Find and replace in editor">
        <div class="ed-find-row">
          <input id="ed-find-input" type="search" placeholder="Find…" aria-label="Find in editor">
          <button class="ed-btn" id="ed-find-case" type="button" title="Match case" aria-pressed="false">Aa</button>
          <span id="ed-find-count" role="status" aria-live="polite">0 / 0</span>
          <button class="ed-btn" id="ed-find-prev" type="button" title="Previous match" aria-label="Previous match">↑</button>
          <button class="ed-btn" id="ed-find-next" type="button" title="Next match" aria-label="Next match">↓</button>
          <button class="ed-btn" id="ed-find-close" type="button" title="Close (Esc)" aria-label="Close find and replace">✕</button>
        </div>
        <div class="ed-replace-row">
          <input id="ed-replace-input" type="text" placeholder="Replace…" aria-label="Replace with">
          <button class="ed-btn" id="ed-replace-one" type="button">Replace</button>
          <button class="ed-btn" id="ed-replace-all" type="button">Replace All</button>
        </div>
      </div>
      <div id="editor-body">
        <div id="editor-gutter" aria-hidden="true"></div>
        <textarea id="editor-textarea" class="${editorWrapEnabled() ? "" : "nowrap"}" aria-label="Markdown source editor" spellcheck="false" autocomplete="off" autocorrect="off" autocapitalize="off"></textarea>
      </div>
      <div id="editor-statusbar" role="status" aria-live="off">
        <span class="ed-status-left" id="ed-status-left"></span>
        <span class="ed-status-right">
          <button class="ed-status-btn" id="ed-status-wrap" type="button" aria-pressed="true"></button>
          <span class="ed-status-eol" id="ed-status-eol"></span>
          <span class="ed-status-state" id="ed-status-state"></span>
        </span>
      </div>
    `;

    editorResizerEl = document.createElement("div");
    editorResizerEl.id = "editor-resizer";
    editorResizerEl.setAttribute("role", "separator");
    editorResizerEl.setAttribute("aria-orientation", "vertical");
    editorResizerEl.setAttribute("aria-label", "Resize editor and preview panes");
    editorResizerEl.setAttribute("aria-valuemin", "20");
    editorResizerEl.setAttribute("aria-valuemax", "80");
    editorResizerEl.setAttribute("aria-valuenow", String(state.config.split_ratio || 50));
    editorResizerEl.setAttribute("tabindex", "0");

    ws.insertBefore(editorPaneEl, readerPane);
    ws.insertBefore(editorResizerEl, readerPane);

    editorTextarea = editorPaneEl.querySelector("#editor-textarea");
    editorGutter = editorPaneEl.querySelector("#editor-gutter");
    edStatusLeftEl = editorPaneEl.querySelector("#ed-status-left");
    edStatusWrapBtn = editorPaneEl.querySelector("#ed-status-wrap");
    edStatusEolEl = editorPaneEl.querySelector("#ed-status-eol");
    edStatusStateEl = editorPaneEl.querySelector("#ed-status-state");
    editorFindBar = editorPaneEl.querySelector("#editor-find-bar");

    edStatusWrapBtn?.addEventListener("click", () => toggleEditorWrap());

    savedBaselineLf = normalizeLf(state.raw_markdown || "");
    editorTextarea.value = savedBaselineLf;
    const initSelStart = Math.max(
      0,
      Math.min(savedBaselineLf.length, safeInt(state.editor_sel_start, 0))
    );
    const initSelEnd = Math.max(
      initSelStart,
      Math.min(savedBaselineLf.length, safeInt(state.editor_sel_end, initSelStart))
    );
    editorTextarea.setSelectionRange(initSelStart, initSelEnd);
    const initEdScroll = Math.max(0, safeInt(state.editor_scroll_top, 0));

    const bind = (id, fn) => editorPaneEl.querySelector(id)?.addEventListener("click", fn);
    bind("#ed-btn-bold", () => wrapEditorSelection("**", "**", "bold text"));
    bind("#ed-btn-italic", () => wrapEditorSelection("*", "*", "italic text"));
    bind("#ed-btn-strike", () => wrapEditorSelection("~~", "~~", "strikethrough"));
    bind("#ed-btn-code", () => toggleEditorCode());
    bind("#ed-btn-heading", () => prefixEditorLines("## "));
    bind("#ed-btn-link", () => insertEditorLink());
    bind("#ed-btn-ul", () => prefixEditorLines("- "));
    bind("#ed-btn-ol", () => prefixEditorLines("1. "));
    bind("#ed-btn-task", () => prefixEditorLines("- [ ] "));
    bind("#ed-btn-quote", () => prefixEditorLines("> "));
    bind("#ed-btn-hr", () => insertEditorBlock("---"));
    bind("#ed-btn-wrap", () => toggleEditorWrap());
    bind("#ed-btn-find", () => openEditorFindBar(true));

    const findInput = editorFindBar.querySelector("#ed-find-input");
    const repInput = editorFindBar.querySelector("#ed-replace-input");
    findInput?.addEventListener("input", () => {
      if (editorFindTimer) clearTimeout(editorFindTimer);
      const val = findInput.value;
      if (editorTextarea && editorTextarea.value.length > 100000) {
        editorFindTimer = setTimeout(() => {
          editorFindTimer = 0;
          runEditorFind(val, true);
        }, 80);
      } else {
        runEditorFind(val, true);
      }
    });
    findInput?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        selectEditorMatch(editorFindIndex + (e.shiftKey ? -1 : 1));
      } else if (e.key === "Escape") {
        closeEditorFindBar(true);
      }
    });
    repInput?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        replaceCurrentEditorMatch();
      } else if (e.key === "Escape") {
        closeEditorFindBar(true);
      }
    });
    editorFindBar.querySelector("#ed-find-case")?.addEventListener("click", (e) => {
      editorFindCase = !editorFindCase;
      e.currentTarget.classList.toggle("active", editorFindCase);
      e.currentTarget.setAttribute("aria-pressed", editorFindCase ? "true" : "false");
      runEditorFind(findInput?.value || "", false);
    });
    editorFindBar.querySelector("#ed-find-prev")?.addEventListener("click", () => {
      selectEditorMatch(editorFindIndex - 1);
    });
    editorFindBar.querySelector("#ed-find-next")?.addEventListener("click", () => {
      selectEditorMatch(editorFindIndex + 1);
    });
    editorFindBar.querySelector("#ed-find-close")?.addEventListener("click", () => {
      closeEditorFindBar(true);
    });
    editorFindBar.querySelector("#ed-replace-one")?.addEventListener("click", () => {
      replaceCurrentEditorMatch();
    });
    editorFindBar.querySelector("#ed-replace-all")?.addEventListener("click", () => {
      replaceAllEditorMatches();
    });

    editorTextarea.addEventListener("input", () => onEditorInput());
    editorTextarea.addEventListener("keyup", () => updateEditorStatus());
    editorTextarea.addEventListener("click", () => updateEditorStatus());
    editorTextarea.addEventListener("select", () => updateEditorStatus());
    editorTextarea.addEventListener(
      "scroll",
      () => {
        if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
        if (editorScrollSyncPending) return;
        editorScrollSyncPending = true;
        requestAnimationFrame(() => {
          editorScrollSyncPending = false;
          syncPreviewFromEditorScroll();
        });
      },
      { passive: true }
    );
    editorTextarea.addEventListener("keydown", (e) => {
      if (e.key === "Tab" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        handleEditorIndent(e.shiftKey);
      } else if (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
        if (handleEditorSmartEnter()) {
          e.preventDefault();
        }
      }
    });

    readerPane.addEventListener(
      "scroll",
      () => {
        if (viewMode !== "split" || previewScrollSyncPending) return;
        previewScrollSyncPending = true;
        requestAnimationFrame(() => {
          previewScrollSyncPending = false;
          syncEditorFromPreviewScroll();
        });
      },
      { passive: true }
    );

    if (typeof ResizeObserver === "function") {
      editorResizeObserver = new ResizeObserver(() => {
        if (editorWrapEnabled() && viewMode !== "read") {
          if (editorWrapMeasureTimer) clearTimeout(editorWrapMeasureTimer);
          editorWrapMeasureTimer = setTimeout(() => {
            editorWrapMeasureTimer = 0;
            measureWrappedGutter();
          }, 80);
        }
      });
      editorResizeObserver.observe(editorTextarea);
    }

    window.addEventListener("resize", () => {
      if (editorWrapEnabled() && viewMode !== "read") {
        if (editorWrapMeasureTimer) clearTimeout(editorWrapMeasureTimer);
        editorWrapMeasureTimer = setTimeout(() => {
          editorWrapMeasureTimer = 0;
          measureWrappedGutter();
        }, 80);
      }
    });

    wireEditorResizer();
    applySplitRatioStyle(state.config.split_ratio || 50);
    editorInitialized = true;
    updateEditorGutterFast();
    updateEditorStatus();
    if (initEdScroll > 0) {
      requestAnimationFrame(() => {
        if (editorTextarea) {
          editorTextarea.scrollTop = initEdScroll;
          if (editorGutter) editorGutter.scrollTop = initEdScroll;
        }
      });
    }
  }

  function setViewMode(nextMode, opts = {}) {
    if (state.is_empty) return;
    const mode = nextMode === "split" || nextMode === "edit" ? nextMode : "read";
    if (mode === viewMode && !opts.force) return;

    if (mode !== "read") {
      if (sourceMode) {
        sourceMode = false;
        const docWrap = document.getElementById("doc-wrapper");
        const srcView = document.getElementById("source-view");
        if (docWrap) docWrap.classList.remove("hidden");
        if (srcView) srcView.classList.add("hidden");
      }
      ensureEditorInitialized();
    }

    viewMode = mode;
    document.documentElement.setAttribute("data-view-mode", viewMode);
    if (viewMode !== "read") {
      applySplitRatioStyle(state.config.split_ratio || 50);
      updateEditorGutterFast();
      updateEditorStatus();
      if (!opts.skipPreview) {
        schedulePreviewRender(true);
      }
      if (!opts.skipFocus && editorTextarea) {
        requestAnimationFrame(() => {
          editorTextarea?.focus({ preventScroll: true });
        });
      }
    } else if (editorFindBar && !editorFindBar.classList.contains("hidden")) {
      closeEditorFindBar(false);
    }

    renderToolbar();
    if (!opts.skipIpc) {
      postIpc("set_view_mode", { mode: viewMode, ...editorPayloadFields() });
    }
    const label =
      viewMode === "split" ? "Split view" : viewMode === "edit" ? "Edit view" : "Read view";
    if (!opts.silent) announce(label);
  }

  function cycleViewMode() {
    if (state.is_empty) return;
    const order = ["read", "split", "edit"];
    const idx = order.indexOf(viewMode);
    setViewMode(order[(idx + 1) % order.length]);
  }

  function currentScrollY() {
    const pane = document.getElementById("reader-pane");
    return Math.max(0, Math.round(pane ? pane.scrollTop : 0));
  }

  let scrollSaveTimer = 0;

  function scheduleSaveScroll() {
    if (state.is_empty || sourceMode || state.config.remember_scroll_position === false) return;
    if (scrollSaveTimer) clearTimeout(scrollSaveTimer);
    scrollSaveTimer = setTimeout(() => {
      scrollSaveTimer = 0;
      postIpc("save_scroll", { scroll_y: currentScrollY() });
    }, 800);
  }

  function exportBaseName(suffix) {
    const stem = (state.file_name || "document").replace(/\.[^.]+$/, "");
    return suffix ? `${stem}-${suffix}` : stem;
  }

  function navigateHistory(dir) {
    if (dir === "back") {
      if (state.can_back) {
        postIpc("history_back", { scroll_y: currentScrollY(), ...editorPayloadFields() });
      }
    } else if (dir === "forward") {
      if (state.can_forward) {
        postIpc("history_forward", { scroll_y: currentScrollY(), ...editorPayloadFields() });
      }
    }
  }

  function escapeHtml(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function safeInt(val, fallback = 0) {
    const n = Math.trunc(Number(val));
    return Number.isFinite(n) ? n : fallback;
  }

  function isMdfileUrl(rawUrl) {
    if (!rawUrl || typeof rawUrl !== "string") return false;
    try {
      const parsed = new URL(rawUrl);
      return (
        parsed.protocol === mdfileBaseUrl.protocol &&
        parsed.host === mdfileBaseUrl.host
      );
    } catch {
      return false;
    }
  }

  function effectiveTheme() {
    const mode = state.config.theme || "system";
    if (mode === "light" || mode === "dark") return mode;
    return state.system_dark ? "dark" : "light";
  }

  function bodyFontCss(name) {
    if (!name || name === "System UI") {
      return '"Segoe UI Variable", "Segoe UI", system-ui, -apple-system, sans-serif';
    }
    if (name === "Serif") {
      return '"Georgia", "Cambria", "Times New Roman", serif';
    }
    if (name === "Monospace") {
      return '"Cascadia Mono", "Consolas", monospace';
    }
    return `"${name.replace(/"/g, "")}", "Segoe UI", sans-serif`;
  }

  function codeFontCss(name) {
    const clean = (name || "Cascadia Mono").replace(/"/g, "");
    return `"${clean}", "Consolas", "Courier New", monospace`;
  }

  function readingWidthCss(w) {
    switch (w) {
      case "narrow": return "680px";
      case "wide": return "1120px";
      case "full": return "100%";
      default: return "860px";
    }
  }

  function marginCss(m) {
    switch (m) {
      case "compact": return "8mm";
      case "wide": return "25mm";
      default: return "15mm";
    }
  }

  function applyConfigStyles() {
    const cfg = state.config;
    const html = document.documentElement;
    const eff = effectiveTheme();
    html.setAttribute("data-theme", eff);
    html.setAttribute("data-theme-mode", cfg.theme || "system");

    const print = cfg.print || {};
    html.setAttribute("data-print-force-light", String(print.force_light !== false));
    html.setAttribute("data-print-wrap-code", String(print.wrap_code !== false));
    html.setAttribute("data-print-frontmatter", String(!!print.include_frontmatter));

    html.style.setProperty("--body-font", bodyFontCss(cfg.body_font));
    html.style.setProperty("--code-font", codeFontCss(cfg.code_font));
    html.style.setProperty("--base-font-size", `${cfg.base_font_size || 16}px`);
    html.style.setProperty("--toc-font-size", `${cfg.toc_font_size || 13}px`);
    html.style.setProperty("--sidebar-width", `${cfg.toc_width || 250}px`);
    html.style.setProperty("--reading-width", readingWidthCss(cfg.reading_width));
    html.style.setProperty("--zoom-scale", String((cfg.zoom_percent || 100) / 100));
    html.style.setProperty("--print-font-scale", String((print.font_scale || 100) / 100));

    let pageStyle = document.getElementById("print-page-style");
    if (!pageStyle) {
      pageStyle = document.createElement("style");
      pageStyle.id = "print-page-style";
      document.head.appendChild(pageStyle);
    }
    pageStyle.textContent = `@page { margin: ${marginCss(print.margins)}; }`;

    document.body.classList.toggle("toolbar-hidden", !cfg.toolbar_visible);

    const isSidebarClosed = !cfg.toc_open || state.is_empty;
    const tocSidebar = document.getElementById("toc-sidebar");
    if (tocSidebar) {
      const closingWithFocus =
        isSidebarClosed &&
        document.activeElement instanceof HTMLElement &&
        tocSidebar.contains(document.activeElement);
      tocSidebar.classList.toggle("closed", isSidebarClosed);
      if (closingWithFocus) {
        const fallback = document.getElementById("btn-toc") || safeFocusFallback();
        restoreFocusTarget(fallback);
      }
    }
    const resizer = document.getElementById("sidebar-resizer");
    if (resizer) {
      resizer.classList.toggle("closed", isSidebarClosed);
      resizer.setAttribute("aria-valuenow", String(cfg.toc_width || 250));
    }
  }

  function updateConfig(patch, shouldReRenderPopovers = false) {
    if (patch.print) {
      state.config.print = { ...(state.config.print || {}), ...patch.print };
      const rest = { ...patch };
      delete rest.print;
      Object.assign(state.config, rest);
    } else {
      Object.assign(state.config, patch);
    }
    state.config.zoom_percent = Math.max(50, Math.min(300, state.config.zoom_percent || 100));
    state.config.base_font_size = Math.max(12, Math.min(24, state.config.base_font_size || 16));
    state.config.toc_font_size = Math.max(10, Math.min(20, state.config.toc_font_size || 13));
    state.config.toc_width = Math.max(180, Math.min(520, state.config.toc_width || 250));
    state.config.split_ratio = Math.max(20, Math.min(80, Math.round(state.config.split_ratio || 50)));
    state.config.view_mode =
      state.config.view_mode === "split" || state.config.view_mode === "edit"
        ? state.config.view_mode
        : "read";
    state.config.sidebar_tab = state.config.sidebar_tab === "files" ? "files" : "outline";
    if (state.config.print) {
      state.config.print.font_scale = Math.max(50, Math.min(200, state.config.print.font_scale || 100));
    }

    const prevTheme = document.documentElement.getAttribute("data-theme");
    applyConfigStyles();
    const newTheme = document.documentElement.getAttribute("data-theme");
    if (prevTheme !== newTheme && state.has_mermaid) {
      renderMermaid();
    }
    renderToolbar();
    renderTabBar();
    if (!state.is_empty && patch.sidebar_tab !== undefined) {
      renderToc();
    }
    if (shouldReRenderPopovers && activePopover) {
      openPopover(activePopover.kind, activePopover.anchorId);
    }
    if (patch.block_remote_images !== undefined) {
      postIpc("update_config", { patch, ...editorPayloadFields() });
    } else {
      postIpc("update_config", { patch });
    }
  }

  function renderToolbar() {
    const tb = document.getElementById("toolbar");
    if (!tb) return;
    const focusedToolbarId =
      document.activeElement instanceof HTMLElement && tb.contains(document.activeElement)
        ? document.activeElement.id
        : null;
    const cfg = state.config;
    const zoomPercent = safeInt(cfg.zoom_percent, 100);
    const themeLabel =
      cfg.theme === "light" ? "Light" : cfg.theme === "dark" ? "Dark" : "System";

    const menuButtons = `
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_file" ? "active" : ""}" id="btn-menu-file" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_file" ? "true" : "false"}">File</button>
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_edit" ? "active" : ""}" id="btn-menu-edit" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_edit" ? "true" : "false"}">Edit</button>
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_view" ? "active" : ""}" id="btn-menu-view" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_view" ? "true" : "false"}">View</button>
      <button class="tb-btn tb-menu-btn" id="btn-menu-about" type="button" aria-haspopup="dialog">About</button>
    `;

    const leftHtml = state.is_empty
      ? `<div class="tb-group">${menuButtons}</div>`
      : `<div class="tb-group">
           ${menuButtons}
           <span class="tb-sep" aria-hidden="true"></span>
           <button class="tb-btn" id="btn-back" type="button" ${state.can_back ? "" : "disabled"} title="Back (Alt+Left)" aria-label="Back">${ICONS.back}</button>
           <button class="tb-btn" id="btn-fwd" type="button" ${state.can_forward ? "" : "disabled"} title="Forward (Alt+Right)" aria-label="Forward">${ICONS.fwd}</button>
           <button class="tb-btn" id="btn-reload" type="button" ${state.file_path ? "" : "disabled"} title="Reload (Ctrl+R)" aria-label="Reload document">${ICONS.reload}</button>
           <button class="tb-btn ${cfg.toc_open ? "active" : ""}" id="btn-toc" type="button" title="Outline (Ctrl+Shift+O)" aria-label="Outline" aria-pressed="${cfg.toc_open ? "true" : "false"}">${ICONS.toc}</button>
         </div>`;

    const modeSwitcherHtml = state.is_empty
      ? ""
      : `<div class="mode-group" role="group" aria-label="View mode">
           <button class="tb-btn mode-btn ${viewMode === "read" ? "active" : ""}" id="btn-mode-read" type="button" title="Read Mode (Ctrl+E to cycle)" aria-pressed="${viewMode === "read" ? "true" : "false"}">Read</button>
           <button class="tb-btn mode-btn ${viewMode === "split" ? "active" : ""}" id="btn-mode-split" type="button" title="Split Editor &amp; Preview (Ctrl+E to cycle)" aria-pressed="${viewMode === "split" ? "true" : "false"}">Split</button>
           <button class="tb-btn mode-btn ${viewMode === "edit" ? "active" : ""}" id="btn-mode-edit" type="button" title="Edit Mode (Ctrl+E to cycle)" aria-pressed="${viewMode === "edit" ? "true" : "false"}">Edit</button>
         </div>`;
    const showSaveBtn = !state.is_empty && (viewMode !== "read" || state.dirty);
    const saveBtnHtml = showSaveBtn
      ? `<button class="tb-btn ${state.dirty ? "tb-save-dirty" : ""}" id="btn-save" type="button" title="Save (Ctrl+S)" aria-label="${state.dirty ? "Save unsaved changes" : "Save"}">${state.dirty ? "Save ●" : "Save"}</button>`
      : "";

    const rightHtml = `<div class="tb-group">
      ${modeSwitcherHtml}
      ${saveBtnHtml}
      ${state.is_empty || viewMode !== "read" ? "" : `<button class="tb-btn ${sourceMode ? "active" : ""}" id="btn-source" type="button" title="View Source (Ctrl+U)" aria-pressed="${sourceMode ? "true" : "false"}">${ICONS.code}<span>Source</span></button>`}
      <div class="zoom-group" role="group" aria-label="Zoom">
        <button class="tb-btn" id="btn-zoom-out" type="button" title="Zoom Out (Ctrl+-)" aria-label="Zoom out">−</button>
        <button class="tb-btn" id="btn-zoom-reset" type="button" title="Reset Zoom (Ctrl+0)" aria-label="Reset zoom, ${zoomPercent}%">${zoomPercent}%</button>
        <button class="tb-btn" id="btn-zoom-in" type="button" title="Zoom In (Ctrl+=)" aria-label="Zoom in">+</button>
      </div>
      <button class="tb-btn" id="btn-theme" type="button" title="Cycle Theme (Ctrl+Shift+T)" aria-label="Theme: ${themeLabel}. Cycle theme mode">${ICONS.sun}<span>${themeLabel}</span></button>
      <button class="tb-btn ${cfg.always_on_top ? "active" : ""}" id="btn-pin" type="button" title="Always on Top (Ctrl+Shift+P)" aria-label="Always on top" aria-pressed="${cfg.always_on_top ? "true" : "false"}">${ICONS.pin}</button>
    </div>`;

    tb.innerHTML = leftHtml + rightHtml;

    const on = (id, fn) => {
      const el = document.getElementById(id);
      if (el) el.addEventListener("click", fn);
    };

    const wireMenuBtn = (id, kind) => {
      const el = document.getElementById(id);
      if (!el) return;
      el.addEventListener("click", (e) => {
        e.stopPropagation();
        togglePopover(kind, id);
      });
      el.addEventListener("mouseenter", () => {
        if (activePopover && activePopover.kind.startsWith("menu_") && activePopover.kind !== kind) {
          openPopover(kind, id, false);
        }
      });
    };

    wireMenuBtn("btn-menu-file", "menu_file");
    wireMenuBtn("btn-menu-edit", "menu_edit");
    wireMenuBtn("btn-menu-view", "menu_view");
    on("btn-menu-about", () => openAboutModal());

    on("btn-back", () => navigateHistory("back"));
    on("btn-fwd", () => navigateHistory("forward"));
    on("btn-reload", () => triggerManualReload());
    on("btn-toc", () => {
      if (state.is_empty) return;
      const next = !state.config.toc_open;
      updateConfig({ toc_open: next });
      announce(next ? "Sidebar shown" : "Sidebar hidden");
    });
    on("btn-mode-read", () => setViewMode("read"));
    on("btn-mode-split", () => setViewMode("split"));
    on("btn-mode-edit", () => setViewMode("edit"));
    on("btn-save", () => saveCurrentDocument(false));
    on("btn-source", () => toggleSourceView());
    on("btn-zoom-out", () => stepZoom(-10));
    on("btn-zoom-in", () => stepZoom(10));
    on("btn-zoom-reset", () => resetZoom());
    on("btn-theme", () => cycleTheme());
    on("btn-pin", () => toggleAlwaysOnTop());

    if (focusedToolbarId && !activePopover) {
      const target = document.getElementById(focusedToolbarId);
      if (target && !target.disabled) {
        target.focus({ preventScroll: true });
      }
    }
  }

  function spinReloadButton() {
    const btn = document.getElementById("btn-reload");
    if (!btn) return;
    btn.classList.remove("spinning");
    void btn.offsetWidth;
    btn.classList.add("spinning");
    const clear = () => btn.classList.remove("spinning");
    btn.addEventListener("animationend", clear, { once: true });
    setTimeout(clear, 500);
  }

  function triggerManualReload() {
    if (state.is_empty || !state.file_path) return;
    spinReloadButton();
    postIpc("manual_reload", editorPayloadFields());
  }

  function runPrintNow() {
    const print = state.config.print || {};
    const forceLight = print.force_light !== false;
    if (state.has_mermaid && effectiveTheme() === "dark" && forceLight) {
      printRestoringMermaid = true;
      renderMermaid("default").then(() => {
        window.print();
      });
    } else {
      window.print();
    }
  }

  let printRestoringMermaid = false;
  function triggerPrint() {
    if (state.is_empty) return;
    if (viewMode !== "read" && previewDebounceTimer) {
      pendingPrintAfterPreview = true;
      if (pendingPrintTimer) clearTimeout(pendingPrintTimer);
      pendingPrintTimer = setTimeout(() => {
        pendingPrintTimer = 0;
        if (pendingPrintAfterPreview) {
          pendingPrintAfterPreview = false;
          runPrintNow();
        }
      }, 1000);
      schedulePreviewRender(true);
      return;
    }
    runPrintNow();
  }

  window.addEventListener("afterprint", () => {
    if (printRestoringMermaid) {
      printRestoringMermaid = false;
      renderMermaid();
    }
  });

  let cleanupTabDrag = null;
  let suppressTabClickUntil = 0;

  function renderTabBar() {
    if (typeof cleanupTabDrag === "function") {
      cleanupTabDrag();
    }
    const bar = document.getElementById("tab-bar");
    if (!bar) return;
    const prevActiveEl =
      document.activeElement instanceof HTMLElement && bar.contains(document.activeElement)
        ? document.activeElement
        : null;
    const prevFocusWasAdd = prevActiveEl?.id === "btn-new-tab";
    const prevFocusTabId = prevActiveEl?.getAttribute("data-tab-id");

    const tabs = state.tabs || [];
    if (tabs.length < 2 && !state.config.always_show_tab_bar) {
      bar.classList.add("hidden");
      bar.innerHTML = "";
      return;
    }
    bar.classList.remove("hidden");
    const itemsHtml = tabs
      .map((t) => {
        const tabId = safeInt(t.id, 0);
        const tooltip = t.file_path || t.title;
        const dirtyDot = t.dirty
          ? '<span class="tab-dirty-dot" aria-label="Unsaved changes">●</span>'
          : "";
        const closeLabel = t.dirty
          ? `Close ${escapeHtml(t.title)} (unsaved changes)`
          : `Close ${escapeHtml(t.title)}`;
        return `<div class="tab-item ${t.active ? "active" : ""}" data-tab-id="${tabId}" role="tab" aria-selected="${t.active ? "true" : "false"}" aria-controls="reader-pane" tabindex="${t.active ? "0" : "-1"}" title="${escapeHtml(tooltip)}">
          ${dirtyDot}<span class="tab-title">${escapeHtml(t.title)}</span>
          ${tabs.length >= 2 ? `<button class="tab-close" type="button" data-close-id="${tabId}" title="Close Tab (Ctrl+W)" aria-label="${closeLabel}">×</button>` : ""}
        </div>`;
      })
      .join("");
    bar.innerHTML = `${itemsHtml}<button class="tab-add-btn" id="btn-new-tab" type="button" title="New Tab (Ctrl+T)" aria-label="New tab">+</button>`;

    const tabEls = Array.from(bar.querySelectorAll(".tab-item"));
    tabEls.forEach((el, idx) => {
      const id = Number(el.getAttribute("data-tab-id"));
      el.addEventListener("click", () => {
        if (Date.now() < suppressTabClickUntil) return;
        if (!el.classList.contains("active")) {
          postIpc("switch_tab", {
            id,
            from_scroll_y: currentScrollY(),
            ...editorPayloadFields(),
          });
        }
      });
      el.addEventListener("auxclick", (e) => {
        if (e.button === 1 && tabs.length >= 2) {
          e.preventDefault();
          postIpc("close_tab", {
            id,
            ...(id === activeTabId() ? editorPayloadFields() : {}),
          });
        }
      });
      if (tabs.length >= 2) {
        el.addEventListener("pointerdown", (e) => {
          if (e.button !== 0) return;
          if (e.target instanceof Element && e.target.closest(".tab-close")) return;
          if (typeof cleanupTabDrag === "function") cleanupTabDrag();

          const fromId = id;
          const fromIdx = idx;
          const startX = e.clientX;
          const startY = e.clientY;
          let started = false;
          let targetId = null;

          const cleanup = () => {
            window.removeEventListener("pointermove", onMove);
            window.removeEventListener("pointerup", onUp);
            window.removeEventListener("pointercancel", onCancel);
            window.removeEventListener("keydown", onKey, true);
            cleanupTabDrag = null;
            el.classList.remove("tab-dragging");
            tabEls.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            document.body.classList.remove("tabs-reordering");
          };

          const onMove = (ev) => {
            if (!started) {
              if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
              started = true;
              el.classList.add("tab-dragging");
              document.body.classList.add("tabs-reordering");
            }
            const rects = tabEls.map((t) => t.getBoundingClientRect());
            let candIdx = rects.findIndex((r) => ev.clientX >= r.left && ev.clientX <= r.right);
            if (candIdx === -1 && rects.length > 0) {
              if (ev.clientX < rects[0].left) {
                candIdx = 0;
              } else if (ev.clientX > rects[rects.length - 1].right) {
                candIdx = rects.length - 1;
              } else {
                let bestDist = Infinity;
                rects.forEach((r, rIdx) => {
                  const mid = (r.left + r.right) / 2;
                  const dist = Math.abs(ev.clientX - mid);
                  if (dist < bestDist) {
                    bestDist = dist;
                    candIdx = rIdx;
                  }
                });
              }
            }
            tabEls.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            if (candIdx >= 0 && candIdx !== fromIdx) {
              const candEl = tabEls[candIdx];
              targetId = Number(candEl.getAttribute("data-tab-id"));
              candEl.classList.add(candIdx < fromIdx ? "tab-drop-before" : "tab-drop-after");
            } else {
              targetId = null;
            }
          };

          const onUp = (ev) => {
            if (ev.button !== 0) return;
            const didStart = started;
            const dropTarget = targetId;
            cleanup();
            if (didStart) {
              suppressTabClickUntil = Date.now() + 250;
              if (dropTarget !== null && dropTarget !== fromId) {
                postIpc("reorder_tab", { from_id: fromId, to_id: dropTarget });
              }
            }
          };

          const onCancel = () => {
            if (started) suppressTabClickUntil = Date.now() + 250;
            cleanup();
          };

          const onKey = (ev) => {
            if (ev.key === "Escape") {
              ev.preventDefault();
              ev.stopPropagation();
              if (started) suppressTabClickUntil = Date.now() + 250;
              cleanup();
            }
          };

          cleanupTabDrag = cleanup;
          window.addEventListener("pointermove", onMove);
          window.addEventListener("pointerup", onUp);
          window.addEventListener("pointercancel", onCancel);
          window.addEventListener("keydown", onKey, true);
        });
      }
      el.addEventListener("keydown", (e) => {
        if (e.target !== el) return;
        if (e.altKey && e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
          if (tabs.length >= 2) {
            const targetIdx = idx + (e.key === "ArrowLeft" ? -1 : 1);
            if (targetIdx >= 0 && targetIdx < tabs.length) {
              e.preventDefault();
              postIpc("reorder_tab", { from_id: id, to_id: tabs[targetIdx].id });
              announce(e.key === "ArrowLeft" ? "Moved tab left." : "Moved tab right.");
            }
          }
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          tabEls[(idx + 1) % tabEls.length]?.focus();
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          tabEls[(idx - 1 + tabEls.length) % tabEls.length]?.focus();
        } else if (e.key === "Home") {
          e.preventDefault();
          tabEls[0]?.focus();
        } else if (e.key === "End") {
          e.preventDefault();
          tabEls[tabEls.length - 1]?.focus();
        } else if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          if (!el.classList.contains("active")) {
            postIpc("switch_tab", {
              id,
              from_scroll_y: currentScrollY(),
              ...editorPayloadFields(),
            });
          }
        } else if (e.key === "Delete" && tabs.length >= 2) {
          e.preventDefault();
          postIpc("close_tab", {
            id,
            ...(id === activeTabId() ? editorPayloadFields() : {}),
          });
        }
      });
    });

    bar.querySelectorAll(".tab-close").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = Number(btn.getAttribute("data-close-id"));
        postIpc("close_tab", {
          id,
          ...(id === activeTabId() ? editorPayloadFields() : {}),
        });
      });
    });

    bar.querySelector("#btn-new-tab")?.addEventListener("click", () => {
      postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() });
    });

    if (prevFocusWasAdd) {
      bar.querySelector("#btn-new-tab")?.focus({ preventScroll: true });
    } else if (prevFocusTabId) {
      const target =
        bar.querySelector(`.tab-item[data-tab-id="${prevFocusTabId}"]`) ||
        bar.querySelector('.tab-item[tabindex="0"]');
      target?.focus({ preventScroll: true });
    }
  }

  function stepZoom(delta) {
    const next = Math.max(50, Math.min(300, (state.config.zoom_percent || 100) + delta));
    updateConfig({ zoom_percent: next });
    announce(`Zoom ${next}%`);
  }

  function resetZoom() {
    updateConfig({ zoom_percent: 100 });
    announce("Zoom 100%");
  }

  function cycleTheme() {
    const order = ["system", "light", "dark"];
    const idx = order.indexOf(state.config.theme || "system");
    const next = order[(idx + 1) % order.length];
    updateConfig({ theme: next });
    const label = next === "light" ? "Light" : next === "dark" ? "Dark" : "System";
    announce(`Theme mode: ${label}`);
  }

  function requestWorkspaceFiles(force = false) {
    if (state.is_empty) return;
    if (!force && (workspaceLoading || workspaceLoaded)) return;
    workspaceLoading = true;
    postIpc("list_workspace_files");
  }

  function toggleSidebarTab(tabName) {
    if (state.is_empty) return;
    const curTab = state.config.sidebar_tab === "files" ? "files" : "outline";
    if (!state.config.toc_open || curTab !== tabName) {
      updateConfig({ toc_open: true, sidebar_tab: tabName });
      if (tabName === "files") {
        requestWorkspaceFiles();
        announce("Workspace files shown");
      } else {
        announce("Outline shown");
      }
    } else {
      updateConfig({ toc_open: false });
      announce(tabName === "files" ? "Workspace files hidden" : "Outline hidden");
    }
  }

  function toggleToc() {
    toggleSidebarTab("outline");
  }

  function toggleFilesSidebar() {
    toggleSidebarTab("files");
  }

  function wireSidebarResizer() {
    const resizer = document.getElementById("sidebar-resizer");
    const sidebar = document.getElementById("toc-sidebar");
    if (!resizer || !sidebar) return;

    const maxAllowedWidth = () =>
      Math.min(520, Math.max(180, window.innerWidth - 260));

    const applyLiveWidth = (w) => {
      const clamped = Math.round(Math.max(180, Math.min(maxAllowedWidth(), w)));
      document.documentElement.style.setProperty("--sidebar-width", `${clamped}px`);
      resizer.setAttribute("aria-valuenow", String(clamped));
      return clamped;
    };

    resizer.addEventListener("mousedown", (e) => {
      if (e.button !== 0 || sidebar.classList.contains("closed")) return;
      e.preventDefault();
      const startX = e.clientX;
      const startWidth = sidebar.getBoundingClientRect().width || state.config.toc_width || 250;
      let latestWidth = Math.round(startWidth);
      resizer.classList.add("dragging");
      document.body.classList.add("sidebar-resizing");

      const onMove = (ev) => {
        latestWidth = applyLiveWidth(startWidth + (ev.clientX - startX));
      };
      const onUp = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        resizer.classList.remove("dragging");
        document.body.classList.remove("sidebar-resizing");
        updateConfig({ toc_width: latestWidth });
        announce(`Sidebar width ${latestWidth}px`);
      };

      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
    });

    resizer.addEventListener("dblclick", () => {
      updateConfig({ toc_width: 250 });
      announce("Sidebar width reset to 250px");
    });

    resizer.addEventListener("keydown", (e) => {
      if (sidebar.classList.contains("closed")) return;
      const cur = state.config.toc_width || 250;
      let next = null;
      if (e.key === "ArrowLeft") next = Math.max(180, cur - 16);
      else if (e.key === "ArrowRight") next = Math.min(maxAllowedWidth(), cur + 16);
      else if (e.key === "Home") next = 180;
      else if (e.key === "End") next = maxAllowedWidth();
      else if (e.key === "Enter") next = 250;
      if (next !== null) {
        e.preventDefault();
        updateConfig({ toc_width: next });
        announce(`Sidebar width ${next}px`);
      }
    });
  }

  function toggleAlwaysOnTop() {
    const next = !state.config.always_on_top;
    updateConfig({ always_on_top: next });
    announce(next ? "Always on top enabled" : "Always on top disabled");
  }

  function wireMenuKeyboard(menuEl, { onClose, onSwitchMenu }) {
    const getItems = () =>
      Array.from(menuEl.querySelectorAll(".menu-item:not([disabled])")).filter(
        (el) => el.getClientRects().length > 0
      );

    menuEl.addEventListener("keydown", (e) => {
      const items = getItems();
      const idx = items.indexOf(document.activeElement);
      if (e.key === "ArrowDown") {
        e.preventDefault();
        if (items.length > 0) items[(idx + 1) % items.length].focus();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        if (items.length > 0) {
          items[idx <= 0 ? items.length - 1 : idx - 1].focus();
        }
      } else if (e.key === "Home") {
        e.preventDefault();
        items[0]?.focus();
      } else if (e.key === "End") {
        e.preventDefault();
        items[items.length - 1]?.focus();
      } else if (e.key === "ArrowRight" && typeof onSwitchMenu === "function") {
        e.preventDefault();
        onSwitchMenu(1);
      } else if (e.key === "ArrowLeft" && typeof onSwitchMenu === "function") {
        e.preventDefault();
        onSwitchMenu(-1);
      } else if (e.key === "Tab") {
        e.preventDefault();
        onClose(true);
      } else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose(true);
      }
    });
  }

  function closePopover(restoreFocus = false) {
    const root = document.getElementById("popover-root");
    if (root) root.innerHTML = "";
    const wasMenu = activePopover && activePopover.kind.startsWith("menu_");
    const returnAnchorId = popoverReturnAnchorId;
    const returnEl = popoverReturnFocus;
    popoverReturnAnchorId = null;
    popoverReturnFocus = null;
    activePopover = null;
    if (wasMenu) renderToolbar();
    if (restoreFocus) {
      const resolved =
        (returnAnchorId && document.getElementById(returnAnchorId)) || returnEl;
      restoreFocusTarget(resolved);
    }
  }

  function togglePopover(kind, anchorId) {
    if (activePopover && activePopover.kind === kind) {
      closePopover(true);
    } else {
      openPopover(kind, anchorId, true);
    }
  }

  function positionPopover(pop, anchorId) {
    const anchor = document.getElementById(anchorId);
    if (!anchor) return;
    const rect = anchor.getBoundingClientRect();
    const popRect = pop.getBoundingClientRect();
    let left = rect.left;
    if (left + popRect.width > window.innerWidth - 10) {
      left = Math.max(10, rect.right - popRect.width);
    }
    pop.style.left = `${left}px`;
    pop.style.top = `${Math.max(40, rect.bottom + 4)}px`;
  }

  function openPopover(kind, anchorId, focusFirst = true) {
    const root = document.getElementById("popover-root");
    if (!root) return;
    popoverReturnAnchorId = anchorId || null;
    popoverReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    activePopover = { kind, anchorId };
    if (kind.startsWith("menu_")) renderToolbar();

    const menuOrder = [
      { kind: "menu_file", anchorId: "btn-menu-file" },
      { kind: "menu_edit", anchorId: "btn-menu-edit" },
      { kind: "menu_view", anchorId: "btn-menu-view" },
    ];
    const switchMenu = (delta) => {
      const curIdx = menuOrder.findIndex((m) => m.kind === kind);
      if (curIdx < 0) return;
      const next = menuOrder[(curIdx + delta + menuOrder.length) % menuOrder.length];
      openPopover(next.kind, next.anchorId, true);
    };

    const pop = document.createElement("div");
    pop.className = "popover";
    pop.setAttribute("role", "menu");
    pop.addEventListener("click", (e) => e.stopPropagation());

    const finalizeMenu = (label) => {
      pop.setAttribute("aria-label", label);
      root.innerHTML = "";
      root.appendChild(pop);
      positionPopover(pop, anchorId);
      wireMenuKeyboard(pop, {
        onClose: (restore) => closePopover(restore),
        onSwitchMenu: switchMenu,
      });
      if (focusFirst) {
        const first = pop.querySelector(".menu-item:not([disabled])");
        first?.focus();
      }
    };

    if (kind === "menu_file") {
      const recents = (state.config.recent_files || [])
        .map((p) => {
          const name = p.split(/[\\/]/).pop() || p;
          return `<button class="menu-item recent-open-btn" type="button" role="menuitem" data-path="${escapeHtml(p)}" title="${escapeHtml(p)}"><span>${escapeHtml(name)}</span></button>`;
        })
        .join("");
      const recentsHeader = recents
        ? `<div class="recent-header-row"><span class="menu-section-title">Recent Files</span><button class="link-btn" id="fm-clear-recent" type="button">Clear</button></div>${recents}`
        : "";
      const tabs = state.tabs || [];
      pop.innerHTML = `
        <button class="menu-item" id="fm-new-doc" type="button" role="menuitem" aria-keyshortcuts="Control+N"><span>New Document</span><span class="menu-shortcut" aria-hidden="true">Ctrl+N</span></button>
        <button class="menu-item" id="fm-open" type="button" role="menuitem" aria-keyshortcuts="Control+O"><span>Open File…</span><span class="menu-shortcut" aria-hidden="true">Ctrl+O</span></button>
        <button class="menu-item" id="fm-new-tab" type="button" role="menuitem" aria-keyshortcuts="Control+T"><span>New Tab</span><span class="menu-shortcut" aria-hidden="true">Ctrl+T</span></button>
        ${!state.is_empty ? `
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="fm-save" type="button" role="menuitem" aria-keyshortcuts="Control+S"><span>Save</span><span class="menu-shortcut" aria-hidden="true">Ctrl+S</span></button>
          <button class="menu-item" id="fm-save-as" type="button" role="menuitem" aria-keyshortcuts="Control+Shift+S"><span>Save As…</span><span class="menu-shortcut" aria-hidden="true">Ctrl+Shift+S</span></button>
        ` : ""}
        ${tabs.length >= 2 ? `<button class="menu-item" id="fm-close-tab" type="button" role="menuitem" aria-keyshortcuts="Control+W"><span>Close Tab</span><span class="menu-shortcut" aria-hidden="true">Ctrl+W</span></button>` : ""}
        ${!state.is_empty ? `<div class="menu-divider" role="separator"></div>
          ${state.file_path ? `<button class="menu-item" id="fm-reveal" type="button" role="menuitem"><span>Reveal in ${fileManagerLabel}</span></button>` : ""}
          <button class="menu-item" id="fm-export-html" type="button" role="menuitem"><span>Export Standalone HTML…</span></button>
          <button class="menu-item" id="fm-print" type="button" role="menuitem" aria-keyshortcuts="Control+P"><span>Print / Save as PDF…</span><span class="menu-shortcut" aria-hidden="true">Ctrl+P</span></button>` : ""}
        ${recentsHeader ? `<div class="menu-divider" role="separator"></div>${recentsHeader}` : ""}
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="fm-prefs" type="button" role="menuitem" aria-keyshortcuts="Control+Comma"><span>Preferences…</span><span class="menu-shortcut" aria-hidden="true">Ctrl+,</span></button>
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="fm-exit" type="button" role="menuitem" aria-keyshortcuts="Alt+F4"><span>Exit</span><span class="menu-shortcut" aria-hidden="true">Alt+F4</span></button>
      `;
      finalizeMenu("File menu");

      pop.querySelector("#fm-new-doc")?.addEventListener("click", () => {
        closePopover();
        openNewUntitledDocument();
      });
      pop.querySelector("#fm-open")?.addEventListener("click", () => {
        closePopover();
        postIpc("open_file_dialog", editorPayloadFields());
      });
      pop.querySelector("#fm-new-tab")?.addEventListener("click", () => {
        closePopover();
        postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() });
      });
      pop.querySelector("#fm-save")?.addEventListener("click", () => {
        closePopover();
        saveCurrentDocument(false);
      });
      pop.querySelector("#fm-save-as")?.addEventListener("click", () => {
        closePopover();
        saveCurrentDocument(true);
      });
      pop.querySelector("#fm-close-tab")?.addEventListener("click", () => {
        closePopover();
        const active = (state.tabs || []).find((t) => t.active);
        if (active) postIpc("close_tab", { id: active.id, ...editorPayloadFields() });
      });
      pop.querySelector("#fm-reveal")?.addEventListener("click", () => {
        closePopover();
        postIpc("reveal_current_file");
      });
      pop.querySelector("#fm-export-html")?.addEventListener("click", () => {
        closePopover();
        postIpc("export_html", editorPayloadFields());
      });
      pop.querySelector("#fm-print")?.addEventListener("click", () => {
        closePopover();
        setTimeout(() => triggerPrint(), 30);
      });
      pop.querySelector("#fm-clear-recent")?.addEventListener("click", () => {
        postIpc("clear_recent_files");
      });
      pop.querySelectorAll(".recent-open-btn").forEach((btn) => {
        btn.addEventListener("click", () => {
          const p = btn.getAttribute("data-path");
          closePopover();
          if (p) postIpc("open_path", { path: p, ...editorPayloadFields() });
        });
      });
      pop.querySelector("#fm-prefs")?.addEventListener("click", () => {
        closePopover(true);
        openPrefsModal();
      });
      pop.querySelector("#fm-exit")?.addEventListener("click", () => {
        closePopover();
        postIpc("close_window", { scroll_y: currentScrollY(), ...editorPayloadFields() });
      });
      return;
    }

    if (kind === "menu_edit") {
      const sel = window.getSelection ? window.getSelection().toString() : "";
      pop.innerHTML = `
        <button class="menu-item" id="em-copy" type="button" role="menuitem" aria-keyshortcuts="Control+C" ${sel ? "" : "disabled"}><span>Copy</span><span class="menu-shortcut" aria-hidden="true">Ctrl+C</span></button>
        ${!state.is_empty ? `
          <button class="menu-item" id="em-copy-md" type="button" role="menuitem"><span>Copy Raw Markdown</span></button>
          <button class="menu-item" id="em-copy-html" type="button" role="menuitem"><span>Copy as HTML</span></button>
          ${state.file_path ? `<button class="menu-item" id="em-copy-path" type="button" role="menuitem"><span>Copy File Path</span></button>` : ""}
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="em-find" type="button" role="menuitem" aria-keyshortcuts="Control+F"><span>Find in Page…</span><span class="menu-shortcut" aria-hidden="true">Ctrl+F</span></button>
        ` : ""}
      `;
      finalizeMenu("Edit menu");

      pop.querySelector("#em-copy")?.addEventListener("click", () => {
        if (sel) copyText(sel);
        closePopover();
      });
      pop.querySelector("#em-copy-md")?.addEventListener("click", () => {
        copyText(state.raw_markdown || "");
        closePopover();
      });
      pop.querySelector("#em-copy-html")?.addEventListener("click", () => {
        copyDocumentHtml();
        closePopover();
      });
      pop.querySelector("#em-copy-path")?.addEventListener("click", () => {
        if (state.file_path) copyText(state.file_path);
        closePopover();
      });
      pop.querySelector("#em-find")?.addEventListener("click", () => {
        closePopover(true);
        openFindBar();
      });
      return;
    }

    if (kind === "menu_view") {
      const cfg = state.config;
      const zoomPercent = safeInt(cfg.zoom_percent, 100);
      const curSbTab = cfg.sidebar_tab === "files" ? "files" : "outline";
      const outlineOn = cfg.toc_open && curSbTab === "outline";
      const filesOn = cfg.toc_open && curSbTab === "files";
      const modeLabel =
        cfg.theme === "light" ? "Light" : cfg.theme === "dark" ? "Dark" : "System";
      pop.innerHTML = `
        <button class="menu-item" id="vm-palette" type="button" role="menuitem" aria-keyshortcuts="Control+K">
          <span>Command Palette…</span>
          <span class="menu-shortcut" aria-hidden="true">Ctrl+K</span>
        </button>
        <div class="menu-divider" role="separator"></div>
        ${!state.is_empty ? `
          <button class="menu-item" id="vm-mode-read" type="button" role="menuitemradio" aria-checked="${viewMode === "read" ? "true" : "false"}" aria-keyshortcuts="Control+E">
            <span>Read Mode</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "read" ? "Active ✓" : "Ctrl+E"}</span>
          </button>
          <button class="menu-item" id="vm-mode-split" type="button" role="menuitemradio" aria-checked="${viewMode === "split" ? "true" : "false"}" aria-keyshortcuts="Control+E">
            <span>Split Mode (Editor + Preview)</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "split" ? "Active ✓" : "Ctrl+E"}</span>
          </button>
          <button class="menu-item" id="vm-mode-edit" type="button" role="menuitemradio" aria-checked="${viewMode === "edit" ? "true" : "false"}" aria-keyshortcuts="Control+E">
            <span>Edit Mode</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "edit" ? "Active ✓" : "Ctrl+E"}</span>
          </button>
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="vm-source" type="button" role="menuitemcheckbox" aria-checked="${sourceMode ? "true" : "false"}" aria-keyshortcuts="Control+U">
            <span>${sourceMode ? "View Rendered ✓" : "View Source"}</span>
            <span class="menu-shortcut" aria-hidden="true">Ctrl+U</span>
          </button>
          <button class="menu-item" id="vm-toc" type="button" role="menuitemcheckbox" aria-checked="${outlineOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+O">
            <span>Outline / TOC</span>
            <span class="menu-shortcut" aria-hidden="true">${outlineOn ? "On ✓" : "Ctrl+Shift+O"}</span>
          </button>
          <button class="menu-item" id="vm-files" type="button" role="menuitemcheckbox" aria-checked="${filesOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+E">
            <span>Workspace Files</span>
            <span class="menu-shortcut" aria-hidden="true">${filesOn ? "On ✓" : "Ctrl+Shift+E"}</span>
          </button>
          <div class="menu-divider" role="separator"></div>
        ` : ""}
        <button class="menu-item" id="vm-zoom-in" type="button" role="menuitem" aria-keyshortcuts="Control+Equal"><span>Zoom In</span><span class="menu-shortcut" aria-hidden="true">Ctrl+=</span></button>
        <button class="menu-item" id="vm-zoom-out" type="button" role="menuitem" aria-keyshortcuts="Control+Minus"><span>Zoom Out</span><span class="menu-shortcut" aria-hidden="true">Ctrl+-</span></button>
        <button class="menu-item" id="vm-zoom-reset" type="button" role="menuitem" aria-keyshortcuts="Control+0"><span>Reset Zoom (${zoomPercent}%)</span><span class="menu-shortcut" aria-hidden="true">Ctrl+0</span></button>
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="vm-theme" type="button" role="menuitem" aria-keyshortcuts="Control+Shift+T">
          <span>Cycle Theme Mode</span>
          <span class="menu-shortcut" aria-hidden="true">${modeLabel} · Ctrl+Shift+T</span>
        </button>
        <button class="menu-item" id="vm-pin" type="button" role="menuitemcheckbox" aria-checked="${cfg.always_on_top ? "true" : "false"}" aria-keyshortcuts="Control+Shift+P">
          <span>Always on Top</span>
          <span class="menu-shortcut" aria-hidden="true">${cfg.always_on_top ? "On ✓" : "Ctrl+Shift+P"}</span>
        </button>
        <button class="menu-item" id="vm-fullscreen" type="button" role="menuitem" aria-keyshortcuts="F11"><span>Toggle Fullscreen</span><span class="menu-shortcut" aria-hidden="true">F11</span></button>
        <button class="menu-item" id="vm-toolbar" type="button" role="menuitem" aria-keyshortcuts="Control+B"><span>Hide Toolbar</span><span class="menu-shortcut" aria-hidden="true">Ctrl+B</span></button>
      `;
      finalizeMenu("View menu");

      pop.querySelector("#vm-palette")?.addEventListener("click", () => {
        closePopover(true);
        openCommandPalette();
      });
      pop.querySelector("#vm-mode-read")?.addEventListener("click", () => {
        closePopover();
        setViewMode("read");
      });
      pop.querySelector("#vm-mode-split")?.addEventListener("click", () => {
        closePopover();
        setViewMode("split");
      });
      pop.querySelector("#vm-mode-edit")?.addEventListener("click", () => {
        closePopover();
        setViewMode("edit");
      });
      pop.querySelector("#vm-source")?.addEventListener("click", () => {
        closePopover();
        toggleSourceView();
      });
      pop.querySelector("#vm-toc")?.addEventListener("click", () => {
        closePopover();
        toggleToc();
      });
      pop.querySelector("#vm-files")?.addEventListener("click", () => {
        closePopover();
        toggleFilesSidebar();
      });
      pop.querySelector("#vm-zoom-in")?.addEventListener("click", () => stepZoom(10));
      pop.querySelector("#vm-zoom-out")?.addEventListener("click", () => stepZoom(-10));
      pop.querySelector("#vm-zoom-reset")?.addEventListener("click", () => resetZoom());
      pop.querySelector("#vm-theme")?.addEventListener("click", () => {
        cycleTheme();
        openPopover("menu_view", anchorId, true);
      });
      pop.querySelector("#vm-pin")?.addEventListener("click", () => {
        toggleAlwaysOnTop();
        openPopover("menu_view", anchorId, true);
      });
      pop.querySelector("#vm-fullscreen")?.addEventListener("click", () => {
        closePopover();
        postIpc("toggle_fullscreen");
      });
      pop.querySelector("#vm-toolbar")?.addEventListener("click", () => {
        closePopover();
        updateConfig({ toolbar_visible: !state.config.toolbar_visible });
        announce(state.config.toolbar_visible ? "Toolbar shown" : "Toolbar hidden");
      });
      return;
    }
  }

  function flattenWorkspaceFiles(nodes, out = []) {
    if (!Array.isArray(nodes)) return out;
    nodes.forEach((n) => {
      if (n.kind === "file") {
        out.push(n);
      } else if (n.kind === "dir" && Array.isArray(n.children)) {
        flattenWorkspaceFiles(n.children, out);
      }
    });
    return out;
  }

  function renderOutlineInto(panel) {
    const items = state.toc || [];
    if (items.length === 0) {
      panel.innerHTML = `<div class="toc-empty">No headings</div>`;
      return;
    }

    const rootUl = document.createElement("ul");
    rootUl.className = "toc-list";
    const baseLevel = Math.min(...items.map((h) => Math.max(1, Math.min(4, Number(h.level) || 1))));
    const stack = [{ level: baseLevel, ul: rootUl }];

    items.forEach((h) => {
      const level = Math.max(1, Math.min(4, Number(h.level) || 1));
      while (stack.length > 1 && level < stack[stack.length - 1].level) {
        stack.pop();
      }
      if (level > stack[stack.length - 1].level) {
        const parentUl = stack[stack.length - 1].ul;
        let hostLi = parentUl.lastElementChild;
        if (!hostLi) {
          hostLi = document.createElement("li");
          parentUl.appendChild(hostLi);
        }
        const nestedUl = document.createElement("ul");
        nestedUl.className = "toc-list";
        hostLi.appendChild(nestedUl);
        stack.push({ level, ul: nestedUl });
      }
      const li = document.createElement("li");
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `toc-item toc-level-${level}`;
      btn.setAttribute("data-id", h.id);
      btn.title = h.text;
      btn.textContent = h.text;
      li.appendChild(btn);
      stack[stack.length - 1].ul.appendChild(li);
    });

    panel.innerHTML = "";
    panel.appendChild(rootUl);

    const tocButtons = Array.from(panel.querySelectorAll(".toc-item"));
    tocButtons.forEach((btn, idx) => {
      btn.addEventListener("click", () => {
        const id = btn.getAttribute("data-id");
        if (!id) return;
        if (sourceMode) toggleSourceView(false);
        postIpc("push_anchor", { fragment: id, from_scroll_y: currentScrollY() });
        scrollToAnchor(id, true, true);
      });
      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          tocButtons[(idx + 1) % tocButtons.length]?.focus();
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          tocButtons[(idx - 1 + tocButtons.length) % tocButtons.length]?.focus();
        } else if (e.key === "Home") {
          e.preventDefault();
          tocButtons[0]?.focus();
        } else if (e.key === "End") {
          e.preventDefault();
          tocButtons[tocButtons.length - 1]?.focus();
        }
      });
    });
    updateTocScrollSpy();
  }

  function renderWorkspaceTreeList(container) {
    if (!container) return;
    if (workspaceLoading && !workspaceLoaded) {
      container.innerHTML = `<div class="ws-empty">Scanning workspace…</div>`;
      return;
    }
    if (!workspaceTree || !Array.isArray(workspaceTree.nodes) || workspaceTree.nodes.length === 0) {
      container.innerHTML = `<div class="ws-empty">No Markdown files found in this folder.</div>`;
      return;
    }

    const curPathLower = (state.file_path || "").toLowerCase();
    const filter = wsFilterQuery.trim().toLowerCase();

    if (filter) {
      const allFiles = flattenWorkspaceFiles(workspaceTree.nodes);
      const matches = allFiles.filter(
        (f) => f.rel_path.toLowerCase().includes(filter) || f.name.toLowerCase().includes(filter)
      );
      if (matches.length === 0) {
        container.innerHTML = `<div class="ws-empty">No matching Markdown files.</div>`;
        return;
      }
      const ul = document.createElement("ul");
      ul.className = "ws-tree";
      ul.setAttribute("role", "tree");
      ul.setAttribute("aria-label", "Filtered workspace files");
      matches.forEach((f) => {
        const isCurrent = f.path.toLowerCase() === curPathLower;
        const slashIdx = f.rel_path.lastIndexOf("/");
        const dirLabel = slashIdx >= 0 ? f.rel_path.slice(0, slashIdx) : "";
        const li = document.createElement("li");
        li.setAttribute("role", "none");
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = `ws-item ws-file ${isCurrent ? "active" : ""}`;
        btn.setAttribute("role", "treeitem");
        btn.setAttribute("data-ws-path", f.path);
        if (isCurrent) btn.setAttribute("aria-current", "page");
        btn.title = f.rel_path;
        btn.innerHTML = `<span class="ws-item-label">${escapeHtml(f.name)}</span>${dirLabel ? `<span class="ws-item-sub">${escapeHtml(dirLabel)}</span>` : ""}`;
        li.appendChild(btn);
        ul.appendChild(li);
      });
      container.innerHTML = "";
      container.appendChild(ul);
    } else {
      const buildBranch = (nodes, depth) => {
        const ul = document.createElement("ul");
        ul.className = "ws-tree";
        ul.setAttribute("role", depth === 0 ? "tree" : "group");
        if (depth === 0) ul.setAttribute("aria-label", "Workspace Markdown files");

        nodes.forEach((node) => {
          const li = document.createElement("li");
          li.setAttribute("role", "none");
          if (node.kind === "dir") {
            const expanded = wsExpandedDirs.has(node.rel_path);
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "ws-item ws-dir";
            btn.setAttribute("role", "treeitem");
            btn.setAttribute("aria-expanded", expanded ? "true" : "false");
            btn.setAttribute("data-ws-dir", node.rel_path);
            btn.style.paddingLeft = `${8 + depth * 14}px`;
            btn.title = node.rel_path;
            btn.innerHTML = `<span class="ws-chevron" aria-hidden="true">${expanded ? "▾" : "▸"}</span><span class="ws-item-label">${escapeHtml(node.name)}</span>`;
            li.appendChild(btn);
            if (expanded && Array.isArray(node.children) && node.children.length > 0) {
              li.appendChild(buildBranch(node.children, depth + 1));
            }
          } else {
            const isCurrent = node.path.toLowerCase() === curPathLower;
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = `ws-item ws-file ${isCurrent ? "active" : ""}`;
            btn.setAttribute("role", "treeitem");
            btn.setAttribute("data-ws-path", node.path);
            btn.style.paddingLeft = `${25 + depth * 14}px`;
            if (isCurrent) btn.setAttribute("aria-current", "page");
            btn.title = node.rel_path;
            btn.innerHTML = `<span class="ws-item-label">${escapeHtml(node.name)}</span>`;
            li.appendChild(btn);
          }
          ul.appendChild(li);
        });
        return ul;
      };

      container.innerHTML = "";
      container.appendChild(buildBranch(workspaceTree.nodes, 0));
      if (workspaceTree.truncated) {
        const note = document.createElement("div");
        note.className = "ws-truncated";
        note.textContent = `Showing first ${workspaceTree.total_files} Markdown files.`;
        container.appendChild(note);
      }
    }

    const treeItems = Array.from(container.querySelectorAll(".ws-item"));
    treeItems.forEach((btn, idx) => {
      const dirRel = btn.getAttribute("data-ws-dir");
      const filePath = btn.getAttribute("data-ws-path");
      if (dirRel) {
        btn.addEventListener("click", () => {
          if (wsExpandedDirs.has(dirRel)) wsExpandedDirs.delete(dirRel);
          else wsExpandedDirs.add(dirRel);
          renderWorkspaceTreeList(container);
          container.querySelector(`.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`)?.focus();
        });
      } else if (filePath) {
        btn.addEventListener("click", (e) => {
          if (e.ctrlKey || e.metaKey) {
            const bg = state.config.open_middle_click_in_background !== false;
            postIpc("open_path_new_tab", {
              path: filePath,
              background: bg,
              from_scroll_y: currentScrollY(),
              ...(bg ? {} : editorPayloadFields()),
            });
          } else {
            postIpc("open_path", { path: filePath, ...editorPayloadFields() });
          }
        });
        btn.addEventListener("auxclick", (e) => {
          if (e.button === 1) {
            e.preventDefault();
            const bg = state.config.open_middle_click_in_background !== false;
            postIpc("open_path_new_tab", {
              path: filePath,
              background: bg,
              from_scroll_y: currentScrollY(),
              ...(bg ? {} : editorPayloadFields()),
            });
          }
        });
      }

      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          treeItems[(idx + 1) % treeItems.length]?.focus();
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          treeItems[(idx - 1 + treeItems.length) % treeItems.length]?.focus();
        } else if (e.key === "Home") {
          e.preventDefault();
          treeItems[0]?.focus();
        } else if (e.key === "End") {
          e.preventDefault();
          treeItems[treeItems.length - 1]?.focus();
        } else if (e.key === "ArrowRight" && dirRel) {
          e.preventDefault();
          if (!wsExpandedDirs.has(dirRel)) {
            wsExpandedDirs.add(dirRel);
            renderWorkspaceTreeList(container);
            container.querySelector(`.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`)?.focus();
          } else {
            treeItems[idx + 1]?.focus();
          }
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          if (dirRel && wsExpandedDirs.has(dirRel)) {
            wsExpandedDirs.delete(dirRel);
            renderWorkspaceTreeList(container);
            container.querySelector(`.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`)?.focus();
          } else {
            const parentGroup = btn.closest('ul[role="group"]');
            const parentDirBtn = parentGroup?.previousElementSibling;
            if (parentDirBtn && parentDirBtn.classList.contains("ws-dir")) {
              parentDirBtn.focus();
            }
          }
        }
      });
    });
  }

  function renderFilesInto(panel) {
    if (!workspaceLoaded && !workspaceLoading) {
      requestWorkspaceFiles();
    }
    const rootName = workspaceTree?.root_name || "Workspace";
    const badgeHtml = workspaceTree?.is_git_root ? `<span class="ws-badge">git</span>` : "";
    panel.innerHTML = `
      <div class="ws-header">
        <span class="ws-root-name" id="ws-root-name" title="${escapeHtml(workspaceTree?.root_path || "")}">
          <span>${escapeHtml(rootName)}</span>${badgeHtml}
        </span>
        <button class="tb-btn" id="ws-refresh" type="button" title="Refresh Workspace Files" aria-label="Refresh workspace files">${ICONS.reload}</button>
      </div>
      <div class="ws-filter-wrap">
        <input class="ws-filter-input" id="ws-filter" type="search" placeholder="Filter files…" aria-label="Filter workspace files" value="${escapeHtml(wsFilterQuery)}">
      </div>
      <div id="ws-tree-container"></div>
    `;

    panel.querySelector("#ws-refresh")?.addEventListener("click", () => {
      workspaceLoaded = false;
      requestWorkspaceFiles(true);
      renderWorkspaceTreeList(panel.querySelector("#ws-tree-container"));
    });
    const filterInput = panel.querySelector("#ws-filter");
    filterInput?.addEventListener("input", () => {
      wsFilterQuery = filterInput.value;
      renderWorkspaceTreeList(panel.querySelector("#ws-tree-container"));
    });

    renderWorkspaceTreeList(panel.querySelector("#ws-tree-container"));
  }

  function renderToc() {
    const sidebar = document.getElementById("toc-sidebar");
    if (!sidebar) return;
    const activeFocusId =
      document.activeElement instanceof HTMLElement && sidebar.contains(document.activeElement)
        ? document.activeElement.id
        : null;
    const tab = state.config.sidebar_tab === "files" ? "files" : "outline";

    sidebar.innerHTML = `
      <div class="sidebar-tabs" role="tablist" aria-label="Sidebar views">
        <button class="sidebar-tab-btn ${tab === "outline" ? "active" : ""}" id="sb-tab-outline" type="button" role="tab" aria-selected="${tab === "outline" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "outline" ? "0" : "-1"}">Outline</button>
        <button class="sidebar-tab-btn ${tab === "files" ? "active" : ""}" id="sb-tab-files" type="button" role="tab" aria-selected="${tab === "files" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "files" ? "0" : "-1"}">Files</button>
      </div>
      <div class="sidebar-panel" id="sidebar-panel" role="tabpanel" aria-labelledby="${tab === "outline" ? "sb-tab-outline" : "sb-tab-files"}"></div>
    `;

    const tabBtns = [
      sidebar.querySelector("#sb-tab-outline"),
      sidebar.querySelector("#sb-tab-files"),
    ];
    tabBtns.forEach((btn, idx) => {
      if (!btn) return;
      const targetTab = btn.id === "sb-tab-files" ? "files" : "outline";
      btn.addEventListener("click", () => {
        if ((state.config.sidebar_tab || "outline") !== targetTab) {
          updateConfig({ sidebar_tab: targetTab });
          if (targetTab === "files") requestWorkspaceFiles();
        }
      });
      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
          e.preventDefault();
          const other = tabBtns[(idx + 1) % 2];
          if (!other) return;
          const nextTab = other.id === "sb-tab-files" ? "files" : "outline";
          updateConfig({ sidebar_tab: nextTab });
          if (nextTab === "files") requestWorkspaceFiles();
          document.getElementById(other.id)?.focus({ preventScroll: true });
        }
      });
    });

    const panel = sidebar.querySelector("#sidebar-panel");
    if (panel) {
      if (tab === "files") {
        renderFilesInto(panel);
      } else {
        renderOutlineInto(panel);
      }
    }

    if (activeFocusId === "sb-tab-outline" || activeFocusId === "sb-tab-files") {
      sidebar.querySelector(`#${activeFocusId}`)?.focus({ preventScroll: true });
    }
  }

  function formatReadingStats() {
    const words = state.word_count || 0;
    const mins = state.reading_minutes || 0;
    const wordLabel = `${words.toLocaleString()} ${words === 1 ? "word" : "words"}`;
    const minLabel = mins > 0 ? `${mins} min read` : "< 1 min read";
    return `${wordLabel} · ${minLabel}`;
  }

  function renderDocStats() {
    const el = document.getElementById("doc-stats");
    if (!el) return;
    if (state.is_empty) {
      el.classList.add("hidden");
      return;
    }
    el.classList.remove("hidden");
    el.innerHTML = `<span class="doc-stats-file" title="${escapeHtml(state.file_path || state.file_name)}">${escapeHtml(state.file_name)}</span><span class="doc-stats-reading">${escapeHtml(formatReadingStats())}</span>`;
  }

  let spyPending = false;
  function updateTocScrollSpy() {
    if (sourceMode || state.is_empty) return;
    const sidebar = document.getElementById("toc-sidebar");
    const pane = document.getElementById("reader-pane");
    if (!sidebar || sidebar.classList.contains("closed") || !pane) return;
    const items = state.toc || [];
    if (items.length === 0) return;

    const threshold = pane.getBoundingClientRect().top + 96;
    let activeId = items[0].id;
    for (const item of items) {
      const target = findAnchorTarget(item.id);
      if (!target) continue;
      if (target.getBoundingClientRect().top <= threshold) {
        activeId = item.id;
      } else {
        break;
      }
    }

    const scrollHost = sidebar.querySelector("#sidebar-panel") || sidebar;
    sidebar.querySelectorAll(".toc-item").forEach((btn) => {
      const isMatch = btn.getAttribute("data-id") === activeId;
      btn.classList.toggle("active", isMatch);
      if (isMatch) {
        btn.setAttribute("aria-current", "location");
        const sRect = scrollHost.getBoundingClientRect();
        const bRect = btn.getBoundingClientRect();
        if (bRect.top < sRect.top + 8) {
          scrollHost.scrollTop = Math.max(0, scrollHost.scrollTop + (bRect.top - sRect.top) - 8);
        } else if (bRect.bottom > sRect.bottom - 8) {
          scrollHost.scrollTop += (bRect.bottom - sRect.bottom) + 8;
        }
      } else {
        btn.removeAttribute("aria-current");
      }
    });
  }

  function wireTocScrollSpy() {
    const pane = document.getElementById("reader-pane");
    if (!pane) return;
    pane.addEventListener(
      "scroll",
      () => {
        if (spyPending) return;
        spyPending = true;
        requestAnimationFrame(() => {
          spyPending = false;
          updateTocScrollSpy();
        });
      },
      { passive: true }
    );
  }

  function renderFrontmatter() {
    const fmBar = document.getElementById("frontmatter-bar");
    if (!fmBar) return;
    const items = state.frontmatter || [];
    if (items.length === 0) {
      fmBar.classList.add("hidden");
      fmBar.innerHTML = "";
      return;
    }
    fmBar.classList.remove("hidden");
    const extraRows = [];
    if (state.file_name) {
      extraRows.push({ key: "File", value: state.file_name });
    }
    if (state.file_path) {
      extraRows.push({ key: "Path", value: state.file_path });
    }
    const allRows = [...extraRows, ...items];
    const rows = allRows
      .map(
        (entry) =>
          `<tr><th>${escapeHtml(entry.key)}</th><td>${escapeHtml(entry.value)}</td></tr>`
      )
      .join("");
    fmBar.innerHTML = `<details><summary>Metadata (${items.length} ${items.length === 1 ? "field" : "fields"})</summary><table class="fm-table">${rows}</table></details>`;
  }

  function copyText(text, btn, label = "Copied to clipboard") {
    const done = () => {
      announce(label);
      if (!btn) return;
      const orig = btn.textContent;
      btn.textContent = "Copied!";
      setTimeout(() => {
        btn.textContent = orig;
      }, 1200);
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done).catch(() => fallbackCopy(text, done));
    } else {
      fallbackCopy(text, done);
    }
  }

  function fallbackCopy(text, cb) {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try {
      document.execCommand("copy");
      if (cb) cb();
    } finally {
      ta.remove();
    }
  }

  function copyDocumentHtml() {
    const docEl = document.getElementById("doc-content");
    if (!docEl) return;
    const clone = docEl.cloneNode(true);
    clone.querySelectorAll(".code-copy-btn").forEach((b) => {
      b.remove();
    });
    clone.querySelectorAll("mark.find-match").forEach((mark) => {
      const parent = mark.parentNode;
      if (parent) {
        parent.replaceChild(document.createTextNode(mark.textContent || ""), mark);
        parent.normalize();
      }
    });
    copyText(clone.innerHTML);
  }

  function enhanceHeadingAnchors() {
    const root = document.getElementById("doc-content");
    if (!root) return;
    root.querySelectorAll("h1 a.anchor, h2 a.anchor, h3 a.anchor, h4 a.anchor, h5 a.anchor, h6 a.anchor").forEach((a) => {
      if (!a.textContent || !a.textContent.trim()) {
        a.textContent = "#";
      }
      a.setAttribute("aria-label", "Copy link to section");
      a.setAttribute("title", "Copy section anchor");
    });
  }

  function enhanceCodeBlocks() {
    const root = document.getElementById("doc-content");
    if (!root) return;
    root.querySelectorAll("pre").forEach((pre) => {
      if (pre.classList.contains("mermaid")) return;
      if (pre.querySelector(".code-copy-btn")) return;
      const codeEl = pre.querySelector("code");
      if (!codeEl) return;
      const btn = document.createElement("button");
      btn.className = "code-copy-btn";
      btn.type = "button";
      btn.textContent = "Copy";
      btn.setAttribute("aria-label", "Copy code block");
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        copyText(codeEl.textContent || "", btn, "Code copied to clipboard");
      });
      pre.appendChild(btn);
    });
  }

  function renderMath() {
    if (!window.katex) return;
    const root = document.getElementById("doc-content");
    if (!root) return;
    root.querySelectorAll("[data-math-style]").forEach((el) => {
      if (el.dataset.katexDone === "1") return;
      const tex = el.textContent || "";
      const displayMode = el.getAttribute("data-math-style") === "display";
      try {
        window.katex.render(tex, el, { displayMode, throwOnError: false });
        el.dataset.katexDone = "1";
      } catch (_) {}
    });
  }

  function serializeMermaidSvg(svgEl) {
    if (!svgEl) return "";
    const clone = svgEl.cloneNode(true);
    clone.setAttribute("xmlns", "http://www.w3.org/2000/svg");
    clone.setAttribute("xmlns:xlink", "http://www.w3.org/1999/xlink");
    const rect = svgEl.getBoundingClientRect();
    const vb = svgEl.viewBox?.baseVal;
    const width = Math.max(1, Math.ceil((vb && vb.width > 0 ? vb.width : rect.width) || 600));
    const height = Math.max(1, Math.ceil((vb && vb.height > 0 ? vb.height : rect.height) || 400));
    clone.setAttribute("width", String(width));
    clone.setAttribute("height", String(height));
    clone.style.maxWidth = "";
    const serializer = new XMLSerializer();
    return `<?xml version="1.0" encoding="UTF-8"?>\n${serializer.serializeToString(clone)}`;
  }

  function exportMermaidSvg(svgEl, baseName) {
    const svgText = serializeMermaidSvg(svgEl);
    if (!svgText) return;
    postIpc("save_exported_file", {
      kind: "svg",
      default_name: `${baseName}.svg`,
      utf8: svgText,
    });
  }

  function exportMermaidPng(svgEl, baseName) {
    const svgText = serializeMermaidSvg(svgEl);
    if (!svgText) return;
    const rect = svgEl.getBoundingClientRect();
    const vb = svgEl.viewBox?.baseVal;
    const width = Math.max(1, Math.ceil((vb && vb.width > 0 ? vb.width : rect.width) || 600));
    const height = Math.max(1, Math.ceil((vb && vb.height > 0 ? vb.height : rect.height) || 400));
    const scale = 2;
    const bytes = new TextEncoder().encode(svgText);
    let bin = "";
    for (let i = 0; i < bytes.length; i++) {
      bin += String.fromCharCode(bytes[i]);
    }
    const svgDataUrl = `data:image/svg+xml;base64,${btoa(bin)}`;
    const img = new Image();
    img.onload = () => {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = Math.min(8192, width * scale);
        canvas.height = Math.min(8192, height * scale);
        const ctx = canvas.getContext("2d");
        if (!ctx) return;
        const bg = getComputedStyle(document.body).backgroundColor || "#ffffff";
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        const dataUrl = canvas.toDataURL("image/png");
        const prefix = "data:image/png;base64,";
        if (!dataUrl.startsWith(prefix)) return;
        postIpc("save_exported_file", {
          kind: "png",
          default_name: `${baseName}.png`,
          base64: dataUrl.slice(prefix.length),
        });
      } catch (_) {
        announce("PNG export failed for this diagram; try Save SVG instead.");
      }
    };
    img.onerror = () => {
      announce("PNG export failed for this diagram; try Save SVG instead.");
    };
    img.src = svgDataUrl;
  }

  function renderMermaid(themeOverride) {
    if (!window.mermaid) return Promise.resolve();
    const root = document.getElementById("doc-content");
    if (!root) return Promise.resolve();
    const blocks = Array.from(root.querySelectorAll("pre.mermaid"));
    if (blocks.length === 0) return Promise.resolve();

    const theme = themeOverride || (effectiveTheme() === "dark" ? "dark" : "default");
    window.mermaid.initialize({
      startOnLoad: false,
      theme,
      securityLevel: "strict",
      htmlLabels: false,
      flowchart: { htmlLabels: false },
    });

    blocks.forEach((el, idx) => {
      el.dataset.mermaidIndex = String(idx + 1);
      if (!el.dataset.mermaidSource) {
        el.dataset.mermaidSource = el.textContent || "";
      } else {
        el.removeAttribute("data-processed");
        el.textContent = el.dataset.mermaidSource;
      }
    });

    try {
      return Promise.resolve(window.mermaid.run({ nodes: blocks }))
        .then(() => {
          blocks.forEach((el, idx) => {
            const svg = el.querySelector("svg");
            if (svg) {
              el.setAttribute("tabindex", "0");
              el.setAttribute("role", "button");
              el.setAttribute("aria-label", "Mermaid diagram, open zoomed view");
              svg.setAttribute("aria-hidden", "true");
              const baseName = exportBaseName(`diagram-${idx + 1}`);
              const actions = document.createElement("div");
              actions.className = "mermaid-actions";
              const btnSvg = document.createElement("button");
              btnSvg.type = "button";
              btnSvg.className = "mermaid-action-btn";
              btnSvg.textContent = "Save SVG";
              btnSvg.title = "Save diagram as SVG";
              btnSvg.addEventListener("click", (e) => {
                e.stopPropagation();
                exportMermaidSvg(svg, baseName);
              });
              const btnPng = document.createElement("button");
              btnPng.type = "button";
              btnPng.className = "mermaid-action-btn";
              btnPng.textContent = "Save PNG";
              btnPng.title = "Save diagram as PNG";
              btnPng.addEventListener("click", (e) => {
                e.stopPropagation();
                exportMermaidPng(svg, baseName);
              });
              actions.appendChild(btnSvg);
              actions.appendChild(btnPng);
              el.appendChild(actions);
            }
          });
        })
        .catch(() => {});
    } catch (_) {
      return Promise.resolve();
    }
  }

  function renderSourceView() {
    const view = document.getElementById("source-view");
    if (!view) return;
    const raw = state.raw_markdown || "";
    const lines = raw.split(/\r?\n/);
    const wrap = state.config.source_wrap !== false;

    const rowsHtml = lines
      .map(
        (line, i) =>
          `<tr><td class="src-ln" aria-hidden="true">${i + 1}</td><td class="src-txt">${escapeHtml(line) || " "}</td></tr>`
      )
      .join("");

    view.innerHTML = `
      <div class="source-header">
        <span>${escapeHtml(state.file_name)} — ${lines.length} lines</span>
        <div class="source-actions">
          <button class="tb-btn ${wrap ? "active" : ""}" id="src-wrap-btn" type="button" aria-pressed="${wrap ? "true" : "false"}">Word Wrap</button>
          <button class="tb-btn" id="src-copy-btn" type="button">Copy Raw Markdown</button>
        </div>
      </div>
      <table class="source-table ${wrap ? "" : "nowrap"}" id="source-table">
        <tbody>${rowsHtml}</tbody>
      </table>
    `;

    view.querySelector("#src-wrap-btn")?.addEventListener("click", () => {
      const nextWrap = !(state.config.source_wrap !== false);
      updateConfig({ source_wrap: nextWrap });
      const tbl = document.getElementById("source-table");
      const btn = document.getElementById("src-wrap-btn");
      if (tbl) tbl.classList.toggle("nowrap", !nextWrap);
      if (btn) {
        btn.classList.toggle("active", nextWrap);
        btn.setAttribute("aria-pressed", nextWrap ? "true" : "false");
      }
      announce(nextWrap ? "Source word wrap enabled" : "Source word wrap disabled");
    });
    view.querySelector("#src-copy-btn")?.addEventListener("click", (e) => {
      copyText(raw, e.currentTarget, "Raw Markdown copied to clipboard");
    });
  }

  function toggleSourceView(force) {
    if (state.is_empty) return;
    const next = typeof force === "boolean" ? force : !sourceMode;
    if (next && viewMode !== "read") {
      setViewMode("read", { skipFocus: true, silent: true });
    }
    if (next === sourceMode) return;

    const pane = document.getElementById("reader-pane");
    const maxScroll = pane ? Math.max(1, pane.scrollHeight - pane.clientHeight) : 1;
    const ratio = pane ? pane.scrollTop / maxScroll : 0;

    clearFindMarks();
    sourceMode = next;

    const docWrap = document.getElementById("doc-wrapper");
    const srcView = document.getElementById("source-view");
    if (docWrap) docWrap.classList.toggle("hidden", sourceMode);
    if (srcView) srcView.classList.toggle("hidden", !sourceMode);

    if (sourceMode) {
      renderSourceView();
    }
    renderToolbar();
    announce(sourceMode ? "Source view" : "Rendered view");

    if (pane) {
      requestAnimationFrame(() => {
        const newMax = Math.max(0, pane.scrollHeight - pane.clientHeight);
        pane.scrollTop = ratio * newMax;
      });
    }

    const findBar = document.getElementById("find-bar");
    if (findBar && !findBar.classList.contains("hidden")) {
      runFind(document.getElementById("find-input")?.value || "");
    }
  }

  function findAnchorTarget(id) {
    if (!id) return null;
    const content = document.getElementById("doc-content");
    if (!content) return null;
    const prefixed = document.getElementById(`user-content-${id}`);
    if (prefixed && content.contains(prefixed)) return prefixed;
    const raw = document.getElementById(id);
    if (raw && content.contains(raw)) return raw;
    return null;
  }

  function scrollToAnchor(id, smooth = true, moveFocus = false) {
    if (!id) return;
    const decoded = (() => {
      try {
        return decodeURIComponent(id);
      } catch (_) {
        return id;
      }
    })();
    const el = findAnchorTarget(decoded);
    const pane = document.getElementById("reader-pane");
    if (el && pane) {
      document.documentElement.scrollTop = 0;
      document.body.scrollTop = 0;
      const paneRect = pane.getBoundingClientRect();
      const elRect = el.getBoundingClientRect();
      const targetTop = Math.max(0, pane.scrollTop + (elRect.top - paneRect.top) - 16);
      const useSmooth = smooth && !prefersReducedMotion();
      pane.scrollTo({ top: targetTop, behavior: useSmooth ? "smooth" : "auto" });
      if (moveFocus) {
        const focusTarget =
          el.classList.contains("anchor") && el.parentElement ? el.parentElement : el;
        if (!focusTarget.hasAttribute("tabindex")) {
          focusTarget.setAttribute("tabindex", "-1");
        }
        focusTarget.focus({ preventScroll: true });
      }
    }
  }

  function clearFindMarks() {
    findMatches.forEach((mark) => {
      const parent = mark.parentNode;
      if (!parent) return;
      parent.replaceChild(document.createTextNode(mark.textContent || ""), mark);
      parent.normalize();
    });
    findMatches = [];
    findIndex = -1;
    updateFindCount();
  }

  function updateFindCount() {
    const countEl = document.getElementById("find-count");
    if (!countEl) return;
    if (findMatches.length === 0) {
      const q = document.getElementById("find-input")?.value.trim() || "";
      countEl.textContent = q ? "No matches" : "0 / 0";
    } else {
      countEl.textContent = `${findIndex + 1} / ${findMatches.length}`;
    }
  }

  function runFind(query) {
    clearFindMarks();
    const q = query.trim();
    if (!q) return;

    const container = sourceMode
      ? document.getElementById("source-table")
      : document.getElementById("doc-content");
    if (!container) return;

    const qLower = q.toLowerCase();
    const walker = document.createTreeWalker(container, NodeFilter.SHOW_TEXT, {
      acceptNode(node) {
        if (!node.nodeValue || !node.nodeValue.trim()) return NodeFilter.FILTER_REJECT;
        const p = node.parentElement;
        if (!p) return NodeFilter.FILTER_REJECT;
        if (p.closest(".code-copy-btn, .src-ln, .katex-mathml, svg, script, style")) {
          return NodeFilter.FILTER_REJECT;
        }
        return NodeFilter.FILTER_ACCEPT;
      },
    });

    const textNodes = [];
    let cur = walker.nextNode();
    while (cur) {
      textNodes.push(cur);
      cur = walker.nextNode();
    }

    textNodes.forEach((node) => {
      const text = node.nodeValue;
      const lower = text.toLowerCase();
      let pos = 0;
      let idx = lower.indexOf(qLower, pos);
      if (idx === -1) return;

      const frag = document.createDocumentFragment();
      while (idx !== -1) {
        if (idx > pos) {
          frag.appendChild(document.createTextNode(text.slice(pos, idx)));
        }
        const mark = document.createElement("mark");
        mark.className = "find-match";
        mark.textContent = text.slice(idx, idx + q.length);
        frag.appendChild(mark);
        findMatches.push(mark);
        pos = idx + q.length;
        idx = lower.indexOf(qLower, pos);
      }
      if (pos < text.length) {
        frag.appendChild(document.createTextNode(text.slice(pos)));
      }
      node.parentNode.replaceChild(frag, node);
    });

    if (findMatches.length > 0) {
      jumpToMatch(0);
    } else {
      updateFindCount();
    }
  }

  function jumpToMatch(idx) {
    if (findMatches.length === 0) return;
    if (findIndex >= 0 && findMatches[findIndex]) {
      findMatches[findIndex].classList.remove("find-match-active");
    }
    findIndex = ((idx % findMatches.length) + findMatches.length) % findMatches.length;
    const active = findMatches[findIndex];
    active.classList.add("find-match-active");
    const pane = document.getElementById("reader-pane");
    if (pane) {
      document.documentElement.scrollTop = 0;
      document.body.scrollTop = 0;
      const paneRect = pane.getBoundingClientRect();
      const mRect = active.getBoundingClientRect();
      const offset = (mRect.top - paneRect.top) - (pane.clientHeight / 2) + (mRect.height / 2);
      pane.scrollTop = Math.max(0, pane.scrollTop + offset);
    }
    updateFindCount();
  }

  function initFindBar() {
    const bar = document.getElementById("find-bar");
    if (!bar) return;
    bar.innerHTML = `
      <input id="find-input" type="search" placeholder="Find in page…" aria-label="Find in page">
      <span id="find-count" role="status" aria-live="polite" aria-atomic="true">0 / 0</span>
      <button class="tb-btn" id="find-prev" type="button" title="Previous (Shift+Enter)" aria-label="Previous match">↑</button>
      <button class="tb-btn" id="find-next" type="button" title="Next (Enter)" aria-label="Next match">↓</button>
      <button class="tb-btn" id="find-close" type="button" title="Close (Esc)" aria-label="Close find bar">✕</button>
    `;

    const input = bar.querySelector("#find-input");
    input.addEventListener("input", () => runFind(input.value));
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        jumpToMatch(findIndex + (e.shiftKey ? -1 : 1));
      } else if (e.key === "Escape") {
        closeFindBar();
      }
    });
    bar.querySelector("#find-prev").addEventListener("click", () => jumpToMatch(findIndex - 1));
    bar.querySelector("#find-next").addEventListener("click", () => jumpToMatch(findIndex + 1));
    bar.querySelector("#find-close").addEventListener("click", () => closeFindBar());
  }

  function openFindBar() {
    if (state.is_empty) return;
    const bar = document.getElementById("find-bar");
    if (!bar) return;
    if (bar.classList.contains("hidden") && document.activeElement instanceof HTMLElement) {
      findReturnFocus = document.activeElement;
    }
    bar.classList.remove("hidden");
    const input = document.getElementById("find-input");
    if (input) {
      input.focus();
      input.select();
      if (input.value) runFind(input.value);
    }
  }

  function closeFindBar(restoreFocus = true) {
    const bar = document.getElementById("find-bar");
    if (bar) bar.classList.add("hidden");
    clearFindMarks();
    const target = findReturnFocus;
    findReturnFocus = null;
    if (restoreFocus) {
      restoreFocusTarget(target);
    }
  }

  function renderEmptyState() {
    const el = document.getElementById("empty-state");
    if (!el) return;
    const recents = state.config.recent_files || [];
    const recentsHtml =
      recents.length > 0
        ? `<div class="recent-box">
             <div class="recent-header-row">
               <span class="menu-section-title">Recent Files</span>
               <button class="link-btn" id="empty-clear-recent" type="button">Clear</button>
             </div>
             ${recents
               .map((p) => {
                 const name = p.split(/[\\/]/).pop() || p;
                 return `<button class="recent-item" type="button" data-path="${escapeHtml(p)}">
                   <span class="recent-name">${escapeHtml(name)}</span>
                   <span class="recent-path">${escapeHtml(p)}</span>
                 </button>`;
               })
               .join("")}
           </div>`
        : "";

    el.innerHTML = `
      <div class="empty-card">
        <h1>CaelMark</h1>
        <p class="empty-subtitle">Drop a Markdown file (<code>.md</code>, <code>.markdown</code>, <code>.mdown</code>, <code>.mkd</code>) here to read.</p>
        <div class="empty-actions">
          <button class="primary-btn" id="empty-open-btn" type="button">Open File…</button>
          <button class="secondary-btn" id="empty-new-btn" type="button">New Document</button>
        </div>
        ${recentsHtml}
        <div class="assoc-box">
          <span>Default <code>.md</code> viewer: <strong>${state.is_associated ? "Registered" : "Not registered"}</strong></span>
          <div>
            <button class="secondary-btn" id="empty-assoc-btn" type="button">${state.is_associated ? "Unregister" : "Register"}</button>
            ${isWindows ? '<button class="secondary-btn" id="empty-default-apps" type="button">Windows Defaults…</button>' : ""}
          </div>
        </div>
      </div>
    `;

    el.querySelector("#empty-open-btn")?.addEventListener("click", () => postIpc("open_file_dialog"));
    el.querySelector("#empty-new-btn")?.addEventListener("click", () => openNewUntitledDocument());
    el.querySelector("#empty-clear-recent")?.addEventListener("click", () => postIpc("clear_recent_files"));
    el.querySelectorAll(".recent-item").forEach((btn) => {
      btn.addEventListener("click", () => {
        const p = btn.getAttribute("data-path");
        if (p) postIpc("open_path", { path: p });
      });
    });
    el.querySelector("#empty-assoc-btn")?.addEventListener("click", () => postIpc("toggle_association"));
    el.querySelector("#empty-default-apps")?.addEventListener("click", () => postIpc("open_default_apps"));
  }

  const PREVIEW_BADGES = {
    anchor: "Section",
    external: "External",
    markdown: "Markdown",
    missing: "Missing",
    explorer: isWindows ? "Explorer" : "Reveal",
    folder: "Folder",
    blocked: "Blocked",
  };

  function showLinkPreview(anchorEl, kind, label) {
    const pill = document.getElementById("link-preview");
    if (!pill) return;
    const badgeText = PREVIEW_BADGES[kind] || "";
    const badgeHtml = badgeText
      ? `<span class="lp-badge lp-badge-${escapeHtml(kind)}">${escapeHtml(badgeText)}</span>`
      : "";
    pill.innerHTML = `${badgeHtml}<span class="lp-text">${escapeHtml(label)}</span>`;
    pill.classList.remove("hidden");

    if (anchorEl && typeof anchorEl.getBoundingClientRect === "function") {
      const rect = anchorEl.getBoundingClientRect();
      const nearBottomLeft =
        rect.bottom > window.innerHeight - 44 && rect.left < window.innerWidth * 0.65;
      pill.classList.toggle("flip-right", nearBottomLeft);
    } else {
      pill.classList.remove("flip-right");
    }
  }

  function hideLinkPreview() {
    hoveredHref = null;
    hoveredAnchorEl = null;
    const pill = document.getElementById("link-preview");
    if (pill) {
      pill.classList.add("hidden");
      pill.classList.remove("flip-right");
    }
  }

  function resolveAnchorPreviewLabel(href) {
    const rawId = href.slice(1);
    if (!rawId) return href;
    let decoded = rawId;
    try {
      decoded = decodeURIComponent(rawId);
    } catch (_) {}
    const target = findAnchorTarget(decoded);
    if (target) {
      const text =
        (target.textContent || "").trim() ||
        (target.parentElement ? target.parentElement.textContent || "" : "").trim();
      if (text) return `${text} (${href})`;
    }
    return href;
  }

  function previewAnchorElement(a) {
    const href = a.getAttribute("href");
    if (!href) {
      hideLinkPreview();
      return;
    }
    if (hoveredHref === href) return;
    hoveredHref = href;
    hoveredAnchorEl = a;

    if (href.startsWith("#")) {
      showLinkPreview(a, "anchor", resolveAnchorPreviewLabel(href));
      return;
    }
    if (/^(https?:|mailto:)/i.test(href.trim())) {
      showLinkPreview(a, "external", href.trim());
      return;
    }
    if (linkPreviewCache.has(href)) {
      const cached = linkPreviewCache.get(href);
      showLinkPreview(a, cached.kind, cached.label);
      return;
    }
    showLinkPreview(a, "markdown", href);
    postIpc("preview_link", { href, seq: ++linkPreviewSeq });
  }

  function wireDocumentLinks() {
    const content = document.getElementById("doc-content");
    if (!content) return;

    content.addEventListener("mouseover", (e) => {
      const a = e.target.closest("a[href]");
      if (!a) return;
      previewAnchorElement(a);
    });

    content.addEventListener("mouseout", (e) => {
      const fromA = e.target.closest("a[href]");
      if (!fromA) return;
      const toA = e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest("a[href]") : null;
      if (fromA !== toA) {
        hideLinkPreview();
      }
    });

    content.addEventListener("focusin", (e) => {
      const a = e.target.closest("a[href]");
      if (a) previewAnchorElement(a);
    });

    content.addEventListener("focusout", (e) => {
      const fromA = e.target.closest("a[href]");
      if (!fromA) return;
      const toA = e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest("a[href]") : null;
      if (fromA !== toA) {
        hideLinkPreview();
      }
    });

    const pane = document.getElementById("reader-pane");
    if (pane) {
      pane.addEventListener(
        "scroll",
        () => {
          hideLinkPreview();
          scheduleSaveScroll();
        },
        { passive: true }
      );
    }
    window.addEventListener("blur", () => hideLinkPreview());

    content.addEventListener("mousedown", (e) => {
      if (e.button === 1 && e.target.closest("a[href]")) {
        e.preventDefault();
      }
    });

    content.addEventListener("click", (e) => {
      const a = e.target.closest("a[href]");
      if (a) {
        const href = a.getAttribute("href");
        if (!href) return;
        e.preventDefault();
        hideLinkPreview();
        const isHeadingAnchor = a.classList.contains("anchor");
        if (!isHeadingAnchor && (e.ctrlKey || e.metaKey)) {
          if (state.config.open_in_tabs !== false) {
            const bg = state.config.open_middle_click_in_background !== false;
            postIpc("open_link_new_tab", {
              href,
              background: bg,
              from_scroll_y: currentScrollY(),
              ...(bg ? {} : editorPayloadFields()),
            });
          } else {
            postIpc("open_link_new_window", { href });
          }
        } else if (!isHeadingAnchor && e.shiftKey) {
          postIpc("open_link_new_window", { href });
        } else if (href.startsWith("#")) {
          const targetId = href.slice(1);
          if (isHeadingAnchor) {
            scrollToAnchor(targetId, true, false);
            copyText(href, null, `Copied section link ${href}`);
            showLinkPreview(a, "anchor", `Copied ${href}`);
            setTimeout(() => hideLinkPreview(), 1200);
          } else {
            postIpc("push_anchor", { fragment: targetId, from_scroll_y: currentScrollY() });
            scrollToAnchor(targetId, true, true);
          }
        } else {
          postIpc("navigate_link", {
            href,
            from_scroll_y: currentScrollY(),
            ...editorPayloadFields(),
          });
        }
        return;
      }

      const img = e.target.closest("img");
      if (img && !img.closest("a[href]")) {
        openLightboxFromImage(img);
        return;
      }

      if (e.target.closest("button")) return;

      const mermaidPre = e.target.closest("pre.mermaid");
      if (mermaidPre && mermaidPre.querySelector("svg")) {
        openLightboxFromMermaid(mermaidPre);
      }
    });

    content.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      const target = e.target;
      if (!target || target.closest("a[href], button")) return;
      if (target.matches && target.matches("img.zoomable")) {
        e.preventDefault();
        openLightboxFromImage(target);
      } else if (target.matches && target.matches("pre.mermaid") && target.querySelector("svg")) {
        e.preventDefault();
        openLightboxFromMermaid(target);
      }
    });

    content.addEventListener("auxclick", (e) => {
      if (e.button !== 1) return;
      const a = e.target.closest("a[href]");
      if (!a) return;
      const href = a.getAttribute("href");
      if (!href) return;
      e.preventDefault();
      hideLinkPreview();
      if (state.config.open_in_tabs !== false) {
        const bg = state.config.open_middle_click_in_background !== false;
        postIpc("open_link_new_tab", {
          href,
          background: bg,
          from_scroll_y: currentScrollY(),
          ...(bg ? {} : editorPayloadFields()),
        });
      } else {
        postIpc("open_link_new_window", { href });
      }
    });
  }

  function markZoomableMedia() {
    const content = document.getElementById("doc-content");
    if (!content) return;
    content.querySelectorAll("img").forEach((img) => {
      const zoomable = !img.closest("a[href]");
      img.classList.toggle("zoomable", zoomable);
      if (zoomable) {
        img.setAttribute("tabindex", "0");
        img.setAttribute("role", "button");
        img.setAttribute("aria-label", img.alt ? `Zoom image: ${img.alt}` : "Zoom image");
      } else {
        img.removeAttribute("tabindex");
        img.removeAttribute("role");
        img.removeAttribute("aria-label");
      }
    });
  }

  let lbScale = 1;
  let lbX = 0;
  let lbY = 0;
  let lbCleanup = null;

  function applyLightboxTransform() {
    const content = document.querySelector("#lightbox .lb-content");
    const label = document.getElementById("lb-zoom-label");
    const pct = `${Math.round(lbScale * 100)}%`;
    if (content) {
      content.style.transform = `translate(${lbX}px, ${lbY}px) scale(${lbScale})`;
    }
    if (label) {
      label.textContent = pct;
      label.setAttribute("aria-label", `Reset zoom, ${pct}`);
    }
  }

  function closeLightbox() {
    if (typeof lbCleanup === "function") {
      lbCleanup();
      lbCleanup = null;
    }
    const lb = document.getElementById("lightbox");
    if (!lb) return;
    const wasOpen = !lb.classList.contains("hidden");
    lb.classList.add("hidden");
    lb.innerHTML = "";
    if (wasOpen) deactivateModal(lb);
  }

  function openLightboxWithNode(title, node, exportOpts = null) {
    const lb = document.getElementById("lightbox");
    if (!lb) return;
    closeLightbox();
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    lbScale = 1;
    lbX = 0;
    lbY = 0;

    let exportHtml = "";
    if (exportOpts && exportOpts.kind === "mermaid") {
      exportHtml = `
        <button class="tb-btn" id="lb-save-svg" type="button" title="Save diagram as SVG">Save SVG…</button>
        <button class="tb-btn" id="lb-save-png" type="button" title="Save diagram as PNG">Save PNG…</button>
      `;
    } else if (exportOpts && exportOpts.kind === "mdfile") {
      exportHtml = `
        <button class="tb-btn" id="lb-save-img" type="button" title="Save image copy">Save Image…</button>
      `;
    }

    lb.innerHTML = `
      <div class="lb-toolbar">
        <span>${escapeHtml(title)}</span>
        <div class="lb-controls">
          ${exportHtml}
          <button class="tb-btn" id="lb-zoom-out" type="button" title="Zoom Out" aria-label="Zoom out">−</button>
          <button class="tb-btn" id="lb-zoom-label" type="button" title="Reset Zoom" aria-label="Reset zoom, 100%">100%</button>
          <button class="tb-btn" id="lb-zoom-in" type="button" title="Zoom In" aria-label="Zoom in">+</button>
          <button class="tb-btn" id="lb-close" type="button" title="Close (Esc)" aria-label="Close viewer">✕</button>
        </div>
      </div>
      <div class="lb-stage" id="lb-stage">
        <div class="lb-content"></div>
      </div>
    `;
    const holder = lb.querySelector(".lb-content");
    holder.appendChild(node);
    lb.classList.remove("hidden");
    applyLightboxTransform();

    if (exportOpts && exportOpts.kind === "mermaid") {
      lb.querySelector("#lb-save-svg")?.addEventListener("click", () => {
        exportMermaidSvg(exportOpts.svg, exportOpts.baseName);
      });
      lb.querySelector("#lb-save-png")?.addEventListener("click", () => {
        exportMermaidPng(exportOpts.svg, exportOpts.baseName);
      });
    } else if (exportOpts && exportOpts.kind === "mdfile") {
      lb.querySelector("#lb-save-img")?.addEventListener("click", () => {
        postIpc("save_mdfile_image", { uri_path: exportOpts.uriPath });
      });
    }

    const stepLb = (delta) => {
      lbScale = Math.max(0.5, Math.min(4.0, +(lbScale + delta).toFixed(2)));
      applyLightboxTransform();
    };

    lb.querySelector("#lb-zoom-out")?.addEventListener("click", () => stepLb(-0.25));
    lb.querySelector("#lb-zoom-in")?.addEventListener("click", () => stepLb(0.25));
    lb.querySelector("#lb-zoom-label")?.addEventListener("click", () => {
      lbScale = 1;
      lbX = 0;
      lbY = 0;
      applyLightboxTransform();
    });
    lb.querySelector("#lb-close")?.addEventListener("click", () => closeLightbox());

    const stage = lb.querySelector("#lb-stage");
    let dragging = false;
    let moved = false;
    let startX = 0;
    let startY = 0;

    stage.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      dragging = true;
      moved = false;
      startX = e.clientX - lbX;
      startY = e.clientY - lbY;
      stage.classList.add("dragging");
    });

    const onMove = (e) => {
      if (!dragging) return;
      moved = true;
      lbX = e.clientX - startX;
      lbY = e.clientY - startY;
      applyLightboxTransform();
    };

    const onUp = (e) => {
      if (!dragging) return;
      dragging = false;
      stage.classList.remove("dragging");
      if (!moved && e.target === stage) {
        closeLightbox();
      }
    };

    const onLbKeyDown = (e) => {
      if (lb.classList.contains("hidden")) return;
      if (!e.ctrlKey && !e.altKey && !e.metaKey) {
        if (e.key === "+" || e.key === "=") {
          e.preventDefault();
          stepLb(0.25);
        } else if (e.key === "-") {
          e.preventDefault();
          stepLb(-0.25);
        } else if (e.key === "0") {
          e.preventDefault();
          lbScale = 1;
          lbX = 0;
          lbY = 0;
          applyLightboxTransform();
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          lbX += 40;
          applyLightboxTransform();
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          lbX -= 40;
          applyLightboxTransform();
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          lbY += 40;
          applyLightboxTransform();
        } else if (e.key === "ArrowDown") {
          e.preventDefault();
          lbY -= 40;
          applyLightboxTransform();
        }
      }
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    lb.addEventListener("keydown", onLbKeyDown);
    lbCleanup = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      lb.removeEventListener("keydown", onLbKeyDown);
    };

    activateModal(lb, "#lb-close");

    stage.addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        e.stopPropagation();
        stepLb(e.deltaY < 0 ? 0.2 : -0.2);
      },
      { passive: false }
    );
  }

  function openLightboxFromImage(img) {
    const clone = document.createElement("img");
    const rawSrc = img.currentSrc || img.src;
    clone.src = rawSrc;
    clone.alt = img.alt || "";
    const exportOpts = isMdfileUrl(rawSrc) ? { kind: "mdfile", uriPath: rawSrc } : null;
    openLightboxWithNode(img.alt || "Image Preview", clone, exportOpts);
  }

  function openLightboxFromMermaid(pre) {
    const svg = pre.querySelector("svg");
    if (!svg) return;
    const clone = svg.cloneNode(true);
    clone.removeAttribute("style");
    const idx = pre.dataset.mermaidIndex || "1";
    openLightboxWithNode("Mermaid Diagram", clone, {
      kind: "mermaid",
      svg,
      baseName: exportBaseName(`diagram-${idx}`),
    });
  }

  let contextMenuWired = false;

  function closeContextMenu(restoreFocus = false) {
    const menu = document.getElementById("context-menu");
    if (!menu) return;
    menu.classList.add("hidden");
    menu.innerHTML = "";
    const target = contextMenuReturnFocus;
    contextMenuReturnFocus = null;
    if (restoreFocus) {
      restoreFocusTarget(target);
    }
  }

  function wireContextMenu() {
    const menuEl = document.getElementById("context-menu");
    if (menuEl && !contextMenuWired) {
      contextMenuWired = true;
      wireMenuKeyboard(menuEl, { onClose: (restore) => closeContextMenu(restore) });
    }

    document.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      closePopover();
      const menu = document.getElementById("context-menu");
      if (!menu) return;
      contextMenuReturnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;

      const selectedText = window.getSelection ? window.getSelection().toString() : "";
      const anchor = e.target.closest ? e.target.closest("a[href]") : null;
      const img = e.target.closest ? e.target.closest("img") : null;
      const mermaidPre = e.target.closest ? e.target.closest("pre.mermaid") : null;

      const items = [];
      if (selectedText) {
        items.push({ label: "Copy", shortcut: "Ctrl+C", fn: () => copyText(selectedText) });
      }
      if (anchor) {
        const href = anchor.getAttribute("href");
        if (href) {
          items.push({
            label: "Open Link",
            fn: () => {
              if (href.startsWith("#")) {
                const targetId = href.slice(1);
                postIpc("push_anchor", { fragment: targetId, from_scroll_y: currentScrollY() });
                scrollToAnchor(targetId);
              } else {
                postIpc("navigate_link", { href, from_scroll_y: currentScrollY() });
              }
            },
          });
          if (!anchor.classList.contains("anchor")) {
            items.push({
              label: "Open in New Tab",
              fn: () =>
                postIpc("open_link_new_tab", {
                  href,
                  background: false,
                  from_scroll_y: currentScrollY(),
                }),
            });
            items.push({
              label: "Open in New Window",
              fn: () => postIpc("open_link_new_window", { href }),
            });
          }
          items.push({ label: "Copy Link Address", fn: () => copyText(href) });
        }
      }
      if (img && !img.closest("a[href]")) {
        items.push({ label: "Zoom Image", fn: () => openLightboxFromImage(img) });
        const rawSrc = img.currentSrc || img.src;
        if (isMdfileUrl(rawSrc)) {
          items.push({
            label: "Save Image…",
            fn: () => postIpc("save_mdfile_image", { uri_path: rawSrc }),
          });
        }
      } else if (mermaidPre && mermaidPre.querySelector("svg")) {
        const svg = mermaidPre.querySelector("svg");
        const baseName = exportBaseName(`diagram-${mermaidPre.dataset.mermaidIndex || "1"}`);
        items.push({ label: "Zoom Diagram", fn: () => openLightboxFromMermaid(mermaidPre) });
        items.push({ label: "Save Diagram as SVG…", fn: () => exportMermaidSvg(svg, baseName) });
        items.push({ label: "Save Diagram as PNG…", fn: () => exportMermaidPng(svg, baseName) });
      }

      if (items.length > 0) {
        items.push({ divider: true });
      }

      if (!state.is_empty) {
        items.push({
          label: sourceMode ? "View Rendered" : "View Source",
          shortcut: "Ctrl+U",
          fn: () => toggleSourceView(),
        });
        items.push({ label: "Find in Page…", shortcut: "Ctrl+F", fn: () => openFindBar() });
        items.push({ label: "Reload", shortcut: "Ctrl+R", fn: () => triggerManualReload() });
        items.push({ label: "Print / Save as PDF…", shortcut: "Ctrl+P", fn: () => triggerPrint() });
        if (state.file_path) {
          items.push({ divider: true });
          items.push({ label: "Copy as HTML", fn: () => copyDocumentHtml() });
          items.push({ label: "Copy File Path", fn: () => copyText(state.file_path) });
          items.push({ label: `Reveal in ${fileManagerLabel}`, fn: () => postIpc("reveal_current_file") });
        }
      } else {
        items.push({ label: "New Document", shortcut: "Ctrl+N", fn: () => openNewUntitledDocument() });
        items.push({ label: "Open File…", shortcut: "Ctrl+O", fn: () => postIpc("open_file_dialog") });
      }

      menu.innerHTML = items
        .map((it, idx) =>
          it.divider
            ? '<div class="menu-divider" role="separator"></div>'
            : `<button class="menu-item" type="button" role="menuitem" data-cm-idx="${idx}"><span>${escapeHtml(it.label)}</span>${it.shortcut ? `<span class="menu-shortcut" aria-hidden="true">${escapeHtml(it.shortcut)}</span>` : ""}</button>`
        )
        .join("");

      menu.classList.remove("hidden");
      const mRect = menu.getBoundingClientRect();
      const left = Math.min(e.clientX, Math.max(8, window.innerWidth - mRect.width - 8));
      const top = Math.min(e.clientY, Math.max(8, window.innerHeight - mRect.height - 8));
      menu.style.left = `${left}px`;
      menu.style.top = `${top}px`;

      menu.querySelectorAll("[data-cm-idx]").forEach((btn) => {
        btn.addEventListener("click", (ev) => {
          ev.stopPropagation();
          const idx = Number(btn.getAttribute("data-cm-idx"));
          closeContextMenu();
          items[idx]?.fn?.();
        });
      });

      menu.querySelector(".menu-item")?.focus();
    });

    window.addEventListener("blur", () => closeContextMenu());
  }

  let prefsTab = "appearance";

  function closePrefsModal() {
    const modal = document.getElementById("prefs-modal");
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal);
  }

  function openPrefsModal(tab) {
    if (tab) prefsTab = tab;
    closePopover();
    closeContextMenu();
    hideLinkPreview();
    if (!cachedFonts) postIpc("list_fonts");
    renderPrefsModal(true);
  }

  function capturePrefsFocusSelector(modal) {
    const active = document.activeElement;
    if (!(active instanceof HTMLElement) || !modal.contains(active)) return null;
    if (active.id) return `#${active.id}`;
    for (const attr of ["data-prefs-tab", "data-theme-mode", "data-pref-width", "data-pref-margin", "data-pref-view-mode"]) {
      const val = active.getAttribute(attr);
      if (val) return `[${attr}="${val}"]`;
    }
    return null;
  }

  function renderPrefsModal(isInitialOpen = false) {
    const modal = document.getElementById("prefs-modal");
    if (!modal) return;
    const restoreSelector = isInitialOpen ? null : capturePrefsFocusSelector(modal);
    const cfg = state.config;
    const print = cfg.print || {};

    const categories = [
      { id: "appearance", label: "Appearance" },
      { id: "reading", label: "Reading & Fonts" },
      { id: "behavior", label: "Behavior" },
      { id: "security", label: "Security" },
      { id: "print", label: "Print" },
      { id: "windows", label: isWindows ? "Windows" : "Desktop" },
    ];

    const navHtml = categories
      .map(
        (c) =>
          `<button class="prefs-nav-btn ${prefsTab === c.id ? "active" : ""}" data-prefs-tab="${c.id}" type="button" ${prefsTab === c.id ? 'aria-current="page"' : ""}>${escapeHtml(c.label)}</button>`
      )
      .join("");

    let panelHtml = "";
    if (prefsTab === "appearance") {
      const themesList = (state.themes && state.themes.length > 0)
        ? state.themes
        : [{ id: "default", name: "Default", is_user: false }];
      const currentColorTheme = cfg.color_theme || "default";
      const themeOpts = themesList
        .map((t) => {
          const label = t.is_user ? `${t.name} (Custom)` : t.name;
          return `<option value="${escapeHtml(t.id)}" ${currentColorTheme === t.id ? "selected" : ""}>${escapeHtml(label)}</option>`;
        })
        .join("");

      panelHtml = `
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-theme-mode"><span>Theme Mode</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-theme-mode">
            <button class="seg-btn ${(cfg.theme || "system") === "system" ? "active" : ""}" data-theme-mode="system" type="button" aria-pressed="${(cfg.theme || "system") === "system" ? "true" : "false"}">System</button>
            <button class="seg-btn ${cfg.theme === "light" ? "active" : ""}" data-theme-mode="light" type="button" aria-pressed="${cfg.theme === "light" ? "true" : "false"}">Light</button>
            <button class="seg-btn ${cfg.theme === "dark" ? "active" : ""}" data-theme-mode="dark" type="button" aria-pressed="${cfg.theme === "dark" ? "true" : "false"}">Dark</button>
          </div>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-color-theme"><span>Color Theme</span></label>
          <select class="pop-select" id="pref-color-theme">${themeOpts}</select>
          <div class="prefs-desc">Add custom <code>.css</code> themes in <code>${isWindows ? "%APPDATA%\\Cael\\CaelMark\\themes" : "~/.config/cael/caelmark/themes"}</code> or override styles in <code>custom.css</code>.</div>
          <div class="prefs-actions-row">
            <button class="about-btn" id="pref-open-themes" type="button">Open Themes Folder…</button>
          </div>
        </div>
        ${isWindows ? `<div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-match-titlebar" ${cfg.match_titlebar_color !== false ? "checked" : ""}>
            <span>Match titlebar color to active theme</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-mica" ${cfg.mica_backdrop !== false ? "checked" : ""}>
            <span>Windows 11 Mica titlebar backdrop</span>
          </label>
        </div>` : ""}
      `;
    } else if (prefsTab === "reading") {
      const bodyPresets = ["System UI", "Serif", "Monospace"];
      const allFonts = cachedFonts ? cachedFonts.all : [];
      const monoFonts = cachedFonts ? cachedFonts.monospace : [];

      const bodyOpts = (() => {
        const presetOpts = bodyPresets
          .map((f) => `<option value="${escapeHtml(f)}" ${cfg.body_font === f ? "selected" : ""}>${escapeHtml(f)}</option>`)
          .join("");
        const sysOpts = allFonts
          .filter((f) => !bodyPresets.includes(f))
          .map((f) => `<option value="${escapeHtml(f)}" ${cfg.body_font === f ? "selected" : ""}>${escapeHtml(f)}</option>`)
          .join("");
        const customOpt =
          !bodyPresets.includes(cfg.body_font) && !allFonts.includes(cfg.body_font)
            ? `<option value="${escapeHtml(cfg.body_font)}" selected>${escapeHtml(cfg.body_font)}</option>`
            : "";
        return `<optgroup label="Presets">${presetOpts}</optgroup>${customOpt}${sysOpts ? `<optgroup label="Installed Fonts">${sysOpts}</optgroup>` : ""}`;
      })();

      const codeOpts = (() => {
        const codePresets = ["Cascadia Mono", "Consolas"];
        const merged = Array.from(new Set([...codePresets, ...monoFonts]));
        const monoOpts = merged
          .map((f) => `<option value="${escapeHtml(f)}" ${cfg.code_font === f ? "selected" : ""}>${escapeHtml(f)}</option>`)
          .join("");
        const extraOpts = allFonts
          .filter((f) => !merged.includes(f))
          .map((f) => `<option value="${escapeHtml(f)}" ${cfg.code_font === f ? "selected" : ""}>${escapeHtml(f)}</option>`)
          .join("");
        return `<optgroup label="Monospace">${monoOpts}</optgroup>${extraOpts ? `<optgroup label="All Installed Fonts">${extraOpts}</optgroup>` : ""}`;
      })();

      const baseFontSize = safeInt(cfg.base_font_size, 16);
      const tocFontSize = safeInt(cfg.toc_font_size, 13);
      panelHtml = `
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-body-font"><span>Body Font</span></label>
          <select class="pop-select" id="pref-body-font">${bodyOpts}</select>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-code-font"><span>Code Font</span></label>
          <select class="pop-select" id="pref-code-font">${codeOpts}</select>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-base-fs"><span>Base Font Size</span><span>${baseFontSize}px</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-base-fs">
            <button class="seg-btn" id="pref-fs-dec" type="button" aria-label="Decrease base font size">−</button>
            <button class="seg-btn" id="pref-fs-reset" type="button" aria-label="Reset base font size to 16px">16px</button>
            <button class="seg-btn" id="pref-fs-inc" type="button" aria-label="Increase base font size">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-toc-fs"><span>Outline / TOC Font Size</span><span>${tocFontSize}px</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-toc-fs">
            <button class="seg-btn" id="pref-toc-fs-dec" type="button" aria-label="Decrease outline font size">−</button>
            <button class="seg-btn" id="pref-toc-fs-reset" type="button" aria-label="Reset outline font size to 13px">13px</button>
            <button class="seg-btn" id="pref-toc-fs-inc" type="button" aria-label="Increase outline font size">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-reading-width"><span>Reading Width</span></div>
          <div class="seg-group" role="group" aria-labelledby="lbl-reading-width">
            <button class="seg-btn ${cfg.reading_width === "narrow" ? "active" : ""}" data-pref-width="narrow" type="button" aria-pressed="${cfg.reading_width === "narrow" ? "true" : "false"}">Narrow</button>
            <button class="seg-btn ${cfg.reading_width === "standard" ? "active" : ""}" data-pref-width="standard" type="button" aria-pressed="${cfg.reading_width === "standard" ? "true" : "false"}">Std</button>
            <button class="seg-btn ${cfg.reading_width === "wide" ? "active" : ""}" data-pref-width="wide" type="button" aria-pressed="${cfg.reading_width === "wide" ? "true" : "false"}">Wide</button>
            <button class="seg-btn ${cfg.reading_width === "full" ? "active" : ""}" data-pref-width="full" type="button" aria-pressed="${cfg.reading_width === "full" ? "true" : "false"}">Full</button>
          </div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-source-wrap" ${cfg.source_wrap !== false ? "checked" : ""}>
            <span>Word wrap lines in View Source</span>
          </label>
        </div>
      `;
    } else if (prefsTab === "behavior") {
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-open-tabs" ${cfg.open_in_tabs !== false ? "checked" : ""}>
            <span>Open files in tabs (single-window mode)</span>
          </label>
          <div class="prefs-desc">When enabled, opening a Markdown file from ${fileManagerLabel} opens it as a new tab in the running CaelMark window. Disable to launch a separate window per file.</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-bg-tabs" ${cfg.open_middle_click_in_background !== false ? "checked" : ""}>
            <span>Open middle-clicked links in background tabs</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-always-tabs" ${cfg.always_show_tab_bar ? "checked" : ""}>
            <span>Always show tab bar (even with one tab)</span>
          </label>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-restore-session" ${cfg.restore_session !== false ? "checked" : ""}>
            <span>Restore previous tabs on startup</span>
          </label>
          <div class="prefs-desc">Reopens your open tabs and active tab when launching CaelMark without a file argument. Disabling clears saved session tabs.</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-remember-scroll" ${cfg.remember_scroll_position !== false ? "checked" : ""}>
            <span>Remember scroll position per file</span>
          </label>
          <div class="prefs-desc">Saves your reading position for each Markdown file so reopening it resumes where you left off. Disabling clears saved positions.</div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-default-view-mode"><span>Default View Mode</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-default-view-mode">
            <button class="seg-btn ${(cfg.view_mode || "read") === "read" ? "active" : ""}" data-pref-view-mode="read" type="button" aria-pressed="${(cfg.view_mode || "read") === "read" ? "true" : "false"}">Read</button>
            <button class="seg-btn ${cfg.view_mode === "split" ? "active" : ""}" data-pref-view-mode="split" type="button" aria-pressed="${cfg.view_mode === "split" ? "true" : "false"}">Split</button>
            <button class="seg-btn ${cfg.view_mode === "edit" ? "active" : ""}" data-pref-view-mode="edit" type="button" aria-pressed="${cfg.view_mode === "edit" ? "true" : "false"}">Edit</button>
          </div>
          <div class="prefs-desc">Choose whether newly opened Markdown files start in Read mode, Split editor + preview mode, or full-width Edit mode.</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-pin" ${cfg.always_on_top ? "checked" : ""}>
            <span>Keep window Always on Top (<code>Ctrl+Shift+P</code>)</span>
          </label>
        </div>
      `;
    } else if (prefsTab === "security") {
      const allowedExts = Array.isArray(cfg.allowed_file_extensions)
        ? cfg.allowed_file_extensions
        : state.default_safe_extensions || [];
      const openSafe = cfg.open_safe_local_files !== false;
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-block-remote" ${cfg.block_remote_images ? "checked" : ""}>
            <span>Strict Offline Mode (block remote <code>https://</code> images)</span>
          </label>
          <div class="prefs-desc">Blocks remote network image requests in Content Security Policy so documents cannot phone home or load tracking pixels. Only local workspace images will render.</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-confirm-ext" ${cfg.confirm_external_links ? "checked" : ""}>
            <span>Confirm before opening external links</span>
          </label>
          <div class="prefs-desc">Prompts with the exact URL before launching <code>http://</code>, <code>https://</code>, or <code>mailto:</code> links in your browser or email client.</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-open-safe-files" ${openSafe ? "checked" : ""}>
            <span>Open allowlisted non-Markdown files in their default app</span>
          </label>
          <div class="prefs-desc">When disabled, clicking any local non-Markdown file reveals it in ${isWindows ? "File Explorer" : "your file manager"} instead of launching it.</div>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-allowed-exts"><span>Allowed File Extensions</span></label>
          <div class="prefs-desc">Comma- or whitespace-separated extensions opened directly when enabled above. Executable, script, shortcut, and macro extensions (such as <code>exe</code>, <code>ps1</code>, <code>bat</code>, <code>lnk</code>, <code>sh</code>, <code>desktop</code>) are always blocked and reveal in ${fileManagerLabel}.</div>
          <textarea class="prefs-textarea" id="pref-allowed-exts" spellcheck="false" ${openSafe ? "" : "disabled"}>${escapeHtml(allowedExts.join(", "))}</textarea>
          <div class="prefs-actions-row">
            <button class="about-btn about-btn-primary" id="pref-save-exts" type="button" ${openSafe ? "" : "disabled"}>Apply Extensions</button>
            <button class="about-btn" id="pref-reset-exts" type="button" ${openSafe ? "" : "disabled"}>Reset to Defaults</button>
          </div>
          <div class="prefs-notice" id="pref-ext-feedback" role="status" aria-live="polite"></div>
        </div>
      `;
    } else if (prefsTab === "print") {
      const printScale = safeInt(print.font_scale, 100);
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-light" ${print.force_light !== false ? "checked" : ""}>
            <span>Print using Light Theme (recommended for paper/PDF)</span>
          </label>
          <div class="prefs-desc">Prints crisp dark text and full color on a white page even when viewing in Dark Mode. Uncheck to print using your active dark theme background.</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-wrap" ${print.wrap_code !== false ? "checked" : ""}>
            <span>Wrap Long Code Lines on Print</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-fm" ${print.include_frontmatter ? "checked" : ""}>
            <span>Include YAML Frontmatter on Print</span>
          </label>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-print-scale"><span>Print Font Scale</span><span>${printScale}%</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-print-scale">
            <button class="seg-btn" id="pref-pr-scale-dec" type="button" aria-label="Decrease print font scale">−</button>
            <button class="seg-btn" id="pref-pr-scale-reset" type="button" aria-label="Reset print font scale to 100%">100%</button>
            <button class="seg-btn" id="pref-pr-scale-inc" type="button" aria-label="Increase print font scale">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-page-margins"><span>Page Margins</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-page-margins">
            <button class="seg-btn ${(print.margins || "normal") === "compact" ? "active" : ""}" data-pref-margin="compact" type="button" aria-pressed="${(print.margins || "normal") === "compact" ? "true" : "false"}">Compact</button>
            <button class="seg-btn ${(print.margins || "normal") === "normal" ? "active" : ""}" data-pref-margin="normal" type="button" aria-pressed="${(print.margins || "normal") === "normal" ? "true" : "false"}">Normal</button>
            <button class="seg-btn ${(print.margins || "normal") === "wide" ? "active" : ""}" data-pref-margin="wide" type="button" aria-pressed="${(print.margins || "normal") === "wide" ? "true" : "false"}">Wide</button>
          </div>
        </div>
      `;
    } else if (prefsTab === "windows") {
      const assocDesc = isWindows
        ? "Registers <code>.md</code>, <code>.markdown</code>, <code>.mdown</code>, and <code>.mkd</code> under your per-user Windows registry (<code>HKCU</code>) without requiring Administrator permission."
        : "Installs a per-user desktop entry at <code>~/.local/share/applications/caelmark.desktop</code> and associates Markdown MIME types via <code>xdg-mime</code>.";
      panelHtml = `
        <div class="prefs-row">
          <div class="prefs-row-label"><span>Default Markdown Viewer</span><span>${state.is_associated ? "Registered ✓" : "Not registered"}</span></div>
          <div class="prefs-desc">${assocDesc}</div>
          <div class="prefs-actions-row">
            <button class="about-btn about-btn-primary" id="pref-assoc" type="button">${state.is_associated ? "Unregister" : "Register CaelMark"}</button>
            ${isWindows ? '<button class="about-btn" id="pref-default-apps" type="button">Open Windows Default Apps…</button>' : ""}
          </div>
        </div>
      `;
    }

    modal.innerHTML = `
      <div class="prefs-card">
        <div class="prefs-header">
          <h2>Preferences</h2>
          <button class="tb-btn" id="prefs-close" title="Close (Esc)" aria-label="Close preferences" type="button">✕</button>
        </div>
        <div class="prefs-body">
          <nav class="prefs-nav" aria-label="Preference sections">${navHtml}</nav>
          <div class="prefs-panel">${panelHtml}</div>
        </div>
      </div>
    `;
    modal.classList.remove("hidden");

    modal.onclick = (e) => {
      if (e.target === modal) closePrefsModal();
    };
    modal.querySelector("#prefs-close")?.addEventListener("click", () => closePrefsModal());
    const navButtons = Array.from(modal.querySelectorAll("[data-prefs-tab]"));
    navButtons.forEach((btn, idx) => {
      btn.addEventListener("click", () => {
        prefsTab = btn.getAttribute("data-prefs-tab") || "appearance";
        renderPrefsModal();
      });
      btn.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          navButtons[(idx + 1) % navButtons.length]?.focus();
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          navButtons[(idx - 1 + navButtons.length) % navButtons.length]?.focus();
        }
      });
    });

    // Appearance events
    modal.querySelectorAll("[data-theme-mode]").forEach((btn) => {
      btn.addEventListener("click", () => {
        updateConfig({ theme: btn.getAttribute("data-theme-mode") });
        renderPrefsModal();
      });
    });
    modal.querySelector("#pref-color-theme")?.addEventListener("change", (e) => {
      const themeId = e.target.value;
      const themeLink = document.getElementById("theme-css");
      if (themeLink) {
        themeLink.href = `${mdappOrigin}/theme.css?id=${encodeURIComponent(themeId)}&v=${Date.now()}`;
      }
      updateConfig({ color_theme: themeId });
      if (state.has_mermaid) {
        setTimeout(() => renderMermaid(), 60);
      }
    });
    modal.querySelector("#pref-open-themes")?.addEventListener("click", () => {
      postIpc("open_themes_folder");
    });
    modal.querySelector("#pref-match-titlebar")?.addEventListener("change", (e) => {
      updateConfig({ match_titlebar_color: e.target.checked });
    });
    modal.querySelector("#pref-mica")?.addEventListener("change", (e) => {
      updateConfig({ mica_backdrop: e.target.checked });
    });

    // Reading events
    modal.querySelector("#pref-body-font")?.addEventListener("change", (e) => {
      updateConfig({ body_font: e.target.value });
    });
    modal.querySelector("#pref-code-font")?.addEventListener("change", (e) => {
      updateConfig({ code_font: e.target.value });
      if (sourceMode) renderSourceView();
    });
    modal.querySelector("#pref-fs-dec")?.addEventListener("click", () => {
      const next = Math.max(12, cfg.base_font_size - 1);
      updateConfig({ base_font_size: next });
      renderPrefsModal();
      announce(`Base font size ${next}px`);
    });
    modal.querySelector("#pref-fs-reset")?.addEventListener("click", () => {
      updateConfig({ base_font_size: 16 });
      renderPrefsModal();
      announce("Base font size 16px");
    });
    modal.querySelector("#pref-fs-inc")?.addEventListener("click", () => {
      const next = Math.min(24, cfg.base_font_size + 1);
      updateConfig({ base_font_size: next });
      renderPrefsModal();
      announce(`Base font size ${next}px`);
    });
    modal.querySelector("#pref-toc-fs-dec")?.addEventListener("click", () => {
      const next = Math.max(10, (cfg.toc_font_size || 13) - 1);
      updateConfig({ toc_font_size: next });
      renderPrefsModal();
      announce(`Outline font size ${next}px`);
    });
    modal.querySelector("#pref-toc-fs-reset")?.addEventListener("click", () => {
      updateConfig({ toc_font_size: 13 });
      renderPrefsModal();
      announce("Outline font size 13px");
    });
    modal.querySelector("#pref-toc-fs-inc")?.addEventListener("click", () => {
      const next = Math.min(20, (cfg.toc_font_size || 13) + 1);
      updateConfig({ toc_font_size: next });
      renderPrefsModal();
      announce(`Outline font size ${next}px`);
    });
    modal.querySelectorAll("[data-pref-width]").forEach((btn) => {
      btn.addEventListener("click", () => {
        updateConfig({ reading_width: btn.getAttribute("data-pref-width") });
        renderPrefsModal();
      });
    });
    modal.querySelector("#pref-source-wrap")?.addEventListener("change", (e) => {
      updateConfig({ source_wrap: e.target.checked });
      if (sourceMode) renderSourceView();
    });

    // Behavior events
    modal.querySelectorAll("[data-pref-view-mode]").forEach((btn) => {
      btn.addEventListener("click", () => {
        updateConfig({ view_mode: btn.getAttribute("data-pref-view-mode") });
        renderPrefsModal();
      });
    });
    modal.querySelector("#pref-open-tabs")?.addEventListener("change", (e) => {
      updateConfig({ open_in_tabs: e.target.checked });
    });
    modal.querySelector("#pref-bg-tabs")?.addEventListener("change", (e) => {
      updateConfig({ open_middle_click_in_background: e.target.checked });
    });
    modal.querySelector("#pref-always-tabs")?.addEventListener("change", (e) => {
      updateConfig({ always_show_tab_bar: e.target.checked });
    });
    modal.querySelector("#pref-restore-session")?.addEventListener("change", (e) => {
      updateConfig({ restore_session: e.target.checked });
    });
    modal.querySelector("#pref-remember-scroll")?.addEventListener("change", (e) => {
      updateConfig({ remember_scroll_position: e.target.checked });
    });
    modal.querySelector("#pref-pin")?.addEventListener("change", (e) => {
      updateConfig({ always_on_top: e.target.checked });
    });

    // Security events
    modal.querySelector("#pref-block-remote")?.addEventListener("change", (e) => {
      updateConfig({ block_remote_images: e.target.checked });
    });
    modal.querySelector("#pref-confirm-ext")?.addEventListener("change", (e) => {
      updateConfig({ confirm_external_links: e.target.checked });
    });
    modal.querySelector("#pref-open-safe-files")?.addEventListener("change", (e) => {
      updateConfig({ open_safe_local_files: e.target.checked });
      linkPreviewCache.clear();
      renderPrefsModal();
    });
    modal.querySelector("#pref-save-exts")?.addEventListener("click", () => {
      const raw = modal.querySelector("#pref-allowed-exts")?.value || "";
      const blockedSet = new Set(state.dangerous_extensions || []);
      const seen = new Set();
      const cleaned = [];
      const blocked = [];
      const invalid = [];
      for (const part of raw.split(/[\s,;]+/)) {
        const ext = part.trim().replace(/^\.+/, "").toLowerCase();
        if (!ext) continue;
        if (!/^[a-z0-9_+-]{1,16}$/.test(ext)) {
          invalid.push(part.trim());
          continue;
        }
        if (blockedSet.has(ext)) {
          if (!blocked.includes(ext)) blocked.push(ext);
          continue;
        }
        if (!seen.has(ext)) {
          seen.add(ext);
          cleaned.push(ext);
        }
      }
      updateConfig({ allowed_file_extensions: cleaned });
      linkPreviewCache.clear();
      renderPrefsModal();
      const fb = modal.querySelector("#pref-ext-feedback");
      if (fb) {
        const notes = [];
        if (blocked.length > 0) {
          notes.push(`Blocked unsafe extension(s): ${blocked.join(", ")}.`);
        }
        if (invalid.length > 0) {
          notes.push(`Ignored invalid token(s): ${invalid.join(", ")}.`);
        }
        if (notes.length > 0) {
          fb.className = "prefs-notice warn";
          fb.textContent = `${notes.join(" ")} Saved ${cleaned.length} allowed extension(s).`;
        } else {
          fb.className = "prefs-notice";
          fb.textContent = `Saved ${cleaned.length} allowed extension(s).`;
        }
      }
    });
    modal.querySelector("#pref-reset-exts")?.addEventListener("click", () => {
      const defs = [...(state.default_safe_extensions || [])];
      updateConfig({ allowed_file_extensions: defs });
      linkPreviewCache.clear();
      renderPrefsModal();
      const fb = modal.querySelector("#pref-ext-feedback");
      if (fb) {
        fb.className = "prefs-notice";
        fb.textContent = `Restored ${defs.length} default extensions.`;
      }
    });

    // Print events
    modal.querySelector("#pref-pr-light")?.addEventListener("change", (e) => {
      updateConfig({ print: { force_light: e.target.checked } });
    });
    modal.querySelector("#pref-pr-wrap")?.addEventListener("change", (e) => {
      updateConfig({ print: { wrap_code: e.target.checked } });
    });
    modal.querySelector("#pref-pr-fm")?.addEventListener("change", (e) => {
      updateConfig({ print: { include_frontmatter: e.target.checked } });
    });
    modal.querySelector("#pref-pr-scale-dec")?.addEventListener("click", () => {
      const next = Math.max(50, (print.font_scale || 100) - 10);
      updateConfig({ print: { font_scale: next } });
      renderPrefsModal();
      announce(`Print font scale ${next}%`);
    });
    modal.querySelector("#pref-pr-scale-reset")?.addEventListener("click", () => {
      updateConfig({ print: { font_scale: 100 } });
      renderPrefsModal();
      announce("Print font scale 100%");
    });
    modal.querySelector("#pref-pr-scale-inc")?.addEventListener("click", () => {
      const next = Math.min(200, (print.font_scale || 100) + 10);
      updateConfig({ print: { font_scale: next } });
      renderPrefsModal();
      announce(`Print font scale ${next}%`);
    });
    modal.querySelectorAll("[data-pref-margin]").forEach((btn) => {
      btn.addEventListener("click", () => {
        updateConfig({ print: { margins: btn.getAttribute("data-pref-margin") } });
        renderPrefsModal();
      });
    });

    // Windows events
    modal.querySelector("#pref-assoc")?.addEventListener("click", () => {
      postIpc("toggle_association");
    });
    modal.querySelector("#pref-default-apps")?.addEventListener("click", () => {
      postIpc("open_default_apps");
    });

    if (isInitialOpen) {
      activateModal(modal, "#prefs-close");
    } else if (restoreSelector) {
      const target = modal.querySelector(restoreSelector);
      if (target && !target.disabled && typeof target.focus === "function") {
        target.focus({ preventScroll: true });
      }
    }
  }

  function closeAboutModal() {
    const modal = document.getElementById("about-modal");
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal);
  }

  function openAboutModal() {
    const modal = document.getElementById("about-modal");
    if (!modal) return;
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    const ver = escapeHtml(state.app_version || "0.1.0");
    modal.innerHTML = `
      <div class="about-card">
        <div class="about-header">
          <div class="about-title-row">
            <h2 class="about-title">CaelMark</h2>
            <span class="about-version">v${ver}</span>
          </div>
          <button class="tb-btn" id="about-close" type="button" title="Close (Esc)" aria-label="Close about dialog">✕</button>
        </div>
        <p class="about-desc">Fast, lightweight, offline Markdown viewer with GitHub Flavored Markdown, KaTeX math, Mermaid diagrams, and native printing.</p>
        <div class="about-actions">
          <button class="about-btn about-btn-primary" id="btn-check-updates" type="button">Check for Updates…</button>
          <button class="about-btn" id="btn-about-repo" type="button">GitHub Repository</button>
        </div>
        <div class="about-update-status hidden" id="about-update-status" role="status" aria-live="polite"></div>
        <div class="about-credits">
          Licensed under MIT. Built with Rust, tao/wry (${isWindows ? "WebView2" : "WebKitGTK"}), comrak, syntect/two-face, ammonia, KaTeX, and Mermaid.
        </div>
      </div>
    `;
    modal.classList.remove("hidden");

    modal.onclick = (e) => {
      if (e.target === modal) closeAboutModal();
    };
    modal.querySelector("#about-close")?.addEventListener("click", () => closeAboutModal());
    modal.querySelector("#btn-about-repo")?.addEventListener("click", () => {
      if (state.repo_url) postIpc("open_external", { url: state.repo_url });
    });
    modal.querySelector("#btn-check-updates")?.addEventListener("click", () => {
      const btn = modal.querySelector("#btn-check-updates");
      const statusBox = modal.querySelector("#about-update-status");
      if (btn) btn.disabled = true;
      if (statusBox) {
        statusBox.className = "about-update-status";
        statusBox.textContent = "Checking GitHub Releases…";
      }
      postIpc("check_updates");
    });

    activateModal(modal, "#btn-check-updates");
  }

  window.__caelmarkUpdateResult = (res) => {
    const modal = document.getElementById("about-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    const btn = modal.querySelector("#btn-check-updates");
    const statusBox = modal.querySelector("#about-update-status");
    if (btn) btn.disabled = false;
    if (!statusBox || !res) return;

    const statusClass =
      res.status === "update_available"
        ? "about-update-status status-available"
        : res.status === "error"
          ? "about-update-status status-error"
          : "about-update-status";
    statusBox.className = statusClass;

    if (res.status === "update_available" && res.release_url) {
      statusBox.innerHTML = `
        <span>${escapeHtml(res.message || "Update available.")}</span>
        <div><button class="about-btn about-btn-primary" id="btn-open-release" type="button">View Release on GitHub</button></div>
      `;
      statusBox.querySelector("#btn-open-release")?.addEventListener("click", () => {
        postIpc("open_external", { url: res.release_url });
      });
    } else {
      statusBox.textContent = res.message || "Update check finished.";
    }
  };

  let paletteSelectedIndex = 0;
  let paletteFilteredItems = [];

  function closeCommandPalette(restoreFocus = true) {
    const modal = document.getElementById("palette-modal");
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    modal.classList.add("hidden");
    modal.innerHTML = "";
    paletteFilteredItems = [];
    paletteSelectedIndex = 0;
    if (wasOpen) deactivateModal(modal, restoreFocus);
  }

  function scorePaletteMatch(query, title, sub = "") {
    if (!query) return 1;
    const q = query.toLowerCase();
    const t = title.toLowerCase();
    const s = sub.toLowerCase();
    if (t === q) return 1000;
    if (t.startsWith(q)) return 800 - t.length;
    if (t.includes(` ${q}`) || t.includes(`/${q}`) || t.includes(`-${q}`)) return 650 - t.length;
    if (t.includes(q)) return 500 - t.indexOf(q);
    if (s.includes(q)) return 320 - s.indexOf(q);
    // Ordered subsequence fuzzy match against title + sub
    const hay = `${t} ${s}`;
    let qi = 0;
    let span = 0;
    for (let i = 0; i < hay.length && qi < q.length; i++) {
      if (hay[i] === q[qi]) {
        qi++;
      } else if (qi > 0) {
        span++;
      }
    }
    if (qi === q.length) {
      return Math.max(10, 200 - span);
    }
    return 0;
  }

  function buildPaletteItems(rawQuery) {
    const trimmed = rawQuery.trim();
    let mode = "all";
    let query = trimmed;
    if (trimmed.startsWith("#")) {
      mode = "headings";
      query = trimmed.slice(1).trim();
    } else if (trimmed.startsWith("@")) {
      mode = "themes";
      query = trimmed.slice(1).trim();
    } else if (trimmed.startsWith(">")) {
      mode = "commands";
      query = trimmed.slice(1).trim();
    }

    const candidates = [];
    const cfg = state.config;
    const tabs = state.tabs || [];

    if (!state.is_empty && (mode === "all" || mode === "headings")) {
      (state.toc || []).forEach((h) => {
        candidates.push({
          badge: `H${h.level}`,
          title: h.text,
          sub: `#${h.id}`,
          kind: "heading",
          run: () => {
            if (sourceMode) toggleSourceView(false);
            postIpc("push_anchor", { fragment: h.id, from_scroll_y: currentScrollY() });
            closeCommandPalette(false);
            scrollToAnchor(h.id, true, true);
          },
        });
      });
    }

    const seenFilePaths = new Set();
    if (!state.is_empty && workspaceTree && Array.isArray(workspaceTree.nodes) && mode === "all") {
      flattenWorkspaceFiles(workspaceTree.nodes).forEach((f) => {
        seenFilePaths.add(f.path.toLowerCase());
        candidates.push({
          badge: "File",
          title: f.name,
          sub: f.rel_path,
          kind: "file",
          run: (newTab) => {
            closeCommandPalette(false);
            if (newTab) {
              const bg = cfg.open_middle_click_in_background !== false;
              postIpc("open_path_new_tab", {
                path: f.path,
                background: bg,
                from_scroll_y: currentScrollY(),
                ...(bg ? {} : editorPayloadFields()),
              });
            } else {
              postIpc("open_path", { path: f.path, ...editorPayloadFields() });
            }
          },
        });
      });
    }

    if (mode === "all") {
      (cfg.recent_files || []).forEach((p) => {
        if (seenFilePaths.has(p.toLowerCase())) return;
        const name = p.split(/[\\/]/).pop() || p;
        candidates.push({
          badge: "Recent",
          title: name,
          sub: p,
          kind: "file",
          run: (newTab) => {
            closeCommandPalette(false);
            if (newTab) {
              const bg = cfg.open_middle_click_in_background !== false;
              postIpc("open_path_new_tab", {
                path: p,
                background: bg,
                from_scroll_y: currentScrollY(),
                ...(bg ? {} : editorPayloadFields()),
              });
            } else {
              postIpc("open_path", { path: p, ...editorPayloadFields() });
            }
          },
        });
      });
    }

    if (mode === "all" || mode === "commands") {
      const cmds = [
        {
          title: "New Untitled Document",
          sub: "Ctrl+N",
          restoreFocus: false,
          fn: () => openNewUntitledDocument(),
        },
        {
          title: "Open File…",
          sub: "Ctrl+O",
          restoreFocus: true,
          fn: () => postIpc("open_file_dialog", editorPayloadFields()),
        },
        {
          title: "New Tab",
          sub: "Ctrl+T",
          restoreFocus: false,
          fn: () => postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() }),
        },
      ];
      if (tabs.length >= 2) {
        const active = tabs.find((t) => t.active);
        if (active) {
          cmds.push({
            title: "Close Active Tab",
            sub: "Ctrl+W",
            restoreFocus: false,
            fn: () => postIpc("close_tab", { id: active.id, ...editorPayloadFields() }),
          });
        }
      }
      if (!state.is_empty) {
        cmds.push(
          {
            title: "Save",
            sub: "Ctrl+S",
            restoreFocus: true,
            fn: () => saveCurrentDocument(false),
          },
          {
            title: "Save As…",
            sub: "Ctrl+Shift+S",
            restoreFocus: true,
            fn: () => saveCurrentDocument(true),
          },
          {
            title: "Cycle View Mode (Read / Split / Edit)",
            sub: "Ctrl+E",
            restoreFocus: false,
            fn: () => cycleViewMode(),
          },
          {
            title: "View Mode: Read",
            sub: viewMode === "read" ? "Active" : "Read-only viewer",
            restoreFocus: true,
            fn: () => setViewMode("read"),
          },
          {
            title: "View Mode: Split (Editor + Preview)",
            sub: viewMode === "split" ? "Active" : "Side by side",
            restoreFocus: false,
            fn: () => setViewMode("split"),
          },
          {
            title: "View Mode: Edit",
            sub: viewMode === "edit" ? "Active" : "Full-width editor",
            restoreFocus: false,
            fn: () => setViewMode("edit"),
          },
          {
            title: "Find & Replace in Editor…",
            sub: "Ctrl+H",
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              openEditorFindBar(true);
            },
          },
          {
            title: "Toggle Outline / TOC",
            sub: "Ctrl+Shift+O",
            restoreFocus: true,
            fn: () => toggleToc(),
          },
          {
            title: "Toggle Workspace Files",
            sub: "Ctrl+Shift+E",
            restoreFocus: true,
            fn: () => toggleFilesSidebar(),
          },
          {
            title: sourceMode ? "View Rendered Document" : "View Source",
            sub: "Ctrl+U",
            restoreFocus: true,
            fn: () => toggleSourceView(),
          },
          {
            title: "Find in Page…",
            sub: "Ctrl+F",
            restoreFocus: false,
            fn: () => openFindBar(),
          },
          {
            title: "Reload Document",
            sub: "Ctrl+R",
            restoreFocus: true,
            fn: () => triggerManualReload(),
          },
          {
            title: "Export Standalone HTML…",
            sub: "HTML file",
            restoreFocus: true,
            fn: () => postIpc("export_html", editorPayloadFields()),
          },
          {
            title: "Print / Save as PDF…",
            sub: "Ctrl+P",
            restoreFocus: true,
            fn: () => setTimeout(() => triggerPrint(), 30),
          }
        );
      }
      cmds.push(
        {
          title: "Cycle Theme Mode (System / Light / Dark)",
          sub: "Ctrl+Shift+T",
          restoreFocus: true,
          fn: () => cycleTheme(),
        },
        {
          title: "Toggle Always on Top",
          sub: "Ctrl+Shift+P",
          restoreFocus: true,
          fn: () => toggleAlwaysOnTop(),
        },
        {
          title: "Zoom In",
          sub: "Ctrl+=",
          restoreFocus: true,
          fn: () => stepZoom(10),
        },
        {
          title: "Zoom Out",
          sub: "Ctrl+-",
          restoreFocus: true,
          fn: () => stepZoom(-10),
        },
        {
          title: "Reset Zoom (100%)",
          sub: "Ctrl+0",
          restoreFocus: true,
          fn: () => resetZoom(),
        },
        {
          title: cfg.toolbar_visible ? "Hide Toolbar" : "Show Toolbar",
          sub: "Ctrl+B",
          restoreFocus: true,
          fn: () => {
            const next = !state.config.toolbar_visible;
            updateConfig({ toolbar_visible: next });
            announce(next ? "Toolbar shown" : "Toolbar hidden");
          },
        },
        {
          title: "Toggle Fullscreen",
          sub: "F11",
          restoreFocus: true,
          fn: () => postIpc("toggle_fullscreen"),
        },
        {
          title: "Preferences…",
          sub: "Ctrl+,",
          restoreFocus: false,
          fn: () => openPrefsModal(),
        },
        {
          title: "About CaelMark",
          sub: "Version & updates",
          restoreFocus: false,
          fn: () => openAboutModal(),
        }
      );

      cmds.forEach((c) => {
        candidates.push({
          badge: "Cmd",
          title: c.title,
          sub: c.sub,
          kind: "command",
          run: () => {
            closeCommandPalette(c.restoreFocus);
            c.fn();
          },
        });
      });
    }

    if (mode === "all" || mode === "themes") {
      const themesList = (state.themes && state.themes.length > 0)
        ? state.themes
        : [{ id: "default", name: "Default", is_user: false }];
      themesList.forEach((t) => {
        const active = (cfg.color_theme || "default") === t.id;
        candidates.push({
          badge: "Theme",
          title: `Theme: ${t.name}`,
          sub: active ? "Active" : t.id,
          kind: "theme",
          run: () => {
            const themeLink = document.getElementById("theme-css");
            if (themeLink) {
              themeLink.href = `${mdappOrigin}/theme.css?id=${encodeURIComponent(t.id)}&v=${Date.now()}`;
            }
            updateConfig({ color_theme: t.id });
            if (state.has_mermaid) {
              setTimeout(() => renderMermaid(), 60);
            }
            closeCommandPalette(true);
            announce(`Color theme: ${t.name}`);
          },
        });
      });
    }

    const scored = [];
    candidates.forEach((item) => {
      const score = scorePaletteMatch(query, item.title, item.sub);
      if (score > 0) {
        scored.push({ item, score });
      }
    });
    if (query) {
      scored.sort((a, b) => b.score - a.score);
    }
    return scored.slice(0, 50).map((s) => s.item);
  }

  function renderPaletteResults() {
    const modal = document.getElementById("palette-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    const input = modal.querySelector("#palette-input");
    const list = modal.querySelector("#palette-list");
    const status = modal.querySelector("#palette-status");
    if (!input || !list) return;

    paletteFilteredItems = buildPaletteItems(input.value);
    if (paletteSelectedIndex >= paletteFilteredItems.length) {
      paletteSelectedIndex = 0;
    }

    if (paletteFilteredItems.length === 0) {
      list.innerHTML = `<div class="palette-empty">No matching results.</div>`;
      input.removeAttribute("aria-activedescendant");
      if (status) status.textContent = "No matching results";
      return;
    }

    list.innerHTML = paletteFilteredItems
      .map((item, idx) => {
        const selected = idx === paletteSelectedIndex;
        return `<button class="palette-item ${selected ? "selected" : ""}" id="pal-opt-${idx}" type="button" role="option" aria-selected="${selected ? "true" : "false"}" data-pal-idx="${idx}">
          <span class="palette-item-main">
            <span class="palette-badge">${escapeHtml(item.badge)}</span>
            <span class="palette-title">${escapeHtml(item.title)}</span>
          </span>
          ${item.sub ? `<span class="palette-sub">${escapeHtml(item.sub)}</span>` : ""}
        </button>`;
      })
      .join("");

    const activeOpt = list.querySelector(`#pal-opt-${paletteSelectedIndex}`);
    if (activeOpt) {
      input.setAttribute("aria-activedescendant", activeOpt.id);
      activeOpt.scrollIntoView({ block: "nearest" });
    }
    if (status) {
      status.textContent = `${paletteFilteredItems.length} ${paletteFilteredItems.length === 1 ? "result" : "results"}`;
    }

    list.querySelectorAll(".palette-item").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        const idx = Number(btn.getAttribute("data-pal-idx"));
        const item = paletteFilteredItems[idx];
        if (item) item.run(e.ctrlKey || e.metaKey);
      });
    });
  }

  function updatePaletteSelection(nextIdx) {
    const modal = document.getElementById("palette-modal");
    if (!modal || paletteFilteredItems.length === 0) return;
    paletteSelectedIndex =
      ((nextIdx % paletteFilteredItems.length) + paletteFilteredItems.length) %
      paletteFilteredItems.length;
    const input = modal.querySelector("#palette-input");
    const list = modal.querySelector("#palette-list");
    if (!list) return;
    list.querySelectorAll(".palette-item").forEach((el, idx) => {
      const sel = idx === paletteSelectedIndex;
      el.classList.toggle("selected", sel);
      el.setAttribute("aria-selected", sel ? "true" : "false");
    });
    const activeOpt = list.querySelector(`#pal-opt-${paletteSelectedIndex}`);
    if (activeOpt) {
      input?.setAttribute("aria-activedescendant", activeOpt.id);
      activeOpt.scrollIntoView({ block: "nearest" });
    }
  }

  function openCommandPalette(initialPrefix = "") {
    const modal = document.getElementById("palette-modal");
    if (!modal) return;
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    if (!state.is_empty && !workspaceLoaded && !workspaceLoading) {
      requestWorkspaceFiles();
    }

    paletteSelectedIndex = 0;
    modal.innerHTML = `
      <div class="palette-card">
        <div class="palette-input-wrap">
          <input id="palette-input" type="text" placeholder="Type to search headings, files, themes, or commands…" value="${escapeHtml(initialPrefix)}" autocomplete="off" spellcheck="false" role="combobox" aria-label="Command palette" aria-expanded="true" aria-controls="palette-list" aria-autocomplete="list">
          <div class="palette-hint" aria-hidden="true">
            <span><code>#</code> headings</span>
            <span><code>@</code> themes</span>
            <span><code>&gt;</code> commands</span>
            <span><code>Ctrl+Enter</code> open file in new tab</span>
          </div>
        </div>
        <div class="palette-list" id="palette-list" role="listbox" aria-label="Command palette results"></div>
        <div class="sr-only" id="palette-status" role="status" aria-live="polite" aria-atomic="true"></div>
      </div>
    `;
    modal.classList.remove("hidden");

    modal.onclick = (e) => {
      if (e.target === modal) closeCommandPalette(true);
    };

    const input = modal.querySelector("#palette-input");
    input?.addEventListener("input", () => {
      paletteSelectedIndex = 0;
      renderPaletteResults();
    });
    input?.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        updatePaletteSelection(paletteSelectedIndex + 1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        updatePaletteSelection(paletteSelectedIndex - 1);
      } else if (e.key === "PageDown") {
        e.preventDefault();
        updatePaletteSelection(paletteSelectedIndex + 8);
      } else if (e.key === "PageUp") {
        e.preventDefault();
        updatePaletteSelection(paletteSelectedIndex - 8);
      } else if (e.key === "Enter") {
        e.preventDefault();
        const chosen = paletteFilteredItems[paletteSelectedIndex];
        if (chosen) chosen.run(e.ctrlKey || e.metaKey);
      }
    });

    renderPaletteResults();
    activateModal(modal, "#palette-input");
  }

  function wireShortcuts() {
    document.addEventListener("click", () => {
      closePopover();
      closeContextMenu();
    });

    document.addEventListener("keydown", (e) => {
      const ctrl = e.ctrlKey && !e.altKey;
      const key = e.key.toLowerCase();

      if (e.key === "Escape") {
        const palette = document.getElementById("palette-modal");
        if (palette && !palette.classList.contains("hidden")) {
          closeCommandPalette(true);
          return;
        }
        const prefs = document.getElementById("prefs-modal");
        if (prefs && !prefs.classList.contains("hidden")) {
          closePrefsModal();
          return;
        }
        const about = document.getElementById("about-modal");
        if (about && !about.classList.contains("hidden")) {
          closeAboutModal();
          return;
        }
        const lb = document.getElementById("lightbox");
        if (lb && !lb.classList.contains("hidden")) {
          closeLightbox();
          return;
        }
        const cm = document.getElementById("context-menu");
        if (cm && !cm.classList.contains("hidden")) {
          closeContextMenu(true);
          return;
        }
        if (activePopover) {
          closePopover(true);
          return;
        }
        const edFind = document.getElementById("editor-find-bar");
        if (edFind && !edFind.classList.contains("hidden")) {
          closeEditorFindBar(true);
          return;
        }
        const findBar = document.getElementById("find-bar");
        if (findBar && !findBar.classList.contains("hidden")) {
          closeFindBar(true);
          return;
        }
      }
      if (activeModalEl) return;
      const inEditor = Boolean(editorTextarea && document.activeElement === editorTextarea);
      const inEditorArea =
        inEditor ||
        Boolean(
          editorFindBar &&
            document.activeElement instanceof Node &&
            editorFindBar.contains(document.activeElement)
        );
      const inEditable =
        e.target instanceof HTMLElement &&
        Boolean(e.target.closest("input, textarea, select, [contenteditable]"));
      if (ctrl && !e.shiftKey && key === "n") {
        e.preventDefault();
        openNewUntitledDocument();
        return;
      }
      if (ctrl && !e.shiftKey && key === "e") {
        e.preventDefault();
        cycleViewMode();
        return;
      }
      if (ctrl && !e.shiftKey && key === "s") {
        e.preventDefault();
        saveCurrentDocument(false);
        return;
      }
      if (ctrl && e.shiftKey && key === "s") {
        e.preventDefault();
        saveCurrentDocument(true);
        return;
      }
      if (inEditor && ctrl && !e.shiftKey && key === "b") {
        e.preventDefault();
        wrapEditorSelection("**", "**", "bold text");
        return;
      }
      if (inEditor && ctrl && !e.shiftKey && key === "i") {
        e.preventDefault();
        wrapEditorSelection("*", "*", "italic text");
        return;
      }
      if (inEditor && ctrl && e.shiftKey && key === "c") {
        e.preventDefault();
        toggleEditorCode();
        return;
      }
      if (inEditor && ctrl && e.shiftKey && key === "k") {
        e.preventDefault();
        insertEditorLink();
        return;
      }
      if (ctrl && !e.shiftKey && key === "h" && !state.is_empty && (!inEditable || inEditorArea)) {
        e.preventDefault();
        if (viewMode === "read") setViewMode("split", { skipFocus: true });
        openEditorFindBar(true);
        return;
      }
      if (e.key === "F11" || (ctrl && !e.shiftKey && key === "b")) {
        e.preventDefault();
        if (e.key === "F11") {
          postIpc("toggle_fullscreen");
        } else {
          const next = !state.config.toolbar_visible;
          updateConfig({ toolbar_visible: next });
          announce(next ? "Toolbar shown" : "Toolbar hidden");
        }
        return;
      }
      if (ctrl && !e.shiftKey && key === "o") {
        e.preventDefault();
        postIpc("open_file_dialog", editorPayloadFields());
        return;
      }
      if (ctrl && !e.shiftKey && e.key === ",") {
        e.preventDefault();
        const prefs = document.getElementById("prefs-modal");
        if (prefs && !prefs.classList.contains("hidden")) {
          closePrefsModal();
        } else {
          openPrefsModal();
        }
        return;
      }
      if (ctrl && !e.shiftKey && key === "k") {
        e.preventDefault();
        const palette = document.getElementById("palette-modal");
        if (palette && !palette.classList.contains("hidden")) {
          closeCommandPalette(true);
        } else {
          openCommandPalette();
        }
        return;
      }
      if (ctrl && e.shiftKey && key === "o") {
        e.preventDefault();
        toggleToc();
        return;
      }
      if (ctrl && e.shiftKey && key === "e") {
        e.preventDefault();
        toggleFilesSidebar();
        return;
      }
      if (ctrl && !e.shiftKey && key === "u") {
        e.preventDefault();
        toggleSourceView();
        return;
      }
      if (ctrl && !e.shiftKey && key === "f") {
        e.preventDefault();
        if (inEditorArea) {
          openEditorFindBar(false);
        } else {
          openFindBar();
        }
        return;
      }
      if (ctrl && !e.shiftKey && key === "p") {
        e.preventDefault();
        triggerPrint();
        return;
      }
      if (e.key === "F5" || (ctrl && !e.shiftKey && key === "r")) {
        e.preventDefault();
        triggerManualReload();
        return;
      }
      if (ctrl && e.shiftKey && key === "t") {
        e.preventDefault();
        cycleTheme();
        return;
      }
      if (ctrl && e.shiftKey && key === "p") {
        e.preventDefault();
        toggleAlwaysOnTop();
        return;
      }
      if (ctrl && !e.shiftKey && key === "t") {
        e.preventDefault();
        postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() });
        return;
      }
      if (ctrl && !e.shiftKey && key === "w") {
        const tabs = state.tabs || [];
        if (tabs.length >= 2) {
          e.preventDefault();
          const active = tabs.find((t) => t.active);
          if (active) postIpc("close_tab", { id: active.id, ...editorPayloadFields() });
          return;
        }
      }
      if (ctrl && e.key === "Tab") {
        const tabs = state.tabs || [];
        if (tabs.length >= 2) {
          e.preventDefault();
          const curIdx = tabs.findIndex((t) => t.active);
          if (curIdx >= 0) {
            const delta = e.shiftKey ? -1 : 1;
            const nextIdx = (curIdx + delta + tabs.length) % tabs.length;
            postIpc("switch_tab", {
              id: tabs[nextIdx].id,
              from_scroll_y: currentScrollY(),
              ...editorPayloadFields(),
            });
          }
          return;
        }
      }
      if (ctrl && (e.key === "=" || e.key === "+")) {
        e.preventDefault();
        stepZoom(10);
        return;
      }
      if (ctrl && e.key === "-") {
        e.preventDefault();
        stepZoom(-10);
        return;
      }
      if (ctrl && e.key === "0") {
        e.preventDefault();
        resetZoom();
        return;
      }
      if (
        e.key === "BrowserBack" ||
        (!inEditable && e.altKey && !e.ctrlKey && e.key === "ArrowLeft")
      ) {
        e.preventDefault();
        navigateHistory("back");
        return;
      }
      if (
        e.key === "BrowserForward" ||
        (!inEditable && e.altKey && !e.ctrlKey && e.key === "ArrowRight")
      ) {
        e.preventDefault();
        navigateHistory("forward");
      }
    });

    window.addEventListener("mousedown", (e) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    });

    window.addEventListener("auxclick", (e) => {
      if (e.button === 3 || e.button === 4) {
        e.preventDefault();
      }
    });

    window.addEventListener("mouseup", (e) => {
      if (e.button === 3) {
        e.preventDefault();
        navigateHistory("back");
      } else if (e.button === 4) {
        e.preventDefault();
        navigateHistory("forward");
      }
    });

    window.addEventListener(
      "wheel",
      (e) => {
        if (e.ctrlKey) {
          e.preventDefault();
          stepZoom(e.deltaY < 0 ? 10 : -10);
        }
      },
      { passive: false }
    );
  }

  function patchPreviewDom(payload, preserveScroll = true) {
    const pane = document.getElementById("reader-pane");
    const scrollTop = pane ? pane.scrollTop : 0;

    linkPreviewCache.clear();
    hideLinkPreview();
    clearFindMarks();
    state.toc = payload.toc || [];
    state.frontmatter = payload.frontmatter || [];
    state.has_math = !!payload.has_math;
    state.has_mermaid = !!payload.has_mermaid;
    if (typeof payload.word_count === "number") {
      state.word_count = payload.word_count;
    }
    if (typeof payload.reading_minutes === "number") {
      state.reading_minutes = payload.reading_minutes;
    }

    const docContent = document.getElementById("doc-content");
    if (docContent) {
      if (viewMode === "split") lockScrollSync("editor");
      docContent.innerHTML = payload.html_body || "";
    }
    invalidateSourceposCache();
    renderFrontmatter();
    const sidebar = document.getElementById("toc-sidebar");
    const editingWsFilter =
      document.activeElement instanceof HTMLElement &&
      document.activeElement.id === "ws-filter";
    if (!editingWsFilter && sidebar && (state.config.sidebar_tab || "outline") === "outline") {
      renderToc();
    }
    renderDocStats();
    enhanceHeadingAnchors();
    enhanceCodeBlocks();
    markZoomableMedia();

    if (state.has_math) {
      if (window.katex) {
        renderMath();
      } else if (!katexRenderPending) {
        katexRenderPending = true;
        loadVendorAsset("katex")
          .then(() => {
            katexRenderPending = false;
            renderMath();
          })
          .catch(() => {
            katexRenderPending = false;
          });
      }
    }
    if (state.has_mermaid) {
      if (window.mermaid) {
        renderMermaid();
      } else if (!mermaidRenderPending) {
        mermaidRenderPending = true;
        loadVendorAsset("mermaid")
          .then(() => {
            mermaidRenderPending = false;
            renderMermaid();
          })
          .catch(() => {
            mermaidRenderPending = false;
          });
      }
    }

    const findBar = document.getElementById("find-bar");
    if (findBar && !findBar.classList.contains("hidden")) {
      runFind(document.getElementById("find-input")?.value || "");
    }

    if (preserveScroll && pane) {
      requestAnimationFrame(() => {
        pane.scrollTop = scrollTop;
      });
    }
  }

  window.__caelmarkPreviewPatched = (payload) => {
    if (!payload) return;
    if (payload.seq !== previewReqSeq || payload.tab_id !== activeTabId()) {
      return;
    }
    patchPreviewDom(payload, false);
    if (pendingPrintAfterPreview) {
      pendingPrintAfterPreview = false;
      if (pendingPrintTimer) {
        clearTimeout(pendingPrintTimer);
        pendingPrintTimer = 0;
      }
      requestAnimationFrame(() => runPrintNow());
    }
  };

  window.__caelmarkPreviewError = (message) => {
    if (pendingPrintAfterPreview) {
      pendingPrintAfterPreview = false;
      if (pendingPrintTimer) {
        clearTimeout(pendingPrintTimer);
        pendingPrintTimer = 0;
      }
    }
    announce(message || "Preview update failed");
  };

  window.__caelmarkDirtyState = (payload) => {
    if (!payload) return;
    if (Array.isArray(payload.tabs)) state.tabs = payload.tabs;
    if (typeof payload.dirty === "boolean") state.dirty = payload.dirty;
    if (typeof payload.file_name === "string" && payload.file_name) {
      state.file_name = payload.file_name;
    }
    updateDocumentTitle();
    renderTabBar();
    renderToolbar();
    updateEditorStatus();
  };

  window.__caelmarkSaveComplete = (payload) => {
    if (!payload) return;
    if (Array.isArray(payload.tabs)) state.tabs = payload.tabs;
    if (payload.tab_id === activeTabId()) {
      state.file_path = payload.file_path || state.file_path;
      state.file_name = payload.file_name || state.file_name;
      state.is_untitled = false;
      state.external_conflict = false;
      if (payload.line_ending) state.line_ending = payload.line_ending;
      if (typeof payload.has_bom === "boolean") state.has_bom = payload.has_bom;
      const matchesLatest =
        typeof payload.saved_draft_seq === "number"
          ? payload.saved_draft_seq === editorDraftSeq
          : !payload.dirty;
      if (matchesLatest) {
        state.dirty = false;
        if (editorInitialized && editorTextarea) {
          savedBaselineLf = normalizeLf(editorTextarea.value);
        }
        announce(`Saved ${state.file_name}`);
      } else {
        state.dirty = true;
        postIpc("set_dirty", { tab_id: activeTabId(), dirty: true });
        announce(`Saved earlier snapshot of ${state.file_name}; newer edits remain unsaved`);
      }
      renderConflictBanner();
      renderDocStats();
      updateDocumentTitle();
      updateEditorStatus();
    }
    renderTabBar();
    renderToolbar();
  };

  window.__caelmarkExternalConflict = (active) => {
    state.external_conflict = !!active;
    renderConflictBanner();
  };

  window.__caelmarkRequestClose = (token) => {
    postIpc("close_window", {
      token,
      scroll_y: currentScrollY(),
      ...editorPayloadFields(),
    });
  };

  window.__caelmarkFlushForAction = (token) => {
    postIpc("flush_for_action", {
      token,
      ...editorPayloadFields(),
    });
  };

  window.__caelmarkLiveReload = (payload) => {
    if (previewDebounceTimer) {
      clearTimeout(previewDebounceTimer);
      previewDebounceTimer = 0;
    }
    state.raw_markdown = payload.raw_markdown;
    const nextLf = normalizeLf(payload.raw_markdown || "");
    if (editorInitialized) {
      savedBaselineLf = nextLf;
    }
    if (typeof payload.dirty === "boolean") state.dirty = payload.dirty;
    if (typeof payload.external_conflict === "boolean") {
      state.external_conflict = payload.external_conflict;
    }
    if (payload.line_ending) state.line_ending = payload.line_ending;
    if (typeof payload.has_bom === "boolean") state.has_bom = payload.has_bom;

    patchPreviewDom(payload, true);
    renderConflictBanner();
    updateDocumentTitle();
    renderTabBar();
    renderToolbar();
    if (sourceMode) renderSourceView();
    if (editorInitialized && editorTextarea && payload.force_update_editor) {
      const selStart = editorTextarea.selectionStart;
      const selEnd = editorTextarea.selectionEnd;
      const prevScroll = editorTextarea.scrollTop;
      editorTextarea.value = nextLf;
      editorTextarea.setSelectionRange(
        Math.min(selStart, nextLf.length),
        Math.min(selEnd, nextLf.length)
      );
      editorTextarea.scrollTop = prevScroll;
      if (editorGutter) editorGutter.scrollTop = prevScroll;
      editorDraftSeq++;
      updateEditorGutterFast();
      updateEditorStatus();
    }
    announce("Document reloaded");
  };

  window.__caelmarkSystemTheme = (isDark) => {
    state.system_dark = !!isDark;
    const prev = document.documentElement.getAttribute("data-theme");
    applyConfigStyles();
    const next = document.documentElement.getAttribute("data-theme");
    if (prev !== next && state.has_mermaid) {
      renderMermaid();
    }
  };

  window.__caelmarkFonts = (fonts) => {
    cachedFonts = fonts;
    const prefs = document.getElementById("prefs-modal");
    if (prefs && !prefs.classList.contains("hidden") && prefsTab === "reading") {
      renderPrefsModal();
    }
  };

  window.__caelmarkAssocStatus = (isAssoc) => {
    state.is_associated = !!isAssoc;
    if (state.is_empty) {
      renderEmptyState();
    }
    const prefs = document.getElementById("prefs-modal");
    if (prefs && !prefs.classList.contains("hidden") && prefsTab === "windows") {
      renderPrefsModal();
    }
  };

  window.__caelmarkLinkPreview = (payload) => {
    if (!payload || !payload.href) return;
    linkPreviewCache.set(payload.href, {
      kind: payload.kind || "markdown",
      label: payload.label || payload.href,
    });
    if (payload.href === hoveredHref && payload.seq === linkPreviewSeq) {
      showLinkPreview(hoveredAnchorEl, payload.kind, payload.label);
    }
  };

  window.__caelmarkDragState = (active) => {
    const overlay = document.getElementById("drop-overlay");
    if (overlay) {
      overlay.classList.toggle("hidden", !active);
    }
  };

  window.__caelmarkWorkspaceTree = (tree) => {
    workspaceTree = tree;
    workspaceLoaded = true;
    workspaceLoading = false;

    if (tree && tree.root_path && state.file_path) {
      const rootLower = tree.root_path.replace(/[\\/]+$/, "").toLowerCase();
      const fileLower = state.file_path.toLowerCase();
      if (fileLower.startsWith(rootLower)) {
        const rel = state.file_path
          .slice(tree.root_path.length)
          .replace(/^[\\/]+/, "")
          .replace(/\\/g, "/");
        const parts = rel.split("/");
        let acc = "";
        for (let i = 0; i < parts.length - 1; i++) {
          acc = acc ? `${acc}/${parts[i]}` : parts[i];
          wsExpandedDirs.add(acc);
        }
      }
    }

    if (!state.is_empty && (state.config.sidebar_tab || "outline") === "files") {
      const rootEl = document.getElementById("ws-root-name");
      if (rootEl && tree) {
        const badgeHtml = tree.is_git_root ? `<span class="ws-badge">git</span>` : "";
        rootEl.title = tree.root_path || "";
        rootEl.innerHTML = `<span>${escapeHtml(tree.root_name || "Workspace")}</span>${badgeHtml}`;
      }
      const treeContainer = document.getElementById("ws-tree-container");
      if (treeContainer) {
        renderWorkspaceTreeList(treeContainer);
      } else {
        renderToc();
      }
    }

    const palette = document.getElementById("palette-modal");
    if (palette && !palette.classList.contains("hidden")) {
      renderPaletteResults();
    }
  };

  window.__caelmarkRecentFiles = (list) => {
    state.config.recent_files = Array.isArray(list) ? list : [];
    if (state.is_empty) {
      renderEmptyState();
    }
    if (activePopover && activePopover.kind === "menu_file") {
      openPopover("menu_file", activePopover.anchorId);
    }
  };

  window.__caelmarkTabsUpdated = (tabs) => {
    if (!Array.isArray(tabs)) return;
    state.tabs = tabs;
    renderTabBar();
  };

  window.__caelmarkClearLinkCache = () => {
    linkPreviewCache.clear();
  };

  window.__caelmarkHistoryState = (payload) => {
    if (!payload) return;
    state.can_back = !!payload.can_back;
    state.can_forward = !!payload.can_forward;
    renderToolbar();
  };

  window.__caelmarkHistoryJump = (payload) => {
    if (!payload) return;
    state.can_back = !!payload.can_back;
    state.can_forward = !!payload.can_forward;
    renderToolbar();
    if (sourceMode) {
      toggleSourceView(false);
    }
    const pane = document.getElementById("reader-pane");
    const behavior = prefersReducedMotion() ? "auto" : "smooth";
    if (typeof payload.scroll_y === "number" && pane) {
      document.documentElement.scrollTop = 0;
      document.body.scrollTop = 0;
      pane.scrollTo({ top: Math.max(0, payload.scroll_y), behavior });
    } else if (payload.fragment) {
      scrollToAnchor(payload.fragment, true, true);
    } else if (pane) {
      pane.scrollTo({ top: 0, behavior });
    }
  };

  window.addEventListener("beforeunload", () => {
    if (!state.is_empty && state.file_path) {
      const pane = document.getElementById("reader-pane");
      try {
        sessionStorage.setItem(
          "caelmark_reload_state",
          JSON.stringify({
            path: state.file_path,
            scrollTop: pane ? pane.scrollTop : 0,
            sourceMode,
          })
        );
      } catch (_) {}
    }
  });

  // Boot
  applyConfigStyles();
  renderToolbar();
  renderTabBar();
  wireShortcuts();
  wireContextMenu();
  wireSidebarResizer();
  document.getElementById("skip-link")?.addEventListener("click", (e) => {
    e.preventDefault();
    const pane = document.getElementById("reader-pane");
    if (pane) {
      pane.focus({ preventScroll: true });
      pane.scrollTop = 0;
    }
  });

  if (state.is_empty) {
    renderEmptyState();
  } else {
    renderToc();
    renderFrontmatter();
    renderDocStats();
    initFindBar();
    enhanceHeadingAnchors();
    enhanceCodeBlocks();
    markZoomableMedia();
    wireDocumentLinks();
    wireTocScrollSpy();
    if (state.has_math) renderMath();
    if (state.has_mermaid) renderMermaid();
    if (state.external_conflict) renderConflictBanner();
    if (viewMode !== "read") {
      setViewMode(viewMode, { force: true, skipIpc: true, silent: true, skipFocus: false });
    }

    let restoredReload = false;
    try {
      const params = new URLSearchParams(window.location.search);
      if (params.get("reloaded") === "1") {
        spinReloadButton();
      }
      if (params.get("preserve") === "1") {
        const rawSaved = sessionStorage.getItem("caelmark_reload_state");
        sessionStorage.removeItem("caelmark_reload_state");
        if (rawSaved) {
          const saved = JSON.parse(rawSaved);
          if (saved && saved.path === state.file_path) {
            restoredReload = true;
            if (saved.sourceMode) {
              toggleSourceView(true);
            }
            const pane = document.getElementById("reader-pane");
            if (pane && typeof saved.scrollTop === "number") {
              requestAnimationFrame(() => {
                pane.scrollTop = saved.scrollTop;
              });
            }
          }
        }
      }
    } catch (_) {}

    if (!restoredReload) {
      if (window.location.hash) {
        const targetId = window.location.hash.slice(1);
        requestAnimationFrame(() => {
          scrollToAnchor(targetId, false);
        });
      } else {
        try {
          const scrollParam = new URLSearchParams(window.location.search).get("scroll");
          if (scrollParam !== null) {
            const y = Number(scrollParam);
            const pane = document.getElementById("reader-pane");
            if (pane && Number.isFinite(y) && y > 0) {
              requestAnimationFrame(() => {
                pane.scrollTop = y;
              });
            }
          }
        } catch (_) {}
      }
    }
  }

  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      postIpc("app_ready");
    });
  });
})();
