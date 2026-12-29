(() => {
  "use strict";

  const scriptNonce = document.currentScript ? document.currentScript.nonce || "" : "";
  const stateEl =
    document.querySelector("head > #app-state") || document.getElementById("app-state");
  if (!stateEl) return;

  const state = JSON.parse(stateEl.textContent || "{}");
  stateEl.textContent = "";
  const isWindows = (state.platform || "windows") === "windows";
  const fileManagerLabel = isWindows ? "Explorer" : "File Manager";
  function tStr(key, vars, fallback) {
    const i18n = window.CaelI18n;
    if (i18n && typeof i18n.t === "function") {
      const val = i18n.t(key, vars);
      if (typeof val === "string" && val !== key) return val;
    }
    const base = typeof fallback === "string" ? fallback : key;
    if (vars && typeof vars === "object") {
      return base.replace(/\{([A-Za-z0-9_]+)\}/g, (match, name) =>
        Object.hasOwn(vars, name) ? String(vars[name]) : match,
      );
    }
    return base;
  }
  function fmtNum(n, opts) {
    const num = Number(n);
    if (!Number.isFinite(num)) return String(n ?? "");
    const i18n = window.CaelI18n;
    if (i18n && typeof i18n.formatNumber === "function") {
      return i18n.formatNumber(num, opts);
    }
    try {
      const loc = i18n?.getLocale?.() || document.documentElement.lang || "en-US";
      return new Intl.NumberFormat(loc, opts || undefined).format(num);
    } catch (_err) {
      return String(num);
    }
  }
  function activeLocaleTag() {
    return window.CaelI18n?.getLocale?.() || document.documentElement.lang || "en-US";
  }
  function isRtl() {
    return document.documentElement.dir === "rtl";
  }
  function makeCollator() {
    if (typeof Intl !== "undefined" && typeof Intl.Collator === "function") {
      try {
        return new Intl.Collator(activeLocaleTag(), { sensitivity: "base", numeric: true });
      } catch (_err) {
        return null;
      }
    }
    return null;
  }
  function themeDisplayName(theme) {
    if (!theme || typeof theme !== "object") {
      return typeof theme === "string" ? theme : "";
    }
    const fallback = String(theme.name || theme.id || "");
    if (theme.is_user) return fallback;
    const id = typeof theme.id === "string" ? theme.id : "";
    if (id === "default") {
      return tStr("common.theme.default", null, fallback || "Default");
    }
    if (id === "high-contrast") {
      return tStr("common.theme.high_contrast", null, fallback || "High Contrast");
    }
    return fallback;
  }
  function orderThemes(themes) {
    if (!Array.isArray(themes)) return [];
    const list = themes.filter((t) => t && typeof t === "object" && typeof t.id === "string");
    const collator = makeCollator();
    return list.slice().sort((a, b) => {
      const aDef = a.id === "default";
      const bDef = b.id === "default";
      if (aDef !== bDef) return aDef ? -1 : 1;
      const aUser = Boolean(a.is_user);
      const bUser = Boolean(b.is_user);
      if (aUser !== bUser) return aUser ? 1 : -1;
      const la = themeDisplayName(a);
      const lb = themeDisplayName(b);
      if (collator) return collator.compare(la, lb);
      return la.localeCompare(lb);
    });
  }
  function resolveLocaleNativeName(availableLocales, code) {
    if (!code) return "";
    const target = String(code).toLowerCase();
    const exact = availableLocales.find(
      (entry) => entry && typeof entry.code === "string" && entry.code.toLowerCase() === target,
    );
    if (exact) return String(exact.native_name || exact.name || exact.code);
    const base = target.split("-")[0];
    if (base) {
      const prefix = availableLocales.find(
        (entry) =>
          entry &&
          typeof entry.code === "string" &&
          entry.code.toLowerCase().split("-")[0] === base,
      );
      if (prefix) return String(prefix.native_name || prefix.name || prefix.code);
    }
    return String(code);
  }
  function themeModeLabel(mode) {
    if (mode === "light") return tStr("common.toolbar.theme_light", null, "Light");
    if (mode === "dark") return tStr("common.toolbar.theme_dark", null, "Dark");
    return tStr("common.toolbar.theme_system", null, "System");
  }
  if (state.i18n && window.CaelI18n && typeof window.CaelI18n.init === "function") {
    window.CaelI18n.init(state.i18n);
  }
  const mdfileOrigin =
    state.mdfile_origin === "mdfile://localhost" ? "mdfile://localhost" : "http://mdfile.localhost";
  const mdfileBaseUrl = new URL(mdfileOrigin);
  let sourceMode = false;
  let isExportPdfMode = false;
  try {
    isExportPdfMode = new URLSearchParams(window.location.search).get("export_pdf") === "1";
  } catch (_) {}
  let rawMarkdownLoaded = state.raw_markdown_loaded !== false;
  let rawMarkdownReqSeq = 0;
  const rawMarkdownCallbacks = [];
  let lastRemoteBannerCount = -1;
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
  let edStatusTypewriterBtn = null;
  let edStatusDiffBtn = null;
  let edStatusEolEl = null;
  let edStatusStateEl = null;
  let editorFindBar = null;
  let editorFindMatches = [];
  let editorFindIndex = -1;
  let editorFindCase = false;
  let zenMode = false;
  let wsSearchQuery = "";
  let wsSearchCase = false;
  let wsSearchSeq = 0;
  let wsSearchResult = null;
  let wsSearchLoading = false;
  let wsSearchTimer = 0;
  let backlinksList = null;
  let backlinksLoading = false;
  let toastTimer = 0;
  let latestMemMetrics = null;
  let metricsPollTimer = 0;
  let editorMirrorEl = null;
  let editorWrapMeasureTimer = 0;
  let editorLineOffsets = null;
  let editorLineStarts = null;
  let editorLineStartsText = null;
  let editorVirtSpacer = null;
  let editorVirtWindow = null;
  let editorVirtLastRange = "";
  let editorMetricsCache = null;
  let editorTabMovesFocus = false;
  let editorEscArmed = false;
  let editorStatusRaf = 0;
  let pendingTypewriterCenter = false;
  let lastEditorStatusKey = "";
  let previewDirtyInEditMode = false;
  let previewDebounceTimer = 0;
  let findRehighlightTimer = 0;
  let previewReqSeq = 0;
  let sourceposCache = null;
  let tocHeadingElsCache = null;
  let lastActiveTocId = null;
  let lastActiveTocBtn = null;
  let lastTocSignature = JSON.stringify(state.toc || []);
  let findInputTimer = 0;
  let findMatchesCapped = false;
  const mermaidSvgCache = new Map();
  let scrollSyncSource = null;
  let scrollSyncTimer = 0;
  let katexLoadPromise = null;
  let mermaidLoadPromise = null;
  let copyListenerWired = false;
  let activePopover = null;
  let popoverReturnAnchorId = null;
  let popoverReturnFocus = null;
  let contextMenuReturnFocus = null;
  let findReturnFocus = null;
  let modalReturnFocus = null;
  let activeModalEl = null;
  let activeModalKeyHandler = null;
  let cachedFonts = null;
  let cachedUserFonts =
    state.user_fonts && typeof state.user_fonts === "object"
      ? state.user_fonts
      : { generation: 0, families: [], faces: [], warnings: [] };
  const loadedUserFontFaces = [];
  const USER_FONT_ID_RE = /^[a-z0-9-]+$/;
  const FONT_WEIGHT_RE = /^[0-9]{3}(?: [0-9]{3})?$/;
  const FORBIDDEN_FONT_CHARS_RE = /[;{}\\"'<>`]/;
  const BIDI_CONTROL_FONT_RE = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;

  function stripFontControlChars(str) {
    let out = "";
    for (let i = 0; i < str.length; i += 1) {
      const code = str.charCodeAt(i);
      if (code >= 0x20 && code !== 0x7f) out += str[i];
    }
    return out;
  }

  function sanitizeFontFamily(raw) {
    if (typeof raw !== "string") return null;
    const cleaned = stripFontControlChars(
      raw.replace(BIDI_CONTROL_FONT_RE, "").replace(/\s+/g, " "),
    ).trim();
    if (!cleaned || Array.from(cleaned).length > 100) return null;
    if (FORBIDDEN_FONT_CHARS_RE.test(cleaned)) return null;
    if (cleaned.includes("/*") || cleaned.includes("*/")) return null;
    return cleaned;
  }

  function resolveFontStack(value, kind) {
    const raw = typeof value === "string" ? value.trim() : "";
    const lower = raw.toLowerCase();
    if (!raw || lower === "default") return null;
    if (lower === "system" || (kind === "content" && lower === "system ui")) {
      return kind === "mono"
        ? '"Cascadia Mono", "Consolas", "Courier New", monospace'
        : '"Segoe UI Variable", "Segoe UI", system-ui, -apple-system, sans-serif';
    }
    if (kind === "content" && lower === "serif") {
      return '"Georgia", "Cambria", "Times New Roman", serif';
    }
    if (kind === "content" && lower === "monospace") {
      return '"Cascadia Mono", "Consolas", "Courier New", monospace';
    }
    const clean = sanitizeFontFamily(raw);
    if (!clean) return null;
    const fallback =
      kind === "mono"
        ? '"Cascadia Mono", "Consolas", "Courier New", monospace'
        : '"Segoe UI Variable", "Segoe UI", system-ui, -apple-system, sans-serif';
    return `${JSON.stringify(clean)}, ${fallback}`;
  }

  function setOrRemoveCssVar(style, name, value) {
    if (value) style.setProperty(name, value);
    else style.removeProperty(name);
  }

  function syncUserFontFaces(faces) {
    if (typeof document === "undefined" || !document.fonts || typeof FontFace !== "function") {
      return;
    }
    while (loadedUserFontFaces.length > 0) {
      const prev = loadedUserFontFaces.pop();
      try {
        document.fonts.delete(prev);
      } catch (_err) {}
    }
    if (!Array.isArray(faces) || faces.length === 0) return;
    faces.forEach((entry) => {
      if (!entry || typeof entry !== "object") return;
      const id = typeof entry.id === "string" ? entry.id : "";
      if (!id || id.length > 64 || !USER_FONT_ID_RE.test(id)) return;
      const family = sanitizeFontFamily(entry.family);
      if (!family) return;
      const fmt =
        entry.format === "woff2"
          ? "woff2"
          : entry.format === "truetype" || entry.format === "ttf"
            ? "truetype"
            : entry.format === "opentype" || entry.format === "otf"
              ? "opentype"
              : null;
      if (!fmt) return;
      const style = entry.style === "italic" ? "italic" : "normal";
      const weight =
        typeof entry.weight === "string" && FONT_WEIGHT_RE.test(entry.weight.trim())
          ? entry.weight.trim()
          : "100 900";
      try {
        const ff = new FontFace(
          JSON.stringify(family),
          `url("/cael/user-fonts/${id}") format("${fmt}")`,
          { weight, style, display: "swap" },
        );
        document.fonts.add(ff);
        loadedUserFontFaces.push(ff);
        if (typeof ff.load === "function") ff.load().catch(() => {});
      } catch (_err) {}
    });
  }

  function makeFontCollator() {
    const locale = activeLocaleTag();
    if (typeof Intl !== "undefined" && typeof Intl.Collator === "function") {
      try {
        return new Intl.Collator(locale, { sensitivity: "base", numeric: true });
      } catch (_err) {}
    }
    return null;
  }

  function sortedUniqueFonts(names, collator) {
    const seen = new Set();
    const out = [];
    if (!Array.isArray(names)) return out;
    names.forEach((raw) => {
      const clean = sanitizeFontFamily(raw);
      if (!clean) return;
      const key = clean.toLowerCase();
      if (seen.has(key)) return;
      seen.add(key);
      out.push(clean);
    });
    out.sort((a, b) => (collator ? collator.compare(a, b) : a.localeCompare(b)));
    return out;
  }

  function normalizeFontPref(raw, allowContentPresets) {
    const trimmed = typeof raw === "string" ? raw.trim() : "";
    const lower = trimmed.toLowerCase();
    if (!trimmed || lower === "default") return "default";
    if (lower === "system" || (allowContentPresets && lower === "system ui")) return "system";
    if (allowContentPresets && lower === "serif") return "serif";
    if (allowContentPresets && lower === "monospace") return "monospace";
    return sanitizeFontFamily(trimmed) || "default";
  }

  syncUserFontFaces(cachedUserFonts.faces);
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
    "conflict-banner",
    "remote-img-banner",
    "find-bar",
    "workspace",
    "empty-state",
    "status-bar",
    "popover-root",
    "zen-exit-pill",
  ];
  const MODAL_IDS = [
    "lightbox",
    "slide-deck",
    "about-modal",
    "prefs-modal",
    "palette-modal",
    "diff-modal",
    "copy-notice-modal",
    "app-dialog-modal",
  ];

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
      if (el.tabIndex < 0) return false;
      if (el.closest(".hidden")) return false;
      return el.getClientRects().length > 0;
    });
  }

  function syncModalBackgroundInert() {
    const openModals = MODAL_IDS.map((id) => document.getElementById(id)).filter(
      (m) => m && !m.classList.contains("hidden"),
    );
    const topModal = openModals.length > 0 ? openModals[openModals.length - 1] : null;
    const anyModalOpen = Boolean(topModal);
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
    MODAL_IDS.forEach((id) => {
      const m = document.getElementById(id);
      if (!m) return;
      const underTop = anyModalOpen && !m.classList.contains("hidden") && m !== topModal;
      m.inert = underTop;
      if (underTop) {
        m.setAttribute("aria-hidden", "true");
      } else {
        m.removeAttribute("aria-hidden");
      }
    });
  }

  function activateModal(modalEl, initialFocusSelector, opts = {}) {
    if (!modalEl) return;
    if (
      !opts.preserveReturnFocus &&
      !activeModalEl &&
      document.activeElement instanceof HTMLElement &&
      document.activeElement !== document.body
    ) {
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
    const openModals = MODAL_IDS.map((id) => document.getElementById(id)).filter(
      (m) => m && !m.classList.contains("hidden"),
    );
    if (openModals.length > 0) {
      activateModal(openModals[openModals.length - 1], null, { preserveReturnFocus: true });
      return;
    }
    if (modalReturnFocus) {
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
    reload:
      '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M1.705 8.005a.75.75 0 0 1 .834.656 5.5 5.5 0 0 0 9.592 2.97l-1.204-1.204a.25.25 0 0 1 .177-.427h3.646a.25.25 0 0 1 .25.25v3.646a.25.25 0 0 1-.427.177l-1.38-1.38A7.002 7.002 0 0 1 1.05 8.84a.75.75 0 0 1 .656-.834ZM8 2.5a5.487 5.487 0 0 0-4.131 1.869l1.204 1.204A.25.25 0 0 1 4.896 6H1.25A.25.25 0 0 1 1 5.75V2.104a.25.25 0 0 1 .427-.177l1.38 1.38A7.002 7.002 0 0 1 14.95 7.16a.75.75 0 0 1-1.49.178A5.5 5.5 0 0 0 8 2.5Z"/></svg>',
    toc: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M2 4a1 1 0 1 0 0-2 1 1 0 0 0 0 2Zm3.75-1.5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5Zm0 5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5Zm0 5a.75.75 0 0 0 0 1.5h8.5a.75.75 0 0 0 0-1.5h-8.5ZM3 8a1 1 0 1 1-2 0 1 1 0 0 1 2 0Zm-1 6a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z"/></svg>',
    code: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="m11.28 3.22 4.25 4.25a.75.75 0 0 1 0 1.06l-4.25 4.25a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734L13.94 8l-3.72-3.72a.749.749 0 0 1 .326-1.275.749.749 0 0 1 .734.215Zm-6.56 0a.751.751 0 0 1 1.042.018.751.751 0 0 1 .018 1.042L2.06 8l3.72 3.72a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215L.47 8.53a.75.75 0 0 1 0-1.06Z"/></svg>',
    sun: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M8 12a4 4 0 1 1 0-8 4 4 0 0 1 0 8Zm0-1.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Zm5.657-8.157a.75.75 0 0 1 0 1.061l-1.061 1.06a.749.749 0 0 1-1.275-.326.749.749 0 0 1 .215-.734l1.06-1.06a.75.75 0 0 1 1.061 0Zm-9.193 9.193a.75.75 0 0 1 0 1.06l-1.06 1.061a.75.75 0 1 1-1.061-1.06l1.06-1.061a.75.75 0 0 1 1.061 0ZM8 0a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0V.75A.75.75 0 0 1 8 0ZM3 8a.75.75 0 0 1-.75.75H.75a.75.75 0 0 1 0-1.5h1.5A.75.75 0 0 1 3 8Zm13 0a.75.75 0 0 1-.75.75h-1.5a.75.75 0 0 1 0-1.5h1.5A.75.75 0 0 1 16 8Zm-8 5a.75.75 0 0 1 .75.75v1.5a.75.75 0 0 1-1.5 0v-1.5A.75.75 0 0 1 8 13Z"/></svg>',
    pin: '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M4.456.734a1.75 1.75 0 0 1 2.826.504l.613 1.327a3.081 3.081 0 0 0 2.084 1.707l2.454.584c1.332.317 1.8 1.972.832 2.94L11.06 10l3.72 3.72a.75.75 0 1 1-1.06 1.06L10 11.06l-2.204 2.205c-.968.968-2.623.5-2.94-.832l-.584-2.454a3.081 3.081 0 0 0-1.707-2.084l-1.327-.613a1.75 1.75 0 0 1-.504-2.826L4.456.734ZM5.92 1.866a.25.25 0 0 0-.404-.072L1.794 5.516a.25.25 0 0 0 .072.404l1.327.613A4.582 4.582 0 0 1 5.73 9.63l.584 2.454a.25.25 0 0 0 .42.119L9.47 9.47l.53-.53 2.203-2.204a.25.25 0 0 0-.119-.42l-2.454-.584a4.582 4.582 0 0 1-3.098-2.539L5.92 1.866Z"/></svg>',
    globe:
      '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M8 0a8 8 0 1 1 0 16A8 8 0 0 1 8 0ZM5.78 8.75a9.64 9.64 0 0 0 1.363 4.177c.255.426.542.832.857 1.215.245-.296.551-.705.857-1.215A9.64 9.64 0 0 0 10.22 8.75Zm4.44-1.5a9.64 9.64 0 0 0-1.363-4.177c-.307-.51-.612-.919-.857-1.215a9.927 9.927 0 0 0-.857 1.215A9.64 9.64 0 0 0 5.78 7.25Zm-5.944 1.5H1.543a6.507 6.507 0 0 0 4.666 5.5c-.123-.181-.24-.365-.352-.552-.715-1.192-1.437-2.874-1.581-4.948Zm-2.733-1.5h2.733c.144-2.074.866-3.756 1.58-4.948.12-.197.237-.381.353-.552a6.507 6.507 0 0 0-4.666 5.5Zm10.181 1.5c-.144 2.074-.866 3.756-1.58 4.948-.12.197-.237.381-.353.552a6.507 6.507 0 0 0 4.666-5.5Zm2.733-1.5a6.507 6.507 0 0 0-4.666-5.5c.123.181.24.365.353.552.714 1.192 1.436 2.874 1.58 4.948Z"/></svg>',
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
    const mode = state.config.title_bar_path || "filename";
    if (mode === "hidden") return `${prefix}CaelMark`;
    const docFallback = tStr("caelmark.tabs.document_fallback", null, "Document");
    const label =
      mode === "full_path"
        ? state.file_path || state.file_name || docFallback
        : state.file_name || docFallback;
    return `CaelMark - ${prefix}${label}`;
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
      if (!document.querySelector('link[href*="/vendor/katex/katex.min.css"]')) {
        const link = document.createElement("link");
        link.rel = "stylesheet";
        link.href = "/vendor/katex/katex.min.css";
        link.setAttribute("data-vendor", "katex-css");
        document.head.appendChild(link);
      }
      katexLoadPromise = new Promise((resolve, reject) => {
        const s = document.createElement("script");
        s.src = "/vendor/katex/katex.min.js";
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
        s.src = "/vendor/mermaid/mermaid.min.js";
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

  function showToast(message) {
    if (!message) return;
    let el = document.getElementById("cm-toast");
    if (!el) {
      el = document.createElement("div");
      el.id = "cm-toast";
      el.setAttribute("aria-hidden", "true");
      document.body.appendChild(el);
    }
    el.textContent = String(message);
    el.classList.add("visible");
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastTimer = 0;
      el.classList.remove("visible");
    }, 3200);
    announce(String(message));
  }

  function ensureRawMarkdown(cb) {
    if (state.is_empty) {
      cb();
      return;
    }
    const needBaseline = !!state.dirty && !state.is_untitled && savedBaselineLf === null;
    if (rawMarkdownLoaded && !needBaseline) {
      cb();
      return;
    }
    rawMarkdownCallbacks.push(cb);
    if (rawMarkdownCallbacks.length === 1) {
      rawMarkdownReqSeq++;
      postIpc("get_raw_markdown", { tab_id: activeTabId(), seq: rawMarkdownReqSeq });
    }
  }

  function renderRemoteImagesBanner() {
    let banner = document.getElementById("remote-img-banner");
    const blockedCount =
      state.config.block_remote_images && !state.allow_remote_images_once
        ? safeInt(state.remote_image_count, 0)
        : 0;
    if (blockedCount <= 0 || state.is_empty) {
      lastRemoteBannerCount = 0;
      if (banner) banner.remove();
      return;
    }
    if (banner && lastRemoteBannerCount === blockedCount) {
      return;
    }
    lastRemoteBannerCount = blockedCount;
    if (!banner) {
      banner = document.createElement("div");
      banner.id = "remote-img-banner";
      banner.setAttribute("role", "status");
      const ws = document.getElementById("workspace");
      if (ws && ws.parentNode) {
        ws.parentNode.insertBefore(banner, ws);
      } else {
        return;
      }
    }
    const imagesText = tStr(
      "caelmark.count.remote_images",
      { count: blockedCount },
      `${blockedCount} remote ${blockedCount === 1 ? "image" : "images"}`,
    );
    const bannerMsg = tStr(
      "caelmark.banner.remote_images",
      { images: imagesText },
      `${imagesText} blocked by Strict Offline Mode.`,
    );
    banner.innerHTML = `
      <span class="remote-img-text">${escapeHtml(bannerMsg)}</span>
      <div class="conflict-actions">
        <button class="tb-btn" id="remote-img-allow-btn" type="button">${escapeHtml(tStr("caelmark.banner.allow_for_tab", null, "Allow for this tab"))}</button>
      </div>
    `;
    banner.querySelector("#remote-img-allow-btn")?.addEventListener("click", () => {
      postIpc("allow_remote_images_tab", {
        from_scroll_y: currentScrollY(),
        ...editorPayloadFields(),
      });
    });
    announce(bannerMsg);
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
      <span class="conflict-text">${escapeHtml(tStr("caelmark.banner.conflict", null, "This file changed on disk while you have unsaved edits."))}</span>
      <div class="conflict-actions">
        <button class="tb-btn" id="conflict-diff-btn" type="button">${escapeHtml(tStr("caelmark.banner.view_diff", null, "View Diff"))}</button>
        <button class="tb-btn conflict-btn-reload" id="conflict-reload-btn" type="button">${escapeHtml(tStr("caelmark.banner.reload_disk", null, "Reload from disk"))}</button>
        <button class="tb-btn" id="conflict-keep-btn" type="button">${escapeHtml(tStr("caelmark.banner.keep_edits", null, "Keep my edits"))}</button>
      </div>
    `;
    banner.querySelector("#conflict-diff-btn")?.addEventListener("click", () => {
      requestDiffModal("conflict");
    });
    banner.querySelector("#conflict-reload-btn")?.addEventListener("click", () => {
      postIpc("resolve_conflict", { resolution: "reload" });
    });
    banner.querySelector("#conflict-keep-btn")?.addEventListener("click", () => {
      postIpc("resolve_conflict", { resolution: "keep" });
    });
  }

  let diffRequestId = 0;
  const diffState = {
    baselineKind: "unsaved",
    viewKind: "raw",
    swap: false,
    compareTabId: null,
    compareFilePath: "",
    compareFileName: "",
  };

  function requestDiffModal(mode = "unsaved", opts = {}) {
    if (state.is_empty) return;
    const reqId = ++diffRequestId;
    if (opts.baselineKind !== undefined) diffState.baselineKind = opts.baselineKind;
    else if (mode === "conflict") diffState.baselineKind = "conflict";
    else if (!opts.preserve) diffState.baselineKind = "unsaved";
    if (opts.viewKind !== undefined) diffState.viewKind = opts.viewKind;
    else if (!opts.preserve) diffState.viewKind = "raw";
    if (opts.swap !== undefined) diffState.swap = !!opts.swap;
    else if (!opts.preserve) diffState.swap = false;
    if (opts.compareTabId !== undefined) diffState.compareTabId = opts.compareTabId;
    if (opts.compareFilePath !== undefined) diffState.compareFilePath = opts.compareFilePath;
    if (opts.compareFileName !== undefined) diffState.compareFileName = opts.compareFileName;

    postIpc("compute_diff", {
      request_id: reqId,
      mode,
      baseline_kind: diffState.baselineKind,
      view_kind: diffState.viewKind,
      swap: diffState.swap,
      compare_tab_id: diffState.compareTabId,
      compare_file_path: diffState.compareFilePath,
      ...editorPayloadFields(),
    });
  }

  function closeDiffModal() {
    const modal = document.getElementById("diff-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    diffRequestId++;
    modal.classList.add("hidden");
    modal.innerHTML = "";
    deactivateModal(modal, true);
  }

  function renderProseDiffHtml(prose) {
    if (!prose || typeof prose.html !== "string" || !prose.html.trim()) {
      return `<div class="diff-empty">${escapeHtml(tStr("caelmark.diff.no_differences", null, "No differences found."))}</div>`;
    }
    return `<div class="diff-prose markdown-body">${prose.html}</div>`;
  }

  function openDiffModal(payload) {
    const modal = document.getElementById("diff-modal");
    if (!modal || !payload) return;
    if (
      typeof payload.request_id === "number" &&
      payload.request_id > 0 &&
      payload.request_id < diffRequestId
    ) {
      return;
    }
    // Sync diffState if launched externally (e.g. CLI --diff)
    if (payload.mode === "compare" && typeof payload.request_id === "number") {
      diffRequestId = Math.max(diffRequestId, payload.request_id);
      diffState.baselineKind = payload.baseline_kind || "file";
      diffState.viewKind = payload.view_kind === "prose" ? "prose" : "raw";
      diffState.swap = !!payload.swap;
      if (payload.baseline_kind === "file" && payload.left_label && !diffState.compareFileName) {
        diffState.compareFileName = payload.left_label;
      }
    }
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    const mode = payload.mode === "conflict" ? "conflict" : "compare";
    const baselineKind = payload.baseline_kind || diffState.baselineKind || "unsaved";
    const viewKind = payload.view_kind === "prose" ? "prose" : "raw";
    const swapped = !!payload.swap;
    const summary = payload.summary || { added: 0, removed: 0, truncated: false, lines: [] };
    const prose = payload.prose || null;
    const leftLabel =
      payload.left_label || tStr("caelmark.diff.baseline_fallback", null, "Baseline");
    const rightLabel =
      payload.right_label ||
      payload.title ||
      state.file_name ||
      tStr("caelmark.diff.current_fallback", null, "Current");
    const otherTabs = (state.tabs || []).filter((t) => !t.active);

    const diffName = payload.title || state.file_name;
    const diffNameToken = "\u0000CAEL_DIFF_NAME\u0000";
    let titleRaw = tStr(
      "caelmark.diff.title_compare",
      { name: diffNameToken },
      `Compare — ${diffNameToken}`,
    );
    if (mode === "conflict") {
      titleRaw = tStr(
        "caelmark.diff.title_conflict",
        { name: diffNameToken },
        `External Changes Diff — ${diffNameToken}`,
      );
    }
    const titleHtml = escapeHtml(titleRaw).replace(
      diffNameToken,
      () => `<span class="cael-ltr-isolate" dir="ltr">${escapeHtml(diffName)}</span>`,
    );

    const diffArrow = isRtl() ? "←" : "→";
    const subtitleHtml =
      mode === "conflict" && payload.disk_missing
        ? escapeHtml(
            tStr(
              "caelmark.diff.disk_missing",
              null,
              "File was deleted on disk. Comparing empty (−) against your in-memory edits (+).",
            ),
          )
        : `<span class="cael-ltr-isolate" dir="ltr">${escapeHtml(leftLabel)}</span> (−)  ${diffArrow}  <span class="cael-ltr-isolate" dir="ltr">${escapeHtml(rightLabel)}</span> (+)`;

    const truncSuffix = ` ${tStr("caelmark.diff.truncated", null, "(truncated)")}`;
    let statHtml = `<span class="diff-stat-pill" dir="ltr"><span class="diff-stat-add">+${escapeHtml(fmtNum(safeInt(summary.added, 0)))}</span> / <span class="diff-stat-rem">−${escapeHtml(fmtNum(safeInt(summary.removed, 0)))}</span>${summary.truncated ? escapeHtml(truncSuffix) : ""}</span>`;
    if (viewKind === "prose" && prose) {
      statHtml = `<span class="diff-stat-pill" dir="ltr"><span class="diff-stat-add">+${escapeHtml(fmtNum(safeInt(prose.added_words, 0)))}w</span> / <span class="diff-stat-rem">−${escapeHtml(fmtNum(safeInt(prose.removed_words, 0)))}w</span>${prose.truncated ? escapeHtml(truncSuffix) : ""}</span>`;
    }

    let bodyHtml = "";
    if (payload.error) {
      bodyHtml = `<div class="diff-empty diff-error">${escapeHtml(payload.error)}</div>`;
    } else if (viewKind === "prose") {
      bodyHtml = renderProseDiffHtml(prose);
    } else {
      const lines = Array.isArray(summary.lines) ? summary.lines : [];
      bodyHtml =
        lines.length === 0
          ? `<div class="diff-empty">${escapeHtml(tStr("caelmark.diff.no_differences", null, "No differences found."))}</div>`
          : `<table class="diff-table" dir="ltr"><tbody>${lines
              .map((l) => {
                if (l.kind === "separator") {
                  return `<tr class="diff-row diff-sep"><td class="diff-ln" colspan="2">⋯</td><td class="diff-sign"></td><td class="diff-code">${escapeHtml(l.text || "…")}</td></tr>`;
                }
                const cls =
                  l.kind === "add" ? "diff-add" : l.kind === "remove" ? "diff-rem" : "diff-ctx";
                const sign = l.kind === "add" ? "+" : l.kind === "remove" ? "−" : " ";
                const oldLn = typeof l.old_line === "number" ? String(l.old_line) : "";
                const newLn = typeof l.new_line === "number" ? String(l.new_line) : "";
                return `<tr class="diff-row ${cls}"><td class="diff-ln">${oldLn}</td><td class="diff-ln">${newLn}</td><td class="diff-sign">${sign}</td><td class="diff-code">${escapeHtml(l.text || "") || " "}</td></tr>`;
              })
              .join("")}</tbody></table>`;
    }

    const tabSelectHtml =
      baselineKind === "tab"
        ? `<select class="diff-select" id="diff-tab-select" aria-label="Select open tab to compare">
            ${
              otherTabs.length === 0
                ? `<option value="">${escapeHtml(tStr("caelmark.diff.no_other_tabs", null, "No other open tabs"))}</option>`
                : otherTabs
                    .map(
                      (t) =>
                        `<option value="${t.id}" ${Number(diffState.compareTabId) === Number(t.id) ? "selected" : ""}>${escapeHtml(t.title || tStr("common.tabs.untitled", null, "Untitled"))}</option>`,
                    )
                    .join("")
            }
          </select>`
        : "";

    const filePickHtml =
      baselineKind === "file"
        ? `<button class="about-btn diff-pick-btn" id="diff-pick-file-btn" type="button">${escapeHtml(diffState.compareFileName || tStr("caelmark.diff.choose_file", null, "Choose File…"))}</button>`
        : "";

    const wasOpen = !modal.classList.contains("hidden");
    const prevFocusId =
      wasOpen &&
      document.activeElement instanceof HTMLElement &&
      modal.contains(document.activeElement)
        ? document.activeElement.id
        : null;

    modal.innerHTML = `
      <div class="diff-card diff-compare-card">
        <div class="diff-header">
          <div class="diff-title-block">
            <h2 id="diff-modal-title">${titleHtml}</h2>
            <div class="diff-subtitle">${subtitleHtml} ${statHtml}</div>
          </div>
          <div class="diff-header-actions">
            ${mode === "conflict" && !payload.disk_missing ? `<button class="about-btn" id="diff-reload-btn" type="button">${escapeHtml(tStr("caelmark.banner.reload_disk", null, "Reload from disk"))}</button>` : ""}
            ${state.dirty ? `<button class="about-btn about-btn-primary" id="diff-save-btn" type="button">${escapeHtml(tStr("common.dialog.save", null, "Save"))}</button>` : ""}
            <button class="tb-btn" id="diff-close-btn" type="button" title="Close (Esc)" aria-label="${escapeHtml(tStr("caelmark.a11y.close_compare", null, "Close compare overlay"))}">✕</button>
          </div>
        </div>
        <div class="diff-toolbar" role="toolbar" aria-label="${escapeHtml(tStr("caelmark.a11y.compare_controls", null, "Compare controls"))}">
          <div class="diff-toolbar-group">
            <label class="sr-only" for="diff-baseline-select">Compare baseline</label>
            <select class="diff-select" id="diff-baseline-select" aria-label="Compare baseline">
              <option value="unsaved" ${baselineKind === "unsaved" ? "selected" : ""}>${escapeHtml(tStr("caelmark.diff.baseline_unsaved", null, "Unsaved vs. Saved"))}</option>
              <option value="git_head" ${baselineKind === "git_head" ? "selected" : ""}>${escapeHtml(tStr("caelmark.diff.baseline_git_head", null, "Current vs. Git HEAD"))}</option>
              <option value="tab" ${baselineKind === "tab" ? "selected" : ""}>${escapeHtml(tStr("caelmark.diff.baseline_tab", null, "Compare with Open Tab…"))}</option>
              <option value="file" ${baselineKind === "file" ? "selected" : ""}>${escapeHtml(tStr("caelmark.diff.baseline_file", null, "Compare with File…"))}</option>
              ${mode === "conflict" ? `<option value="conflict" ${baselineKind === "conflict" ? "selected" : ""}>${escapeHtml(tStr("caelmark.diff.baseline_conflict", null, "On Disk vs. Unsaved"))}</option>` : ""}
            </select>
            ${tabSelectHtml}
            ${filePickHtml}
            <button class="about-btn diff-swap-btn" id="diff-swap-btn" type="button" title="${escapeHtml(tStr("caelmark.diff.swap_title", null, "Swap left and right sides"))}" aria-label="${escapeHtml(tStr("caelmark.diff.swap_title", null, "Swap comparison sides"))}" aria-pressed="${swapped ? "true" : "false"}">⇄ ${escapeHtml(tStr("caelmark.diff.swap", null, "Swap"))}</button>
          </div>
          <div class="diff-toolbar-group">
            <div class="seg-group" role="group" aria-label="${escapeHtml(tStr("caelmark.a11y.diff_view_mode", null, "Diff view mode"))}">
              <button class="seg-btn ${viewKind === "raw" ? "active" : ""}" id="diff-view-raw" type="button" aria-pressed="${viewKind === "raw" ? "true" : "false"}">${escapeHtml(tStr("caelmark.diff.mode_raw", null, "Raw Line Diff"))}</button>
              <button class="seg-btn ${viewKind === "prose" ? "active" : ""}" id="diff-view-prose" type="button" aria-pressed="${viewKind === "prose" ? "true" : "false"}">${escapeHtml(tStr("caelmark.diff.mode_prose", null, "Rendered Prose Diff"))}</button>
            </div>
          </div>
        </div>
        <div class="diff-body" tabindex="0" aria-label="${escapeHtml(tStr("caelmark.a11y.diff_contents", null, "Diff contents"))}">${bodyHtml}</div>
      </div>
    `;
    if (viewKind === "prose") {
      const proseEl = modal.querySelector(".diff-prose.markdown-body");
      if (proseEl) {
        localizeMarkdownAlerts([proseEl]);
        applyDocumentContentBidi([proseEl]);
      }
    }
    modal.classList.remove("hidden");
    modal.onclick = (e) => {
      if (e.target === modal) closeDiffModal();
    };
    modal.querySelector("#diff-close-btn")?.addEventListener("click", () => closeDiffModal());
    modal.querySelector("#diff-save-btn")?.addEventListener("click", () => {
      closeDiffModal();
      saveCurrentDocument(false);
    });
    modal.querySelector("#diff-reload-btn")?.addEventListener("click", () => {
      closeDiffModal();
      postIpc("resolve_conflict", { resolution: "reload" });
    });
    modal.querySelector("#diff-baseline-select")?.addEventListener("change", (e) => {
      const next = e.target.value;
      if (next === "tab") {
        const firstOther = otherTabs[0];
        requestDiffModal(mode, {
          preserve: true,
          baselineKind: "tab",
          compareTabId: firstOther ? firstOther.id : null,
        });
      } else if (next === "file") {
        if (diffState.compareFilePath) {
          requestDiffModal(mode, { preserve: true, baselineKind: "file" });
        } else {
          diffState.baselineKind = "file";
          postIpc("pick_diff_file");
        }
      } else {
        requestDiffModal(mode, { preserve: true, baselineKind: next });
      }
    });
    modal.querySelector("#diff-tab-select")?.addEventListener("change", (e) => {
      const tabId = Number(e.target.value);
      if (tabId > 0) {
        requestDiffModal(mode, { preserve: true, baselineKind: "tab", compareTabId: tabId });
      }
    });
    modal.querySelector("#diff-pick-file-btn")?.addEventListener("click", () => {
      postIpc("pick_diff_file");
    });
    modal.querySelector("#diff-swap-btn")?.addEventListener("click", () => {
      requestDiffModal(mode, { preserve: true, swap: !swapped });
    });
    modal.querySelector("#diff-view-raw")?.addEventListener("click", () => {
      if (viewKind !== "raw") requestDiffModal(mode, { preserve: true, viewKind: "raw" });
    });
    modal.querySelector("#diff-view-prose")?.addEventListener("click", () => {
      if (viewKind !== "prose") requestDiffModal(mode, { preserve: true, viewKind: "prose" });
    });

    if (wasOpen && prevFocusId) {
      modal.querySelector(`#${prevFocusId}`)?.focus({ preventScroll: true });
    } else {
      activateModal(modal, "#diff-close-btn");
    }

    if (payload.error) {
      announce(`Compare error: ${payload.error}`);
    } else if (viewKind === "prose" && prose) {
      announce(
        `Rendered prose diff ready: plus ${safeInt(prose.added_words, 0)} words, minus ${safeInt(prose.removed_words, 0)} words`,
      );
    } else {
      announce(
        `Diff ready: plus ${safeInt(summary.added, 0)} lines, minus ${safeInt(summary.removed, 0)} lines`,
      );
    }
  }

  function setZenMode(enabled) {
    if (state.is_empty && enabled) return;
    zenMode = !!enabled;
    document.documentElement.setAttribute("data-zen", zenMode ? "true" : "false");
    let pill = document.getElementById("zen-exit-pill");
    if (zenMode) {
      if (!pill) {
        pill = document.createElement("button");
        pill.id = "zen-exit-pill";
        pill.type = "button";
        pill.textContent = "Exit Focus Mode (Esc · Ctrl+Alt+Z)";
        pill.addEventListener("click", () => setZenMode(false));
        document.body.appendChild(pill);
      }
      announce("Focus mode enabled");
    } else {
      if (pill) pill.remove();
      announce("Focus mode exited");
      scheduleStatusBarAlignment();
    }
  }

  function toggleZenMode() {
    setZenMode(!zenMode);
  }

  function centerEditorCursorTypewriter() {
    if (!editorTextarea || !state.config.typewriter_scroll || viewMode === "read") return;
    const { padTop, lineHeight } = getEditorMetrics();
    const { line } = computeLineCol(editorTextarea.value, editorTextarea.selectionStart || 0);
    let cursorY = padTop + (line - 1) * lineHeight;
    if (editorLineOffsets && line - 1 < editorLineOffsets.length) {
      cursorY = padTop + editorLineOffsets[line - 1];
    }
    const targetTop = Math.max(0, cursorY - editorTextarea.clientHeight * 0.45);
    editorTextarea.scrollTop = targetTop;
    if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
  }

  function saveCurrentDocument(saveAs = false) {
    if (state.is_empty) return;
    if (editModeFlushTimer) {
      clearTimeout(editModeFlushTimer);
      editModeFlushTimer = 0;
    }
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

  let lastSbEditorEnd = "";
  let statusBarAlignRaf = 0;

  function syncStatusBarAlignment() {
    const bar = document.getElementById("status-bar");
    if (!bar) return;
    if (viewMode !== "split" || !editorPaneEl || state.is_empty) {
      if (lastSbEditorEnd !== "") {
        lastSbEditorEnd = "";
        bar.style.removeProperty("--sb-editor-end");
      }
      return;
    }
    const edRect = editorPaneEl.getBoundingClientRect();
    const barRect = bar.getBoundingClientRect();
    if (edRect.width <= 0 || barRect.width <= 0) return;
    const editorEnd = isRtl()
      ? Math.max(0, Math.min(barRect.width, barRect.right - edRect.left))
      : Math.max(0, Math.min(barRect.width, edRect.right - barRect.left));
    const val = `${editorEnd.toFixed(2)}px`;
    if (val !== lastSbEditorEnd) {
      lastSbEditorEnd = val;
      bar.style.setProperty("--sb-editor-end", val);
    }
  }

  function scheduleStatusBarAlignment() {
    if (statusBarAlignRaf) return;
    statusBarAlignRaf = requestAnimationFrame(() => {
      statusBarAlignRaf = 0;
      syncStatusBarAlignment();
    });
  }

  function applySplitRatioStyle(ratio) {
    const clamped = Math.max(20, Math.min(80, Math.round(Number(ratio) || 50)));
    document.documentElement.style.setProperty("--split-ratio", `${clamped}%`);
    if (editorResizerEl) {
      editorResizerEl.setAttribute("aria-valuenow", String(clamped));
    }
    scheduleStatusBarAlignment();
    return clamped;
  }

  function getEditorLineStarts(text) {
    if (editorLineStarts && editorLineStartsText === text) {
      return editorLineStarts;
    }
    const starts = [0];
    let pos = 0;
    while (true) {
      const idx = text.indexOf("\n", pos);
      if (idx === -1) break;
      starts.push(idx + 1);
      pos = idx + 1;
    }
    editorLineStarts = starts;
    editorLineStartsText = text;
    return starts;
  }

  function computeLineCol(text, offset) {
    const end = Math.max(0, Math.min(text.length, offset));
    const starts = getEditorLineStarts(text);
    let lo = 0;
    let hi = starts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (starts[mid] <= end) lo = mid;
      else hi = mid - 1;
    }
    return { line: lo + 1, col: end - starts[lo] + 1 };
  }

  function countWordsInRange(text, start, end) {
    let words = 0;
    let inWord = false;
    const limit = Math.min(end, start + 500000);
    for (let i = start; i < limit; i++) {
      const code = text.charCodeAt(i);
      const isWs =
        code === 32 || code === 9 || code === 10 || code === 13 || code === 12 || code === 160;
      if (isWs) {
        inWord = false;
      } else if (!inWord) {
        inWord = true;
        words++;
      }
    }
    return { words, capped: end - start > 500000 };
  }

  function editorWrapEnabled() {
    return state.config.source_wrap !== false;
  }

  function ensureSyntaxCssLoaded() {
    if (document.querySelector('link[href*="/syntax.css"]')) return;
    const link = document.createElement("link");
    link.rel = "stylesheet";
    link.href = "/syntax.css";
    link.setAttribute("data-vendor", "syntax-css");
    document.head.appendChild(link);
  }

  function invalidateEditorMetrics() {
    editorMetricsCache = null;
  }

  function getEditorMetrics() {
    if (editorMetricsCache) return editorMetricsCache;
    if (!editorTextarea) return { padTop: 0, lineHeight: 22 };
    const style = getComputedStyle(editorTextarea);
    editorMetricsCache = {
      padTop: parseFloat(style.paddingTop) || 0,
      lineHeight: parseFloat(style.lineHeight) || 22,
    };
    return editorMetricsCache;
  }

  function countNewlines(text) {
    return getEditorLineStarts(text).length;
  }

  function updateEditorStatus(knownLineCount = null) {
    if (!edStatusLeftEl || !editorTextarea) return;
    const text = editorTextarea.value;
    const selStart = editorTextarea.selectionStart || 0;
    const selEnd = editorTextarea.selectionEnd || selStart;
    const selLen = Math.max(0, selEnd - selStart);
    const wrap = editorWrapEnabled();
    const tw = !!state.config.typewriter_scroll;
    const statusKey = `${selStart}:${selEnd}:${text.length}:${state.dirty ? 1 : 0}:${state.is_untitled ? 1 : 0}:${state.line_ending}:${state.has_bom ? 1 : 0}:${wrap ? 1 : 0}:${tw ? 1 : 0}:${knownLineCount ?? cachedEditorLineCount}`;
    if (statusKey === lastEditorStatusKey) return;
    lastEditorStatusKey = statusKey;

    const { line, col } = computeLineCol(text, selStart);
    const totalLines =
      typeof knownLineCount === "number" && knownLineCount > 0
        ? knownLineCount
        : cachedEditorLineCount > 0
          ? cachedEditorLineCount
          : countNewlines(text);
    const eol = state.line_ending === "crlf" ? "CRLF" : "LF";
    const bom = state.has_bom ? " · UTF-8 BOM" : "";
    const statusLabel = state.dirty
      ? tStr("caelmark.status.unsaved", null, "Unsaved")
      : state.is_untitled
        ? tStr("caelmark.status.draft", null, "Draft")
        : tStr("caelmark.status.saved", null, "Saved");
    const statusClass = state.dirty ? "ed-status-dirty" : "ed-status-clean";

    const lineNum = safeInt(line, 1);
    const colNum = safeInt(col, 1);
    const totalNum = safeInt(totalLines, 1);
    const linesText = tStr("caelmark.count.lines", { count: totalNum }, `${totalNum} lines`);
    let cursorText;
    if (selLen > 0) {
      const { words: selWords, capped } = countWordsInRange(text, selStart, selEnd);
      const baseWordLabel = tStr(
        "caelmark.count.words",
        { count: selWords },
        `${fmtNum(selWords)} ${selWords === 1 ? "word" : "words"}`,
      );
      const formattedSel = fmtNum(selWords);
      const wordLabel = capped
        ? baseWordLabel.includes(formattedSel)
          ? baseWordLabel.replace(formattedSel, () => `${formattedSel}+`)
          : `${formattedSel}+ ${baseWordLabel}`
        : baseWordLabel;
      const charsText = tStr("caelmark.count.chars", { count: selLen }, `${selLen} chars`);
      cursorText = tStr(
        "caelmark.status.cursor_sel",
        {
          line: fmtNum(lineNum),
          col: fmtNum(colNum),
          words: wordLabel,
          chars: charsText,
          lines: linesText,
        },
        `Ln ${lineNum}, Col ${colNum} · ${wordLabel}, ${charsText} sel · ${linesText}`,
      );
    } else {
      cursorText = tStr(
        "caelmark.status.cursor",
        { line: fmtNum(lineNum), col: fmtNum(colNum), lines: linesText },
        `Ln ${lineNum}, Col ${colNum} · ${linesText}`,
      );
    }
    edStatusLeftEl.textContent = cursorText;
    edStatusLeftEl.title = cursorText;
    const onLabel = tStr("caelmark.status.on", null, "On");
    const offLabel = tStr("caelmark.status.off", null, "Off");
    if (edStatusWrapBtn) {
      edStatusWrapBtn.classList.toggle("active", wrap);
      edStatusWrapBtn.setAttribute("aria-pressed", wrap ? "true" : "false");
      edStatusWrapBtn.textContent = tStr(
        "caelmark.status.wrap_state",
        { state: wrap ? onLabel : offLabel },
        `Wrap: ${wrap ? onLabel : offLabel}`,
      );
    }
    if (edStatusTypewriterBtn) {
      edStatusTypewriterBtn.classList.toggle("active", tw);
      edStatusTypewriterBtn.setAttribute("aria-pressed", tw ? "true" : "false");
      edStatusTypewriterBtn.textContent = tStr(
        "caelmark.status.typewriter_state",
        { state: tw ? onLabel : offLabel },
        `Typewriter: ${tw ? onLabel : offLabel}`,
      );
    }
    if (edStatusDiffBtn) {
      edStatusDiffBtn.classList.toggle("hidden", !state.dirty);
    }
    if (edStatusEolEl) edStatusEolEl.textContent = `${eol}${bom}`;
    if (edStatusStateEl) {
      edStatusStateEl.className = `ed-status-state ${statusClass}`;
      edStatusStateEl.textContent = statusLabel;
    }
  }

  function scheduleEditorStatusUpdate(knownLineCount = null, withTypewriter = false) {
    if (withTypewriter) pendingTypewriterCenter = true;
    if (editorStatusRaf) return;
    editorStatusRaf = requestAnimationFrame(() => {
      editorStatusRaf = 0;
      updateEditorStatus(knownLineCount);
      if (pendingTypewriterCenter) {
        pendingTypewriterCenter = false;
        if (state.config.typewriter_scroll) {
          centerEditorCursorTypewriter();
        }
      }
    });
  }

  function clearEditorMirror() {
    if (editorMirrorEl) {
      editorMirrorEl.textContent = "";
    }
  }

  function renderVirtualGutter(force = false) {
    if (!editorGutter || !editorTextarea) return;
    const totalLines = Math.max(1, cachedEditorLineCount);
    const { lineHeight } = getEditorMetrics();
    const scrollTop = editorTextarea.scrollTop || 0;
    const viewHeight = editorTextarea.clientHeight || 600;
    const overscan = 24;
    const firstLine = Math.max(1, Math.floor(scrollTop / lineHeight) + 1 - overscan);
    const visibleCount = Math.ceil(viewHeight / lineHeight) + overscan * 2;
    const lastLine = Math.min(totalLines, firstLine + visibleCount);

    if (!editorGutter.classList.contains("virtualized") || !editorVirtSpacer || !editorVirtWindow) {
      editorGutter.classList.remove("wrapped");
      editorGutter.classList.add("virtualized");
      editorGutter.textContent = "";
      editorVirtSpacer = document.createElement("div");
      editorVirtSpacer.className = "editor-gutter-virt-spacer";
      editorVirtWindow = document.createElement("div");
      editorVirtWindow.className = "editor-gutter-virt-window";
      editorVirtSpacer.appendChild(editorVirtWindow);
      editorGutter.appendChild(editorVirtSpacer);
      editorVirtLastRange = "";
    }

    const totalHeight = Math.ceil(totalLines * lineHeight);
    editorVirtSpacer.style.height = `${totalHeight}px`;
    const rangeKey = `${firstLine}:${lastLine}:${totalLines}:${lineHeight.toFixed(1)}`;
    if (force || rangeKey !== editorVirtLastRange) {
      editorVirtLastRange = rangeKey;
      let buf = "";
      for (let i = firstLine; i <= lastLine; i++) {
        buf += i === lastLine ? String(i) : `${i}\n`;
      }
      editorVirtWindow.style.transform = `translateY(${(firstLine - 1) * lineHeight}px)`;
      editorVirtWindow.textContent = buf;
    }
    editorGutter.scrollTop = scrollTop;
  }

  function updateEditorGutterFast() {
    if (!editorGutter || !editorTextarea) return -1;
    const text = editorTextarea.value;
    const lineCount = countNewlines(text);
    const wrap = editorWrapEnabled();
    if (!wrap || text.length > 80000 || lineCount > 1500) {
      editorLineOffsets = null;
      clearEditorMirror();
      const countChanged = cachedEditorLineCount !== lineCount;
      cachedEditorLineCount = lineCount;
      renderVirtualGutter(countChanged || !editorGutter.classList.contains("virtualized"));
      return lineCount;
    }
    cachedEditorLineCount = lineCount;
    if (editorWrapMeasureTimer) clearTimeout(editorWrapMeasureTimer);
    editorWrapMeasureTimer = setTimeout(() => {
      editorWrapMeasureTimer = 0;
      measureWrappedGutter();
    }, 180);
    return lineCount;
  }

  function measureWrappedGutter() {
    if (!editorGutter || !editorTextarea || viewMode === "read") {
      clearEditorMirror();
      return;
    }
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
        (parseFloat(taStyle.paddingRight) || 0),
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
    editorMirrorEl.textContent = "";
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
    // Immediately release mirror DOM nodes so a duplicate document copy never sits in live DOM.
    clearEditorMirror();
    editorLineOffsets = offsets;
    editorVirtSpacer = null;
    editorVirtWindow = null;
    editorVirtLastRange = "";
    editorGutter.classList.remove("virtualized");
    editorGutter.classList.add("wrapped");
    editorGutter.textContent = "";
    editorGutter.appendChild(fragGutter);
    editorGutter.scrollTop = editorTextarea.scrollTop;
  }

  function invalidateSourceposCache() {
    sourceposCache = null;
    tocHeadingElsCache = null;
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
    const { padTop, lineHeight: lh } = getEditorMetrics();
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
    return 1 + top / lh;
  }

  function scrollEditorToLine(targetLine) {
    if (!editorTextarea) return;
    const { padTop, lineHeight: lh } = getEditorMetrics();
    const lineIdx = Math.max(0, targetLine - 1);
    const whole = Math.floor(lineIdx);
    const frac = lineIdx - whole;
    let targetTop = 0;
    if (editorLineOffsets && whole + 1 < editorLineOffsets.length) {
      const y0 = editorLineOffsets[whole];
      const y1 = editorLineOffsets[whole + 1];
      targetTop = padTop + y0 + (y1 - y0) * frac;
    } else {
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
    let lo = 0;
    let hi = blocks.length - 1;
    let bestIdx = 0;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (blocks[mid].startLine <= line) {
        bestIdx = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    const chosen = blocks[bestIdx];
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
    let lo = 0;
    let hi = blocks.length - 1;
    let bestIdx = 0;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const top = blocks[mid].el.getBoundingClientRect().top;
      if (top <= paneTop) {
        bestIdx = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    const chosen = blocks[bestIdx];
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

  let editModeFlushTimer = 0;

  function scheduleEditModeDraftFlush() {
    if (editModeFlushTimer) clearTimeout(editModeFlushTimer);
    editModeFlushTimer = setTimeout(() => {
      editModeFlushTimer = 0;
      if (viewMode === "edit" && editorInitialized && editorTextarea) {
        postIpc("flush_draft", editorPayloadFields());
      }
    }, 1200);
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
    const lineCount = updateEditorGutterFast();
    scheduleEditorStatusUpdate(lineCount, true);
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
    if (viewMode === "split") {
      if (editModeFlushTimer) {
        clearTimeout(editModeFlushTimer);
        editModeFlushTimer = 0;
      }
      previewDirtyInEditMode = false;
      schedulePreviewRender(false);
    } else {
      previewDirtyInEditMode = true;
      scheduleEditModeDraftFlush();
    }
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
      replaceEditorRange(
        start,
        end,
        rep,
        start + before.length,
        start + before.length + selected.length,
      );
    } else {
      const rep = `${before}${placeholder}${after}`;
      replaceEditorRange(
        start,
        end,
        rep,
        start + before.length,
        start + before.length + placeholder.length,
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
    editorFindIndex =
      ((idx % editorFindMatches.length) + editorFindMatches.length) % editorFindMatches.length;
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
          editorTextarea.selectionEnd,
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
    const callerFocus =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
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
    const callerFocus =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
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
    const occText = tStr(
      "caelmark.count.occurrences",
      { count },
      `${count} ${count === 1 ? "occurrence" : "occurrences"}`,
    );
    announce(tStr("caelmark.announce.replaced", { occurrences: occText }, `Replaced ${occText}`));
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

      let dragRaf = 0;
      let pendingClientX = startX;
      const onMove = (ev) => {
        pendingClientX = ev.clientX;
        if (dragRaf) return;
        dragRaf = requestAnimationFrame(() => {
          dragRaf = 0;
          const deltaX = isRtl() ? startX - pendingClientX : pendingClientX - startX;
          const deltaPct = (deltaX / avail) * 100;
          latestRatio = applySplitRatioStyle(startRatio + deltaPct);
        });
      };
      const onUp = () => {
        if (dragRaf) {
          cancelAnimationFrame(dragRaf);
          dragRaf = 0;
          const deltaX = isRtl() ? startX - pendingClientX : pendingClientX - startX;
          const deltaPct = (deltaX / avail) * 100;
          latestRatio = applySplitRatioStyle(startRatio + deltaPct);
        }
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
      const dirSign = isRtl() ? -1 : 1;
      let next = null;
      if (e.key === "ArrowLeft") next = Math.max(20, Math.min(80, cur - 2 * dirSign));
      else if (e.key === "ArrowRight") next = Math.max(20, Math.min(80, cur + 2 * dirSign));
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

  function insertEditorTable() {
    const tpl =
      "| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n| Cell 1 | Cell 2 | Cell 3 |\n| Cell 4 | Cell 5 | Cell 6 |";
    insertEditorBlock(tpl);
  }

  function insertEditorAlert(kind = "NOTE") {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const selected = text.slice(start, end) || "Add details here.";
    const quoted = selected
      .split("\n")
      .map((l) => `> ${l}`)
      .join("\n");
    const block = `> [!${kind}]\n${quoted}`;
    const prefix = start > 0 && text[start - 1] !== "\n" ? "\n\n" : "";
    const suffix = end < text.length && text[end] !== "\n" ? "\n\n" : "\n";
    const full = `${prefix}${block}${suffix}`;
    const bodyStart = start + prefix.length + `> [!${kind}]\n> `.length;
    replaceEditorRange(start, end, full, bodyStart, bodyStart + selected.length);
  }

  function charDisplayWidth(cp) {
    if (
      (cp >= 0x1100 && cp <= 0x115f) ||
      cp === 0x2329 ||
      cp === 0x232a ||
      (cp >= 0x2e80 && cp <= 0xa4cf && cp !== 0x303f) ||
      (cp >= 0xac00 && cp <= 0xd7a3) ||
      (cp >= 0xf900 && cp <= 0xfaff) ||
      (cp >= 0xfe10 && cp <= 0xfe19) ||
      (cp >= 0xfe30 && cp <= 0xfe6f) ||
      (cp >= 0xff00 && cp <= 0xff60) ||
      (cp >= 0xffe0 && cp <= 0xffe6) ||
      (cp >= 0x1f300 && cp <= 0x1faff) ||
      (cp >= 0x20000 && cp <= 0x3fffd)
    ) {
      return 2;
    }
    return 1;
  }

  function stringDisplayWidth(str) {
    let w = 0;
    for (const ch of str) {
      const cp = ch.codePointAt(0);
      if (cp !== undefined) w += charDisplayWidth(cp);
    }
    return w;
  }

  function splitMarkdownTableCells(row) {
    const trimmed = row.trim();
    const cells = [];
    let cur = "";
    let inBackticks = 0;
    let i = 0;
    while (i < trimmed.length) {
      const ch = trimmed[i];
      if (ch === "\\" && inBackticks === 0 && i + 1 < trimmed.length) {
        cur += trimmed.slice(i, i + 2);
        i += 2;
        continue;
      }
      if (ch === "`") {
        let j = i;
        while (j < trimmed.length && trimmed[j] === "`") j++;
        const len = j - i;
        if (inBackticks === 0) inBackticks = len;
        else if (inBackticks === len) inBackticks = 0;
        cur += trimmed.slice(i, j);
        i = j;
        continue;
      }
      if (ch === "|" && inBackticks === 0) {
        cells.push(cur.trim());
        cur = "";
        i++;
        continue;
      }
      cur += ch;
      i++;
    }
    cells.push(cur.trim());
    if (trimmed.startsWith("|") && cells.length > 0 && cells[0] === "") {
      cells.shift();
    }
    if (
      trimmed.endsWith("|") &&
      !trimmed.endsWith("\\|") &&
      cells.length > 0 &&
      cells[cells.length - 1] === ""
    ) {
      cells.pop();
    }
    return cells;
  }

  function hasUnescapedPipe(row) {
    let inBackticks = 0;
    for (let i = 0; i < row.length; i++) {
      const ch = row[i];
      if (ch === "\\" && inBackticks === 0 && i + 1 < row.length) {
        i++;
        continue;
      }
      if (ch === "`") {
        let j = i;
        while (j < row.length && row[j] === "`") j++;
        const len = j - i;
        if (inBackticks === 0) inBackticks = len;
        else if (inBackticks === len) inBackticks = 0;
        i = j - 1;
        continue;
      }
      if (ch === "|" && inBackticks === 0) return true;
    }
    return false;
  }

  function formatMarkdownTableAtCursor() {
    if (!editorTextarea) return false;
    const text = editorTextarea.value;
    const lines = text.split("\n");
    const { line } = computeLineCol(text, editorTextarea.selectionStart || 0);
    const curIdx = Math.max(0, Math.min(lines.length - 1, line - 1));
    const isTableRow = (s) => {
      const t = s.trim();
      return t.length >= 2 && hasUnescapedPipe(t);
    };
    if (!isTableRow(lines[curIdx])) {
      showToast(
        tStr(
          "caelmark.toast.table_cursor",
          null,
          "Place the cursor inside a Markdown table to format it.",
        ),
      );
      return false;
    }

    const isSepRow = (cells) => cells.length > 0 && cells.every((c) => /^:?-{1,}:?$/.test(c));

    // Anchor on the nearest valid GFM separator row to avoid absorbing unrelated prose lines.
    let first = curIdx;
    while (first > 0 && isTableRow(lines[first - 1])) first--;
    let last = curIdx;
    while (last + 1 < lines.length && isTableRow(lines[last + 1])) last++;

    let headerIdx = -1;
    for (let i = first + 1; i <= last; i++) {
      if (isSepRow(splitMarkdownTableCells(lines[i]))) {
        headerIdx = i - 1;
        break;
      }
    }
    if (headerIdx < 0 || curIdx < headerIdx) {
      showToast(
        tStr(
          "caelmark.toast.table_needs_header",
          null,
          "Table needs a header row followed by a valid GFM separator (e.g. | --- | --- |).",
        ),
      );
      return false;
    }
    first = headerIdx;

    const parsed = [];
    for (let i = first; i <= last; i++) {
      parsed.push(splitMarkdownTableCells(lines[i]));
    }
    if (parsed.length < 2 || !isSepRow(parsed[1])) {
      showToast(
        tStr(
          "caelmark.toast.table_invalid_sep",
          null,
          "Second line must be a valid GFM table separator (e.g. | --- | --- |).",
        ),
      );
      return false;
    }

    const colCount = Math.max(...parsed.map((r) => r.length));
    const aligns = [];
    for (let c = 0; c < colCount; c++) {
      const sep = parsed[1][c] || "---";
      const left = sep.startsWith(":");
      const right = sep.endsWith(":");
      aligns.push(left && right ? "center" : right ? "right" : left ? "left" : "none");
    }

    const widths = new Array(colCount).fill(3);
    for (let r = 0; r < parsed.length; r++) {
      if (r === 1) continue;
      for (let c = 0; c < colCount; c++) {
        const cell = parsed[r][c] || "";
        widths[c] = Math.max(widths[c], stringDisplayWidth(cell));
      }
    }

    const formatted = parsed.map((cells, r) => {
      const cols = [];
      for (let c = 0; c < colCount; c++) {
        const w = widths[c];
        if (r === 1) {
          const a = aligns[c];
          if (a === "center") cols.push(`:${"-".repeat(Math.max(1, w - 2))}:`);
          else if (a === "right") cols.push(`${"-".repeat(Math.max(2, w - 1))}:`);
          else if (a === "left") cols.push(`:${"-".repeat(Math.max(2, w - 1))}`);
          else cols.push("-".repeat(w));
        } else {
          const val = cells[c] || "";
          const pad = Math.max(0, w - stringDisplayWidth(val));
          cols.push(val + " ".repeat(pad));
        }
      }
      return `| ${cols.join(" | ")} |`;
    });

    let blockStart = 0;
    for (let i = 0; i < first; i++) blockStart += lines[i].length + 1;
    let blockEnd = blockStart;
    for (let i = first; i <= last; i++) {
      blockEnd += lines[i].length + (i < last ? 1 : 0);
    }
    const relLine = Math.max(0, Math.min(formatted.length - 1, curIdx - first));
    let nextCursor = blockStart;
    for (let i = 0; i < relLine; i++) nextCursor += formatted[i].length + 1;

    const outText = formatted.join("\n");
    replaceEditorRange(blockStart, blockEnd, outText, nextCursor, nextCursor);
    showToast(tStr("caelmark.toast.table_formatted", null, "Formatted Markdown table"));
    return true;
  }

  function findTableBoundsAtCursor() {
    if (!editorTextarea) return null;
    const text = editorTextarea.value;
    const lines = text.split("\n");
    const pos = editorTextarea.selectionStart || 0;
    const { line } = computeLineCol(text, pos);
    const curIdx = Math.max(0, Math.min(lines.length - 1, line - 1));
    const isTableRow = (s) => {
      const t = s.trim();
      return t.length >= 2 && hasUnescapedPipe(t);
    };
    const isSepRow = (cells) => cells.length > 0 && cells.every((c) => /^:?-{1,}:?$/.test(c));
    if (!isTableRow(lines[curIdx])) return null;

    let first = curIdx;
    while (first > 0 && isTableRow(lines[first - 1])) first--;
    let last = curIdx;
    while (last + 1 < lines.length && isTableRow(lines[last + 1])) last++;
    let headerIdx = -1;
    for (let i = first + 1; i <= last; i++) {
      if (isSepRow(splitMarkdownTableCells(lines[i]))) {
        headerIdx = i - 1;
        break;
      }
    }
    if (headerIdx < 0 || curIdx < headerIdx) return null;
    first = headerIdx;
    const parsed = [];
    for (let i = first; i <= last; i++) parsed.push(splitMarkdownTableCells(lines[i]));
    if (parsed.length < 2 || !isSepRow(parsed[1])) return null;

    let blockStart = 0;
    for (let i = 0; i < first; i++) blockStart += lines[i].length + 1;
    let blockEnd = blockStart;
    for (let i = first; i <= last; i++) blockEnd += lines[i].length + (i < last ? 1 : 0);

    let lineStart = blockStart;
    for (let i = first; i < curIdx; i++) lineStart += lines[i].length + 1;
    const relColOffset = Math.max(0, pos - lineStart);
    return {
      text,
      lines,
      first,
      last,
      curIdx,
      rowIdx: curIdx - first,
      parsed,
      blockStart,
      blockEnd,
      lineStart,
      relColOffset,
    };
  }

  function formatParsedTableRows(parsed) {
    const colCount = Math.max(1, ...parsed.map((r) => r.length));
    const aligns = [];
    for (let c = 0; c < colCount; c++) {
      const sep = parsed[1]?.[c] || "---";
      const left = sep.startsWith(":");
      const right = sep.endsWith(":");
      aligns.push(left && right ? "center" : right ? "right" : left ? "left" : "none");
    }
    const widths = new Array(colCount).fill(3);
    for (let r = 0; r < parsed.length; r++) {
      if (r === 1) continue;
      for (let c = 0; c < colCount; c++) {
        widths[c] = Math.max(widths[c], stringDisplayWidth(parsed[r][c] || ""));
      }
    }
    return parsed.map((cells, r) => {
      const cols = [];
      for (let c = 0; c < colCount; c++) {
        const w = widths[c];
        if (r === 1) {
          const a = aligns[c];
          if (a === "center") cols.push(`:${"-".repeat(Math.max(1, w - 2))}:`);
          else if (a === "right") cols.push(`${"-".repeat(Math.max(2, w - 1))}:`);
          else if (a === "left") cols.push(`:${"-".repeat(Math.max(2, w - 1))}`);
          else cols.push("-".repeat(w));
        } else {
          const val = cells[c] || "";
          cols.push(val + " ".repeat(Math.max(0, w - stringDisplayWidth(val))));
        }
      }
      return `| ${cols.join(" | ")} |`;
    });
  }

  function getTableCellRanges(rowLine) {
    const ranges = [];
    let inBackticks = 0;
    let cellStart = -1;
    for (let i = 0; i < rowLine.length; i++) {
      const ch = rowLine[i];
      if (ch === "\\" && inBackticks === 0 && i + 1 < rowLine.length) {
        i++;
        continue;
      }
      if (ch === "`") {
        let j = i;
        while (j < rowLine.length && rowLine[j] === "`") j++;
        const len = j - i;
        if (inBackticks === 0) inBackticks = len;
        else if (inBackticks === len) inBackticks = 0;
        i = j - 1;
        continue;
      }
      if (ch === "|" && inBackticks === 0) {
        if (cellStart >= 0) {
          let s = cellStart;
          let e = i;
          while (s < e && rowLine[s] === " ") s++;
          while (e > s && rowLine[e - 1] === " ") e--;
          ranges.push([s, e]);
        }
        cellStart = i + 1;
      }
    }
    return ranges;
  }

  function getCurrentTableCellIndex(rowLine, relOffset) {
    let inBackticks = 0;
    let pipesBefore = 0;
    for (let i = 0; i < Math.min(relOffset, rowLine.length); i++) {
      const ch = rowLine[i];
      if (ch === "\\" && inBackticks === 0 && i + 1 < rowLine.length) {
        i++;
        continue;
      }
      if (ch === "`") {
        let j = i;
        while (j < rowLine.length && rowLine[j] === "`") j++;
        const len = j - i;
        if (inBackticks === 0) inBackticks = len;
        else if (inBackticks === len) inBackticks = 0;
        i = j - 1;
        continue;
      }
      if (ch === "|" && inBackticks === 0) pipesBefore++;
    }
    const offset = rowLine.trimStart().startsWith("|") ? 1 : 0;
    return Math.max(0, pipesBefore - offset);
  }

  function navigateEditorTableCell(reverse) {
    const info = findTableBoundsAtCursor();
    if (!info || !editorTextarea) return false;
    const colCount = Math.max(1, ...info.parsed.map((r) => r.length));
    const curRowLine = info.lines[info.curIdx] || "";
    const colIdx = Math.min(colCount - 1, getCurrentTableCellIndex(curRowLine, info.relColOffset));
    let nextRow = info.rowIdx;
    let nextCol = colIdx + (reverse ? -1 : 1);
    if (nextCol >= colCount) {
      nextCol = 0;
      nextRow++;
      if (nextRow === 1) nextRow = 2;
      if (nextRow >= info.parsed.length) {
        // Append a new empty row on Tab past last cell.
        const newRow = new Array(colCount).fill("");
        info.parsed.push(newRow);
        const formatted = formatParsedTableRows(info.parsed);
        const outText = formatted.join("\n");
        let rowStart = info.blockStart;
        for (let i = 0; i < nextRow; i++) rowStart += formatted[i].length + 1;
        const ranges = getTableCellRanges(formatted[nextRow] || "");
        const [cs, ce] = ranges[0] || [2, 2];
        replaceEditorRange(info.blockStart, info.blockEnd, outText, rowStart + cs, rowStart + ce);
        return true;
      }
    } else if (nextCol < 0) {
      nextCol = colCount - 1;
      nextRow--;
      if (nextRow === 1) nextRow = 0;
      if (nextRow < 0) return false;
    }

    const targetLineIdx = info.first + nextRow;
    let rowStart = 0;
    for (let i = 0; i < targetLineIdx; i++) rowStart += info.lines[i].length + 1;
    const ranges = getTableCellRanges(info.lines[targetLineIdx] || "");
    const target = ranges[nextCol];
    if (target) {
      editorTextarea.setSelectionRange(rowStart + target[0], rowStart + target[1]);
      scheduleEditorStatusUpdate();
      return true;
    }
    editorTextarea.setSelectionRange(rowStart, rowStart);
    return true;
  }

  function mutateTableAtCursor(op) {
    const info = findTableBoundsAtCursor();
    if (!info || !editorTextarea) {
      showToast(
        tStr(
          "caelmark.toast.table_cursor_first",
          null,
          "Place the cursor inside a Markdown table first.",
        ),
      );
      return false;
    }
    const colCount = Math.max(1, ...info.parsed.map((r) => r.length));
    for (const row of info.parsed) {
      while (row.length < colCount) row.push("");
    }
    const curCol = Math.min(
      colCount - 1,
      getCurrentTableCellIndex(info.lines[info.curIdx] || "", info.relColOffset),
    );
    let focusRow = info.rowIdx;
    if (op === "add_row") {
      const insertAt = Math.max(2, info.rowIdx + 1);
      info.parsed.splice(insertAt, 0, new Array(colCount).fill(""));
      focusRow = insertAt;
    } else if (op === "del_row") {
      if (info.rowIdx <= 1 || info.parsed.length <= 2) {
        showToast(
          tStr(
            "caelmark.toast.table_cannot_del_header",
            null,
            "Cannot delete the header or separator row.",
          ),
        );
        return false;
      }
      info.parsed.splice(info.rowIdx, 1);
      focusRow = Math.min(info.rowIdx, info.parsed.length - 1);
    } else if (op === "add_col") {
      const insertCol = curCol + 1;
      for (let r = 0; r < info.parsed.length; r++) {
        info.parsed[r].splice(insertCol, 0, r === 1 ? "---" : r === 0 ? "Column" : "");
      }
    } else if (op === "del_col") {
      if (colCount <= 1) {
        showToast(
          tStr(
            "caelmark.toast.table_cannot_del_last_col",
            null,
            "Cannot delete the only remaining column.",
          ),
        );
        return false;
      }
      for (let r = 0; r < info.parsed.length; r++) {
        info.parsed[r].splice(curCol, 1);
      }
    } else {
      return false;
    }
    const formatted = formatParsedTableRows(info.parsed);
    const outText = formatted.join("\n");
    let rowStart = info.blockStart;
    for (let i = 0; i < focusRow; i++) rowStart += formatted[i].length + 1;
    replaceEditorRange(info.blockStart, info.blockEnd, outText, rowStart, rowStart);
    return true;
  }

  function formatEntireMarkdownDocument() {
    if (!editorTextarea) return false;
    const text = editorTextarea.value;
    const lines = text.split("\n");
    const isTableRow = (s) => {
      const t = s.trim();
      return t.length >= 2 && hasUnescapedPipe(t);
    };
    const isSepRow = (cells) => cells.length > 0 && cells.every((c) => /^:?-{1,}:?$/.test(c));
    const isHeading = (s) => /^#{1,6}[ \t]+\S/.test(s);
    const isListItem = (s) => /^[ \t]*(?:[-*+]|\d+[.)])[ \t]+/.test(s);
    const isFenceLine = (s) => {
      const t = s.trimStart();
      if (t.startsWith("```")) return { ch: "`", len: t.length - t.replace(/^`+/, "").length };
      if (t.startsWith("~~~")) return { ch: "~", len: t.length - t.replace(/^~+/, "").length };
      return null;
    };

    const out = [];
    let i = 0;
    // Preserve leading YAML frontmatter verbatim.
    if (lines[0] === "---") {
      out.push(lines[0]);
      i = 1;
      while (i < lines.length) {
        out.push(lines[i]);
        if (lines[i] === "---") {
          i++;
          break;
        }
        i++;
      }
    }

    let fence = null;
    let blankRun = 0;
    while (i < lines.length) {
      const rawLine = lines[i];
      const f = isFenceLine(rawLine);
      if (fence) {
        out.push(rawLine);
        if (f && f.ch === fence.ch && f.len >= fence.len && rawLine.trim().length === f.len) {
          fence = null;
        }
        i++;
        continue;
      }
      if (f && f.len >= 3) {
        fence = f;
        blankRun = 0;
        out.push(rawLine);
        i++;
        continue;
      }

      // Align GFM tables in-place.
      if (
        isTableRow(rawLine) &&
        i + 1 < lines.length &&
        isTableRow(lines[i + 1]) &&
        isSepRow(splitMarkdownTableCells(lines[i + 1]))
      ) {
        let j = i;
        const tblParsed = [];
        while (j < lines.length && isTableRow(lines[j])) {
          tblParsed.push(splitMarkdownTableCells(lines[j]));
          j++;
        }
        const fmtRows = formatParsedTableRows(tblParsed);
        if (out.length > 0 && out[out.length - 1] !== "") out.push("");
        for (const r of fmtRows) out.push(r);
        blankRun = 0;
        i = j;
        continue;
      }

      // Strip trailing whitespace (preserve intentional two-space hard break).
      let line = rawLine;
      if (!rawLine.endsWith("  ") || rawLine.trim().length === 0) {
        let end = rawLine.length;
        while (end > 0 && (rawLine[end - 1] === " " || rawLine[end - 1] === "\t")) end--;
        line = rawLine.slice(0, end);
      }

      if (line.length === 0) {
        if (blankRun < 1 && out.length > 0) {
          out.push("");
        }
        blankRun++;
        i++;
        continue;
      }

      if (isHeading(line)) {
        if (out.length > 0 && out[out.length - 1] !== "") out.push("");
        out.push(line);
        if (i + 1 < lines.length && lines[i + 1].trim().length > 0 && !isHeading(lines[i + 1])) {
          out.push("");
          blankRun = 1;
        } else {
          blankRun = 0;
        }
        i++;
        continue;
      }

      if (isListItem(line) && out.length > 0) {
        const prev = out[out.length - 1];
        if (prev !== "" && !isListItem(prev) && !prev.startsWith("  ") && !prev.startsWith("\t")) {
          out.push("");
        }
      }
      blankRun = 0;
      out.push(line);
      i++;
    }

    while (out.length > 0 && out[out.length - 1] === "") out.pop();
    const formatted = out.join("\n") + (text.endsWith("\n") && out.length > 0 ? "\n" : "");
    if (formatted === text) {
      showToast(
        tStr("caelmark.toast.doc_already_formatted", null, "Markdown is already formatted."),
      );
      return false;
    }
    const prevSel = Math.min(editorTextarea.selectionStart || 0, formatted.length);
    replaceEditorRange(0, text.length, formatted, prevSel, prevSel);
    showToast(tStr("caelmark.toast.doc_formatted", null, "Formatted Markdown document"));
    return true;
  }

  function moveEditorLines(delta) {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const blockStart = text.lastIndexOf("\n", start - 1) + 1;
    const adjEnd = end > start && text[end - 1] === "\n" ? end - 1 : end;
    const nextNl = text.indexOf("\n", adjEnd);
    const blockEnd = nextNl === -1 ? text.length : nextNl;
    const block = text.slice(blockStart, blockEnd);

    if (delta < 0) {
      if (blockStart === 0) return;
      const prevStart = text.lastIndexOf("\n", blockStart - 2) + 1;
      const prevLine = text.slice(prevStart, blockStart - 1);
      const replaced = `${block}\n${prevLine}`;
      const shift = prevLine.length + 1;
      replaceEditorRange(prevStart, blockEnd, replaced, start - shift, end - shift);
    } else {
      if (blockEnd >= text.length) return;
      const afterNl = text.indexOf("\n", blockEnd + 1);
      const nextEnd = afterNl === -1 ? text.length : afterNl;
      const nextLine = text.slice(blockEnd + 1, nextEnd);
      const replaced = `${nextLine}\n${block}`;
      const shift = nextLine.length + 1;
      replaceEditorRange(blockStart, nextEnd, replaced, start + shift, end + shift);
    }
  }

  function duplicateEditorLinesOrSelection() {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    if (start !== end) {
      const sel = text.slice(start, end);
      replaceEditorRange(end, end, sel, end, end + sel.length);
      return;
    }
    const lineStart = text.lastIndexOf("\n", start - 1) + 1;
    const nextNl = text.indexOf("\n", start);
    const lineEnd = nextNl === -1 ? text.length : nextNl;
    const line = text.slice(lineStart, lineEnd);
    const insert = `\n${line}`;
    replaceEditorRange(lineEnd, lineEnd, insert, start + insert.length, start + insert.length);
  }

  function toggleEditorHtmlComment() {
    if (!editorTextarea) return;
    const text = editorTextarea.value;
    let start = editorTextarea.selectionStart;
    let end = editorTextarea.selectionEnd;
    if (start === end) {
      start = text.lastIndexOf("\n", start - 1) + 1;
      const nextNl = text.indexOf("\n", end);
      end = nextNl === -1 ? text.length : nextNl;
    }
    const sel = text.slice(start, end);
    const trimmed = sel.trim();
    if (trimmed.startsWith("<!--") && trimmed.endsWith("-->") && trimmed.length >= 7) {
      const innerStart = sel.indexOf("<!--") + 4;
      const innerEnd = sel.lastIndexOf("-->");
      const inner = sel.slice(innerStart, innerEnd).trim();
      replaceEditorRange(start, end, inner, start, start + inner.length);
    } else {
      const wrapped = `<!-- ${sel} -->`;
      replaceEditorRange(start, end, wrapped, start + 5, start + 5 + sel.length);
    }
  }

  // Lazy Vault-Free Inline Autocomplete (zero Read-mode DOM/listeners)
  let acPopupEl = null;
  let acItems = [];
  let acIndex = 0;
  let acContext = null;
  let acTargetsLoaded = false;
  let acTargetsLoading = false;
  let acTargets = { files: [], images: [] };
  let acHeadingSeq = 0;
  let acHeadingTimer = 0;
  const acHeadingCache = new Map();

  function ensureAutocompletePopup() {
    if (!acPopupEl && editorPaneEl) {
      acPopupEl = document.createElement("div");
      acPopupEl.id = "editor-autocomplete";
      acPopupEl.className = "editor-autocomplete hidden";
      acPopupEl.setAttribute("role", "listbox");
      acPopupEl.setAttribute("aria-label", "Inline completion suggestions");
      editorPaneEl.appendChild(acPopupEl);
    }
    return acPopupEl;
  }

  function hideAutocomplete() {
    acContext = null;
    acItems = [];
    acIndex = 0;
    if (acPopupEl) {
      acPopupEl.classList.add("hidden");
      acPopupEl.innerHTML = "";
    }
    editorTextarea?.removeAttribute("aria-activedescendant");
    editorTextarea?.removeAttribute("aria-controls");
  }

  function requestCompletionTargetsIfNeeded() {
    if (acTargetsLoaded || acTargetsLoading) return;
    acTargetsLoading = true;
    postIpc("list_completion_targets");
  }

  function encodeMarkdownLinkTarget(relPath) {
    return relPath
      .split("/")
      .map((seg) => encodeURIComponent(seg).replace(/\(/g, "%28").replace(/\)/g, "%29"))
      .join("/");
  }

  function detectAutocompleteContext() {
    if (!editorTextarea) return null;
    const pos = editorTextarea.selectionStart;
    if (pos !== editorTextarea.selectionEnd) return null;
    const text = editorTextarea.value;
    const lineStart = text.lastIndexOf("\n", pos - 1) + 1;
    const before = text.slice(lineStart, pos);

    // 1. Image link: ![](query
    const imgIdx = before.lastIndexOf("![](");
    const mdIdx = before.lastIndexOf("](");
    const wikiIdx = before.lastIndexOf("[[");

    if (imgIdx >= 0 && imgIdx >= mdIdx - 1 && imgIdx >= wikiIdx) {
      const q = before.slice(imgIdx + 4);
      if (!q.includes(")") && !q.startsWith("http:") && !q.startsWith("https:")) {
        return { kind: "image", query: q, replaceStart: lineStart + imgIdx + 4, replaceEnd: pos };
      }
    }
    if (mdIdx >= 0 && mdIdx > wikiIdx) {
      const q = before.slice(mdIdx + 2);
      if (!q.includes(")") && !q.startsWith("http:") && !q.startsWith("https:")) {
        const hashIdx = q.indexOf("#");
        if (hashIdx >= 0) {
          return {
            kind: "anchor",
            filePart: q.slice(0, hashIdx),
            query: q.slice(hashIdx + 1),
            replaceStart: lineStart + mdIdx + 2 + hashIdx + 1,
            replaceEnd: pos,
            isWiki: false,
          };
        }
        return {
          kind: "file",
          query: q,
          replaceStart: lineStart + mdIdx + 2,
          replaceEnd: pos,
          isWiki: false,
        };
      }
    }
    if (wikiIdx >= 0) {
      const q = before.slice(wikiIdx + 2);
      if (!q.includes("]") && !q.includes("|")) {
        const hashIdx = q.indexOf("#");
        if (hashIdx >= 0) {
          return {
            kind: "anchor",
            filePart: q.slice(0, hashIdx),
            query: q.slice(hashIdx + 1),
            replaceStart: lineStart + wikiIdx + 2 + hashIdx + 1,
            replaceEnd: pos,
            isWiki: true,
          };
        }
        return {
          kind: "file",
          query: q,
          replaceStart: lineStart + wikiIdx + 2,
          replaceEnd: pos,
          isWiki: true,
        };
      }
    }
    return null;
  }

  function renderAutocompletePopup() {
    if (!acContext || acItems.length === 0) {
      hideAutocomplete();
      return;
    }
    const popup = ensureAutocompletePopup();
    if (!popup || !editorTextarea) return;
    if (acIndex >= acItems.length) acIndex = 0;
    popup.innerHTML = acItems
      .map((item, idx) => {
        const sel = idx === acIndex;
        return `<button class="ac-item ${sel ? "selected" : ""}" id="ac-opt-${idx}" type="button" role="option" tabindex="-1" aria-selected="${sel ? "true" : "false"}" data-ac-idx="${idx}">
          <span class="ac-label">${escapeHtml(item.label)}</span>
          ${item.sub ? `<span class="ac-sub">${escapeHtml(item.sub)}</span>` : ""}
        </button>`;
      })
      .join("");
    popup.classList.remove("hidden");
    editorTextarea.setAttribute("aria-controls", popup.id);
    editorTextarea.setAttribute("aria-activedescendant", `ac-opt-${acIndex}`);
    popup.querySelectorAll(".ac-item").forEach((btn) => {
      btn.addEventListener("mousedown", (e) => {
        e.preventDefault();
        const idx = Number(btn.getAttribute("data-ac-idx"));
        acceptAutocompleteItem(idx);
      });
    });
  }

  function acceptAutocompleteItem(idx) {
    const item = acItems[idx];
    if (!item || !acContext || !editorTextarea) return;
    const { replaceStart, replaceEnd } = acContext;
    const val = item.insertText;
    hideAutocomplete();
    replaceEditorRange(
      replaceStart,
      replaceEnd,
      val,
      replaceStart + val.length,
      replaceStart + val.length,
    );
  }

  function refreshAutocomplete() {
    const ctx = detectAutocompleteContext();
    if (!ctx) {
      hideAutocomplete();
      return;
    }
    acContext = ctx;
    const ql = ctx.query.toLowerCase();

    if (ctx.kind === "file" || ctx.kind === "image") {
      requestCompletionTargetsIfNeeded();
      const pool = ctx.kind === "image" ? acTargets.images : acTargets.files;
      const matches = [];
      for (const rel of pool) {
        if (rel.startsWith("\\\\") || rel.startsWith("//")) continue;
        if (!ql || rel.toLowerCase().includes(ql)) {
          const insertText = ctx.isWiki
            ? rel.replace(/\.(md|markdown|mdown|mkd)$/i, "")
            : encodeMarkdownLinkTarget(rel);
          matches.push({ label: rel, sub: ctx.kind === "image" ? "image" : "file", insertText });
          if (matches.length >= 25) break;
        }
      }
      acItems = matches;
      acIndex = 0;
      renderAutocompletePopup();
      return;
    }

    if (ctx.kind === "anchor") {
      const targetFile = (ctx.filePart || "").trim();
      if (!targetFile) {
        const toc = Array.isArray(state.toc) ? state.toc : [];
        acItems = toc
          .filter(
            (h) =>
              !ql ||
              (h.id || "").toLowerCase().includes(ql) ||
              (h.text || "").toLowerCase().includes(ql),
          )
          .slice(0, 25)
          .map((h) => ({ label: h.text || h.id, sub: `#${h.id}`, insertText: h.id }));
        acIndex = 0;
        renderAutocompletePopup();
        return;
      }
      const cached = acHeadingCache.get(targetFile);
      if (cached) {
        acItems = cached
          .filter(
            (h) =>
              !ql ||
              (h.id || "").toLowerCase().includes(ql) ||
              (h.text || "").toLowerCase().includes(ql),
          )
          .slice(0, 25)
          .map((h) => ({ label: h.text || h.id, sub: `#${h.id}`, insertText: h.id }));
        acIndex = 0;
        renderAutocompletePopup();
        return;
      }
      if (acHeadingTimer) clearTimeout(acHeadingTimer);
      acHeadingTimer = setTimeout(() => {
        acHeadingTimer = 0;
        const seq = ++acHeadingSeq;
        postIpc("get_file_headings", { seq, target_path: targetFile });
      }, 150);
    }
  }

  function handleEditorAutoPair(e) {
    if (!editorTextarea || e.ctrlKey || e.altKey || e.metaKey) return false;
    const pairs = {
      "`": "`",
      "*": "*",
      _: "_",
      "~": "~",
      "[": "]",
      "(": ")",
      '"': '"',
    };
    const closeCh = pairs[e.key];
    if (!closeCh) return false;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    if (start === end) return false;
    const selected = editorTextarea.value.slice(start, end);
    const hasNewline = selected.includes("\n");
    const hasBlankLine = /\n\s*\n/.test(selected);

    if (e.key === "`" && hasNewline) {
      e.preventDefault();
      const fenced = `\`\`\`\n${selected}\n\`\`\``;
      replaceEditorRange(start, end, fenced, start + 4, start + 4 + selected.length);
      return true;
    }
    if (e.key === "~") {
      if (hasBlankLine) return false;
      e.preventDefault();
      replaceEditorRange(start, end, `~~${selected}~~`, start + 2, end + 2);
      return true;
    }
    if (hasBlankLine && (e.key === "*" || e.key === "_" || e.key === '"')) {
      return false;
    }
    e.preventDefault();
    replaceEditorRange(start, end, `${e.key}${selected}${closeCh}`, start + 1, end + 1);
    return true;
  }

  let htmlPasteSeq = 0;
  let pendingHtmlPaste = null;
  let forcePlainPaste = false;
  let forcePlainPasteTimer = 0;

  function handleEditorPaste(e) {
    if (!editorTextarea || !e.clipboardData) return;
    const pastePlainOnly = forcePlainPaste;
    forcePlainPaste = false;
    if (forcePlainPasteTimer) {
      clearTimeout(forcePlainPasteTimer);
      forcePlainPasteTimer = 0;
    }

    // 1. Clipboard image paste -> save safely via Rust into ./assets/ and insert Markdown image.
    const items = Array.from(e.clipboardData.items || []);
    const imgItem = items.find((it) => it.kind === "file" && it.type.startsWith("image/"));
    if (imgItem) {
      const file = imgItem.getAsFile();
      if (file) {
        e.preventDefault();
        if (file.size > 15 * 1024 * 1024) {
          showToast(
            tStr(
              "caelmark.toast.paste_too_large",
              null,
              "Image exceeds maximum paste size (15 MB).",
            ),
          );
          return;
        }
        const reader = new FileReader();
        reader.onload = () => {
          const result = typeof reader.result === "string" ? reader.result : "";
          const commaIdx = result.indexOf(",");
          if (commaIdx < 0) return;
          postIpc("save_pasted_image", {
            mime: file.type || "image/png",
            base64: result.slice(commaIdx + 1),
          });
        };
        reader.readAsDataURL(file);
        return;
      }
    }

    // 2. Smart URL paste: pasting http(s):// over selected text wraps it as [selected](url).
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    const plainText = e.clipboardData.getData("text/plain") || "";
    if (start !== end) {
      const pasted = plainText.trim();
      const fullText = editorTextarea.value;
      const selected = fullText.slice(start, end);
      const lineStart = fullText.lastIndexOf("\n", start - 1) + 1;
      const beforeOnLine = fullText.slice(lineStart, start);
      const mdOpenIdx = beforeOnLine.lastIndexOf("](");
      const insideExistingHref = mdOpenIdx !== -1 && !beforeOnLine.includes(")", mdOpenIdx + 2);
      if (
        /^https?:\/\/\S+$/i.test(pasted) &&
        !/^https?:\/\//i.test(selected.trim()) &&
        !selected.includes("\n") &&
        !selected.includes("[") &&
        !selected.includes("]") &&
        !insideExistingHref
      ) {
        e.preventDefault();
        const dest = /[()<>]/.test(pasted) ? `<${pasted}>` : pasted;
        const wrapped = `[${selected}](${dest})`;
        replaceEditorRange(start, end, wrapped, start + wrapped.length, start + wrapped.length);
        return;
      }
    }

    // 3. Smart HTML-to-Markdown paste (unless Ctrl+Shift+V or disabled in Preferences -> Editor).
    if (!pastePlainOnly && state.config.smart_html_paste !== false) {
      const htmlData = e.clipboardData.getData("text/html") || "";
      if (htmlData.length > 0 && htmlData.includes("<") && htmlData.includes(">")) {
        e.preventDefault();
        const seq = ++htmlPasteSeq;
        pendingHtmlPaste = {
          seq,
          start,
          end,
          snapshot: editorTextarea.value,
          plainFallback: plainText,
        };
        postIpc("convert_html_paste", { seq, html: htmlData });
        return;
      }
    }

    // 4. Plain text fallback (explicitly intercept only for Ctrl+Shift+V so native undo works).
    if (pastePlainOnly && plainText) {
      e.preventDefault();
      replaceEditorRange(start, end, plainText, start + plainText.length, start + plainText.length);
    }
  }

  function ensureEditorInitialized() {
    if (editorInitialized || state.is_empty) return;
    const ws = document.getElementById("workspace");
    const readerPane = document.getElementById("reader-pane");
    if (!ws || !readerPane) return;

    editorPaneEl = document.createElement("section");
    editorPaneEl.id = "editor-pane";
    editorPaneEl.setAttribute("dir", "ltr");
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
          <button class="ed-btn" id="ed-btn-alert" type="button" title="Insert GitHub Alert ([!NOTE])" aria-label="Insert alert">! Alert</button>
          <button class="ed-btn" id="ed-btn-table" type="button" title="Insert GFM Table" aria-label="Insert table">Table</button>
          <button class="ed-btn" id="ed-btn-tbl-add-row" type="button" title="Add table row" aria-label="Add table row">+Row</button>
          <button class="ed-btn" id="ed-btn-tbl-add-col" type="button" title="Add table column" aria-label="Add table column">+Col</button>
          <button class="ed-btn" id="ed-btn-fmt-table" type="button" title="Format Table at Cursor (Alt+Shift+F)" aria-label="Format table">Align</button>
          <button class="ed-btn" id="ed-btn-fmt-doc" type="button" title="Format Markdown Document" aria-label="Format Markdown document">Format</button>
          <button class="ed-btn" id="ed-btn-hr" type="button" title="Horizontal rule" aria-label="Horizontal rule">—</button>
        </div>
        <div class="ed-tb-group">
          <button class="ed-btn ${editorWrapEnabled() ? "active" : ""}" id="ed-btn-wrap" type="button" title="Toggle word wrap" aria-pressed="${editorWrapEnabled() ? "true" : "false"}">Wrap</button>
          <button class="ed-btn" id="ed-btn-find" type="button" title="Find and Replace (Ctrl+H)">Find</button>
        </div>
      </div>
      <div id="editor-find-bar" class="hidden" role="search" aria-label="Find and replace in editor">
        <div class="ed-find-row">
          <input id="ed-find-input" type="search" placeholder="${escapeHtml(tStr("caelmark.find.placeholder", null, "Find…"))}" aria-label="Find in editor">
          <button class="ed-btn" id="ed-find-case" type="button" title="${escapeHtml(tStr("caelmark.a11y.match_case", null, "Match case"))}" aria-label="${escapeHtml(tStr("caelmark.a11y.match_case", null, "Match case"))}" aria-pressed="false">Aa</button>
          <span id="ed-find-count" role="status" aria-atomic="true">0 / 0</span>
          <button class="ed-btn" id="ed-find-prev" type="button" title="${escapeHtml(tStr("caelmark.find.prev_title", null, "Previous match"))}" aria-label="${escapeHtml(tStr("caelmark.a11y.previous_match", null, "Previous match"))}">↑</button>
          <button class="ed-btn" id="ed-find-next" type="button" title="${escapeHtml(tStr("caelmark.find.next_title", null, "Next match"))}" aria-label="${escapeHtml(tStr("caelmark.a11y.next_match", null, "Next match"))}">↓</button>
          <button class="ed-btn" id="ed-find-close" type="button" title="${escapeHtml(tStr("caelmark.find.close_title", null, "Close (Esc)"))}" aria-label="${escapeHtml(tStr("caelmark.a11y.close_find_bar", null, "Close find and replace"))}">✕</button>
        </div>
        <div class="ed-replace-row">
          <input id="ed-replace-input" type="text" placeholder="${escapeHtml(tStr("caelmark.find.replace_placeholder", null, "Replace…"))}" aria-label="Replace with">
          <button class="ed-btn" id="ed-replace-one" type="button">${escapeHtml(tStr("caelmark.find.replace", null, "Replace"))}</button>
          <button class="ed-btn" id="ed-replace-all" type="button">${escapeHtml(tStr("caelmark.find.replace_all", null, "Replace All"))}</button>
        </div>
      </div>
      <div id="editor-body">
        <div id="editor-gutter" aria-hidden="true"></div>
        <span id="editor-kbd-hint" class="sr-only">Press Escape then Tab, or Ctrl+M, to move keyboard focus out of the editor. Press F6 to cycle between workspace panes.</span>
        <textarea id="editor-textarea" class="${editorWrapEnabled() ? "" : "nowrap"}" aria-label="Markdown source editor" aria-describedby="editor-kbd-hint" spellcheck="false" autocomplete="off" autocorrect="off" autocapitalize="off"></textarea>
      </div>
    `;

    editorResizerEl = document.createElement("div");
    editorResizerEl.id = "editor-resizer";
    editorResizerEl.setAttribute("role", "separator");
    editorResizerEl.setAttribute("aria-orientation", "vertical");
    editorResizerEl.setAttribute("aria-label", "Resize editor and preview panes");
    editorResizerEl.setAttribute("aria-controls", "editor-pane");
    editorResizerEl.setAttribute("aria-valuemin", "20");
    editorResizerEl.setAttribute("aria-valuemax", "80");
    editorResizerEl.setAttribute("aria-valuenow", String(state.config.split_ratio || 50));
    editorResizerEl.setAttribute("tabindex", "0");

    ws.insertBefore(editorPaneEl, readerPane);
    ws.insertBefore(editorResizerEl, readerPane);

    editorTextarea = editorPaneEl.querySelector("#editor-textarea");
    editorGutter = editorPaneEl.querySelector("#editor-gutter");
    editorFindBar = editorPaneEl.querySelector("#editor-find-bar");

    const initTextLf = normalizeLf(state.raw_markdown || "");
    if (savedBaselineLf === null) {
      savedBaselineLf = initTextLf;
    }
    editorTextarea.value = initTextLf;
    const initSelStart = Math.max(
      0,
      Math.min(initTextLf.length, safeInt(state.editor_sel_start, 0)),
    );
    const initSelEnd = Math.max(
      initSelStart,
      Math.min(initTextLf.length, safeInt(state.editor_sel_end, initSelStart)),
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
    bind("#ed-btn-alert", () => insertEditorAlert("NOTE"));
    bind("#ed-btn-table", () => insertEditorTable());
    bind("#ed-btn-tbl-add-row", () => mutateTableAtCursor("add_row"));
    bind("#ed-btn-tbl-add-col", () => mutateTableAtCursor("add_col"));
    bind("#ed-btn-fmt-table", () => formatMarkdownTableAtCursor());
    bind("#ed-btn-fmt-doc", () => formatEntireMarkdownDocument());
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

    editorTextarea.addEventListener("input", () => {
      onEditorInput();
      refreshAutocomplete();
    });
    editorTextarea.addEventListener("keyup", (e) => {
      const navKeys = [
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "PageUp",
        "PageDown",
        "Home",
        "End",
      ];
      scheduleEditorStatusUpdate(null, navKeys.includes(e.key));
    });
    editorTextarea.addEventListener("click", () => scheduleEditorStatusUpdate(null, true));
    editorTextarea.addEventListener("select", () => scheduleEditorStatusUpdate());
    editorTextarea.addEventListener(
      "scroll",
      () => {
        if (editorGutter) {
          if (editorGutter.classList.contains("virtualized")) {
            renderVirtualGutter(false);
          } else {
            editorGutter.scrollTop = editorTextarea.scrollTop;
          }
        }
        if (editorScrollSyncPending) return;
        editorScrollSyncPending = true;
        requestAnimationFrame(() => {
          editorScrollSyncPending = false;
          syncPreviewFromEditorScroll();
        });
      },
      { passive: true },
    );
    const edToolbarBtns = Array.from(editorPaneEl.querySelectorAll("#editor-toolbar .ed-btn"));
    edToolbarBtns.forEach((btn, idx) => {
      btn.setAttribute("tabindex", idx === 0 ? "0" : "-1");
      btn.addEventListener("keydown", (e) => {
        if (
          e.key === "ArrowRight" ||
          e.key === "ArrowLeft" ||
          e.key === "Home" ||
          e.key === "End"
        ) {
          e.preventDefault();
          const nextIdx =
            e.key === "Home"
              ? 0
              : e.key === "End"
                ? edToolbarBtns.length - 1
                : (idx + (e.key === "ArrowRight" ? 1 : -1) + edToolbarBtns.length) %
                  edToolbarBtns.length;
          edToolbarBtns.forEach((b, bIdx) => {
            b.setAttribute("tabindex", bIdx === nextIdx ? "0" : "-1");
          });
          edToolbarBtns[nextIdx]?.focus();
        }
      });
    });

    editorTextarea.addEventListener("blur", () => {
      editorEscArmed = false;
      hideAutocomplete();
    });
    editorTextarea.addEventListener("paste", (e) => handleEditorPaste(e));
    editorTextarea.addEventListener("keydown", (e) => {
      if (acContext && acItems.length > 0) {
        if (e.key === "ArrowDown") {
          e.preventDefault();
          acIndex = (acIndex + 1) % acItems.length;
          renderAutocompletePopup();
          return;
        }
        if (e.key === "ArrowUp") {
          e.preventDefault();
          acIndex = (acIndex - 1 + acItems.length) % acItems.length;
          renderAutocompletePopup();
          return;
        }
        if ((e.key === "Enter" || e.key === "Tab") && !e.ctrlKey && !e.altKey && !e.metaKey) {
          e.preventDefault();
          acceptAutocompleteItem(acIndex);
          return;
        }
        if (e.key === "Escape") {
          e.preventDefault();
          hideAutocomplete();
          return;
        }
      }
      if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && e.key === "ArrowUp") {
        e.preventDefault();
        moveEditorLines(-1);
        return;
      }
      if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && e.key === "ArrowDown") {
        e.preventDefault();
        moveEditorLines(1);
        return;
      }
      if (e.ctrlKey && e.shiftKey && !e.altKey && e.key.toLowerCase() === "d") {
        e.preventDefault();
        duplicateEditorLinesOrSelection();
        return;
      }
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key === "/") {
        e.preventDefault();
        toggleEditorHtmlComment();
        return;
      }
      if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        const findBarEl = document.getElementById("find-bar");
        const ctxMenuEl = document.getElementById("context-menu");
        if (
          !activeModalEl &&
          !activePopover &&
          !zenMode &&
          (!findBarEl || findBarEl.classList.contains("hidden")) &&
          (!ctxMenuEl || ctxMenuEl.classList.contains("hidden")) &&
          (!editorFindBar || editorFindBar.classList.contains("hidden"))
        ) {
          editorEscArmed = true;
          announce("Press Tab or Shift+Tab to leave editor");
        }
        return;
      }
      if (e.key === "Tab" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        if (editorTabMovesFocus || editorEscArmed) {
          editorEscArmed = false;
          return;
        }
        e.preventDefault();
        if (!navigateEditorTableCell(e.shiftKey)) {
          handleEditorIndent(e.shiftKey);
        }
        return;
      }
      editorEscArmed = false;
      if (e.altKey && e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        formatMarkdownTableAtCursor();
        return;
      }
      if (handleEditorAutoPair(e)) return;
      if (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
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
      { passive: true },
    );

    const onEditorLayoutResize = () => {
      invalidateEditorMetrics();
      scheduleStatusBarAlignment();
      if (viewMode === "read") return;
      if (editorGutter?.classList.contains("virtualized")) {
        renderVirtualGutter(false);
      } else if (editorWrapEnabled()) {
        if (editorWrapMeasureTimer) clearTimeout(editorWrapMeasureTimer);
        editorWrapMeasureTimer = setTimeout(() => {
          editorWrapMeasureTimer = 0;
          measureWrappedGutter();
        }, 80);
      }
    };

    if (typeof ResizeObserver === "function") {
      editorResizeObserver = new ResizeObserver(onEditorLayoutResize);
      editorResizeObserver.observe(editorTextarea);
    } else {
      window.addEventListener("resize", onEditorLayoutResize);
    }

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

    if (
      mode !== "read" &&
      (!rawMarkdownLoaded || (state.dirty && !state.is_untitled && savedBaselineLf === null))
    ) {
      ensureRawMarkdown(() => setViewMode(mode, opts));
      return;
    }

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
    const readerMain = document.getElementById("reader-pane");
    if (viewMode === "edit") {
      readerMain?.removeAttribute("role");
      editorPaneEl?.setAttribute("role", "main");
    } else {
      editorPaneEl?.removeAttribute("role");
      readerMain?.setAttribute("role", "main");
    }
    const skipLink = document.getElementById("skip-link");
    if (skipLink) {
      skipLink.setAttribute("href", viewMode === "edit" ? "#editor-textarea" : "#reader-pane");
      skipLink.textContent =
        viewMode === "edit"
          ? "Skip to Markdown editor"
          : tStr("caelmark.a11y.skip_to_document", null, "Skip to document content");
    }
    if (viewMode !== "read") {
      ensureSyntaxCssLoaded();
      applySplitRatioStyle(state.config.split_ratio || 50);
      const lineCount = updateEditorGutterFast();
      updateEditorStatus(lineCount);
      if (viewMode === "split" && !opts.skipPreview) {
        previewDirtyInEditMode = false;
        schedulePreviewRender(true);
      }
      if (!opts.skipFocus && editorTextarea) {
        requestAnimationFrame(() => {
          editorTextarea?.focus({ preventScroll: true });
        });
      }
    } else {
      clearEditorMirror();
      if (previewDirtyInEditMode && !opts.skipPreview) {
        previewDirtyInEditMode = false;
        schedulePreviewRender(true);
      }
      if (editorFindBar && !editorFindBar.classList.contains("hidden")) {
        closeEditorFindBar(false);
      }
    }

    renderToolbar();
    renderTabBar();
    renderStatusBar();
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
      return parsed.protocol === mdfileBaseUrl.protocol && parsed.host === mdfileBaseUrl.host;
    } catch {
      return false;
    }
  }

  function effectiveTheme() {
    const mode = state.config.theme || "system";
    if (mode === "light" || mode === "dark") return mode;
    return state.system_dark ? "dark" : "light";
  }

  function readingWidthCss(w) {
    switch (w) {
      case "narrow":
        return "680px";
      case "wide":
        return "1120px";
      case "full":
        return "100%";
      default:
        return "860px";
    }
  }

  function marginCss(m) {
    switch (m) {
      case "compact":
        return "8mm";
      case "wide":
        return "25mm";
      default:
        return "15mm";
    }
  }

  function applyConfigStyles() {
    const cfg = state.config;
    const html = document.documentElement;
    const eff = effectiveTheme();
    html.setAttribute("data-theme", eff);
    html.setAttribute("data-theme-mode", cfg.theme || "system");
    html.setAttribute("data-contrast", cfg.boost_ui_contrast ? "high" : "standard");
    html.setAttribute("data-backdrop-blur", cfg.modal_backdrop_blur ? "on" : "off");

    const print = cfg.print || {};
    html.setAttribute("data-print-force-light", String(print.force_light !== false));
    html.setAttribute("data-print-wrap-code", String(print.wrap_code !== false));
    html.setAttribute("data-print-frontmatter", String(!!print.include_frontmatter));
    html.setAttribute("data-print-cover", String(!!print.frontmatter_cover));
    html.setAttribute("data-print-page-numbers", String(!!print.page_numbers));

    setOrRemoveCssVar(html.style, "--ui-font", resolveFontStack(cfg.ui_font, "ui"));
    const contentStack = resolveFontStack(cfg.body_font, "content");
    setOrRemoveCssVar(html.style, "--body-font", contentStack);
    setOrRemoveCssVar(html.style, "--content-font", contentStack);
    setOrRemoveCssVar(html.style, "--code-font", resolveFontStack(cfg.code_font, "mono"));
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
    const mCss = marginCss(print.margins);
    pageStyle.textContent = print.page_numbers
      ? `@page { margin: ${mCss}; @bottom-center { content: counter(page) " / " counter(pages); font-size: 9pt; color: #59636e; } }`
      : `@page { margin: ${mCss}; }`;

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
    invalidateEditorMetrics();
    scheduleStatusBarAlignment();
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
    state.config.split_ratio = Math.max(
      20,
      Math.min(80, Math.round(state.config.split_ratio || 50)),
    );
    state.config.view_mode =
      state.config.view_mode === "split" || state.config.view_mode === "edit"
        ? state.config.view_mode
        : "read";
    state.config.sidebar_tab =
      state.config.sidebar_tab === "files" ||
      state.config.sidebar_tab === "search" ||
      state.config.sidebar_tab === "links"
        ? state.config.sidebar_tab
        : "outline";
    if (state.config.print) {
      state.config.print.font_scale = Math.max(
        50,
        Math.min(200, state.config.print.font_scale || 100),
      );
    }

    const prevTheme = document.documentElement.getAttribute("data-theme");
    applyConfigStyles();
    const newTheme = document.documentElement.getAttribute("data-theme");
    if (prevTheme !== newTheme && state.has_mermaid) {
      renderMermaid();
    }
    if (
      patch.theme !== undefined ||
      patch.accent_light !== undefined ||
      patch.accent_dark !== undefined
    ) {
      activeAccentPrefsApi?.sync({
        accentLight: state.config.accent_light || "default",
        accentDark: state.config.accent_dark || "default",
        effectiveTheme: effectiveTheme(),
      });
    }
    renderToolbar();
    renderTabBar();
    renderStatusBar();
    if (
      editorInitialized &&
      viewMode !== "read" &&
      (patch.base_font_size !== undefined ||
        patch.code_font !== undefined ||
        patch.zoom_percent !== undefined)
    ) {
      updateEditorGutterFast();
    }
    if (patch.title_bar_path !== undefined) {
      updateDocumentTitle();
      renderFrontmatter();
    }
    if (patch.show_metrics !== undefined) {
      syncMetricsPolling();
    }
    if (!state.is_empty && (patch.sidebar_tab !== undefined || patch.toc_open === true)) {
      renderToc();
    }
    if (shouldReRenderPopovers && activePopover) {
      openPopover(activePopover.kind, activePopover.anchorId);
    }
    if (patch.block_remote_images !== undefined || patch.enable_wikilinks !== undefined) {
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
    const themeLabel = themeModeLabel(cfg.theme || "system");

    const menuButtons = `
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_file" ? "active" : ""}" id="btn-menu-file" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_file" ? "true" : "false"}">${escapeHtml(tStr("caelmark.menu.file", null, "File"))}</button>
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_edit" ? "active" : ""}" id="btn-menu-edit" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_edit" ? "true" : "false"}">${escapeHtml(tStr("caelmark.menu.edit", null, "Edit"))}</button>
      <button class="tb-btn tb-menu-btn ${activePopover?.kind === "menu_view" ? "active" : ""}" id="btn-menu-view" type="button" aria-haspopup="menu" aria-expanded="${activePopover?.kind === "menu_view" ? "true" : "false"}">${escapeHtml(tStr("caelmark.menu.view", null, "View"))}</button>
      <button class="tb-btn tb-menu-btn" id="btn-menu-commands" type="button" title="${escapeHtml(tStr("common.toolbar.commands_title", null, "Command Palette (Ctrl+K)"))}" aria-haspopup="dialog">${escapeHtml(tStr("common.toolbar.commands", null, "Commands"))}</button>
      <button class="tb-btn tb-menu-btn" id="btn-menu-about" type="button" aria-haspopup="dialog">${escapeHtml(tStr("common.toolbar.about", null, "About"))}</button>
    `;

    const leftHtml = state.is_empty
      ? `<div class="tb-group">${menuButtons}</div>`
      : `<div class="tb-group">
           ${menuButtons}
           <span class="tb-sep" aria-hidden="true"></span>
           <button class="tb-btn" id="btn-back" type="button" ${state.can_back ? "" : "disabled"} title="${escapeHtml(tStr("caelmark.toolbar.back_title", null, "Back (Alt+Left)"))}" aria-label="${escapeHtml(tStr("caelmark.toolbar.back", null, "Back"))}">${ICONS.back}</button>
           <button class="tb-btn" id="btn-fwd" type="button" ${state.can_forward ? "" : "disabled"} title="${escapeHtml(tStr("caelmark.toolbar.forward_title", null, "Forward (Alt+Right)"))}" aria-label="${escapeHtml(tStr("caelmark.toolbar.forward", null, "Forward"))}">${ICONS.fwd}</button>
           <button class="tb-btn" id="btn-reload" type="button" ${state.file_path ? "" : "disabled"} title="${escapeHtml(tStr("caelmark.toolbar.reload_title", null, "Reload (Ctrl+R)"))}" aria-label="${escapeHtml(tStr("caelmark.toolbar.reload", null, "Reload document"))}">${ICONS.reload}</button>
           <button class="tb-btn ${cfg.toc_open ? "active" : ""}" id="btn-toc" type="button" title="${escapeHtml(tStr("caelmark.toolbar.outline_title", null, "Outline (Ctrl+Shift+O)"))}" aria-label="${escapeHtml(tStr("caelmark.toolbar.outline", null, "Outline"))}" aria-pressed="${cfg.toc_open ? "true" : "false"}">${ICONS.toc}</button>
         </div>`;

    const modeSwitcherHtml = state.is_empty
      ? ""
      : `<div class="mode-group" role="group" aria-label="${escapeHtml(tStr("caelmark.a11y.view_mode", null, "View mode"))}">
           <button class="tb-btn mode-btn ${viewMode === "read" ? "active" : ""}" id="btn-mode-read" type="button" title="${escapeHtml(tStr("caelmark.toolbar.mode_read_title", null, "Read Mode (Ctrl+E to cycle)"))}" aria-pressed="${viewMode === "read" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_read", null, "Read"))}</button>
           <button class="tb-btn mode-btn ${viewMode === "split" ? "active" : ""}" id="btn-mode-split" type="button" title="${escapeHtml(tStr("caelmark.toolbar.mode_split_title", null, "Split Editor & Preview (Ctrl+E to cycle)"))}" aria-pressed="${viewMode === "split" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_split", null, "Split"))}</button>
           <button class="tb-btn mode-btn ${viewMode === "edit" ? "active" : ""}" id="btn-mode-edit" type="button" title="${escapeHtml(tStr("caelmark.toolbar.mode_edit_title", null, "Edit Mode (Ctrl+E to cycle)"))}" aria-pressed="${viewMode === "edit" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_edit", null, "Edit"))}</button>
         </div>`;
    const saveText = tStr("caelmark.toolbar.save", null, "Save");
    const showSaveBtn = !state.is_empty && (viewMode !== "read" || state.dirty);
    const saveBtnHtml = showSaveBtn
      ? `<button class="tb-btn ${state.dirty ? "tb-save-dirty" : ""}" id="btn-save" type="button" title="${escapeHtml(tStr("caelmark.toolbar.save_title", null, "Save (Ctrl+S)"))}" aria-label="${escapeHtml(state.dirty ? tStr("caelmark.toolbar.save_unsaved_aria", null, "Save unsaved changes") : saveText)}">${escapeHtml(state.dirty ? `${saveText} ●` : saveText)}</button>`
      : "";

    const rightHtml = `<div class="tb-group">
      ${modeSwitcherHtml}
      ${saveBtnHtml}
      ${state.is_empty || viewMode !== "read" ? "" : `<button class="tb-btn ${sourceMode ? "active" : ""}" id="btn-source" type="button" title="${escapeHtml(tStr("caelmark.toolbar.source_title", null, "View Source (Ctrl+U)"))}" aria-pressed="${sourceMode ? "true" : "false"}">${ICONS.code}<span>${escapeHtml(tStr("caelmark.toolbar.source", null, "Source"))}</span></button>`}
      <div class="zoom-group" role="group" aria-label="${escapeHtml(tStr("common.toolbar.zoom_aria", null, "Zoom"))}">
        <button class="tb-btn" id="btn-zoom-out" type="button" title="${escapeHtml(tStr("common.toolbar.zoom_out_title", null, "Zoom Out (Ctrl+-)"))}" aria-label="${escapeHtml(tStr("common.toolbar.zoom_out_aria", null, "Zoom out"))}">−</button>
        <button class="tb-btn" id="btn-zoom-reset" type="button" title="${escapeHtml(tStr("common.toolbar.zoom_reset_title", null, "Reset Zoom (Ctrl+0)"))}" aria-label="${escapeHtml(tStr("common.toolbar.zoom_reset_aria", { percent: fmtNum(zoomPercent) }, `Reset zoom, ${zoomPercent}%`))}">${escapeHtml(`${fmtNum(zoomPercent)}%`)}</button>
        <button class="tb-btn" id="btn-zoom-in" type="button" title="${escapeHtml(tStr("common.toolbar.zoom_in_title", null, "Zoom In (Ctrl+=)"))}" aria-label="${escapeHtml(tStr("common.toolbar.zoom_in_aria", null, "Zoom in"))}">+</button>
      </div>
      <button class="tb-btn" id="btn-theme" type="button" title="${escapeHtml(tStr("common.toolbar.theme_cycle_title", null, "Cycle Theme (Ctrl+Shift+T)"))}" aria-label="${escapeHtml(tStr("common.toolbar.theme_cycle_aria", { mode: themeLabel }, `Theme: ${themeLabel}. Cycle theme mode`))}">${ICONS.sun}<span>${escapeHtml(themeLabel)}</span></button>
      <button class="tb-btn ${cfg.always_on_top ? "active" : ""}" id="btn-pin" type="button" title="${escapeHtml(tStr("common.toolbar.always_on_top_title", null, "Always on Top (Ctrl+Shift+P)"))}" aria-label="${escapeHtml(tStr("common.toolbar.always_on_top_aria", null, "Always on top"))}" aria-pressed="${cfg.always_on_top ? "true" : "false"}">${ICONS.pin}</button>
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
        if (
          activePopover &&
          activePopover.kind.startsWith("menu_") &&
          activePopover.kind !== kind
        ) {
          openPopover(kind, id, false);
        }
      });
    };

    wireMenuBtn("btn-menu-file", "menu_file");
    wireMenuBtn("btn-menu-edit", "menu_edit");
    wireMenuBtn("btn-menu-view", "menu_view");
    on("btn-menu-commands", () => openCommandPalette());
    on("btn-menu-about", () => openAboutModal());

    on("btn-back", () => navigateHistory("back"));
    on("btn-fwd", () => navigateHistory("forward"));
    on("btn-reload", () => triggerManualReload());
    on("btn-toc", () => {
      if (state.is_empty) return;
      const next = !state.config.toc_open;
      updateConfig({ toc_open: next });
      announce(
        next
          ? tStr("caelmark.announce.sidebar_shown", null, "Sidebar shown")
          : tStr("caelmark.announce.sidebar_hidden", null, "Sidebar hidden"),
      );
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
    const controlsId = state.is_empty
      ? "empty-state"
      : viewMode === "edit"
        ? "editor-pane"
        : "reader-pane";
    const unsavedSr = tStr("common.tabs.unsaved_sr", null, " (unsaved changes)");
    const closeTitle = tStr("common.tabs.close_title", null, "Close Tab (Ctrl+W)");
    const itemsHtml = tabs
      .map((t) => {
        const tabId = safeInt(t.id, 0);
        const tooltip = t.file_path || t.title;
        const dirtyDot = t.dirty
          ? `<span class="tab-dirty-dot" aria-hidden="true">●</span><span class="sr-only">${escapeHtml(unsavedSr)}</span>`
          : "";
        const closeLabel = t.dirty
          ? tStr(
              "common.tabs.close_unsaved_aria",
              { title: t.title },
              `Close ${t.title} (unsaved changes)`,
            )
          : tStr("common.tabs.close_aria", { title: t.title }, `Close ${t.title}`);
        return `<div class="tab-wrapper ${t.active ? "active" : ""}" data-wrap-tab-id="${tabId}">
          <button class="tab-item ${t.active ? "active" : ""}" data-tab-id="${tabId}" type="button" role="tab" aria-selected="${t.active ? "true" : "false"}" aria-controls="${controlsId}" aria-keyshortcuts="Delete Control+W" tabindex="${t.active ? "0" : "-1"}" title="${escapeHtml(tooltip)}">
            ${dirtyDot}<span class="tab-title">${escapeHtml(t.title)}</span>
          </button>
          ${tabs.length >= 2 ? `<button class="tab-close" type="button" tabindex="-1" data-close-id="${tabId}" title="${escapeHtml(closeTitle)}" aria-label="${escapeHtml(closeLabel)}">×</button>` : ""}
        </div>`;
      })
      .join("");
    bar.innerHTML = `${itemsHtml}<button class="tab-add-btn" id="btn-new-tab" type="button" title="${escapeHtml(tStr("common.tabs.new_tab_title", null, "New Tab (Ctrl+T)"))}" aria-label="${escapeHtml(tStr("common.tabs.new_tab_aria", null, "New tab"))}">+</button>`;

    const tabWrappers = Array.from(bar.querySelectorAll(".tab-wrapper"));
    const tabEls = Array.from(bar.querySelectorAll(".tab-item"));
    tabEls.forEach((el, idx) => {
      const wrapEl = tabWrappers[idx] || el;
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
      wrapEl.addEventListener("auxclick", (e) => {
        if (e.button === 1 && tabs.length >= 2) {
          e.preventDefault();
          postIpc("close_tab", {
            id,
            ...(id === activeTabId() ? editorPayloadFields() : {}),
          });
        }
      });
      if (tabs.length >= 2) {
        wrapEl.addEventListener("pointerdown", (e) => {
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
            wrapEl.classList.remove("tab-dragging");
            tabWrappers.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            document.body.classList.remove("tabs-reordering");
          };

          const onMove = (ev) => {
            if (!started) {
              if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 5) return;
              started = true;
              wrapEl.classList.add("tab-dragging");
              document.body.classList.add("tabs-reordering");
            }
            const rects = tabWrappers.map((t) => t.getBoundingClientRect());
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
            tabWrappers.forEach((t) => {
              t.classList.remove("tab-drop-before", "tab-drop-after");
            });
            if (candIdx >= 0 && candIdx !== fromIdx) {
              const candEl = tabWrappers[candIdx];
              targetId = Number(candEl.getAttribute("data-wrap-tab-id"));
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
        const dirSign = isRtl() ? -1 : 1;
        if (e.altKey && e.shiftKey && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
          if (tabs.length >= 2) {
            const step = (e.key === "ArrowLeft" ? -1 : 1) * dirSign;
            const targetIdx = idx + step;
            if (targetIdx >= 0 && targetIdx < tabs.length) {
              e.preventDefault();
              postIpc("reorder_tab", { from_id: id, to_id: tabs[targetIdx].id });
              announce(e.key === "ArrowLeft" ? "Moved tab left." : "Moved tab right.");
            }
          }
        } else if (e.key === "ArrowRight") {
          e.preventDefault();
          tabEls[(idx + dirSign + tabEls.length) % tabEls.length]?.focus();
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          tabEls[(idx - dirSign + tabEls.length) % tabEls.length]?.focus();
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

  let zoomIpcDebounceTimer = 0;

  function stepZoom(delta, opts = {}) {
    const next = Math.max(50, Math.min(300, (state.config.zoom_percent || 100) + delta));
    if (opts.debounceIpc) {
      state.config.zoom_percent = next;
      document.documentElement.style.setProperty("--zoom-scale", String(next / 100));
      const resetBtn = document.getElementById("btn-zoom-reset");
      if (resetBtn) {
        resetBtn.textContent = `${fmtNum(next)}%`;
        resetBtn.setAttribute(
          "aria-label",
          tStr("common.toolbar.zoom_reset_aria", { percent: fmtNum(next) }, `Reset zoom, ${next}%`),
        );
      }
      if (zoomIpcDebounceTimer) clearTimeout(zoomIpcDebounceTimer);
      zoomIpcDebounceTimer = setTimeout(() => {
        zoomIpcDebounceTimer = 0;
        postIpc("update_config", { patch: { zoom_percent: state.config.zoom_percent } });
      }, 300);
      return;
    }
    if (zoomIpcDebounceTimer) {
      clearTimeout(zoomIpcDebounceTimer);
      zoomIpcDebounceTimer = 0;
    }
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
    const label = themeModeLabel(next);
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
    const curTab =
      state.config.sidebar_tab === "files" ||
      state.config.sidebar_tab === "search" ||
      state.config.sidebar_tab === "links"
        ? state.config.sidebar_tab
        : "outline";
    if (!state.config.toc_open || curTab !== tabName) {
      updateConfig({ toc_open: true, sidebar_tab: tabName });
      if (tabName === "files") {
        requestWorkspaceFiles();
        announce("Workspace files shown");
      } else if (tabName === "search") {
        announce("Workspace search shown");
      } else if (tabName === "links") {
        announce(tStr("caelmark.announce.links_audit_shown", null, "Links audit shown"));
      } else {
        announce("Outline shown");
      }
    } else {
      updateConfig({ toc_open: false });
      announce(
        tabName === "files"
          ? "Workspace files hidden"
          : tabName === "search"
            ? "Workspace search hidden"
            : tabName === "links"
              ? "Links audit hidden"
              : "Outline hidden",
      );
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

    const maxAllowedWidth = () => Math.min(520, Math.max(180, window.innerWidth - 260));

    const applyLiveWidth = (w) => {
      const clamped = Math.round(Math.max(180, Math.min(maxAllowedWidth(), w)));
      document.documentElement.style.setProperty("--sidebar-width", `${clamped}px`);
      resizer.setAttribute("aria-valuenow", String(clamped));
      scheduleStatusBarAlignment();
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

      let dragRaf = 0;
      let pendingClientX = startX;
      const onMove = (ev) => {
        pendingClientX = ev.clientX;
        if (dragRaf) return;
        dragRaf = requestAnimationFrame(() => {
          dragRaf = 0;
          const deltaX = isRtl() ? startX - pendingClientX : pendingClientX - startX;
          latestWidth = applyLiveWidth(startWidth + deltaX);
        });
      };
      const onUp = () => {
        if (dragRaf) {
          cancelAnimationFrame(dragRaf);
          dragRaf = 0;
          const deltaX = isRtl() ? startX - pendingClientX : pendingClientX - startX;
          latestWidth = applyLiveWidth(startWidth + deltaX);
        }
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
      const dirSign = isRtl() ? -1 : 1;
      let next = null;
      if (e.key === "ArrowLeft")
        next = Math.max(180, Math.min(maxAllowedWidth(), cur - 16 * dirSign));
      else if (e.key === "ArrowRight")
        next = Math.max(180, Math.min(maxAllowedWidth(), cur + 16 * dirSign));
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
        (el) => el.getClientRects().length > 0,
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
        onSwitchMenu(isRtl() ? -1 : 1);
      } else if (e.key === "ArrowLeft" && typeof onSwitchMenu === "function") {
        e.preventDefault();
        onSwitchMenu(isRtl() ? 1 : -1);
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
      const resolved = (returnAnchorId && document.getElementById(returnAnchorId)) || returnEl;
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
    let left = isRtl() ? rect.right - popRect.width : rect.left;
    if (left + popRect.width > window.innerWidth - 10) {
      left = Math.max(10, rect.right - popRect.width);
    }
    if (left < 10) left = 10;
    pop.style.left = `${left}px`;
    pop.style.top = `${Math.max(40, rect.bottom + 4)}px`;
  }

  function openPopover(kind, anchorId, focusTarget = true) {
    const root = document.getElementById("popover-root");
    if (!root) return;
    popoverReturnAnchorId = anchorId || null;
    popoverReturnFocus =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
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
      if (typeof focusTarget === "string") {
        const specific = pop.querySelector(`#${focusTarget}`);
        (specific || pop.querySelector(".menu-item:not([disabled])"))?.focus();
      } else if (focusTarget) {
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
        ? `<div class="recent-header-row"><span class="menu-section-title">${escapeHtml(tStr("caelmark.menu.recent_files", null, "Recent Files"))}</span></div>${recents}<button class="menu-item" id="fm-clear-recent" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.clear_recent_files", null, "Clear Recent Files"))}</span></button>`
        : "";
      const tabs = state.tabs || [];
      pop.innerHTML = `
        <button class="menu-item" id="fm-new-doc" type="button" role="menuitem" aria-keyshortcuts="Control+N"><span>${escapeHtml(tStr("caelmark.menu.new_document", null, "New Document"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+N</span></button>
        <button class="menu-item" id="fm-open" type="button" role="menuitem" aria-keyshortcuts="Control+O"><span>${escapeHtml(tStr("caelmark.menu.open_file", null, "Open File…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+O</span></button>
        <button class="menu-item" id="fm-new-tab" type="button" role="menuitem" aria-keyshortcuts="Control+T"><span>${escapeHtml(tStr("caelmark.menu.new_tab", null, "New Tab"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+T</span></button>
        ${
          !state.is_empty
            ? `
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="fm-save" type="button" role="menuitem" aria-keyshortcuts="Control+S"><span>${escapeHtml(tStr("caelmark.menu.save", null, "Save"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+S</span></button>
          <button class="menu-item" id="fm-save-as" type="button" role="menuitem" aria-keyshortcuts="Control+Shift+S"><span>${escapeHtml(tStr("caelmark.menu.save_as", null, "Save As…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+Shift+S</span></button>
        `
            : ""
        }
        ${tabs.length >= 2 ? `<button class="menu-item" id="fm-close-tab" type="button" role="menuitem" aria-keyshortcuts="Control+W"><span>${escapeHtml(tStr("caelmark.menu.close_tab", null, "Close Tab"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+W</span></button>` : ""}
        ${
          !state.is_empty
            ? `<div class="menu-divider" role="separator"></div>
          ${state.file_path ? `<button class="menu-item" id="fm-reveal" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.reveal_in", { manager: fileManagerLabel }, `Reveal in ${fileManagerLabel}`))}</span></button>` : ""}
          <button class="menu-item" id="fm-export-html" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.export_html", null, "Export Standalone HTML…"))}</span></button>
          <button class="menu-item" id="fm-export-portable" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.export_portable_html", null, "Export Portable HTML (Inline Images)…"))}</span></button>
          <button class="menu-item" id="fm-print" type="button" role="menuitem" aria-keyshortcuts="Control+P"><span>${escapeHtml(tStr("caelmark.menu.print_pdf", null, "Print / Save as PDF…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+P</span></button>`
            : ""
        }
        ${recentsHeader ? `<div class="menu-divider" role="separator"></div>${recentsHeader}` : ""}
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="fm-prefs" type="button" role="menuitem" aria-keyshortcuts="Control+Comma"><span>${escapeHtml(tStr("caelmark.menu.preferences", null, "Preferences…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+,</span></button>
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="fm-exit" type="button" role="menuitem" aria-keyshortcuts="Alt+F4"><span>${escapeHtml(tStr("caelmark.menu.exit", null, "Exit"))}</span><span class="menu-shortcut" aria-hidden="true">Alt+F4</span></button>
      `;
      finalizeMenu(tStr("caelmark.menu.file_aria", null, "File menu"));

      pop.querySelector("#fm-new-doc")?.addEventListener("click", () => {
        closePopover();
        openNewUntitledDocument();
      });
      pop.querySelector("#fm-open")?.addEventListener("click", () => {
        closePopover(true);
        postIpc("open_file_dialog", editorPayloadFields());
      });
      pop.querySelector("#fm-new-tab")?.addEventListener("click", () => {
        closePopover();
        postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() });
      });
      pop.querySelector("#fm-save")?.addEventListener("click", () => {
        closePopover(true);
        saveCurrentDocument(false);
      });
      pop.querySelector("#fm-save-as")?.addEventListener("click", () => {
        closePopover(true);
        saveCurrentDocument(true);
      });
      pop.querySelector("#fm-close-tab")?.addEventListener("click", () => {
        closePopover(true);
        const active = (state.tabs || []).find((t) => t.active);
        if (active) postIpc("close_tab", { id: active.id, ...editorPayloadFields() });
      });
      pop.querySelector("#fm-reveal")?.addEventListener("click", () => {
        closePopover(true);
        postIpc("reveal_current_file");
      });
      pop.querySelector("#fm-export-html")?.addEventListener("click", () => {
        closePopover(true);
        postIpc("export_html", editorPayloadFields());
      });
      pop.querySelector("#fm-export-portable")?.addEventListener("click", () => {
        closePopover(true);
        postIpc("export_portable_html", editorPayloadFields());
      });
      pop.querySelector("#fm-print")?.addEventListener("click", () => {
        closePopover(true);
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
        <button class="menu-item" id="em-copy" type="button" role="menuitem" aria-keyshortcuts="Control+C" ${sel ? "" : "disabled"}><span>${escapeHtml(tStr("caelmark.menu.copy", null, "Copy"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+C</span></button>
        ${
          !state.is_empty
            ? `
          <button class="menu-item" id="em-copy-md" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.copy_raw_markdown", null, "Copy Raw Markdown"))}</span></button>
          <button class="menu-item" id="em-copy-rich" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.copy_rich_text", null, "Copy as Rich Text (HTML)"))}</span></button>
          <button class="menu-item" id="em-copy-html" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.copy_html_source", null, "Copy HTML Source"))}</span></button>
          ${state.file_path ? `<button class="menu-item" id="em-copy-path" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.copy_file_path", null, "Copy File Path"))}</span></button>` : ""}
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="em-find" type="button" role="menuitem" aria-keyshortcuts="Control+F"><span>${escapeHtml(tStr("caelmark.menu.find_in_page", null, "Find in Page…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+F</span></button>
          <button class="menu-item" id="em-ws-search" type="button" role="menuitem" aria-keyshortcuts="Control+Shift+F"><span>${escapeHtml(tStr("caelmark.menu.search_workspace", null, "Search in Workspace…"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+Shift+F</span></button>
        `
            : ""
        }
      `;
      finalizeMenu(tStr("caelmark.menu.edit_aria", null, "Edit menu"));

      pop.querySelector("#em-copy")?.addEventListener("click", () => {
        if (sel) copyText(sel);
        closePopover(true);
      });
      pop.querySelector("#em-copy-md")?.addEventListener("click", () => {
        closePopover(true);
        ensureRawMarkdown(() =>
          copyText(
            state.raw_markdown || "",
            null,
            tStr("caelmark.toast.copied_raw_md", null, "Raw Markdown copied to clipboard"),
          ),
        );
      });
      pop.querySelector("#em-copy-rich")?.addEventListener("click", () => {
        closePopover(true);
        copyAsRichText();
      });
      pop.querySelector("#em-copy-html")?.addEventListener("click", () => {
        closePopover(true);
        copyDocumentHtml();
      });
      pop.querySelector("#em-copy-path")?.addEventListener("click", () => {
        if (state.file_path) copyText(state.file_path);
        closePopover(true);
      });
      pop.querySelector("#em-find")?.addEventListener("click", () => {
        closePopover(true);
        openFindBar();
      });
      pop.querySelector("#em-ws-search")?.addEventListener("click", () => {
        closePopover();
        openWorkspaceSearch();
      });
      return;
    }

    if (kind === "menu_view") {
      const cfg = state.config;
      const zoomPercent = safeInt(cfg.zoom_percent, 100);
      const curSbTab =
        cfg.sidebar_tab === "files" || cfg.sidebar_tab === "search" || cfg.sidebar_tab === "links"
          ? cfg.sidebar_tab
          : "outline";
      const outlineOn = cfg.toc_open && curSbTab === "outline";
      const filesOn = cfg.toc_open && curSbTab === "files";
      const searchOn = cfg.toc_open && curSbTab === "search";
      const linksOn = cfg.toc_open && curSbTab === "links";
      const modeLabel = themeModeLabel(cfg.theme || "system");
      const activeCheck = tStr("caelmark.menu.active_check", null, "Active");
      const onCheck = tStr("caelmark.menu.on_check", null, "On");
      pop.innerHTML = `
        <button class="menu-item" id="vm-palette" type="button" role="menuitem" aria-keyshortcuts="Control+K">
          <span>${escapeHtml(tStr("caelmark.menu.command_palette", null, "Command Palette…"))}</span>
          <span class="menu-shortcut" aria-hidden="true">Ctrl+K</span>
        </button>
        <div class="menu-divider" role="separator"></div>
        ${
          !state.is_empty
            ? `
          <div class="menu-section-row">
            <span class="menu-section-title">${escapeHtml(tStr("caelmark.menu.view_mode", null, "View Mode"))}</span>
            <span class="menu-shortcut" aria-hidden="true">Ctrl+E</span>
          </div>
          <button class="menu-item" id="vm-mode-read" type="button" role="menuitemradio" aria-checked="${viewMode === "read" ? "true" : "false"}">
            <span>${escapeHtml(tStr("caelmark.menu.view_mode_read", null, "Read Mode"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "read" ? escapeHtml(`${activeCheck} ✓`) : ""}</span>
          </button>
          <button class="menu-item" id="vm-mode-split" type="button" role="menuitemradio" aria-checked="${viewMode === "split" ? "true" : "false"}">
            <span>${escapeHtml(tStr("caelmark.menu.view_mode_split", null, "Split Mode (Editor + Preview)"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "split" ? escapeHtml(`${activeCheck} ✓`) : ""}</span>
          </button>
          <button class="menu-item" id="vm-mode-edit" type="button" role="menuitemradio" aria-checked="${viewMode === "edit" ? "true" : "false"}">
            <span>${escapeHtml(tStr("caelmark.menu.view_mode_edit", null, "Edit Mode"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${viewMode === "edit" ? escapeHtml(`${activeCheck} ✓`) : ""}</span>
          </button>
          <button class="menu-item" id="vm-diff" type="button" role="menuitem"><span>${escapeHtml(tStr("caelmark.menu.compare", null, "Compare…"))}</span></button>
          <button class="menu-item" id="vm-slides" type="button" role="menuitem" aria-keyshortcuts="Shift+F5">
            <span>${escapeHtml(tStr("caelmark.menu.present_slides", null, "Present as Slides"))}</span>
            <span class="menu-shortcut" aria-hidden="true">Shift+F5</span>
          </button>
          <div class="menu-divider" role="separator"></div>
          <button class="menu-item" id="vm-source" type="button" role="menuitemcheckbox" aria-checked="${sourceMode ? "true" : "false"}" aria-keyshortcuts="Control+U">
            <span>${escapeHtml(sourceMode ? `${tStr("caelmark.menu.view_rendered", null, "View Rendered")} ✓` : tStr("caelmark.menu.view_source", null, "View Source"))}</span>
            <span class="menu-shortcut" aria-hidden="true">Ctrl+U</span>
          </button>
          <button class="menu-item" id="vm-toc" type="button" role="menuitemcheckbox" aria-checked="${outlineOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+O">
            <span>${escapeHtml(tStr("caelmark.menu.outline_toc", null, "Outline / TOC"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${outlineOn ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Shift+O"}</span>
          </button>
          <button class="menu-item" id="vm-files" type="button" role="menuitemcheckbox" aria-checked="${filesOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+E">
            <span>${escapeHtml(tStr("caelmark.menu.workspace_files", null, "Workspace Files"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${filesOn ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Shift+E"}</span>
          </button>
          <button class="menu-item" id="vm-search" type="button" role="menuitemcheckbox" aria-checked="${searchOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+F">
            <span>${escapeHtml(tStr("caelmark.menu.workspace_search", null, "Workspace Search"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${searchOn ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Shift+F"}</span>
          </button>
          <button class="menu-item" id="vm-links" type="button" role="menuitemcheckbox" aria-checked="${linksOn ? "true" : "false"}" aria-keyshortcuts="Control+Shift+L">
            <span>${escapeHtml(tStr("caelmark.menu.check_links", null, "Check Links & Images"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${linksOn ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Shift+L"}</span>
          </button>
          <button class="menu-item" id="vm-zen" type="button" role="menuitemcheckbox" aria-checked="${zenMode ? "true" : "false"}" aria-keyshortcuts="Control+Alt+Z">
            <span>${escapeHtml(tStr("caelmark.menu.zen_mode", null, "Focus / Zen Mode"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${zenMode ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Alt+Z"}</span>
          </button>
          <button class="menu-item" id="vm-typewriter" type="button" role="menuitemcheckbox" aria-checked="${cfg.typewriter_scroll ? "true" : "false"}">
            <span>${escapeHtml(tStr("caelmark.menu.typewriter_scroll", null, "Typewriter Scrolling"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${cfg.typewriter_scroll ? escapeHtml(`${onCheck} ✓`) : ""}</span>
          </button>
          <button class="menu-item" id="vm-metrics" type="button" role="menuitemcheckbox" aria-checked="${cfg.show_metrics ? "true" : "false"}">
            <span>${escapeHtml(tStr("caelmark.menu.performance_metrics", null, "Performance Metrics"))}</span>
            <span class="menu-shortcut" aria-hidden="true">${cfg.show_metrics ? escapeHtml(`${onCheck} ✓`) : ""}</span>
          </button>
          <div class="menu-divider" role="separator"></div>
        `
            : ""
        }
        <button class="menu-item" id="vm-zoom-in" type="button" role="menuitem" aria-keyshortcuts="Control+Equal"><span>${escapeHtml(tStr("caelmark.menu.zoom_in", null, "Zoom In"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+=</span></button>
        <button class="menu-item" id="vm-zoom-out" type="button" role="menuitem" aria-keyshortcuts="Control+Minus"><span>${escapeHtml(tStr("caelmark.menu.zoom_out", null, "Zoom Out"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+-</span></button>
        <button class="menu-item" id="vm-zoom-reset" type="button" role="menuitem" aria-keyshortcuts="Control+0"><span>${escapeHtml(tStr("caelmark.menu.reset_zoom", { percent: fmtNum(zoomPercent) }, `Reset Zoom (${zoomPercent}%)`))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+0</span></button>
        <div class="menu-divider" role="separator"></div>
        <button class="menu-item" id="vm-theme" type="button" role="menuitem" aria-keyshortcuts="Control+Shift+T">
          <span>${escapeHtml(tStr("caelmark.menu.cycle_theme", null, "Cycle Theme Mode"))}</span>
          <span class="menu-shortcut" aria-hidden="true">${escapeHtml(modeLabel)} · Ctrl+Shift+T</span>
        </button>
        <button class="menu-item" id="vm-pin" type="button" role="menuitemcheckbox" aria-checked="${cfg.always_on_top ? "true" : "false"}" aria-keyshortcuts="Control+Shift+P">
          <span>${escapeHtml(tStr("caelmark.menu.always_on_top", null, "Always on Top"))}</span>
          <span class="menu-shortcut" aria-hidden="true">${cfg.always_on_top ? escapeHtml(`${onCheck} ✓`) : "Ctrl+Shift+P"}</span>
        </button>
        <button class="menu-item" id="vm-fullscreen" type="button" role="menuitem" aria-keyshortcuts="F11"><span>${escapeHtml(tStr("caelmark.menu.toggle_fullscreen", null, "Toggle Fullscreen"))}</span><span class="menu-shortcut" aria-hidden="true">F11</span></button>
        <button class="menu-item" id="vm-toolbar" type="button" role="menuitem" aria-keyshortcuts="Control+B"><span>${escapeHtml(tStr("caelmark.menu.hide_toolbar", null, "Hide Toolbar"))}</span><span class="menu-shortcut" aria-hidden="true">Ctrl+B</span></button>
      `;
      finalizeMenu(tStr("caelmark.menu.view_aria", null, "View menu"));

      pop.querySelector("#vm-palette")?.addEventListener("click", () => {
        closePopover(true);
        openCommandPalette();
      });
      pop.querySelector("#vm-mode-read")?.addEventListener("click", () => {
        closePopover(true);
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
      pop.querySelector("#vm-diff")?.addEventListener("click", () => {
        closePopover();
        requestDiffModal("unsaved");
      });
      pop.querySelector("#vm-slides")?.addEventListener("click", () => {
        closePopover();
        openSlideDeck();
      });
      pop.querySelector("#vm-source")?.addEventListener("click", () => {
        closePopover(true);
        toggleSourceView();
      });
      pop.querySelector("#vm-toc")?.addEventListener("click", () => {
        closePopover(true);
        toggleToc();
      });
      pop.querySelector("#vm-files")?.addEventListener("click", () => {
        closePopover(true);
        toggleFilesSidebar();
      });
      pop.querySelector("#vm-search")?.addEventListener("click", () => {
        closePopover();
        openWorkspaceSearch();
      });
      pop.querySelector("#vm-links")?.addEventListener("click", () => {
        closePopover();
        openLinksAudit();
      });
      pop.querySelector("#vm-zen")?.addEventListener("click", () => {
        closePopover(true);
        toggleZenMode();
      });
      const refreshMenuZoomLabel = () => {
        const resetSpan = pop.querySelector("#vm-zoom-reset span:first-child");
        if (resetSpan) {
          const zp = safeInt(state.config.zoom_percent, 100);
          resetSpan.textContent = tStr(
            "caelmark.menu.reset_zoom",
            { percent: fmtNum(zp) },
            `Reset Zoom (${zp}%)`,
          );
        }
      };
      pop.querySelector("#vm-typewriter")?.addEventListener("click", () => {
        const next = !state.config.typewriter_scroll;
        updateConfig({ typewriter_scroll: next });
        updateEditorStatus();
        openPopover("menu_view", anchorId, "vm-typewriter");
      });
      pop.querySelector("#vm-metrics")?.addEventListener("click", () => {
        const next = !state.config.show_metrics;
        updateConfig({ show_metrics: next });
        openPopover("menu_view", anchorId, "vm-metrics");
      });
      pop.querySelector("#vm-zoom-in")?.addEventListener("click", () => {
        stepZoom(10);
        refreshMenuZoomLabel();
      });
      pop.querySelector("#vm-zoom-out")?.addEventListener("click", () => {
        stepZoom(-10);
        refreshMenuZoomLabel();
      });
      pop.querySelector("#vm-zoom-reset")?.addEventListener("click", () => {
        resetZoom();
        refreshMenuZoomLabel();
      });
      pop.querySelector("#vm-theme")?.addEventListener("click", () => {
        cycleTheme();
        openPopover("menu_view", anchorId, "vm-theme");
      });
      pop.querySelector("#vm-pin")?.addEventListener("click", () => {
        toggleAlwaysOnTop();
        openPopover("menu_view", anchorId, "vm-pin");
      });
      pop.querySelector("#vm-fullscreen")?.addEventListener("click", () => {
        closePopover(true);
        postIpc("toggle_fullscreen");
      });
      pop.querySelector("#vm-toolbar")?.addEventListener("click", () => {
        closePopover(true);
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
      panel.innerHTML = `<div class="toc-empty">${escapeHtml(tStr("caelmark.sidebar.no_headings", null, "No headings"))}</div>`;
      appendBacklinksSection(panel);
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
    appendBacklinksSection(panel);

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
      container.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.scanning_workspace", null, "Scanning workspace…"))}</div>`;
      return;
    }
    if (!workspaceTree || !Array.isArray(workspaceTree.nodes) || workspaceTree.nodes.length === 0) {
      container.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.no_md_files", null, "No Markdown files found in this folder."))}</div>`;
      return;
    }

    const curPathLower = (state.file_path || "").toLowerCase();
    const filter = wsFilterQuery.trim().toLowerCase();

    if (filter) {
      const allFiles = flattenWorkspaceFiles(workspaceTree.nodes);
      const matches = allFiles.filter(
        (f) => f.rel_path.toLowerCase().includes(filter) || f.name.toLowerCase().includes(filter),
      );
      if (matches.length === 0) {
        container.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.no_matching_files", null, "No matching Markdown files."))}</div>`;
        return;
      }
      const ul = document.createElement("ul");
      ul.className = "ws-tree";
      ul.setAttribute("role", "tree");
      ul.setAttribute(
        "aria-label",
        tStr("caelmark.a11y.filtered_workspace_files", null, "Filtered workspace files"),
      );
      matches.forEach((f, mIdx) => {
        const isCurrent = f.path.toLowerCase() === curPathLower;
        const slashIdx = f.rel_path.lastIndexOf("/");
        const dirLabel = slashIdx >= 0 ? f.rel_path.slice(0, slashIdx) : "";
        const li = document.createElement("li");
        li.setAttribute("role", "none");
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = `ws-item ws-file ${isCurrent ? "active" : ""}`;
        btn.setAttribute("role", "treeitem");
        btn.setAttribute("aria-level", "1");
        btn.setAttribute("aria-posinset", String(mIdx + 1));
        btn.setAttribute("aria-setsize", String(matches.length));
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
        if (depth === 0)
          ul.setAttribute(
            "aria-label",
            tStr("caelmark.a11y.workspace_files", null, "Workspace Markdown files"),
          );

        nodes.forEach((node, nIdx) => {
          const li = document.createElement("li");
          li.setAttribute("role", "none");
          if (node.kind === "dir") {
            const expanded = wsExpandedDirs.has(node.rel_path);
            const btn = document.createElement("button");
            btn.type = "button";
            btn.className = "ws-item ws-dir";
            btn.setAttribute("role", "treeitem");
            btn.setAttribute("aria-level", String(depth + 1));
            btn.setAttribute("aria-posinset", String(nIdx + 1));
            btn.setAttribute("aria-setsize", String(nodes.length));
            btn.setAttribute("aria-expanded", expanded ? "true" : "false");
            btn.setAttribute("data-ws-dir", node.rel_path);
            btn.style.paddingInlineStart = `${8 + depth * 14}px`;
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
            btn.setAttribute("aria-level", String(depth + 1));
            btn.setAttribute("aria-posinset", String(nIdx + 1));
            btn.setAttribute("aria-setsize", String(nodes.length));
            btn.setAttribute("data-ws-path", node.path);
            btn.style.paddingInlineStart = `${25 + depth * 14}px`;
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
        note.textContent = tStr(
          "caelmark.sidebar.showing_first_files",
          { count: fmtNum(workspaceTree.total_files) },
          `Showing first ${workspaceTree.total_files} Markdown files.`,
        );
        container.appendChild(note);
      }
    }

    const treeItems = Array.from(container.querySelectorAll(".ws-item"));
    const activeTreeIdx = Math.max(
      0,
      treeItems.findIndex((item) => item.classList.contains("active")),
    );
    const focusTreeIdx = (targetIdx) => {
      if (treeItems.length === 0) return;
      const clamped = ((targetIdx % treeItems.length) + treeItems.length) % treeItems.length;
      treeItems.forEach((t, tIdx) => {
        t.setAttribute("tabindex", tIdx === clamped ? "0" : "-1");
      });
      treeItems[clamped]?.focus();
    };
    treeItems.forEach((btn, idx) => {
      btn.setAttribute("tabindex", idx === activeTreeIdx ? "0" : "-1");
      const dirRel = btn.getAttribute("data-ws-dir");
      const filePath = btn.getAttribute("data-ws-path");
      if (dirRel) {
        btn.addEventListener("click", () => {
          if (wsExpandedDirs.has(dirRel)) wsExpandedDirs.delete(dirRel);
          else wsExpandedDirs.add(dirRel);
          renderWorkspaceTreeList(container);
          const reopened = container.querySelector(`.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`);
          if (reopened) {
            container.querySelectorAll(".ws-item").forEach((t) => {
              t.setAttribute("tabindex", "-1");
            });
            reopened.setAttribute("tabindex", "0");
            reopened.focus();
          }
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
          focusTreeIdx(idx + 1);
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          focusTreeIdx(idx - 1);
        } else if (e.key === "Home") {
          e.preventDefault();
          focusTreeIdx(0);
        } else if (e.key === "End") {
          e.preventDefault();
          focusTreeIdx(treeItems.length - 1);
        } else if (e.key === "ArrowRight" && dirRel) {
          e.preventDefault();
          if (!wsExpandedDirs.has(dirRel)) {
            wsExpandedDirs.add(dirRel);
            renderWorkspaceTreeList(container);
            const reopened = container.querySelector(
              `.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`,
            );
            if (reopened) {
              container.querySelectorAll(".ws-item").forEach((t) => {
                t.setAttribute("tabindex", "-1");
              });
              reopened.setAttribute("tabindex", "0");
              reopened.focus();
            }
          } else {
            focusTreeIdx(idx + 1);
          }
        } else if (e.key === "ArrowLeft") {
          e.preventDefault();
          if (dirRel && wsExpandedDirs.has(dirRel)) {
            wsExpandedDirs.delete(dirRel);
            renderWorkspaceTreeList(container);
            const reopened = container.querySelector(
              `.ws-dir[data-ws-dir="${CSS.escape(dirRel)}"]`,
            );
            if (reopened) {
              container.querySelectorAll(".ws-item").forEach((t) => {
                t.setAttribute("tabindex", "-1");
              });
              reopened.setAttribute("tabindex", "0");
              reopened.focus();
            }
          } else {
            const parentGroup = btn.closest('ul[role="group"]');
            const parentDirBtn = parentGroup?.previousElementSibling;
            if (parentDirBtn && parentDirBtn.classList.contains("ws-dir")) {
              const pIdx = treeItems.indexOf(parentDirBtn);
              if (pIdx >= 0) focusTreeIdx(pIdx);
              else parentDirBtn.focus();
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
    const rootName =
      workspaceTree?.root_name || tStr("caelmark.sidebar.workspace_fallback", null, "Workspace");
    const badgeHtml = workspaceTree?.is_git_root ? `<span class="ws-badge">git</span>` : "";
    const refreshLabel = tStr("caelmark.sidebar.refresh_files", null, "Refresh workspace files");
    const filterPh = tStr("caelmark.sidebar.filter_files_placeholder", null, "Filter files…");
    panel.innerHTML = `
      <div class="ws-header">
        <span class="ws-root-name" id="ws-root-name" title="${escapeHtml(workspaceTree?.root_path || "")}">
          <span>${escapeHtml(rootName)}</span>${badgeHtml}
        </span>
        <button class="tb-btn" id="ws-refresh" type="button" title="${escapeHtml(refreshLabel)}" aria-label="${escapeHtml(refreshLabel)}">${ICONS.reload}</button>
      </div>
      <div class="ws-filter-wrap">
        <input class="ws-filter-input" id="ws-filter" type="search" placeholder="${escapeHtml(filterPh)}" aria-label="${escapeHtml(filterPh)}" value="${escapeHtml(wsFilterQuery)}">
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

  function requestBacklinks(force = false) {
    if (state.is_empty || !state.file_path) return;
    if (!force && backlinksLoading) return;
    backlinksLoading = true;
    postIpc("find_backlinks");
  }

  function appendBacklinksSection(panel) {
    if (state.is_empty || !state.file_path) return;
    // Defer full-workspace backlink scanning until the sidebar is actually open.
    if (state.config.toc_open && backlinksList === null && !backlinksLoading) {
      requestBacklinks();
    }
    const wrap = document.createElement("div");
    wrap.id = "backlinks-section";
    wrap.className = "backlinks-section";
    renderBacklinksContent(wrap);
    panel.appendChild(wrap);
  }

  function renderBacklinksContent(wrap) {
    if (!wrap) return;
    const blTitle = tStr("caelmark.sidebar.backlinks", null, "Backlinks");
    const blRefresh = tStr("caelmark.sidebar.backlinks_refresh", null, "Refresh backlinks");
    const headerTitle = (countStr) =>
      `<div class="backlinks-header"><span class="backlinks-title">${escapeHtml(blTitle)}${escapeHtml(countStr)}</span><button class="ed-btn backlinks-refresh-btn" id="backlinks-refresh" type="button" title="${escapeHtml(blRefresh)}" aria-label="${escapeHtml(blRefresh)}">↻</button></div>`;
    const wireRefresh = () => {
      wrap.querySelector("#backlinks-refresh")?.addEventListener("click", () => {
        backlinksList = null;
        requestBacklinks(true);
        renderBacklinksContent(wrap);
      });
    };
    if (!state.config.toc_open && backlinksList === null && !backlinksLoading) {
      wrap.innerHTML = `${headerTitle("")}<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.backlinks_open_prompt", null, "Open Outline to scan backlinks."))}</div>`;
      wireRefresh();
      return;
    }
    if (backlinksLoading && backlinksList === null) {
      wrap.innerHTML = `${headerTitle("")}<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.scanning", null, "Scanning…"))}</div>`;
      wireRefresh();
      return;
    }
    const list = Array.isArray(backlinksList) ? backlinksList : [];
    const header = headerTitle(` (${fmtNum(list.length)})`);
    if (list.length === 0) {
      wrap.innerHTML = `${header}<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.backlinks_empty", null, "No workspace files link here."))}</div>`;
      wireRefresh();
      return;
    }
    const itemsHtml = list
      .map(
        (h) => `
        <button class="ws-search-hit" type="button" data-bl-path="${escapeHtml(h.path)}" data-bl-line="${safeInt(h.line, 1)}" title="${escapeHtml(h.rel_path)}:${safeInt(h.line, 1)}">
          <span class="ws-search-hit-file">${escapeHtml(h.name)} <span class="ws-search-ln">:${safeInt(h.line, 1)}</span></span>
          <span class="ws-search-hit-snip">${escapeHtml(h.snippet)}</span>
        </button>`,
      )
      .join("");
    wrap.innerHTML = `${header}<div class="backlinks-list">${itemsHtml}</div>`;
    wireRefresh();
    wrap.querySelectorAll("[data-bl-path]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const p = btn.getAttribute("data-bl-path");
        const ln = safeInt(btn.getAttribute("data-bl-line"), 1);
        if (p) postIpc("open_path", { path: p, line: ln, ...editorPayloadFields() });
      });
    });
  }

  function jumpToLine(lineNum, findQuery = "") {
    const ln = safeInt(lineNum, 0);
    if (ln <= 0 && !findQuery) return;
    if (viewMode !== "read" && editorInitialized && editorTextarea && ln > 0) {
      const text = editorTextarea.value;
      const lines = text.split("\n");
      const targetIdx = Math.max(0, Math.min(lines.length - 1, ln - 1));
      let offset = 0;
      for (let i = 0; i < targetIdx; i++) offset += lines[i].length + 1;
      editorTextarea.focus({ preventScroll: true });
      editorTextarea.setSelectionRange(offset, offset);
      const { padTop, lineHeight } = getEditorMetrics();
      const y =
        editorLineOffsets && targetIdx < editorLineOffsets.length
          ? padTop + editorLineOffsets[targetIdx]
          : padTop + targetIdx * lineHeight;
      editorTextarea.scrollTop = Math.max(0, y - editorTextarea.clientHeight * 0.35);
      if (editorGutter) editorGutter.scrollTop = editorTextarea.scrollTop;
      updateEditorStatus();
      return;
    }
    if (findQuery) {
      openFindBar();
      const inp = document.getElementById("find-input");
      if (inp) {
        inp.value = findQuery;
        runFind(findQuery);
      }
      return;
    }
    if (ln > 0) {
      const blocks = getSourceposBlocks();
      if (blocks.length > 0) {
        let best = blocks[0];
        for (const b of blocks) {
          if (b.startLine <= ln) best = b;
          else break;
        }
        best.el.scrollIntoView({
          behavior: prefersReducedMotion() ? "auto" : "smooth",
          block: "center",
        });
      }
    }
  }

  function triggerWorkspaceSearch(immediate = false) {
    if (wsSearchTimer) {
      clearTimeout(wsSearchTimer);
      wsSearchTimer = 0;
    }
    const q = wsSearchQuery.trim();
    if (!q) {
      wsSearchResult = null;
      wsSearchLoading = false;
      const box = document.getElementById("ws-search-results");
      if (box) renderWorkspaceSearchResults(box);
      return;
    }
    const run = () => {
      wsSearchTimer = 0;
      const seq = ++wsSearchSeq;
      wsSearchLoading = true;
      const box = document.getElementById("ws-search-results");
      if (box) renderWorkspaceSearchResults(box);
      postIpc("search_workspace", {
        seq,
        query: q,
        case_sensitive: wsSearchCase,
      });
    };
    if (immediate) run();
    else wsSearchTimer = setTimeout(run, 180);
  }

  function renderWorkspaceSearchResults(container) {
    if (!container) return;
    const q = wsSearchQuery.trim();
    if (!q) {
      container.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.search_prompt", null, "Type to search across all Markdown files in this workspace."))}</div>`;
      return;
    }
    if (wsSearchLoading && !wsSearchResult) {
      container.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.searching_workspace", null, "Searching workspace…"))}</div>`;
      return;
    }
    if (!wsSearchResult || wsSearchResult.files.length === 0) {
      container.innerHTML = wsSearchLoading
        ? `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.searching_workspace", null, "Searching workspace…"))}</div>`
        : `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.no_matches_for", { query: q }, `No matches found for “${q}”.`))}</div>`;
      return;
    }
    const total = safeInt(wsSearchResult.total_matches, 0);
    const fileCount = wsSearchResult.files.length;
    const loadingSuffix = wsSearchLoading
      ? ` · ${tStr("caelmark.sidebar.searching_short", null, "Searching…")}`
      : "";
    const matchesBase = tStr(
      "caelmark.count.matches",
      { count: total },
      `${fmtNum(total)} ${total === 1 ? "match" : "matches"}`,
    );
    const formattedTotal = fmtNum(total);
    const matchesToken = "\u0000CAEL_MATCHES_CAP\u0000";
    const matchesArg = wsSearchResult.truncated ? matchesToken : matchesBase;
    const filesLabel = tStr(
      "caelmark.count.files",
      { count: fileCount },
      `${fileCount} ${fileCount === 1 ? "file" : "files"}`,
    );
    const metaRaw = tStr(
      "caelmark.sidebar.search_meta",
      { matches: matchesArg, files: filesLabel },
      `${matchesArg} in ${filesLabel}`,
    );
    let metaHtml = escapeHtml(metaRaw);
    if (wsSearchResult.truncated) {
      const capSpan = `<span class="cael-ltr-isolate" dir="ltr">${escapeHtml(formattedTotal)}+</span>`;
      const capLabelHtml = matchesBase.includes(formattedTotal)
        ? escapeHtml(matchesBase).replace(escapeHtml(formattedTotal), () => capSpan)
        : `${capSpan} ${escapeHtml(matchesBase)}`;
      metaHtml = metaHtml.replace(matchesToken, () => capLabelHtml);
    }
    const status = `<div class="ws-search-meta">${metaHtml}${escapeHtml(loadingSuffix)}</div>`;
    const groupsHtml = wsSearchResult.files
      .map((f) => {
        const hitsHtml = f.matches
          .map(
            (m) => `
            <button class="ws-search-hit" type="button" data-sr-path="${escapeHtml(f.path)}" data-sr-line="${safeInt(m.line, 1)}" data-sr-query="${escapeHtml(q)}" title="${escapeHtml(f.rel_path)}:${safeInt(m.line, 1)}">
              <span class="ws-search-ln">Ln ${safeInt(m.line, 1)}</span>
              <span class="ws-search-hit-snip">${escapeHtml(m.snippet)}</span>
            </button>`,
          )
          .join("");
        return `<div class="ws-search-file-group">
          <div class="ws-search-file-hdr" title="${escapeHtml(f.rel_path)}">${escapeHtml(f.rel_path)}</div>
          ${hitsHtml}
        </div>`;
      })
      .join("");
    container.innerHTML = status + groupsHtml;
    container.querySelectorAll("[data-sr-path]").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        const p = btn.getAttribute("data-sr-path");
        const ln = safeInt(btn.getAttribute("data-sr-line"), 1);
        const sq = btn.getAttribute("data-sr-query") || "";
        if (!p) return;
        if (e.ctrlKey || e.metaKey) {
          const bg = state.config.open_middle_click_in_background !== false;
          postIpc("open_path_new_tab", {
            path: p,
            background: bg,
            from_scroll_y: currentScrollY(),
            ...(bg ? {} : editorPayloadFields()),
          });
        } else {
          postIpc("open_path", { path: p, line: ln, find_query: sq, ...editorPayloadFields() });
        }
      });
    });
  }

  function renderSearchInto(panel) {
    const searchPh = tStr("caelmark.sidebar.search_placeholder", null, "Search workspace…");
    const searchAria = tStr(
      "caelmark.a11y.search_workspace_input",
      null,
      "Search text across workspace Markdown files",
    );
    const matchCaseLabel = tStr("caelmark.a11y.match_case", null, "Match case");
    panel.innerHTML = `
      <div class="ws-search-bar">
        <input class="ws-filter-input" id="ws-search-input" type="search" placeholder="${escapeHtml(searchPh)}" aria-label="${escapeHtml(searchAria)}" value="${escapeHtml(wsSearchQuery)}">
        <button class="ed-btn ${wsSearchCase ? "active" : ""}" id="ws-search-case" type="button" title="${escapeHtml(matchCaseLabel)}" aria-label="${escapeHtml(matchCaseLabel)}" aria-pressed="${wsSearchCase ? "true" : "false"}">Aa</button>
      </div>
      <div id="ws-search-results"></div>
    `;
    const input = panel.querySelector("#ws-search-input");
    const caseBtn = panel.querySelector("#ws-search-case");
    const resultsBox = panel.querySelector("#ws-search-results");
    input?.addEventListener("input", () => {
      wsSearchQuery = input.value;
      triggerWorkspaceSearch(false);
    });
    input?.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        wsSearchQuery = input.value;
        triggerWorkspaceSearch(true);
      }
    });
    caseBtn?.addEventListener("click", () => {
      wsSearchCase = !wsSearchCase;
      caseBtn.classList.toggle("active", wsSearchCase);
      caseBtn.setAttribute("aria-pressed", wsSearchCase ? "true" : "false");
      triggerWorkspaceSearch(true);
    });
    renderWorkspaceSearchResults(resultsBox);
  }

  function openWorkspaceSearch() {
    if (state.is_empty) return;
    if (zenMode) setZenMode(false);
    updateConfig({ toc_open: true, sidebar_tab: "search" });
    requestAnimationFrame(() => {
      const inp = document.getElementById("ws-search-input");
      if (inp) {
        inp.focus();
        inp.select();
      }
    });
  }

  let linkAuditReqId = 0;
  let linkAuditScope = "current_file";
  let linkAuditLoading = false;
  let linkAuditReport = null;

  function requestLinkAudit(force = false) {
    if (state.is_empty) return;
    if (!force && linkAuditLoading) return;
    linkAuditLoading = true;
    const reqId = ++linkAuditReqId;
    postIpc("run_link_audit", {
      request_id: reqId,
      scope: linkAuditScope,
      ...editorPayloadFields(),
    });
    const box = document.getElementById("links-audit-results");
    if (box) renderLinkAuditResults(box);
  }

  function renderLinkAuditResults(box) {
    if (!box) return;
    if (linkAuditLoading && !linkAuditReport) {
      box.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.audit_scanning", null, "Scanning links and images offline…"))}</div>`;
      return;
    }
    if (!linkAuditReport) {
      box.innerHTML = `<div class="ws-empty">${escapeHtml(tStr("caelmark.sidebar.audit_prompt", null, "Click Refresh to audit links, #anchors, [[wiki-links]], and local images offline."))}</div>`;
      return;
    }
    const r = linkAuditReport;
    const findings = Array.isArray(r.findings) ? r.findings : [];
    const extCount = safeInt(r.external_skipped, 0);
    const filesLabel = tStr(
      "caelmark.count.files",
      { count: safeInt(r.files_scanned, 0) },
      `${safeInt(r.files_scanned, 0)} files`,
    );
    const linksLabel = tStr(
      "caelmark.count.links",
      { count: safeInt(r.links_checked, 0) },
      `${safeInt(r.links_checked, 0)} links`,
    );
    const imagesLabel = tStr(
      "caelmark.count.images",
      { count: safeInt(r.images_checked, 0) },
      `${safeInt(r.images_checked, 0)} images`,
    );
    const metaText = tStr(
      "caelmark.sidebar.audit_meta",
      { files: filesLabel, links: linksLabel, images: imagesLabel, external: fmtNum(extCount) },
      `${filesLabel} · ${linksLabel} · ${imagesLabel} · ${extCount} external skipped`,
    );
    const truncText = r.truncated
      ? ` ${tStr("caelmark.sidebar.audit_truncated", null, "(truncated)")}`
      : "";
    const meta = `<div class="audit-meta">${escapeHtml(metaText)}${escapeHtml(truncText)}</div>`;
    if (findings.length === 0) {
      box.innerHTML = `${meta}<div class="ws-empty audit-clean">${escapeHtml(tStr("caelmark.sidebar.audit_clean", null, "No broken links or missing images found."))}</div>`;
      return;
    }

    const groups = [
      {
        key: "broken_file_link",
        title: tStr("caelmark.sidebar.audit_broken_files", null, "Broken File Links"),
        items: [],
      },
      {
        key: "missing_anchor",
        title: tStr("caelmark.sidebar.audit_missing_anchors", null, "Missing #Anchors"),
        items: [],
      },
      {
        key: "broken_wikilink",
        title: tStr("caelmark.sidebar.audit_broken_wikilinks", null, "Broken [[Wiki-Links]]"),
        items: [],
      },
      {
        key: "missing_image",
        title: tStr("caelmark.sidebar.audit_missing_images", null, "Missing Local Images"),
        items: [],
      },
    ];
    const byKey = new Map(groups.map((g) => [g.key, g]));
    for (const f of findings) {
      const grp = byKey.get(f.kind) || groups[0];
      grp.items.push(f);
    }

    const groupsHtml = groups
      .filter((g) => g.items.length > 0)
      .map(
        (g) => `
        <section class="audit-group" aria-label="${escapeHtml(g.title)}">
          <div class="audit-group-title">${escapeHtml(g.title)} <span class="audit-count">${g.items.length}</span></div>
          ${g.items
            .map(
              (item) => `
            <button class="ws-search-hit audit-hit" type="button" data-audit-path="${escapeHtml(item.source_path || "")}" data-audit-line="${safeInt(item.line, 1)}" title="${escapeHtml(item.detail || item.target || "")}">
              <span class="ws-search-hit-file">${escapeHtml(item.source_name || state.file_name)} <span class="ws-search-ln">:${safeInt(item.line, 1)}</span></span>
              <span class="ws-search-hit-snip audit-target">${escapeHtml(item.target || "")}</span>
              <span class="audit-detail">${escapeHtml(item.detail || "")}</span>
            </button>`,
            )
            .join("")}
        </section>`,
      )
      .join("");

    box.innerHTML = `${meta}<div class="audit-groups">${groupsHtml}</div>`;
    box.querySelectorAll(".audit-hit").forEach((btn) => {
      btn.addEventListener("click", () => {
        const path = btn.getAttribute("data-audit-path") || "";
        const line = safeInt(btn.getAttribute("data-audit-line"), 1);
        if (!path) {
          jumpToLine(line, "");
        } else {
          postIpc("open_path", { path, line, ...editorPayloadFields() });
        }
      });
    });
  }

  function renderLinksInto(panel) {
    if (!linkAuditReport && !linkAuditLoading) {
      requestLinkAudit();
    }
    const linksRefreshLabel = tStr("caelmark.sidebar.links_refresh", null, "Re-run link audit");
    panel.innerHTML = `
      <div class="ws-header">
        <span class="ws-root-name"><span>${escapeHtml(tStr("caelmark.sidebar.links_audit", null, "Links Audit"))}</span></span>
        <button class="tb-btn" id="links-refresh" type="button" title="${escapeHtml(linksRefreshLabel)}" aria-label="${escapeHtml(linksRefreshLabel)}">${ICONS.reload}</button>
      </div>
      <div class="audit-scope-row">
        <div class="seg-group" role="group" aria-label="${escapeHtml(tStr("caelmark.a11y.audit_scope", null, "Audit scope"))}">
          <button class="seg-btn ${linkAuditScope === "current_file" ? "active" : ""}" id="links-scope-file" type="button" aria-pressed="${linkAuditScope === "current_file" ? "true" : "false"}">${escapeHtml(tStr("caelmark.sidebar.scope_file", null, "File"))}</button>
          <button class="seg-btn ${linkAuditScope === "workspace" ? "active" : ""}" id="links-scope-ws" type="button" aria-pressed="${linkAuditScope === "workspace" ? "true" : "false"}">${escapeHtml(tStr("caelmark.sidebar.scope_workspace", null, "Workspace"))}</button>
        </div>
      </div>
      <div id="links-audit-results"></div>
    `;
    panel.querySelector("#links-refresh")?.addEventListener("click", () => {
      linkAuditReport = null;
      requestLinkAudit(true);
    });
    panel.querySelector("#links-scope-file")?.addEventListener("click", () => {
      if (linkAuditScope !== "current_file") {
        linkAuditScope = "current_file";
        linkAuditReport = null;
        renderLinksInto(panel);
      }
    });
    panel.querySelector("#links-scope-ws")?.addEventListener("click", () => {
      if (linkAuditScope !== "workspace") {
        linkAuditScope = "workspace";
        linkAuditReport = null;
        renderLinksInto(panel);
      }
    });
    renderLinkAuditResults(panel.querySelector("#links-audit-results"));
  }

  function openLinksAudit() {
    if (state.is_empty) return;
    if (zenMode) setZenMode(false);
    updateConfig({ toc_open: true, sidebar_tab: "links" });
    linkAuditReport = null;
    requestLinkAudit(true);
    announce(tStr("caelmark.announce.links_audit_shown", null, "Links audit shown"));
  }

  function renderToc() {
    lastActiveTocId = null;
    lastActiveTocBtn = null;
    const sidebar = document.getElementById("toc-sidebar");
    if (!sidebar || !state.config.toc_open) return;
    const activeFocusId =
      document.activeElement instanceof HTMLElement && sidebar.contains(document.activeElement)
        ? document.activeElement.id
        : null;
    const tab =
      state.config.sidebar_tab === "files" ||
      state.config.sidebar_tab === "search" ||
      state.config.sidebar_tab === "links"
        ? state.config.sidebar_tab
        : "outline";

    const labelledBy =
      tab === "files"
        ? "sb-tab-files"
        : tab === "search"
          ? "sb-tab-search"
          : tab === "links"
            ? "sb-tab-links"
            : "sb-tab-outline";

    sidebar.innerHTML = `
      <div class="sidebar-tabs" role="tablist" aria-label="${escapeHtml(tStr("caelmark.a11y.sidebar", null, "Sidebar views"))}">
        <button class="sidebar-tab-btn ${tab === "outline" ? "active" : ""}" id="sb-tab-outline" type="button" role="tab" aria-selected="${tab === "outline" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "outline" ? "0" : "-1"}">${escapeHtml(tStr("caelmark.sidebar.tab_outline", null, "Outline"))}</button>
        <button class="sidebar-tab-btn ${tab === "files" ? "active" : ""}" id="sb-tab-files" type="button" role="tab" aria-selected="${tab === "files" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "files" ? "0" : "-1"}">${escapeHtml(tStr("caelmark.sidebar.tab_files", null, "Files"))}</button>
        <button class="sidebar-tab-btn ${tab === "search" ? "active" : ""}" id="sb-tab-search" type="button" role="tab" aria-selected="${tab === "search" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "search" ? "0" : "-1"}">${escapeHtml(tStr("caelmark.sidebar.tab_search", null, "Search"))}</button>
        <button class="sidebar-tab-btn ${tab === "links" ? "active" : ""}" id="sb-tab-links" type="button" role="tab" aria-selected="${tab === "links" ? "true" : "false"}" aria-controls="sidebar-panel" tabindex="${tab === "links" ? "0" : "-1"}">${escapeHtml(tStr("caelmark.sidebar.tab_links", null, "Links"))}</button>
      </div>
      <div class="sidebar-panel" id="sidebar-panel" role="tabpanel" aria-labelledby="${labelledBy}"></div>
    `;

    const tabOrder = [
      { el: sidebar.querySelector("#sb-tab-outline"), id: "sb-tab-outline", key: "outline" },
      { el: sidebar.querySelector("#sb-tab-files"), id: "sb-tab-files", key: "files" },
      { el: sidebar.querySelector("#sb-tab-search"), id: "sb-tab-search", key: "search" },
      { el: sidebar.querySelector("#sb-tab-links"), id: "sb-tab-links", key: "links" },
    ];
    tabOrder.forEach((entry, idx) => {
      if (!entry.el) return;
      entry.el.addEventListener("click", () => {
        if ((state.config.sidebar_tab || "outline") !== entry.key) {
          updateConfig({ sidebar_tab: entry.key });
          if (entry.key === "files") requestWorkspaceFiles();
        }
      });
      entry.el.addEventListener("keydown", (e) => {
        if (
          e.key === "ArrowRight" ||
          e.key === "ArrowLeft" ||
          e.key === "Home" ||
          e.key === "End"
        ) {
          e.preventDefault();
          const dirSign = isRtl() ? -1 : 1;
          const nextIdx =
            e.key === "Home"
              ? 0
              : e.key === "End"
                ? tabOrder.length - 1
                : (idx + (e.key === "ArrowRight" ? dirSign : -dirSign) + tabOrder.length) %
                  tabOrder.length;
          const next = tabOrder[nextIdx];
          if (!next) return;
          updateConfig({ sidebar_tab: next.key });
          if (next.key === "files") requestWorkspaceFiles();
          document.getElementById(next.id)?.focus({ preventScroll: true });
        }
      });
    });

    const panel = sidebar.querySelector("#sidebar-panel");
    if (panel) {
      if (tab === "files") {
        renderFilesInto(panel);
      } else if (tab === "search") {
        renderSearchInto(panel);
      } else if (tab === "links") {
        renderLinksInto(panel);
      } else {
        renderOutlineInto(panel);
      }
    }

    if (
      activeFocusId === "sb-tab-outline" ||
      activeFocusId === "sb-tab-files" ||
      activeFocusId === "sb-tab-search" ||
      activeFocusId === "sb-tab-links"
    ) {
      sidebar.querySelector(`#${activeFocusId}`)?.focus({ preventScroll: true });
    }
  }

  function formatReadingStats() {
    const words = state.word_count || 0;
    const mins = state.reading_minutes || 0;
    const wordLabel = tStr(
      "caelmark.count.words",
      { count: words },
      `${fmtNum(words)} ${words === 1 ? "word" : "words"}`,
    );
    const minLabel =
      mins > 0
        ? tStr("caelmark.status.min_read", { minutes: fmtNum(mins) }, `${mins} min read`)
        : tStr("caelmark.status.under_min_read", null, "Under 1 min read");
    return tStr(
      "caelmark.status.reading_stats",
      { words: wordLabel, time: minLabel },
      `${wordLabel} · ${minLabel}`,
    );
  }

  function formatBytesCompact(bytes) {
    const b = Math.max(0, Number(bytes) || 0);
    if (window.CaelI18n && typeof window.CaelI18n.formatBytes === "function") {
      return window.CaelI18n.formatBytes(b);
    }
    if (b < 1024) return `${fmtNum(b)} B`;
    if (b < 1024 * 1024)
      return `${fmtNum(b / 1024, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} KB`;
    return `${fmtNum(b / (1024 * 1024), { minimumFractionDigits: 1, maximumFractionDigits: 1 })} MB`;
  }

  function formatMbCompact(bytes) {
    const mb = Math.max(0, Number(bytes) || 0) / (1024 * 1024);
    return mb >= 100
      ? `${fmtNum(Math.round(mb))} MB`
      : `${fmtNum(mb, { minimumFractionDigits: mb < 10 ? 1 : 0, maximumFractionDigits: mb < 10 ? 1 : 0 })} MB`;
  }

  function formatRenderTime(us) {
    const ms = Math.max(0, Number(us) || 0) / 1000;
    if (ms < 0.1) return tStr("caelmark.status.render_under_tenth_ms", null, "Under 0.1 ms");
    if (ms < 10) return `${fmtNum(ms, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} ms`;
    return `${fmtNum(Math.round(ms))} ms`;
  }

  function formatMetricsText() {
    const parts = [];
    if (!state.is_empty) {
      const sizeBytes =
        typeof state.file_bytes === "number" ? state.file_bytes : (state.raw_markdown || "").length;
      parts.push(formatBytesCompact(sizeBytes));
      parts.push(
        tStr(
          "caelmark.status.render_time",
          { time: formatRenderTime(state.render_time_us) },
          `Render ${formatRenderTime(state.render_time_us)}`,
        ),
      );
    }
    const tabCount = Array.isArray(state.tabs) ? state.tabs.length : 0;
    if (tabCount > 1) {
      parts.push(tStr("caelmark.count.tabs", { count: tabCount }, `${tabCount} tabs`));
    }
    if (latestMemMetrics && latestMemMetrics.app_bytes > 0) {
      if (latestMemMetrics.webview_bytes > 0) {
        parts.push(
          tStr(
            "caelmark.status.ram_both",
            {
              total: formatMbCompact(latestMemMetrics.total_bytes),
              app: formatMbCompact(latestMemMetrics.app_bytes),
              webview: formatMbCompact(latestMemMetrics.webview_bytes),
            },
            `RAM ${formatMbCompact(latestMemMetrics.total_bytes)} (App ${formatMbCompact(latestMemMetrics.app_bytes)} · WebView ${formatMbCompact(latestMemMetrics.webview_bytes)})`,
          ),
        );
      } else {
        parts.push(
          tStr(
            "caelmark.status.ram_app",
            { app: formatMbCompact(latestMemMetrics.app_bytes) },
            `RAM ${formatMbCompact(latestMemMetrics.app_bytes)}`,
          ),
        );
      }
    }
    return parts.join(" · ");
  }

  function updateStatusBarMetrics() {
    const el = document.getElementById("sb-metrics");
    if (!el) return;
    if (!state.config.show_metrics) {
      el.classList.add("hidden");
      el.textContent = "";
      el.removeAttribute("title");
      return;
    }
    const txt = formatMetricsText();
    el.classList.toggle("hidden", !txt);
    el.textContent = txt;
    if (txt) {
      const procRaw =
        latestMemMetrics && latestMemMetrics.webview_processes > 0
          ? latestMemMetrics.webview_processes
          : 0;
      const procCount =
        procRaw > 0
          ? ` (${tStr("caelmark.status.webview_procs", { processes: tStr("caelmark.count.webview_processes", { count: procRaw }, `${procRaw} WebView ${procRaw === 1 ? "process" : "processes"}`) }, `${procRaw} WebView processes`)})`
          : "";
      el.title = `${txt}${procCount}`;
    } else {
      el.removeAttribute("title");
    }
  }

  function syncMetricsPolling() {
    if (metricsPollTimer) {
      clearInterval(metricsPollTimer);
      metricsPollTimer = 0;
    }
    if (!state.config.show_metrics) {
      latestMemMetrics = null;
      updateStatusBarMetrics();
      return;
    }
    if (document.hidden) return;
    postIpc("get_metrics");
    metricsPollTimer = setInterval(() => {
      if (!document.hidden && state.config.show_metrics) {
        postIpc("get_metrics");
      }
    }, 4000);
  }

  function renderStatusBar() {
    const bar = document.getElementById("status-bar");
    if (!bar) return;
    const focusedStatusId =
      document.activeElement instanceof HTMLElement && bar.contains(document.activeElement)
        ? document.activeElement.id
        : null;
    const showMetrics = !!state.config.show_metrics;
    if (state.is_empty && !showMetrics) {
      bar.classList.add("hidden");
      bar.innerHTML = "";
      edStatusLeftEl = null;
      edStatusWrapBtn = null;
      edStatusTypewriterBtn = null;
      edStatusDiffBtn = null;
      edStatusEolEl = null;
      edStatusStateEl = null;
      return;
    }

    bar.classList.remove("hidden");
    const showEditorParts = !state.is_empty && viewMode !== "read" && editorInitialized;

    const metricsHtml = showMetrics
      ? `<span class="sb-item sb-metrics sb-mono" id="sb-metrics" dir="ltr"></span>`
      : "";

    const diffLabel = tStr("caelmark.status.diff", null, "Diff");
    const diffTitle = tStr("caelmark.status.diff_title", null, "View unsaved changes diff");
    const twTitle = tStr(
      "caelmark.status.typewriter_title",
      null,
      "Keep cursor vertically centered while typing",
    );
    const eolAria = tStr("caelmark.a11y.line_ending", null, "Line ending format");
    const editorGroupHtml = showEditorParts
      ? `<div class="sb-editor-group">
           <button class="ed-status-btn hidden" id="ed-status-diff" type="button" title="${escapeHtml(diffTitle)}" aria-label="${escapeHtml(diffTitle)}">${escapeHtml(diffLabel)}</button>
           <button class="ed-status-btn" id="ed-status-typewriter" type="button" aria-pressed="false" title="${escapeHtml(twTitle)}"></button>
           <button class="ed-status-btn" id="ed-status-wrap" type="button" aria-pressed="true"></button>
           <span class="ed-status-eol sb-mono" id="ed-status-eol" dir="ltr" aria-label="${escapeHtml(eolAria)}"></span>
           <span class="ed-status-state" id="ed-status-state"></span>
           <span class="sb-sep" aria-hidden="true"></span>
           <span class="sb-item sb-editor-cursor sb-mono" id="ed-status-left" dir="ltr"></span>
         </div>`
      : "";

    const editModeSepHtml =
      showEditorParts && viewMode === "edit" && !state.is_empty
        ? `<span class="sb-sep" aria-hidden="true"></span>`
        : "";
    const readingHtml = !state.is_empty
      ? `<span class="sb-item sb-reading" id="sb-reading-stats">${escapeHtml(formatReadingStats())}</span>`
      : "";

    bar.innerHTML = `
      <div class="sb-left-zone">${metricsHtml}${editorGroupHtml}</div>
      <div class="sb-right-zone">${editModeSepHtml}${readingHtml}</div>
    `;

    edStatusLeftEl = bar.querySelector("#ed-status-left");
    edStatusWrapBtn = bar.querySelector("#ed-status-wrap");
    edStatusTypewriterBtn = bar.querySelector("#ed-status-typewriter");
    edStatusDiffBtn = bar.querySelector("#ed-status-diff");
    edStatusEolEl = bar.querySelector("#ed-status-eol");
    edStatusStateEl = bar.querySelector("#ed-status-state");

    edStatusWrapBtn?.addEventListener("click", () => toggleEditorWrap());
    edStatusTypewriterBtn?.addEventListener("click", () => {
      const next = !state.config.typewriter_scroll;
      updateConfig({ typewriter_scroll: next });
      updateEditorStatus();
      announce(
        next
          ? tStr("caelmark.announce.typewriter_enabled", null, "Typewriter scrolling enabled")
          : tStr("caelmark.announce.typewriter_disabled", null, "Typewriter scrolling disabled"),
      );
    });
    edStatusDiffBtn?.addEventListener("click", () => requestDiffModal("unsaved"));

    lastEditorStatusKey = "";
    if (showEditorParts) {
      updateEditorStatus();
    }
    updateStatusBarMetrics();
    scheduleStatusBarAlignment();

    if (focusedStatusId) {
      const target = bar.querySelector(`#${focusedStatusId}`);
      if (target && !target.classList.contains("hidden") && typeof target.focus === "function") {
        target.focus({ preventScroll: true });
      }
    }
  }

  function renderDocStats() {
    const readingEl = document.getElementById("sb-reading-stats");
    if (readingEl && !state.is_empty) {
      readingEl.textContent = formatReadingStats();
      updateStatusBarMetrics();
    } else {
      renderStatusBar();
    }
  }

  function getTocHeadingEls() {
    if (tocHeadingElsCache) return tocHeadingElsCache;
    const items = state.toc || [];
    const resolved = [];
    for (const item of items) {
      const target = findAnchorTarget(item.id);
      if (target) resolved.push({ id: item.id, el: target });
    }
    tocHeadingElsCache = resolved;
    return resolved;
  }

  let spyPending = false;
  function updateTocScrollSpy() {
    if (sourceMode || state.is_empty) return;
    const sidebar = document.getElementById("toc-sidebar");
    const pane = document.getElementById("reader-pane");
    if (!sidebar || sidebar.classList.contains("closed") || !pane) return;
    const headings = getTocHeadingEls();
    if (headings.length === 0) return;

    const threshold = pane.getBoundingClientRect().top + 96;
    // Binary search for the last heading at or above the scroll threshold: O(log H).
    let lo = 0;
    let hi = headings.length - 1;
    let matchIdx = 0;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (headings[mid].el.getBoundingClientRect().top <= threshold) {
        matchIdx = mid;
        lo = mid + 1;
      } else {
        hi = mid - 1;
      }
    }
    const activeId = headings[matchIdx].id;
    if (activeId === lastActiveTocId && lastActiveTocBtn && lastActiveTocBtn.isConnected) {
      return;
    }

    if (lastActiveTocBtn && lastActiveTocBtn.isConnected) {
      lastActiveTocBtn.classList.remove("active");
      lastActiveTocBtn.removeAttribute("aria-current");
    }
    let nextBtn = null;
    const items = sidebar.querySelectorAll(".toc-item");
    for (let i = 0; i < items.length; i++) {
      if (items[i].getAttribute("data-id") === activeId) {
        nextBtn = items[i];
        break;
      }
    }
    lastActiveTocId = activeId;
    lastActiveTocBtn = nextBtn;
    if (!nextBtn) return;

    nextBtn.classList.add("active");
    nextBtn.setAttribute("aria-current", "location");
    const scrollHost = sidebar.querySelector("#sidebar-panel") || sidebar;
    const sRect = scrollHost.getBoundingClientRect();
    const bRect = nextBtn.getBoundingClientRect();
    if (bRect.top < sRect.top + 8) {
      scrollHost.scrollTop = Math.max(0, scrollHost.scrollTop + (bRect.top - sRect.top) - 8);
    } else if (bRect.bottom > sRect.bottom - 8) {
      scrollHost.scrollTop += bRect.bottom - sRect.bottom + 8;
    }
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
      { passive: true },
    );
  }

  let frontmatterOpen = false;
  let lastFrontmatterMarkup = "";

  function renderPrintCoverHeader() {
    const coverEl = document.getElementById("print-cover-header");
    if (!coverEl) return;
    const items = Array.isArray(state.frontmatter) ? state.frontmatter : [];
    const lookup = (name) =>
      items.find((e) => String(e.key || "").toLowerCase() === name)?.value || "";
    const title = lookup("title") || state.file_name || "";
    const subtitle = lookup("subtitle");
    const author = lookup("author");
    const date = lookup("date");
    if (!title && !author && !date && !subtitle) {
      coverEl.classList.add("hidden");
      coverEl.innerHTML = "";
      return;
    }
    const metaParts = [author, date].filter(Boolean).map((v) => escapeHtml(v));
    coverEl.innerHTML = `
      <h1 class="print-cover-title">${escapeHtml(title)}</h1>
      ${subtitle ? `<p class="print-cover-subtitle">${escapeHtml(subtitle)}</p>` : ""}
      ${metaParts.length > 0 ? `<div class="print-cover-meta">${metaParts.join(" · ")}</div>` : ""}
    `;
    coverEl.classList.remove("hidden");
  }

  function renderFrontmatter() {
    renderPrintCoverHeader();
    const fmBar = document.getElementById("frontmatter-bar");
    if (!fmBar) return;
    const existingDetails = fmBar.querySelector("details");
    if (existingDetails) {
      frontmatterOpen = existingDetails.open;
    }
    const items = state.frontmatter || [];
    if (items.length === 0) {
      fmBar.classList.add("hidden");
      fmBar.innerHTML = "";
      lastFrontmatterMarkup = "";
      return;
    }
    fmBar.classList.remove("hidden");
    const extraRows = [];
    const pathMode = state.config.title_bar_path || "filename";
    if (pathMode !== "hidden" && state.file_name) {
      extraRows.push({ key: "File", value: state.file_name });
    }
    if (pathMode === "full_path" && state.file_path) {
      extraRows.push({ key: "Path", value: state.file_path });
    }
    const allRows = [...extraRows, ...items];
    const rows = allRows
      .map(
        (entry) => `<tr><th>${escapeHtml(entry.key)}</th><td>${escapeHtml(entry.value)}</td></tr>`,
      )
      .join("");
    const innerContent = `<summary>Metadata (${items.length} ${items.length === 1 ? "field" : "fields"})</summary><table class="fm-table">${rows}</table>`;
    if (existingDetails && innerContent === lastFrontmatterMarkup) {
      return;
    }
    lastFrontmatterMarkup = innerContent;
    fmBar.innerHTML = `<details${frontmatterOpen ? " open" : ""}>${innerContent}</details>`;
    const details = fmBar.querySelector("details");
    if (details) {
      details.addEventListener("toggle", () => {
        frontmatterOpen = details.open;
      });
    }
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
      navigator.clipboard
        .writeText(text)
        .then(done)
        .catch(() => fallbackCopy(text, done));
    } else {
      fallbackCopy(text, done);
    }
  }

  function fallbackCopy(text, cb) {
    const prevFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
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
      if (prevFocus && prevFocus.isConnected) {
        prevFocus.focus({ preventScroll: true });
      }
    }
  }

  function splitSrcsetCandidates(raw) {
    const out = [];
    const s = String(raw || "");
    let i = 0;
    while (i < s.length) {
      while (i < s.length && (s[i] === "," || /\s/.test(s[i]))) i++;
      if (i >= s.length) break;
      const start = i;
      const isDataUri = s.slice(start, start + 5).toLowerCase() === "data:";
      let sawDataComma = false;
      while (i < s.length) {
        if (s[i] === ",") {
          if (isDataUri && !sawDataComma) {
            sawDataComma = true;
            i++;
            continue;
          }
          break;
        }
        i++;
      }
      const entry = s.slice(start, i).trim();
      if (entry) out.push(entry);
      if (i < s.length && s[i] === ",") i++;
    }
    return out;
  }

  function inspectAndCleanFragment(container, stripDisallowed) {
    const strictOffline = !!state.config.block_remote_images && !state.allow_remote_images_once;
    let blockedRemoteCount = 0;
    let localMdfileCount = 0;

    const isRemoteHttp = (url) => /^https?:\/\//i.test((url || "").trim());

    container.querySelectorAll("img[src], source[src]").forEach((el) => {
      const src = el.getAttribute("src") || "";
      // Check internal mdfile:// / http://mdfile.localhost URLs before generic http(s)://
      // so Windows local workspace images are never misclassified as remote trackers.
      if (isMdfileUrl(src)) {
        localMdfileCount++;
        if (stripDisallowed) el.removeAttribute("src");
      } else if (strictOffline && isRemoteHttp(src)) {
        blockedRemoteCount++;
        if (stripDisallowed) el.removeAttribute("src");
      }
    });

    container.querySelectorAll("source[srcset], img[srcset]").forEach((el) => {
      const srcset = el.getAttribute("srcset") || "";
      const kept = [];
      let changed = false;
      for (const trimmed of splitSrcsetCandidates(srcset)) {
        const url = trimmed.split(/\s+/)[0] || "";
        if (isMdfileUrl(url)) {
          localMdfileCount++;
          changed = true;
        } else if (strictOffline && isRemoteHttp(url)) {
          blockedRemoteCount++;
          changed = true;
        } else {
          kept.push(trimmed);
        }
      }
      if (stripDisallowed && changed) {
        if (kept.length > 0) el.setAttribute("srcset", kept.join(", "));
        else el.removeAttribute("srcset");
      }
    });

    return {
      blockedRemoteCount,
      localMdfileCount,
      html: container.innerHTML,
      plain: container.textContent || "",
    };
  }

  function buildCleanHtmlContainer(selectionOnly = false) {
    const docEl = document.getElementById("doc-content");
    if (!docEl) return null;
    const sel = window.getSelection ? window.getSelection() : null;
    const hasSelection = sel && sel.rangeCount > 0 && !sel.isCollapsed;
    const range = hasSelection ? sel.getRangeAt(0) : null;
    const fullyInside = !!(range && docEl.contains(range.commonAncestorContainer));
    const intersectsDoc = !!(
      range &&
      (fullyInside || (typeof range.intersectsNode === "function" && range.intersectsNode(docEl)))
    );

    if (selectionOnly && !intersectsDoc) return null;

    const container = document.createElement("div");
    let crossedOutside = false;
    if (intersectsDoc && range) {
      if (fullyInside) {
        container.appendChild(range.cloneContents());
      } else {
        // Clip cross-boundary selections (such as `Ctrl+A` or dragging across `#frontmatter-bar`)
        // strictly to `#doc-content` so UI chrome never leaks and Strict Offline checks always run.
        crossedOutside = true;
        const clipped = document.createRange();
        clipped.selectNodeContents(docEl);
        if (range.compareBoundaryPoints(Range.START_TO_START, clipped) > 0) {
          clipped.setStart(range.startContainer, range.startOffset);
        }
        if (range.compareBoundaryPoints(Range.END_TO_END, clipped) < 0) {
          clipped.setEnd(range.endContainer, range.endOffset);
        }
        container.appendChild(clipped.cloneContents());
      }
    } else {
      container.appendChild(docEl.cloneNode(true));
    }
    let strippedChrome = false;
    container.querySelectorAll(".code-copy-btn, .mermaid-actions, a.anchor").forEach((el) => {
      strippedChrome = true;
      el.remove();
    });
    // Unwrap accessibility-only zoom buttons and table scroll wrappers so copied HTML stays pure.
    container.querySelectorAll("button.img-zoom-btn, div.table-wrap").forEach((wrap) => {
      const parent = wrap.parentNode;
      if (!parent) return;
      strippedChrome = true;
      while (wrap.firstChild) {
        parent.insertBefore(wrap.firstChild, wrap);
      }
      wrap.remove();
    });
    const touched = new Set();
    container.querySelectorAll("mark.find-match").forEach((mark) => {
      const parent = mark.parentNode;
      if (parent) {
        strippedChrome = true;
        parent.replaceChild(document.createTextNode(mark.textContent || ""), mark);
        touched.add(parent);
      }
    });
    touched.forEach((p) => {
      p.normalize();
    });
    return { container, strippedChrome, crossedOutside };
  }

  function writeHtmlToClipboard(kind, html, plain, strippedNote = "") {
    if (!html) return;
    if (kind === "html_source") {
      copyText(html, null, strippedNote || "HTML source copied to clipboard");
      return;
    }
    if (
      navigator.clipboard &&
      typeof navigator.clipboard.write === "function" &&
      typeof ClipboardItem === "function"
    ) {
      const item = new ClipboardItem({
        "text/html": new Blob([html], { type: "text/html" }),
        "text/plain": new Blob([plain], { type: "text/plain" }),
      });
      navigator.clipboard
        .write([item])
        .then(() =>
          showToast(
            strippedNote ||
              tStr("caelmark.toast.copied_rich_text", null, "Copied as rich text (HTML)"),
          ),
        )
        .catch(() => copyText(plain, null, "Copied plain text fallback"));
    } else {
      copyText(plain, null, "Copied plain text");
    }
  }

  let activeAppDialogId = 0;
  let activeAppDialogCancelId = "cancel";
  let activeAppDialogDetail = "";
  const pendingAppNotices = [];

  function resolveAppDialog(choice) {
    const modal = document.getElementById("app-dialog-modal");
    const id = activeAppDialogId;
    const detail = activeAppDialogDetail;
    activeAppDialogId = 0;
    activeAppDialogDetail = "";
    const resolvedChoice = String(choice || "");
    if (resolvedChoice === "copy" && detail) {
      const copiedMsg = tStr(
        "common.dialog.external_link_copied",
        null,
        "Link copied to clipboard.",
      );
      const failedMsg = tStr(
        "common.dialog.external_link_copy_failed",
        null,
        "Could not copy link.",
      );
      if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
        navigator.clipboard
          .writeText(detail)
          .then(() => showToast(copiedMsg))
          .catch(() => {
            try {
              fallbackCopy(detail, () => showToast(copiedMsg));
            } catch (_err) {
              showToast(failedMsg);
            }
          });
      } else {
        try {
          fallbackCopy(detail, () => showToast(copiedMsg));
        } catch (_err) {
          showToast(failedMsg);
        }
      }
    }
    if (modal && !modal.classList.contains("hidden")) {
      modal.classList.add("hidden");
      modal.innerHTML = "";
      deactivateModal(modal, true);
    }
    if (id > 0) {
      postIpc("dialog_response", { id, choice: resolvedChoice });
    }
    if (pendingAppNotices.length > 0) {
      setTimeout(() => {
        const curModal = document.getElementById("app-dialog-modal");
        if (
          activeAppDialogId === 0 &&
          curModal &&
          curModal.classList.contains("hidden") &&
          pendingAppNotices.length > 0
        ) {
          const nextNotice = pendingAppNotices.shift();
          if (nextNotice) openAppDialog(nextNotice);
        }
      }, 80);
    }
  }

  function openAppDialog(spec) {
    const modal = document.getElementById("app-dialog-modal");
    if (!modal || !spec || typeof spec !== "object") return;
    const incomingId = Math.max(0, safeInt(spec.id, 0));
    // Never let a background notice (id === 0) clobber an active interactive confirmation prompt.
    if (incomingId === 0 && activeAppDialogId > 0 && !modal.classList.contains("hidden")) {
      if (pendingAppNotices.length < 8) {
        pendingAppNotices.push(spec);
      }
      return;
    }
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    const level =
      spec.level === "error" || spec.level === "warning" || spec.level === "info"
        ? spec.level
        : "info";
    const iconSvg =
      level === "error"
        ? '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M2.343 13.657A8 8 0 1 1 13.658 2.343 8 8 0 0 1 2.343 13.657ZM6.03 4.97a.751.751 0 0 0-1.042.018.751.751 0 0 0-.018 1.042L6.94 8 4.97 9.97a.749.749 0 0 0 .326 1.275.749.749 0 0 0 .734-.215L8 9.06l1.97 1.97a.749.749 0 0 0 1.275-.326.749.749 0 0 0-.215-.734L9.06 8l1.97-1.97a.749.749 0 0 0-.326-1.275.749.749 0 0 0-.734.215L8 6.94Z"/></svg>'
        : level === "warning"
          ? '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M6.457 1.047c.659-1.234 2.427-1.234 3.086 0l6.082 11.378A1.75 1.75 0 0 1 14.082 15H1.918a1.75 1.75 0 0 1-1.543-2.575Zm1.763.707a.25.25 0 0 0-.44 0L1.698 13.132a.25.25 0 0 0 .22.368h12.164a.25.25 0 0 0 .22-.368Zm.53 3.996v2.5a.75.75 0 0 1-1.5 0v-2.5a.75.75 0 0 1 1.5 0ZM9 11a1 1 0 1 1-2 0 1 1 0 0 1 2 0Z"/></svg>'
          : '<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" focusable="false"><path d="M0 8a8 8 0 1 1 16 0A8 8 0 0 1 0 8Zm8-6.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13ZM6.5 7.75A.75.75 0 0 1 7.25 7h1a.75.75 0 0 1 .75.75v2.75h.25a.75.75 0 0 1 0 1.5h-2a.75.75 0 0 1 0-1.5h.25v-2h-.25a.75.75 0 0 1-.75-.75ZM8 6a1 1 0 1 1 0-2 1 1 0 0 1 0 2Z"/></svg>';

    const rawButtons =
      Array.isArray(spec.buttons) && spec.buttons.length > 0
        ? spec.buttons
        : [{ id: "ok", label: tStr("common.dialog.ok", null, "OK"), variant: "primary" }];
    const defaultFocusId = String(spec.default_focus_id || rawButtons[0].id || "ok");
    activeAppDialogId = Math.max(0, safeInt(spec.id, 0));
    activeAppDialogCancelId = String(spec.cancel_id || "cancel");

    const buttonsHtml = rawButtons
      .map((btn) => {
        const choiceId = String(btn.id || "ok");
        const label = String(btn.label || tStr("common.dialog.ok", null, "OK"));
        const cls =
          btn.variant === "primary"
            ? "about-btn about-btn-primary"
            : btn.variant === "danger"
              ? "about-btn app-dialog-btn-danger"
              : "about-btn";
        const idAttr = choiceId === defaultFocusId ? ' id="app-dialog-default-btn"' : "";
        return `<button class="${cls}"${idAttr} type="button" data-dialog-choice="${escapeHtml(choiceId)}">${escapeHtml(label)}</button>`;
      })
      .join("");

    const detailText = typeof spec.detail === "string" && spec.detail.length > 0 ? spec.detail : "";
    activeAppDialogDetail = detailText;
    const detailHtml = detailText
      ? `<div class="app-dialog-detail cael-ltr-isolate" dir="ltr">${escapeHtml(detailText)}</div>`
      : "";

    modal.setAttribute("role", level === "error" || level === "warning" ? "alertdialog" : "dialog");
    modal.setAttribute("aria-describedby", "app-dialog-message");
    modal.innerHTML = `
      <div class="app-dialog-card">
        <div class="app-dialog-header">
          <div class="app-dialog-title-wrap">
            <span class="app-dialog-icon level-${level}" aria-hidden="true">${iconSvg}</span>
            <h2 id="app-dialog-title">${escapeHtml(spec.title || "CaelMark")}</h2>
          </div>
          <button class="tb-btn" id="app-dialog-close" type="button" title="Close (Esc)" aria-label="${escapeHtml(tStr("common.a11y.close_dialog", null, "Close dialog"))}">✕</button>
        </div>
        <p class="app-dialog-message" id="app-dialog-message">${escapeHtml(spec.message || "")}</p>
        ${detailHtml}
        <div class="app-dialog-actions">${buttonsHtml}</div>
      </div>
    `;
    modal.classList.remove("hidden");
    modal.onclick = (e) => {
      if (e.target === modal) resolveAppDialog(activeAppDialogCancelId);
    };
    modal.querySelector("#app-dialog-close")?.addEventListener("click", () => {
      resolveAppDialog(activeAppDialogCancelId);
    });
    modal.querySelectorAll("[data-dialog-choice]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const choice = btn.getAttribute("data-dialog-choice") || activeAppDialogCancelId;
        resolveAppDialog(choice);
      });
    });
    activateModal(modal, "#app-dialog-default-btn");
  }

  function closeCopyNoticeModal() {
    const modal = document.getElementById("copy-notice-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    modal.classList.add("hidden");
    modal.innerHTML = "";
    deactivateModal(modal, true);
  }

  function openCopyNoticeModal(kind, info, container) {
    const modal = document.getElementById("copy-notice-modal");
    if (!modal) {
      const cleaned = inspectAndCleanFragment(container, true);
      writeHtmlToClipboard(kind, cleaned.html, info.plain || cleaned.plain);
      return;
    }
    closePopover();
    closeContextMenu();
    hideLinkPreview();

    const bullets = [];
    if (info.blockedRemoteCount > 0) {
      const remText = tStr(
        "caelmark.count.remote_images",
        { count: info.blockedRemoteCount },
        `${info.blockedRemoteCount} remote images`,
      );
      bullets.push(
        `<li>${escapeHtml(tStr("caelmark.copy_notice.remote_item", { images: remText }, `${remText} blocked by Strict Offline Mode — keeping these URLs may cause the receiving app to load external tracking pixels.`))}</li>`,
      );
    }
    if (info.localMdfileCount > 0) {
      const locText = tStr(
        "caelmark.count.local_image_links",
        { count: info.localMdfileCount },
        `${info.localMdfileCount} local workspace image links`,
      );
      bullets.push(
        `<li>${escapeHtml(tStr("caelmark.copy_notice.local_item", { images: locText }, `${locText} using internal CaelMark URLs that will not load in other apps.`))}</li>`,
      );
    }

    const actionLabel =
      kind === "html_source"
        ? tStr("caelmark.copy_notice.kind_html", null, "HTML source")
        : tStr("caelmark.copy_notice.kind_rich", null, "rich text (HTML)");
    modal.innerHTML = `
      <div class="copy-notice-card">
        <div class="copy-notice-header">
          <h2 id="copy-notice-title">${escapeHtml(tStr("caelmark.copy_notice.title", null, "Image URLs in Copied Content"))}</h2>
          <button class="tb-btn" id="copy-notice-close" type="button" title="Close (Esc)" aria-label="${escapeHtml(tStr("caelmark.a11y.close_notice", null, "Close notice"))}">✕</button>
        </div>
        <p class="copy-notice-lead">${escapeHtml(tStr("caelmark.copy_notice.lead", { kind: actionLabel }, `Before copying ${actionLabel} to your clipboard, note that the content includes:`))}</p>
        <ul class="copy-notice-list">${bullets.join("")}</ul>
        <div class="copy-notice-actions">
          <button class="about-btn about-btn-primary" id="copy-notice-strip" type="button">${escapeHtml(tStr("caelmark.copy_notice.strip", null, "Copy Without These Image URLs"))}</button>
          <button class="about-btn" id="copy-notice-raw" type="button">${escapeHtml(tStr("caelmark.copy_notice.keep", null, "Copy As-Is (Keep URLs)"))}</button>
          <button class="about-btn" id="copy-notice-cancel" type="button">${escapeHtml(tStr("common.dialog.cancel", null, "Cancel"))}</button>
        </div>
      </div>
    `;
    modal.classList.remove("hidden");
    modal.onclick = (e) => {
      if (e.target === modal) closeCopyNoticeModal();
    };
    modal
      .querySelector("#copy-notice-close")
      ?.addEventListener("click", () => closeCopyNoticeModal());
    modal
      .querySelector("#copy-notice-cancel")
      ?.addEventListener("click", () => closeCopyNoticeModal());
    modal.querySelector("#copy-notice-strip")?.addEventListener("click", () => {
      const cleaned = inspectAndCleanFragment(container.cloneNode(true), true);
      closeCopyNoticeModal();
      writeHtmlToClipboard(
        kind,
        cleaned.html,
        info.plain || cleaned.plain,
        kind === "html_source"
          ? tStr(
              "caelmark.toast.copied_html_stripped",
              null,
              "Copied HTML source (blocked/local image URLs removed)",
            )
          : tStr(
              "caelmark.toast.copied_rich_stripped",
              null,
              "Copied rich text (blocked/local image URLs removed)",
            ),
      );
    });
    modal.querySelector("#copy-notice-raw")?.addEventListener("click", () => {
      closeCopyNoticeModal();
      writeHtmlToClipboard(kind, info.html, info.plain);
    });
    activateModal(modal, "#copy-notice-strip");
  }

  function copyDocumentHtml() {
    const built = buildCleanHtmlContainer();
    if (!built) return;
    const { container } = built;
    const info = inspectAndCleanFragment(container, false);
    if (!info.html) return;
    if (info.blockedRemoteCount > 0 || info.localMdfileCount > 0) {
      openCopyNoticeModal("html_source", info, container);
      return;
    }
    writeHtmlToClipboard("html_source", info.html, info.plain);
  }

  function copyAsRichText() {
    const built = buildCleanHtmlContainer();
    if (!built) return;
    const { container } = built;
    const info = inspectAndCleanFragment(container, false);
    if (!info.html) return;
    if (info.blockedRemoteCount > 0 || info.localMdfileCount > 0) {
      openCopyNoticeModal("rich_text", info, container);
      return;
    }
    writeHtmlToClipboard("rich_text", info.html, info.plain);
  }

  function taskItemAccessibleLabel(cb) {
    const li = cb.closest("li");
    if (!li) return "Task item";
    const clone = li.cloneNode(true);
    clone.querySelectorAll("ul, ol, input").forEach((n) => {
      n.remove();
    });
    const text = (clone.textContent || "").replace(/\s+/g, " ").trim();
    return text ? text.slice(0, 140) : "Task item";
  }

  function queryElementsInScope(selector, scopeNodes) {
    if (Array.isArray(scopeNodes)) {
      const out = [];
      for (let i = 0; i < scopeNodes.length; i++) {
        const node = scopeNodes[i];
        if (!node || node.nodeType !== Node.ELEMENT_NODE) continue;
        if (node.matches && node.matches(selector)) out.push(node);
        node.querySelectorAll(selector).forEach((el) => {
          out.push(el);
        });
      }
      return out;
    }
    const root = document.getElementById("doc-content");
    return root ? Array.from(root.querySelectorAll(selector)) : [];
  }

  function enhanceTaskCheckboxes(scopeNodes = null) {
    if (state.is_empty) return;
    queryElementsInScope("input.task-list-item-checkbox[data-task-line]", scopeNodes).forEach(
      (cb) => {
        if (cb.dataset.taskWired === "1") return;
        const lineNum = Number(cb.getAttribute("data-task-line"));
        if (!Number.isInteger(lineNum) || lineNum <= 0) return;
        cb.dataset.taskWired = "1";
        cb.disabled = false;
        cb.setAttribute("aria-label", taskItemAccessibleLabel(cb));
        cb.title = "Toggle task";
        cb.addEventListener("change", (e) => {
          e.stopPropagation();
          if (viewMode !== "read" && editorInitialized && editorTextarea) {
            const text = editorTextarea.value;
            const lines = text.split("\n");
            const idx = lineNum - 1;
            if (idx >= 0 && idx < lines.length) {
              const m = /^([\t >]*(?:[-*+]|\d+[.)])[\t ]+\[)([ xX])(\])/.exec(lines[idx]);
              if (m) {
                let offset = 0;
                for (let i = 0; i < idx; i++) offset += lines[i].length + 1;
                const charPos = offset + m[1].length;
                const nextChar = m[2] === " " ? "x" : " ";
                const prevStart = editorTextarea.selectionStart;
                const prevEnd = editorTextarea.selectionEnd;
                replaceEditorRange(charPos, charPos + 1, nextChar, prevStart, prevEnd, {
                  restoreFocusEl: cb,
                });
                return;
              }
            }
          }
          postIpc("toggle_task_item", {
            line: lineNum,
            ...editorPayloadFields(),
          });
        });
      },
    );
  }

  function enhanceHeadingAnchors(scopeNodes = null) {
    queryElementsInScope(
      "h1 a.anchor, h2 a.anchor, h3 a.anchor, h4 a.anchor, h5 a.anchor, h6 a.anchor",
      scopeNodes,
    ).forEach((a) => {
      if (!a.textContent || !a.textContent.trim()) {
        a.textContent = "#";
      }
      const heading = a.closest("h1, h2, h3, h4, h5, h6");
      const headingText = heading
        ? (heading.textContent || "").replace(/^#\s*/, "").replace(/\s+/g, " ").trim().slice(0, 120)
        : "";
      a.setAttribute(
        "aria-label",
        headingText ? `Copy link to section: ${headingText}` : "Copy link to section",
      );
      a.setAttribute("title", "Copy section anchor");
    });
  }

  function enhanceCodeBlocks(scopeNodes = null) {
    queryElementsInScope("pre", scopeNodes).forEach((pre) => {
      if (pre.classList.contains("mermaid")) return;
      pre.setAttribute("dir", "ltr");
      if (pre.querySelector(".code-copy-btn")) return;
      const codeEl = pre.querySelector("code");
      if (!codeEl) return;
      codeEl.setAttribute("dir", "ltr");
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

  const ALERT_TITLE_KEYS = {
    "markdown-alert-note": ["caelmark.alert.note", "Note"],
    "markdown-alert-tip": ["caelmark.alert.tip", "Tip"],
    "markdown-alert-important": ["caelmark.alert.important", "Important"],
    "markdown-alert-warning": ["caelmark.alert.warning", "Warning"],
    "markdown-alert-caution": ["caelmark.alert.caution", "Caution"],
  };

  function localizeMarkdownAlerts(scopeNodes = null) {
    if (isExportPdfMode || state.is_empty) return;
    queryElementsInScope(".markdown-alert", scopeNodes).forEach((alertEl) => {
      let spec = null;
      for (const cls of Object.keys(ALERT_TITLE_KEYS)) {
        if (alertEl.classList.contains(cls)) {
          spec = ALERT_TITLE_KEYS[cls];
          break;
        }
      }
      if (!spec) return;
      const titleEl = alertEl.querySelector(".markdown-alert-title");
      if (!titleEl) return;
      const label = tStr(spec[0], null, spec[1]);
      // Update only the text node while preserving `<svg class="alert-icon">` intact.
      let updated = false;
      for (let i = 0; i < titleEl.childNodes.length; i++) {
        const node = titleEl.childNodes[i];
        if (node.nodeType === Node.TEXT_NODE && (node.nodeValue || "").trim().length > 0) {
          node.nodeValue = label;
          updated = true;
          break;
        }
      }
      if (!updated) {
        titleEl.appendChild(document.createTextNode(label));
      }
    });
  }

  function applyDocumentContentBidi(scopeNodes = null) {
    if (state.is_empty) return;
    const autoSelector = "p, h1, h2, h3, h4, h5, h6, li, blockquote, th, td";
    queryElementsInScope(autoSelector, scopeNodes).forEach((el) => {
      if (el.classList.contains("markdown-alert-title")) return;
      if (!el.hasAttribute("dir")) {
        el.setAttribute("dir", "auto");
      }
    });
    queryElementsInScope("pre, code, .katex, .mermaid", scopeNodes).forEach((el) => {
      el.setAttribute("dir", "ltr");
    });
  }

  let mathRenderGen = 0;

  function renderMath(scopeRoot = null) {
    if (!window.katex) return;
    const root = scopeRoot || document.getElementById("doc-content");
    if (!root) return;
    const MAX_KATEX_TEX_LEN = 16384;
    const pending = [];
    root.querySelectorAll("[data-math-style]").forEach((el) => {
      if (el.dataset.katexDone !== "1") pending.push(el);
    });
    if (pending.length === 0) return;

    const renderOne = (el) => {
      if (!el.isConnected || el.dataset.katexDone === "1") return;
      const tex = el.textContent || "";
      if (tex.length > MAX_KATEX_TEX_LEN) {
        el.dataset.katexDone = "1";
        return;
      }
      const displayMode = el.getAttribute("data-math-style") === "display";
      try {
        window.katex.render(tex, el, {
          displayMode,
          throwOnError: false,
          trust: false,
          strict: "ignore",
          maxSize: 20,
          maxExpand: 1000,
        });
        el.dataset.katexDone = "1";
      } catch (_) {}
    };

    if (pending.length <= 50) {
      for (let i = 0; i < pending.length; i++) renderOne(pending[i]);
      return;
    }

    const gen = ++mathRenderGen;
    let idx = 0;
    const step = () => {
      if (gen !== mathRenderGen) return;
      const start = performance.now();
      while (idx < pending.length) {
        renderOne(pending[idx++]);
        if (idx % 12 === 0 && performance.now() - start > 12) break;
      }
      if (idx < pending.length) {
        requestAnimationFrame(step);
      }
    };
    step();
  }

  function bytesToBase64Chunked(bytes) {
    const CHUNK = 8192;
    const parts = [];
    for (let i = 0; i < bytes.length; i += CHUNK) {
      const sub = bytes.subarray(i, i + CHUNK);
      parts.push(String.fromCharCode.apply(null, sub));
    }
    return btoa(parts.join(""));
  }

  function serializeMermaidSvg(svgEl) {
    if (!svgEl) return "";
    const clone = sanitizeMermaidSvg(svgEl.cloneNode(true));
    clone.removeAttribute("aria-hidden");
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
    // Clamp proportionally by both axis length (8192 px) and total pixel area (16 MP)
    // so large square diagrams never allocate ~268 MB transient RGBA bitmaps.
    const maxPixels = 16 * 1024 * 1024;
    const pixelScale = Math.sqrt(maxPixels / (width * height));
    const scale = Math.min(2, 8192 / width, 8192 / height, pixelScale);
    const outW = Math.max(1, Math.round(width * scale));
    const outH = Math.max(1, Math.round(height * scale));
    const bytes = new TextEncoder().encode(svgText);
    const svgDataUrl = `data:image/svg+xml;base64,${bytesToBase64Chunked(bytes)}`;
    const img = new Image();
    img.onload = () => {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = outW;
        canvas.height = outH;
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

  function mermaidAccessibleLabel(svg, idx) {
    if (!svg) return `Mermaid diagram ${idx + 1}`;
    const titleText = svg.querySelector("title")?.textContent?.trim() || "";
    const descText = svg.querySelector("desc")?.textContent?.trim() || "";
    if (titleText && descText) {
      return `Mermaid diagram: ${titleText} — ${descText}`;
    }
    if (titleText) return `Mermaid diagram: ${titleText}`;
    if (descText) return `Mermaid diagram: ${descText}`;
    return `Mermaid diagram ${idx + 1}`;
  }

  function decorateMermaidBlock(el, svg, idx) {
    // Use `role="group"` (never `role="button"`) on the diagram stage so screen readers can
    // traverse the Shadow DOM SVG `<title>`, `<desc>`, and node/edge labels; expose zoom as
    // a sibling button inside `.mermaid-actions`.
    el.removeAttribute("tabindex");
    el.removeAttribute("role");
    el.removeAttribute("aria-label");
    const stage = el.querySelector(".mermaid-stage");
    if (stage) {
      stage.removeAttribute("tabindex");
      stage.setAttribute("role", "group");
      stage.setAttribute("aria-label", mermaidAccessibleLabel(svg, idx));
    }
    const baseName = exportBaseName(`diagram-${idx + 1}`);
    const actions = document.createElement("div");
    actions.className = "mermaid-actions";
    const btnZoom = document.createElement("button");
    btnZoom.type = "button";
    btnZoom.className = "mermaid-action-btn";
    btnZoom.textContent = "Zoom";
    btnZoom.title = "Open zoomed diagram viewer";
    btnZoom.setAttribute("aria-label", `Zoom Mermaid diagram ${idx + 1}`);
    btnZoom.addEventListener("click", (e) => {
      e.stopPropagation();
      openLightboxFromMermaid(el);
    });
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
    actions.appendChild(btnZoom);
    actions.appendChild(btnSvg);
    actions.appendChild(btnPng);
    el.appendChild(actions);
  }

  const MERMAID_SECURE_KEYS = [
    "secure",
    "securityLevel",
    "startOnLoad",
    "maxTextSize",
    "suppressErrorRendering",
    "maxEdges",
    "themeCSS",
    "fontFamily",
    "altFontFamily",
    "themeVariables",
    "htmlLabels",
    "flowchart",
    "class",
    "state",
    "sequence",
    "er",
    "gantt",
    "journey",
    "timeline",
    "mindmap",
    "gitGraph",
    "c4",
    "pie",
    "quadrantChart",
    "requirement",
    "sankey",
    "xychart",
    "block",
    "packet",
    "kanban",
    "architecture",
    "radar",
  ];

  function getMermaidSvg(pre) {
    if (!pre) return null;
    const stage = pre.querySelector(".mermaid-stage");
    if (stage && stage.shadowRoot) {
      return stage.shadowRoot.querySelector("svg");
    }
    return pre.querySelector("svg");
  }

  function stripCssCommentsLinear(css) {
    let out = "";
    let i = 0;
    while (i < css.length) {
      const start = css.indexOf("/*", i);
      if (start === -1) {
        out += css.slice(i);
        break;
      }
      out += css.slice(i, start);
      const end = css.indexOf("*/", start + 2);
      if (end === -1) break;
      i = end + 2;
    }
    return out;
  }

  function sanitizeMermaidCss(cssText) {
    let css = String(cssText || "");
    for (let pass = 0; pass < 4; pass++) {
      let next = stripCssCommentsLinear(css);
      // Strip CSS backslash escapes (`\75 rl`, `\40 import`) so obfuscated tokens cannot bypass checks.
      if (next.includes("\\")) {
        next = next.replace(/\\[0-9a-fA-F]{1,6}\s?|\\./g, "");
      }
      next = next.replace(/@import\b[^;]*(;|$)/gi, "");
      next = next.replace(/\b(?:image-set|image|src)\([^)]*(?:\)|$)/gi, "none");
      next = next.replace(/url\(([^)]*)(?:\)|$)/gi, (match, inner) => {
        const cleaned = String(inner || "")
          .trim()
          .replace(/^['"]|['"]$/g, "")
          .trim();
        return /^#[A-Za-z0-9_-]+$/.test(cleaned) ? match : "none";
      });
      if (next === css) break;
      css = next;
    }
    return css;
  }

  const MERMAID_URL_REF_ATTRS = new Set([
    "fill",
    "stroke",
    "filter",
    "clip-path",
    "mask",
    "marker",
    "marker-start",
    "marker-mid",
    "marker-end",
    "cursor",
  ]);

  function sanitizeMermaidSvg(svg) {
    if (!svg) return svg;
    svg
      .querySelectorAll(
        "foreignObject, script, iframe, object, embed, image, animate, animateTransform, animateMotion, set",
      )
      .forEach((n) => {
        n.remove();
      });
    svg.querySelectorAll("style").forEach((styleEl) => {
      styleEl.textContent = sanitizeMermaidCss(styleEl.textContent || "");
    });
    const allNodes = [svg, ...Array.from(svg.querySelectorAll("*"))];
    allNodes.forEach((node) => {
      const attrs = Array.from(node.attributes || []);
      for (const attr of attrs) {
        const name = attr.name.toLowerCase();
        if (name.startsWith("on")) {
          node.removeAttribute(attr.name);
        } else if (name === "href" || name === "xlink:href") {
          const val = (attr.value || "").trim();
          if (!/^#[A-Za-z0-9_-]+$/.test(val)) {
            node.removeAttribute(attr.name);
          }
        } else if (name === "style" || MERMAID_URL_REF_ATTRS.has(name)) {
          const rawVal = attr.value || "";
          const cleanVal = sanitizeMermaidCss(rawVal);
          if (cleanVal !== rawVal) {
            if (cleanVal.trim()) node.setAttribute(attr.name, cleanVal);
            else node.removeAttribute(attr.name);
          }
        }
      }
      if (node.localName === "use") {
        const href = node.getAttribute("href") || node.getAttribute("xlink:href") || "";
        if (!/^#[A-Za-z0-9_-]+$/.test(href.trim())) {
          node.remove();
        }
      }
    });
    return svg;
  }

  function parseDetachedSvg(svgMarkup) {
    try {
      const doc = new DOMParser().parseFromString(String(svgMarkup || ""), "image/svg+xml");
      if (!doc.querySelector("parsererror")) {
        const root = doc.documentElement;
        if (root && root.localName === "svg") {
          return document.importNode(root, true);
        }
      }
    } catch (_) {}
    // Fail closed on XML parser errors — never fall back to HTML5 `<template>.innerHTML`.
    return null;
  }

  function mountMermaidSvg(el, svg) {
    el.textContent = "";
    const stage = document.createElement("div");
    stage.className = "mermaid-stage";
    if (typeof stage.attachShadow === "function") {
      const shadow = stage.attachShadow({ mode: "open" });
      const baseStyle = document.createElement("style");
      baseStyle.textContent = ":host{display:block}svg{max-width:100%;height:auto;cursor:zoom-in;}";
      shadow.appendChild(baseStyle);
      shadow.appendChild(svg);
    } else {
      stage.appendChild(svg);
    }
    el.appendChild(stage);
  }

  let mermaidRenderIdSeq = 0;

  function renderMermaid(themeOverride) {
    if (!window.mermaid) return Promise.resolve();
    const root = document.getElementById("doc-content");
    if (!root) return Promise.resolve();
    const blocks = Array.from(root.querySelectorAll("pre.mermaid"));
    if (blocks.length === 0) return Promise.resolve();

    const theme = themeOverride || (effectiveTheme() === "dark" ? "dark" : "default");
    const uncached = [];

    blocks.forEach((el, idx) => {
      el.dataset.mermaidIndex = String(idx + 1);
      const src = el.dataset.mermaidSource || el.textContent || "";
      el.dataset.mermaidSource = src;
      const cacheKey = `${theme}\0${src}`;
      if (el.dataset.mermaidRenderedKey === cacheKey && getMermaidSvg(el)) {
        return;
      }
      const cachedSvg = mermaidSvgCache.get(cacheKey);
      if (cachedSvg) {
        const cloned = cachedSvg.cloneNode(true);
        mountMermaidSvg(el, cloned);
        el.setAttribute("data-processed", "true");
        el.dataset.mermaidRenderedKey = cacheKey;
        decorateMermaidBlock(el, cloned, idx);
      } else {
        el.removeAttribute("data-processed");
        el.removeAttribute("data-mermaid-rendered-key");
        el.textContent = src;
        uncached.push({ el, idx, src, cacheKey });
      }
    });

    if (uncached.length === 0) {
      return Promise.resolve();
    }

    window.mermaid.initialize({
      startOnLoad: false,
      theme,
      securityLevel: "strict",
      suppressErrorRendering: true,
      secure: MERMAID_SECURE_KEYS,
      themeCSS: "",
      htmlLabels: false,
    });

    // Note (Mermaid 11.17.2): `mermaid.render()` temporarily attaches a scratch container
    // (`#d${renderId}`) to the light DOM (`document.body`) for layout measurement before
    // returning SVG markup (orphans are removed in `catch`). Today this is mitigated by
    // `securityLevel: "strict"`, `secure: MERMAID_SECURE_KEYS`, `htmlLabels: false`,
    // nonce-locked `script-src`, `connect-src 'none'`, `frame-src 'none'`, and Strict Offline
    // Mode, followed by fail-closed `parseDetachedSvg` + `sanitizeMermaidSvg` + Shadow DOM mount.
    // TODO(mermaid-v13): Migrate Mermaid rendering into a dedicated offline Web Worker once
    // Mermaid v13's DOM-free core matures into a single-file bundle, removing the transient
    // light-DOM mount without weakening `frame-src 'none'`.
    return (async () => {
      for (const { el, idx, src, cacheKey } of uncached) {
        if (!el.isConnected) continue;
        const renderId = `cm-mmd-${++mermaidRenderIdSeq}`;
        try {
          const out = await window.mermaid.render(renderId, src);
          if (!el.isConnected || !out || typeof out.svg !== "string") continue;
          const parsedSvg = parseDetachedSvg(out.svg);
          if (!parsedSvg) continue;
          const svg = sanitizeMermaidSvg(parsedSvg);
          if (mermaidSvgCache.size >= 64) {
            const oldestKey = mermaidSvgCache.keys().next().value;
            if (oldestKey !== undefined) mermaidSvgCache.delete(oldestKey);
          }
          mermaidSvgCache.set(cacheKey, svg.cloneNode(true));
          mountMermaidSvg(el, svg);
          el.setAttribute("data-processed", "true");
          el.dataset.mermaidRenderedKey = cacheKey;
          decorateMermaidBlock(el, svg, idx);
        } catch (_) {
          // Leave invalid diagram as plain source text without affecting sibling diagrams.
          const orphan =
            document.getElementById(`d${renderId}`) || document.getElementById(renderId);
          if (orphan && !el.contains(orphan)) orphan.remove();
        }
      }
    })();
  }

  let sourceRenderToken = 0;

  function renderSourceView() {
    const view = document.getElementById("source-view");
    if (!view) return;
    const token = ++sourceRenderToken;
    const raw = state.raw_markdown || "";
    const lines = raw.split(/\r?\n/);
    const wrap = state.config.source_wrap !== false;

    const INITIAL_ROWS = 1500;
    const CHUNK_ROWS = 2000;
    const buildRows = (start, end) => {
      const parts = [];
      for (let i = start; i < end; i++) {
        parts.push(
          `<tr><td class="src-ln" aria-hidden="true">${i + 1}</td><td class="src-txt">${escapeHtml(lines[i]) || " "}</td></tr>`,
        );
      }
      return parts.join("");
    };

    const firstEnd = Math.min(lines.length, INITIAL_ROWS);
    const srcLinesLabel = tStr(
      "caelmark.count.lines",
      { count: lines.length },
      `${lines.length} lines`,
    );
    const srcHeaderText = tStr(
      "caelmark.source.header",
      { name: state.file_name, lines: srcLinesLabel },
      `${state.file_name} — ${srcLinesLabel}`,
    );
    view.innerHTML = `
      <div class="source-header">
        <span>${escapeHtml(srcHeaderText)}</span>
        <div class="source-actions">
          <button class="tb-btn ${wrap ? "active" : ""}" id="src-wrap-btn" type="button" aria-pressed="${wrap ? "true" : "false"}">${escapeHtml(tStr("caelmark.source.word_wrap", null, "Word Wrap"))}</button>
          <button class="tb-btn" id="src-copy-btn" type="button">${escapeHtml(tStr("caelmark.source.copy_raw", null, "Copy Raw Markdown"))}</button>
        </div>
      </div>
      <table class="source-table ${wrap ? "" : "nowrap"}" id="source-table" dir="ltr">
        <tbody>${buildRows(0, firstEnd)}</tbody>
      </table>
    `;

    if (firstEnd < lines.length) {
      const tbody = view.querySelector("#source-table tbody");
      let cursor = firstEnd;
      const appendNext = () => {
        if (token !== sourceRenderToken || !sourceMode || !tbody || !tbody.isConnected) return;
        const nextEnd = Math.min(lines.length, cursor + CHUNK_ROWS);
        const tpl = document.createElement("template");
        tpl.innerHTML = `<table><tbody>${buildRows(cursor, nextEnd)}</tbody></table>`;
        const rows = tpl.content.querySelector("tbody");
        if (rows) {
          const frag = document.createDocumentFragment();
          while (rows.firstChild) frag.appendChild(rows.firstChild);
          tbody.appendChild(frag);
        }
        cursor = nextEnd;
        if (cursor < lines.length) {
          requestAnimationFrame(appendNext);
        }
      };
      requestAnimationFrame(appendNext);
    }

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
      announce(
        nextWrap
          ? tStr("caelmark.announce.source_wrap_enabled", null, "Source word wrap enabled")
          : tStr("caelmark.announce.source_wrap_disabled", null, "Source word wrap disabled"),
      );
    });
    view.querySelector("#src-copy-btn")?.addEventListener("click", (e) => {
      copyText(
        raw,
        e.currentTarget,
        tStr("caelmark.toast.copied_raw_md", null, "Raw Markdown copied to clipboard"),
      );
    });
  }

  function toggleSourceView(force) {
    if (state.is_empty) return;
    const next = typeof force === "boolean" ? force : !sourceMode;
    if (next && !rawMarkdownLoaded) {
      ensureRawMarkdown(() => toggleSourceView(true));
      return;
    }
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
      if (findRehighlightTimer) clearTimeout(findRehighlightTimer);
      findRehighlightTimer = setTimeout(() => {
        findRehighlightTimer = 0;
        const bar = document.getElementById("find-bar");
        if (bar && !bar.classList.contains("hidden")) {
          runFind(document.getElementById("find-input")?.value || "");
        }
      }, 250);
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
    const touchedParents = new Set();
    findMatches.forEach((mark) => {
      const parent = mark.parentNode;
      if (!parent) return;
      parent.replaceChild(document.createTextNode(mark.textContent || ""), mark);
      touchedParents.add(parent);
    });
    touchedParents.forEach((parent) => {
      parent.normalize();
    });
    findMatches = [];
    findIndex = -1;
    findMatchesCapped = false;
    updateFindCount();
  }

  function updateFindCount() {
    const countEl = document.getElementById("find-count");
    if (!countEl) return;
    if (findMatches.length === 0) {
      const q = document.getElementById("find-input")?.value.trim() || "";
      countEl.textContent = q ? "No matches" : "0 / 0";
    } else {
      const suffix = findMatchesCapped ? "+" : "";
      countEl.textContent = `${findIndex + 1} / ${findMatches.length}${suffix}`;
    }
  }

  function runFind(query) {
    const MAX_FIND_MATCHES = 5000;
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

    for (let nIdx = 0; nIdx < textNodes.length; nIdx++) {
      if (findMatches.length >= MAX_FIND_MATCHES) {
        findMatchesCapped = true;
        break;
      }
      const node = textNodes[nIdx];
      const text = node.nodeValue;
      const lower = text.toLowerCase();
      let pos = 0;
      let idx = lower.indexOf(qLower, pos);
      if (idx === -1) continue;

      const frag = document.createDocumentFragment();
      while (idx !== -1) {
        if (findMatches.length >= MAX_FIND_MATCHES) {
          findMatchesCapped = true;
          break;
        }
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
    }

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
      const offset = mRect.top - paneRect.top - pane.clientHeight / 2 + mRect.height / 2;
      pane.scrollTop = Math.max(0, pane.scrollTop + offset);
    }
    updateFindCount();
  }

  function initFindBar() {
    const bar = document.getElementById("find-bar");
    if (!bar) return;
    const findPh = tStr("caelmark.find.placeholder", null, "Find in page…");
    const findAria = tStr("caelmark.a11y.find_in_page", null, "Find in page");
    const prevAria = tStr("caelmark.a11y.previous_match", null, "Previous match");
    const nextAria = tStr("caelmark.a11y.next_match", null, "Next match");
    const closeAria = tStr("caelmark.a11y.close_find_bar", null, "Close find bar");
    bar.innerHTML = `
      <input id="find-input" type="search" placeholder="${escapeHtml(findPh)}" aria-label="${escapeHtml(findAria)}">
      <span id="find-count" role="status" aria-live="polite" aria-atomic="true">0 / 0</span>
      <button class="tb-btn" id="find-prev" type="button" title="${escapeHtml(tStr("caelmark.find.prev_title", null, "Previous (Shift+Enter)"))}" aria-label="${escapeHtml(prevAria)}">↑</button>
      <button class="tb-btn" id="find-next" type="button" title="${escapeHtml(tStr("caelmark.find.next_title", null, "Next (Enter)"))}" aria-label="${escapeHtml(nextAria)}">↓</button>
      <button class="tb-btn" id="find-close" type="button" title="${escapeHtml(tStr("caelmark.find.close_title", null, "Close (Esc)"))}" aria-label="${escapeHtml(closeAria)}">✕</button>
    `;

    const input = bar.querySelector("#find-input");
    input.addEventListener("input", () => {
      if (findInputTimer) {
        clearTimeout(findInputTimer);
        findInputTimer = 0;
      }
      if (!input.value.trim()) {
        runFind("");
      } else {
        findInputTimer = setTimeout(() => {
          findInputTimer = 0;
          runFind(input.value);
        }, 100);
      }
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        if (findInputTimer) {
          clearTimeout(findInputTimer);
          findInputTimer = 0;
          runFind(input.value);
        } else {
          jumpToMatch(findIndex + (e.shiftKey ? -1 : 1));
        }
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
               <span class="menu-section-title">${escapeHtml(tStr("caelmark.empty.recent_files", null, "Recent Files"))}</span>
               <button class="link-btn" id="empty-clear-recent" type="button">${escapeHtml(tStr("caelmark.empty.clear", null, "Clear"))}</button>
             </div>
             ${recents
               .map((p) => {
                 const name = p.split(/[\\/]/).pop() || p;
                 return `<button class="recent-item" type="button" data-path="${escapeHtml(p)}">
                   <span class="recent-name">${escapeHtml(name)}</span>
                   <span class="recent-path cael-ltr-isolate" dir="ltr">${escapeHtml(p)}</span>
                 </button>`;
               })
               .join("")}
           </div>`
        : "";

    const assocStatusText = state.is_associated
      ? tStr("caelmark.empty.registered", null, "Registered")
      : tStr("caelmark.empty.not_registered", null, "Not registered");
    const assocBtnText = state.is_associated
      ? tStr("caelmark.empty.unregister", null, "Unregister")
      : tStr("caelmark.empty.register", null, "Register");
    el.innerHTML = `
      <div class="empty-card">
        <h1>CaelMark</h1>
        <p class="empty-subtitle">${escapeHtml(tStr("caelmark.empty.subtitle", null, "Drop a Markdown file (.md, .markdown, .mdown, .mkd) here to read or edit."))}</p>
        <div class="empty-actions">
          <button class="primary-btn" id="empty-open-btn" type="button">${escapeHtml(tStr("caelmark.empty.open_file", null, "Open File…"))}</button>
          <button class="secondary-btn" id="empty-new-btn" type="button">${escapeHtml(tStr("caelmark.empty.new_document", null, "New Document"))}</button>
        </div>
        ${recentsHtml}
        <div class="assoc-box">
          <span>${escapeHtml(tStr("caelmark.empty.default_app_label", null, "Default .md app:"))} <strong>${escapeHtml(assocStatusText)}</strong></span>
          <div>
            <button class="secondary-btn" id="empty-assoc-btn" type="button">${escapeHtml(assocBtnText)}</button>
            ${isWindows ? `<button class="secondary-btn" id="empty-default-apps" type="button">${escapeHtml(tStr("caelmark.empty.windows_defaults", null, "Windows Defaults…"))}</button>` : ""}
          </div>
        </div>
      </div>
    `;

    el.querySelector("#empty-open-btn")?.addEventListener("click", () =>
      postIpc("open_file_dialog"),
    );
    el.querySelector("#empty-new-btn")?.addEventListener("click", () => openNewUntitledDocument());
    el.querySelector("#empty-clear-recent")?.addEventListener("click", () =>
      postIpc("clear_recent_files"),
    );
    el.querySelectorAll(".recent-item").forEach((btn) => {
      btn.addEventListener("click", () => {
        const p = btn.getAttribute("data-path");
        if (p) postIpc("open_path", { path: p });
      });
    });
    el.querySelector("#empty-assoc-btn")?.addEventListener("click", () =>
      postIpc("toggle_association"),
    );
    el.querySelector("#empty-default-apps")?.addEventListener("click", () =>
      postIpc("open_default_apps"),
    );
  }

  function previewBadgeText(kind) {
    switch (kind) {
      case "anchor":
        return tStr("caelmark.preview.badge_anchor", null, "Section");
      case "external":
        return tStr("caelmark.preview.badge_external", null, "External");
      case "markdown":
        return tStr("caelmark.preview.badge_markdown", null, "Markdown");
      case "missing":
        return tStr("caelmark.preview.badge_missing", null, "Missing");
      case "explorer":
        return isWindows
          ? tStr("caelmark.preview.badge_explorer", null, "Explorer")
          : tStr("caelmark.preview.badge_reveal", null, "Reveal");
      case "folder":
        return tStr("caelmark.preview.badge_folder", null, "Folder");
      case "blocked":
        return tStr("caelmark.preview.badge_blocked", null, "Blocked");
      default:
        return "";
    }
  }

  function showLinkPreview(anchorEl, kind, label) {
    const pill = document.getElementById("link-preview");
    if (!pill) return;
    const badgeText = previewBadgeText(kind);
    const badgeHtml = badgeText
      ? `<span class="lp-badge lp-badge-${escapeHtml(kind)}">${escapeHtml(badgeText)}</span>`
      : "";
    pill.innerHTML = `${badgeHtml}<span class="lp-text cael-ltr-isolate" dir="ltr">${escapeHtml(label)}</span>`;
    pill.classList.remove("hidden");

    if (anchorEl && typeof anchorEl.getBoundingClientRect === "function") {
      const rect = anchorEl.getBoundingClientRect();
      const nearStartEdge = isRtl()
        ? rect.right > window.innerWidth * 0.35
        : rect.left < window.innerWidth * 0.65;
      const shouldFlip = rect.bottom > window.innerHeight - 44 && nearStartEdge;
      pill.classList.toggle("flip-right", shouldFlip);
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
      const toA =
        e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest("a[href]") : null;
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
      const toA =
        e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest("a[href]") : null;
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
        { passive: true },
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

      const imgBtn = e.target.closest("button.img-zoom-btn");
      if (imgBtn) {
        const innerImg = imgBtn.querySelector("img");
        if (innerImg) openLightboxFromImage(innerImg);
        return;
      }

      const img = e.target.closest("img");
      const isDecorative = img && img.hasAttribute("alt") && img.getAttribute("alt") === "";
      if (img && !isDecorative && !img.closest("a[href]")) {
        openLightboxFromImage(img);
        return;
      }

      if (e.target.closest("button")) return;

      const mermaidPre = e.target.closest("pre.mermaid");
      if (mermaidPre && getMermaidSvg(mermaidPre)) {
        openLightboxFromMermaid(mermaidPre);
      }
    });

    if (!copyListenerWired) {
      copyListenerWired = true;
      document.addEventListener("copy", (e) => {
        const active = document.activeElement;
        if (
          active &&
          (active.id === "editor-textarea" ||
            active.tagName === "INPUT" ||
            active.tagName === "TEXTAREA" ||
            active.closest(
              '#source-view, [aria-modal="true"]:not(.hidden), #lightbox:not(.hidden)',
            ))
        ) {
          return;
        }
        const docContent = document.getElementById("doc-content");
        if (!docContent || sourceMode) return;
        const sel = window.getSelection ? window.getSelection() : null;
        if (!sel || sel.rangeCount === 0 || sel.isCollapsed) return;
        const range = sel.getRangeAt(0);
        const touchesDoc =
          docContent.contains(range.commonAncestorContainer) ||
          (typeof range.intersectsNode === "function" && range.intersectsNode(docContent));
        if (!touchesDoc) return;
        const built = buildCleanHtmlContainer(true);
        if (!built) return;
        const { container, strippedChrome, crossedOutside } = built;
        const info = inspectAndCleanFragment(container, false);
        if (!info.html) return;
        const hasDisallowedUrls = info.blockedRemoteCount > 0 || info.localMdfileCount > 0;
        // Preserve native browser rich-text copy (including enclosing inline/block formatting)
        // whenever the selection is cleanly inside `#doc-content` with no disallowed URLs or chrome.
        if (!hasDisallowedUrls && !strippedChrome && !crossedOutside) {
          return;
        }
        e.preventDefault();
        const plainText = crossedOutside ? info.plain : sel.toString() || info.plain;
        if (hasDisallowedUrls) {
          openCopyNoticeModal("rich_text", { ...info, plain: plainText }, container);
          return;
        }
        if (e.clipboardData) {
          e.clipboardData.setData("text/html", info.html);
          e.clipboardData.setData("text/plain", plainText);
        }
      });
    }

    content.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      const target = e.target;
      if (!target || target.closest("a[href], button")) return;
      if (target.matches && target.matches("img.zoomable")) {
        e.preventDefault();
        openLightboxFromImage(target);
      } else if (target.matches && target.matches(".mermaid-stage")) {
        const pre = target.closest("pre.mermaid");
        if (pre && getMermaidSvg(pre)) {
          e.preventDefault();
          openLightboxFromMermaid(pre);
        }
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

  function wrapResponsiveTables(scopeNodes = null) {
    queryElementsInScope("table", scopeNodes).forEach((tbl) => {
      if (tbl.parentElement?.classList.contains("table-wrap")) return;
      const wrap = document.createElement("div");
      wrap.className = "table-wrap";
      wrap.setAttribute("tabindex", "0");
      wrap.setAttribute("role", "region");
      wrap.setAttribute("aria-label", "Scrollable table");
      const prevSig = rawBlockSigMap.get(tbl);
      if (prevSig !== undefined) {
        rawBlockSigMap.set(wrap, prevSig);
      }
      tbl.parentNode?.insertBefore(wrap, tbl);
      wrap.appendChild(tbl);
    });
  }

  function markZoomableMedia(scopeNodes = null) {
    queryElementsInScope("img", scopeNodes).forEach((img) => {
      const inLink = !!img.closest("a[href]");
      const isDecorative = img.hasAttribute("alt") && img.getAttribute("alt") === "";
      const zoomable = !inLink && !isDecorative;
      img.classList.toggle("zoomable", zoomable);
      if (zoomable) {
        if (!img.parentElement?.classList.contains("img-zoom-btn")) {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.className = "img-zoom-btn";
          btn.setAttribute("aria-label", img.alt ? `Zoom image: ${img.alt}` : "Zoom image");
          img.parentNode?.insertBefore(btn, img);
          btn.appendChild(img);
        }
      } else if (img.parentElement?.classList.contains("img-zoom-btn")) {
        const btn = img.parentElement;
        btn.parentNode?.insertBefore(img, btn);
        btn.remove();
      }
      img.removeAttribute("tabindex");
      img.removeAttribute("role");
      img.removeAttribute("aria-label");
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

  // Slide Deck Mode (splits rendered document on top-level <hr>, Shift+F5)
  let slideDeckSlides = [];
  let slideDeckNotes = [];
  let slideDeckIndex = 0;
  let slideDeckGrid = false;
  let slideDeckShowNotes = false;

  function cloneSlideNodeWithMermaid(srcNode) {
    const clone = srcNode.cloneNode(true);
    const srcCards =
      srcNode.nodeType === 1
        ? Array.from(
            srcNode.matches?.(".mermaid-card")
              ? [srcNode]
              : srcNode.querySelectorAll(".mermaid-card"),
          )
        : [];
    const cloneCards =
      clone.nodeType === 1
        ? Array.from(
            clone.matches?.(".mermaid-card") ? [clone] : clone.querySelectorAll(".mermaid-card"),
          )
        : [];
    for (let i = 0; i < srcCards.length; i++) {
      const sHost = srcCards[i]?.querySelector(".mermaid-stage");
      const cHost = cloneCards[i]?.querySelector(".mermaid-stage");
      if (sHost?.shadowRoot && cHost) {
        const sSvg = sHost.shadowRoot.querySelector("svg");
        if (sSvg) {
          cHost.innerHTML = "";
          const sr = cHost.attachShadow({ mode: "open" });
          sr.appendChild(sSvg.cloneNode(true));
        }
      }
    }
    return clone;
  }

  function buildSlidesFromDoc() {
    const docEl = document.getElementById("doc-content");
    if (!docEl) return [];
    const slides = [];
    let bucket = [];
    for (const child of Array.from(docEl.childNodes)) {
      if (child.nodeType === 1 && child.tagName === "HR") {
        if (bucket.some((n) => n.nodeType === 1 || (n.textContent || "").trim().length > 0)) {
          slides.push(bucket);
        }
        bucket = [];
        continue;
      }
      bucket.push(child);
    }
    if (bucket.some((n) => n.nodeType === 1 || (n.textContent || "").trim().length > 0)) {
      slides.push(bucket);
    }
    return slides;
  }

  function closeSlideDeck() {
    const deck = document.getElementById("slide-deck");
    if (!deck || deck.classList.contains("hidden")) return;
    slideDeckGrid = false;
    slideDeckShowNotes = false;
    deck.classList.add("hidden");
    deck.innerHTML = "";
    slideDeckSlides = [];
    deactivateModal(deck, true);
    announce("Exited slide deck");
  }

  function renderSlideDeck() {
    const deck = document.getElementById("slide-deck");
    if (!deck || slideDeckSlides.length === 0) return;
    const total = slideDeckSlides.length;
    slideDeckIndex = Math.max(0, Math.min(total - 1, slideDeckIndex));
    const noteText = (slideDeckNotes[slideDeckIndex] || "").trim();

    const exitDeckAria = tStr("caelmark.a11y.exit_slide_deck", null, "Exit slide deck");
    if (slideDeckGrid) {
      deck.innerHTML = `
        <div class="slide-chrome">
          <div class="slide-counter">${escapeHtml(tStr("caelmark.slides.overview", { count: fmtNum(total) }, `Slide Overview (${total})`))}</div>
          <div class="slide-controls">
            <button class="about-btn" id="slide-grid-close" type="button">${escapeHtml(tStr("caelmark.slides.back_to_slide", null, "Back to Slide (G)"))}</button>
            <button class="tb-btn" id="slide-exit-btn" type="button" aria-label="${escapeHtml(exitDeckAria)}">✕</button>
          </div>
        </div>
        <div class="slide-grid" id="slide-grid-list"></div>
      `;
      const gridEl = deck.querySelector("#slide-grid-list");
      slideDeckSlides.forEach((nodes, idx) => {
        const card = document.createElement("button");
        card.type = "button";
        card.className = `slide-thumb ${idx === slideDeckIndex ? "active" : ""}`;
        card.setAttribute(
          "aria-label",
          tStr(
            "caelmark.slides.go_to_slide",
            { index: fmtNum(idx + 1), total: fmtNum(total) },
            `Go to slide ${idx + 1} of ${total}`,
          ),
        );
        const num = document.createElement("span");
        num.className = "slide-thumb-num";
        num.textContent = String(idx + 1);
        const body = document.createElement("div");
        body.className = "slide-thumb-preview markdown-body";
        for (const n of nodes) body.appendChild(cloneSlideNodeWithMermaid(n));
        card.appendChild(num);
        card.appendChild(body);
        card.addEventListener("click", () => {
          slideDeckIndex = idx;
          slideDeckGrid = false;
          renderSlideDeck();
        });
        gridEl?.appendChild(card);
      });
      deck.querySelector("#slide-grid-close")?.addEventListener("click", () => {
        slideDeckGrid = false;
        renderSlideDeck();
      });
      deck.querySelector("#slide-exit-btn")?.addEventListener("click", () => closeSlideDeck());
      return;
    }

    const prevArrow = isRtl() ? "→" : "←";
    const nextArrow = isRtl() ? "←" : "→";
    deck.innerHTML = `
      <div class="slide-stage-wrap">
        <div class="slide-stage markdown-body" id="slide-stage"></div>
      </div>
      ${
        slideDeckShowNotes
          ? `<aside class="slide-notes-drawer" aria-label="${escapeHtml(tStr("caelmark.a11y.speaker_notes", null, "Speaker notes"))}">
              <div class="slide-notes-title">${escapeHtml(tStr("caelmark.slides.speaker_notes", null, "Speaker Notes"))}</div>
              <div class="slide-notes-body">${noteText ? escapeHtml(noteText).replace(/\n/g, "<br>") : `<em>${escapeHtml(tStr("caelmark.slides.no_notes", null, "No speaker notes for this slide."))}</em>`}</div>
            </aside>`
          : ""
      }
      <div class="slide-chrome slide-footer">
        <div class="slide-controls">
          <button class="about-btn" id="slide-prev-btn" type="button" ${slideDeckIndex === 0 ? "disabled" : ""} aria-label="${escapeHtml(tStr("caelmark.slides.prev_aria", null, "Previous slide"))}">${prevArrow} ${escapeHtml(tStr("caelmark.slides.prev", null, "Prev"))}</button>
          <span class="slide-counter" aria-live="polite" dir="ltr">${escapeHtml(fmtNum(slideDeckIndex + 1))} / ${escapeHtml(fmtNum(total))}</span>
          <button class="about-btn" id="slide-next-btn" type="button" ${slideDeckIndex >= total - 1 ? "disabled" : ""} aria-label="${escapeHtml(tStr("caelmark.slides.next_aria", null, "Next slide"))}">${escapeHtml(tStr("caelmark.slides.next", null, "Next"))} ${nextArrow}</button>
        </div>
        <div class="slide-controls">
          <button class="about-btn ${slideDeckShowNotes ? "active" : ""}" id="slide-notes-btn" type="button" aria-pressed="${slideDeckShowNotes ? "true" : "false"}">${escapeHtml(tStr("caelmark.slides.notes_btn", null, "Notes (N)"))}</button>
          <button class="about-btn" id="slide-grid-btn" type="button">${escapeHtml(tStr("caelmark.slides.grid_btn", null, "Grid (G)"))}</button>
          <button class="tb-btn" id="slide-exit-btn" type="button" title="Exit (Esc)" aria-label="${escapeHtml(exitDeckAria)}">✕</button>
        </div>
      </div>
    `;
    const stage = deck.querySelector("#slide-stage");
    if (stage) {
      for (const n of slideDeckSlides[slideDeckIndex]) {
        stage.appendChild(cloneSlideNodeWithMermaid(n));
      }
    }
    deck.querySelector("#slide-prev-btn")?.addEventListener("click", () => {
      if (slideDeckIndex > 0) {
        slideDeckIndex--;
        renderSlideDeck();
      }
    });
    deck.querySelector("#slide-next-btn")?.addEventListener("click", () => {
      if (slideDeckIndex < total - 1) {
        slideDeckIndex++;
        renderSlideDeck();
      }
    });
    deck.querySelector("#slide-notes-btn")?.addEventListener("click", () => {
      slideDeckShowNotes = !slideDeckShowNotes;
      renderSlideDeck();
    });
    deck.querySelector("#slide-grid-btn")?.addEventListener("click", () => {
      slideDeckGrid = true;
      renderSlideDeck();
    });
    deck.querySelector("#slide-exit-btn")?.addEventListener("click", () => closeSlideDeck());
    announce(
      tStr(
        "caelmark.slides.announce",
        { index: fmtNum(slideDeckIndex + 1), total: fmtNum(total) },
        `Slide ${slideDeckIndex + 1} of ${total}`,
      ),
    );
  }

  function openSlideDeck() {
    if (state.is_empty) return;
    const deck = document.getElementById("slide-deck");
    if (!deck) return;
    closePopover();
    closeContextMenu();
    hideLinkPreview();
    slideDeckSlides = buildSlidesFromDoc();
    if (slideDeckSlides.length === 0) {
      showToast(tStr("caelmark.slides.empty", null, "No slide content available."));
      return;
    }
    slideDeckIndex = 0;
    slideDeckGrid = false;
    slideDeckShowNotes = false;
    slideDeckNotes = [];
    postIpc("get_slide_notes");
    deck.classList.remove("hidden");
    renderSlideDeck();
    activateModal(deck, "#slide-exit-btn");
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
        <button class="tb-btn" id="lb-save-svg" type="button" title="${escapeHtml(tStr("caelmark.lightbox.save_svg_title", null, "Save diagram as SVG"))}">${escapeHtml(tStr("caelmark.lightbox.save_svg", null, "Save SVG…"))}</button>
        <button class="tb-btn" id="lb-save-png" type="button" title="${escapeHtml(tStr("caelmark.lightbox.save_png_title", null, "Save diagram as PNG"))}">${escapeHtml(tStr("caelmark.lightbox.save_png", null, "Save PNG…"))}</button>
      `;
    } else if (exportOpts && exportOpts.kind === "mdfile") {
      exportHtml = `
        <button class="tb-btn" id="lb-save-img" type="button" title="${escapeHtml(tStr("caelmark.lightbox.save_image_title", null, "Save image copy"))}">${escapeHtml(tStr("caelmark.lightbox.save_image", null, "Save Image…"))}</button>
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
      { passive: false },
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
    const svg = getMermaidSvg(pre);
    if (!svg) return;
    const clone = sanitizeMermaidSvg(svg.cloneNode(true));
    clone.removeAttribute("style");
    clone.removeAttribute("aria-hidden");
    const host = document.createElement("div");
    host.className = "mermaid-lb-host";
    if (typeof host.attachShadow === "function") {
      const shadow = host.attachShadow({ mode: "open" });
      const st = document.createElement("style");
      st.textContent =
        ":host{display:block;pointer-events:none;}svg{width:min(86vw,1100px);max-width:90vw;max-height:82vh;height:auto;background:var(--bg);padding:16px;border-radius:8px;box-sizing:border-box;pointer-events:none;}";
      shadow.appendChild(st);
      shadow.appendChild(clone);
    } else {
      host.appendChild(clone);
    }
    const idx = pre.dataset.mermaidIndex || "1";
    openLightboxWithNode("Mermaid Diagram", host, {
      kind: "mermaid",
      svg: clone,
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
      contextMenuReturnFocus =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;

      const selectedText = window.getSelection ? window.getSelection().toString() : "";
      const anchor = e.target.closest ? e.target.closest("a[href]") : null;
      const img = e.target.closest ? e.target.closest("img") : null;
      const mermaidPre = e.target.closest ? e.target.closest("pre.mermaid") : null;

      const items = [];
      if (selectedText) {
        items.push({
          label: tStr("caelmark.menu.copy", null, "Copy"),
          shortcut: "Ctrl+C",
          fn: () => copyText(selectedText),
        });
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
      } else if (mermaidPre && getMermaidSvg(mermaidPre)) {
        const svg = getMermaidSvg(mermaidPre);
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
          label: sourceMode
            ? tStr("caelmark.menu.view_rendered", null, "View Rendered")
            : tStr("caelmark.menu.view_source", null, "View Source"),
          shortcut: "Ctrl+U",
          fn: () => toggleSourceView(),
        });
        items.push({
          label: tStr("caelmark.menu.find_in_page", null, "Find in Page…"),
          shortcut: "Ctrl+F",
          fn: () => openFindBar(),
        });
        items.push({
          label: tStr("caelmark.toolbar.reload", null, "Reload"),
          shortcut: "Ctrl+R",
          fn: () => triggerManualReload(),
        });
        items.push({
          label: tStr("caelmark.menu.print_pdf", null, "Print / Save as PDF…"),
          shortcut: "Ctrl+P",
          fn: () => triggerPrint(),
        });
        if (state.file_path) {
          items.push({ divider: true });
          items.push({
            label: tStr("caelmark.menu.copy_html_source", null, "Copy as HTML"),
            fn: () => copyDocumentHtml(),
          });
          items.push({
            label: tStr("caelmark.menu.copy_file_path", null, "Copy File Path"),
            fn: () => copyText(state.file_path),
          });
          items.push({
            label: tStr(
              "caelmark.menu.reveal_in",
              { manager: fileManagerLabel },
              `Reveal in ${fileManagerLabel}`,
            ),
            fn: () => postIpc("reveal_current_file"),
          });
        }
      } else {
        items.push({
          label: tStr("caelmark.menu.new_document", null, "New Document"),
          shortcut: "Ctrl+N",
          fn: () => openNewUntitledDocument(),
        });
        items.push({
          label: tStr("caelmark.menu.open_file", null, "Open File…"),
          shortcut: "Ctrl+O",
          fn: () => postIpc("open_file_dialog"),
        });
      }

      menu.innerHTML = items
        .map((it, idx) =>
          it.divider
            ? '<div class="menu-divider" role="separator"></div>'
            : `<button class="menu-item" type="button" role="menuitem" data-cm-idx="${idx}"><span>${escapeHtml(it.label)}</span>${it.shortcut ? `<span class="menu-shortcut" aria-hidden="true">${escapeHtml(it.shortcut)}</span>` : ""}</button>`,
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
          closeContextMenu(true);
          items[idx]?.fn?.();
        });
      });

      menu.querySelector(".menu-item")?.focus();
    });

    window.addEventListener("blur", () => closeContextMenu());
  }

  let prefsTab = "";
  let activeAccentPrefsApi = null;

  function closePrefsModal() {
    const modal = document.getElementById("prefs-modal");
    if (!modal) return;
    const wasOpen = !modal.classList.contains("hidden");
    activeAccentPrefsApi = null;
    window.CaelUI?.clearAccentPreviewCss?.();
    modal.classList.add("hidden");
    modal.innerHTML = "";
    if (wasOpen) deactivateModal(modal);
  }

  function openPrefsModal(tab) {
    prefsTab = tab || "";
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
    for (const attr of [
      "data-prefs-tab",
      "data-theme-mode",
      "data-pref-width",
      "data-pref-margin",
      "data-pref-view-mode",
      "data-pref-tb-path",
      "data-pref-tab-eviction",
    ]) {
      const val = active.getAttribute(attr);
      if (val) return `[${attr}="${val}"]`;
    }
    return null;
  }

  function renderPrefsModal(isInitialOpen = false) {
    const modal = document.getElementById("prefs-modal");
    if (!modal) return;
    activeAccentPrefsApi = null;
    const restoreSelector = isInitialOpen ? null : capturePrefsFocusSelector(modal);
    const cfg = state.config;
    const print = cfg.print || {};

    const collator = makeCollator();
    const categories = [
      { id: "appearance", label: tStr("caelmark.prefs.appearance", null, "Appearance") },
      { id: "reading", label: tStr("caelmark.prefs.reading", null, "Reading & Fonts") },
      { id: "editor", label: tStr("caelmark.prefs.editor", null, "Editor") },
      { id: "behavior", label: tStr("caelmark.prefs.behavior", null, "Behavior") },
      { id: "performance", label: tStr("caelmark.prefs.performance", null, "Performance") },
      { id: "security", label: tStr("caelmark.prefs.security", null, "Security") },
      { id: "print", label: tStr("caelmark.prefs.print", null, "Print") },
      {
        id: "windows",
        label: isWindows
          ? tStr("caelmark.prefs.windows", null, "Windows")
          : tStr("caelmark.prefs.desktop", null, "Desktop"),
      },
      { id: "language", icon: "globe", label: tStr("common.prefs.language.tab", null, "Language") },
    ].sort((a, b) =>
      collator ? collator.compare(a.label, b.label) : a.label.localeCompare(b.label),
    );
    if (!categories.some((c) => c.id === prefsTab)) {
      prefsTab = categories[0]?.id || "appearance";
    }

    const navHtml = categories
      .map((c) => {
        const iconSvg =
          typeof c.icon === "string" && Object.hasOwn(ICONS, c.icon) ? ICONS[c.icon] : "";
        const iconHtml = iconSvg
          ? `<span class="prefs-nav-icon" aria-hidden="true">${iconSvg}</span>`
          : "";
        return `<button class="prefs-nav-btn ${prefsTab === c.id ? "active" : ""}" data-prefs-tab="${c.id}" type="button" ${prefsTab === c.id ? 'aria-current="page"' : ""}>${iconHtml}<span class="prefs-nav-label">${escapeHtml(c.label)}</span></button>`;
      })
      .join("");

    let panelHtml = "";
    if (prefsTab === "appearance") {
      const themesList = orderThemes(
        state.themes && state.themes.length > 0
          ? state.themes
          : [{ id: "default", name: "Default", is_user: false }],
      );
      const currentColorTheme = cfg.color_theme || "default";
      const themeOpts = themesList
        .map((t) => {
          const baseName = themeDisplayName(t);
          const label = t.is_user
            ? tStr("caelmark.prefs.theme_custom_suffix", { name: baseName }, `${baseName} (Custom)`)
            : baseName;
          return `<option value="${escapeHtml(t.id)}" ${currentColorTheme === t.id ? "selected" : ""}>${escapeHtml(label)}</option>`;
        })
        .join("");
      const themeWarnings = Array.isArray(state.theme_warnings) ? state.theme_warnings : [];
      const themeWarnItemsHtml = themeWarnings
        .filter((w) => w && typeof w === "object")
        .map((w) => {
          const sf =
            typeof w.file === "string"
              ? stripFontControlChars(w.file.replace(BIDI_CONTROL_FONT_RE, "")).slice(0, 128)
              : "";
          const sm =
            typeof w.message === "string"
              ? stripFontControlChars(w.message.replace(BIDI_CONTROL_FONT_RE, ""))
              : "";
          return `<li>${sf ? `<span class="cael-ltr-isolate">${escapeHtml(sf)}</span>: ` : ""}${escapeHtml(sm)}</li>`;
        })
        .join("");
      const themeWarnHtml =
        themeWarnItemsHtml.length > 0
          ? `<div class="prefs-notice warn" id="pref-themes-warnings" role="status"><strong>${escapeHtml(tStr("common.prefs.theme.warnings_title", null, "Theme warnings"))}</strong><ul>${themeWarnItemsHtml}</ul></div>`
          : `<div class="prefs-notice warn hidden" id="pref-themes-warnings" role="status"></div>`;

      panelHtml = `
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-theme-mode"><span>${escapeHtml(tStr("caelmark.prefs.theme_mode", null, "Theme Mode"))}</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-theme-mode">
            <button class="seg-btn ${(cfg.theme || "system") === "system" ? "active" : ""}" data-theme-mode="system" type="button" aria-pressed="${(cfg.theme || "system") === "system" ? "true" : "false"}">${escapeHtml(tStr("common.toolbar.theme_system", null, "System"))}</button>
            <button class="seg-btn ${cfg.theme === "light" ? "active" : ""}" data-theme-mode="light" type="button" aria-pressed="${cfg.theme === "light" ? "true" : "false"}">${escapeHtml(tStr("common.toolbar.theme_light", null, "Light"))}</button>
            <button class="seg-btn ${cfg.theme === "dark" ? "active" : ""}" data-theme-mode="dark" type="button" aria-pressed="${cfg.theme === "dark" ? "true" : "false"}">${escapeHtml(tStr("common.toolbar.theme_dark", null, "Dark"))}</button>
          </div>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-color-theme"><span>${escapeHtml(tStr("caelmark.prefs.color_theme", null, "Color Theme"))}</span></label>
          <select class="pop-select" id="pref-color-theme">${themeOpts}</select>
          <div class="prefs-desc">${escapeHtml(tStr("common.prefs.theme.description", null, "Drop 27-token .css themes into your themes folder to add or override color palettes."))}</div>
          <div class="prefs-actions-row">
            <button class="about-btn" id="btn-themes-open-folder" type="button">${escapeHtml(tStr("common.prefs.theme.open_folder", null, "Open Themes Folder"))}</button>
            <button class="about-btn" id="btn-themes-export" type="button">${escapeHtml(tStr("common.prefs.theme.export_current", null, "Export Current Theme…"))}</button>
            <button class="about-btn" id="btn-themes-reload" type="button">${escapeHtml(tStr("common.prefs.theme.reload", null, "Reload Themes"))}</button>
          </div>
          <div class="prefs-notice" id="pref-themes-status" role="status" aria-live="polite"></div>
          ${themeWarnHtml}
        </div>
        <div id="pref-accent-mount"></div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-boost-contrast" ${cfg.boost_ui_contrast ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.boost_contrast", null, "Boost UI Contrast (WCAG 2.1 AA)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.boost_contrast_desc", null, "Keeps your selected color theme while strengthening contrast for accessibility: active tabs, toolbar buttons, and outline items switch to crisp body text with a bold accent border; form borders sharpen to at least 3:1; and Find highlights and GitHub Alert colors meet WCAG AA (at least 4.5:1)."))}</div>
        </div>
        ${
          isWindows
            ? `<div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-match-titlebar" ${cfg.match_titlebar_color !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.match_titlebar", null, "Match titlebar color to active theme"))}</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-mica" ${cfg.mica_backdrop !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.mica_backdrop", null, "Windows 11 Mica titlebar backdrop"))}</span>
          </label>
        </div>`
            : ""
        }
      `;
    } else if (prefsTab === "reading") {
      const collator = makeFontCollator();
      const customList = sortedUniqueFonts(cachedUserFonts?.families, collator);
      const customKeys = new Set(customList.map((n) => n.toLowerCase()));
      const allSorted = sortedUniqueFonts(cachedFonts?.all, collator).filter(
        (n) => !customKeys.has(n.toLowerCase()),
      );
      const monoSorted = sortedUniqueFonts(cachedFonts?.monospace, collator).filter(
        (n) => !customKeys.has(n.toLowerCase()),
      );
      const monoKeys = new Set(monoSorted.map((n) => n.toLowerCase()));

      const buildSelectOptions = (kind, rawValue) => {
        const allowContent = kind === "content";
        const isMono = kind === "mono";
        const cur = normalizeFontPref(rawValue, allowContent);
        const curLower = cur.toLowerCase();
        const defaultLabel = isMono
          ? tStr("common.prefs.font.default_mono", null, "Default (Atkinson Hyperlegible Mono)")
          : tStr("common.prefs.font.default_ui", null, "Default (Atkinson Hyperlegible Next)");
        const opts = [
          `<option value="default" ${curLower === "default" ? "selected" : ""}>${escapeHtml(defaultLabel)}</option>`,
          `<option value="system" ${curLower === "system" ? "selected" : ""}>${escapeHtml(tStr("common.prefs.font.system_default", null, "System Default"))}</option>`,
        ];
        if (allowContent) {
          opts.push(
            `<option value="serif" ${curLower === "serif" ? "selected" : ""}>${escapeHtml(tStr("common.prefs.font.preset_serif", null, "Serif"))}</option>`,
            `<option value="monospace" ${curLower === "monospace" ? "selected" : ""}>${escapeHtml(tStr("common.prefs.font.preset_monospace", null, "Monospace"))}</option>`,
          );
        }
        const known = new Set(["default", "system"]);
        if (allowContent) {
          known.add("serif");
          known.add("monospace");
        }
        if (customList.length > 0) {
          const customLabel = escapeHtml(
            tStr("common.prefs.font.group_custom", null, "Custom Fonts"),
          );
          const cOpts = customList
            .map((f) => {
              known.add(f.toLowerCase());
              return `<option value="${escapeHtml(f)}" ${curLower === f.toLowerCase() ? "selected" : ""}>${escapeHtml(f)}</option>`;
            })
            .join("");
          opts.push(`<optgroup label="${customLabel}">${cOpts}</optgroup>`);
        }
        if (!cachedFonts) {
          opts.push(
            `<option value="__loading__" disabled>${escapeHtml(tStr("common.prefs.font.loading", null, "Loading installed fonts…"))}</option>`,
          );
        } else if (isMono) {
          if (monoSorted.length > 0) {
            const mLabel = escapeHtml(
              tStr("common.prefs.font.group_monospace", null, "Monospace Fonts"),
            );
            const mOpts = monoSorted
              .map((f) => {
                known.add(f.toLowerCase());
                return `<option value="${escapeHtml(f)}" ${curLower === f.toLowerCase() ? "selected" : ""}>${escapeHtml(f)}</option>`;
              })
              .join("");
            opts.push(`<optgroup label="${mLabel}">${mOpts}</optgroup>`);
          }
          const others = allSorted.filter((f) => !monoKeys.has(f.toLowerCase()));
          if (others.length > 0) {
            const oLabel = escapeHtml(
              tStr("common.prefs.font.group_other_installed", null, "Other Installed Fonts"),
            );
            const oOpts = others
              .map((f) => {
                known.add(f.toLowerCase());
                return `<option value="${escapeHtml(f)}" ${curLower === f.toLowerCase() ? "selected" : ""}>${escapeHtml(f)}</option>`;
              })
              .join("");
            opts.push(`<optgroup label="${oLabel}">${oOpts}</optgroup>`);
          }
        } else if (allSorted.length > 0) {
          const iLabel = escapeHtml(
            tStr("common.prefs.font.group_installed", null, "Installed Fonts"),
          );
          const iOpts = allSorted
            .map((f) => {
              known.add(f.toLowerCase());
              return `<option value="${escapeHtml(f)}" ${curLower === f.toLowerCase() ? "selected" : ""}>${escapeHtml(f)}</option>`;
            })
            .join("");
          opts.push(`<optgroup label="${iLabel}">${iOpts}</optgroup>`);
        }
        if (!known.has(curLower)) {
          opts.push(`<option value="${escapeHtml(cur)}" selected>${escapeHtml(cur)}</option>`);
        }
        return opts.join("");
      };

      const uiOpts = buildSelectOptions("ui", cfg.ui_font);
      const bodyOpts = buildSelectOptions("content", cfg.body_font);
      const codeOpts = buildSelectOptions("mono", cfg.code_font);
      const fontWarnings = Array.isArray(cachedUserFonts?.warnings) ? cachedUserFonts.warnings : [];
      const fontWarnHtml =
        fontWarnings.length > 0
          ? `<div class="prefs-notice warn" id="pref-fonts-warnings" role="status"><strong>${escapeHtml(tStr("common.prefs.font.warnings_title", null, "Font warnings"))}</strong><ul>${fontWarnings
              .filter((w) => w && typeof w === "object")
              .map((w) => {
                const sf =
                  typeof w.file === "string"
                    ? stripFontControlChars(w.file.replace(BIDI_CONTROL_FONT_RE, "")).slice(0, 128)
                    : "";
                const sm =
                  typeof w.message === "string"
                    ? stripFontControlChars(w.message.replace(BIDI_CONTROL_FONT_RE, ""))
                    : "";
                return `<li>${sf ? `<span class="cael-ltr-isolate">${escapeHtml(sf)}</span>: ` : ""}${escapeHtml(sm)}</li>`;
              })
              .join("")}</ul></div>`
          : "";

      const baseFontSize = safeInt(cfg.base_font_size, 16);
      const tocFontSize = safeInt(cfg.toc_font_size, 13);
      panelHtml = `
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-ui-font"><span>${escapeHtml(tStr("common.prefs.font.ui_label", null, "UI Font"))}</span></label>
          <select class="pop-select" id="pref-ui-font">${uiOpts}</select>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-body-font"><span>${escapeHtml(tStr("common.prefs.font.content_label", null, "Content / Reading Font"))}</span></label>
          <select class="pop-select" id="pref-body-font">${bodyOpts}</select>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-code-font"><span>${escapeHtml(tStr("common.prefs.font.mono_label", null, "Monospace Font"))}</span></label>
          <select class="pop-select" id="pref-code-font">${codeOpts}</select>
          <p class="prefs-desc">${escapeHtml(tStr("common.prefs.font.description", null, "Drop .woff2, .ttf, or .otf files into your fonts folder to use portable custom fonts."))}</p>
          <div class="prefs-actions-row">
            <button class="about-btn" id="btn-fonts-open-folder" type="button">${escapeHtml(tStr("common.prefs.font.open_folder", null, "Open Fonts Folder"))}</button>
            <button class="about-btn" id="btn-fonts-reload" type="button">${escapeHtml(tStr("common.prefs.font.reload", null, "Reload Fonts"))}</button>
          </div>
          ${fontWarnHtml}
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-base-fs"><span>${escapeHtml(tStr("caelmark.prefs.base_font_size", null, "Base Font Size"))}</span><span dir="ltr">${escapeHtml(fmtNum(baseFontSize))}px</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-base-fs">
            <button class="seg-btn" id="pref-fs-dec" type="button" aria-label="Decrease base font size">−</button>
            <button class="seg-btn" id="pref-fs-reset" type="button" aria-label="Reset base font size to 16px" dir="ltr">${escapeHtml(fmtNum(16))}px</button>
            <button class="seg-btn" id="pref-fs-inc" type="button" aria-label="Increase base font size">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-toc-fs"><span>${escapeHtml(tStr("caelmark.prefs.toc_font_size", null, "Outline / TOC Font Size"))}</span><span dir="ltr">${escapeHtml(fmtNum(tocFontSize))}px</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-toc-fs">
            <button class="seg-btn" id="pref-toc-fs-dec" type="button" aria-label="Decrease outline font size">−</button>
            <button class="seg-btn" id="pref-toc-fs-reset" type="button" aria-label="Reset outline font size to 13px" dir="ltr">${escapeHtml(fmtNum(13))}px</button>
            <button class="seg-btn" id="pref-toc-fs-inc" type="button" aria-label="Increase outline font size">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-reading-width"><span>${escapeHtml(tStr("caelmark.prefs.reading_width", null, "Reading Width"))}</span></div>
          <div class="seg-group" role="group" aria-labelledby="lbl-reading-width">
            <button class="seg-btn ${cfg.reading_width === "narrow" ? "active" : ""}" data-pref-width="narrow" type="button" aria-pressed="${cfg.reading_width === "narrow" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.width_narrow", null, "Narrow"))}</button>
            <button class="seg-btn ${cfg.reading_width === "standard" ? "active" : ""}" data-pref-width="standard" type="button" aria-pressed="${cfg.reading_width === "standard" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.width_standard", null, "Std"))}</button>
            <button class="seg-btn ${cfg.reading_width === "wide" ? "active" : ""}" data-pref-width="wide" type="button" aria-pressed="${cfg.reading_width === "wide" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.width_wide", null, "Wide"))}</button>
            <button class="seg-btn ${cfg.reading_width === "full" ? "active" : ""}" data-pref-width="full" type="button" aria-pressed="${cfg.reading_width === "full" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.width_full", null, "Full"))}</button>
          </div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-source-wrap" ${cfg.source_wrap !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.source_wrap", null, "Word wrap lines in Editor & View Source"))}</span>
          </label>
        </div>
      `;
    } else if (prefsTab === "editor") {
      panelHtml = `
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-default-view-mode"><span>${escapeHtml(tStr("caelmark.prefs.default_view_mode", null, "Default View Mode"))}</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-default-view-mode">
            <button class="seg-btn ${(cfg.view_mode || "read") === "read" ? "active" : ""}" data-pref-view-mode="read" type="button" aria-pressed="${(cfg.view_mode || "read") === "read" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_read", null, "Read"))}</button>
            <button class="seg-btn ${cfg.view_mode === "split" ? "active" : ""}" data-pref-view-mode="split" type="button" aria-pressed="${cfg.view_mode === "split" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_split", null, "Split"))}</button>
            <button class="seg-btn ${cfg.view_mode === "edit" ? "active" : ""}" data-pref-view-mode="edit" type="button" aria-pressed="${cfg.view_mode === "edit" ? "true" : "false"}">${escapeHtml(tStr("caelmark.toolbar.mode_edit", null, "Edit"))}</button>
          </div>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.default_view_mode_desc", null, "Choose whether newly opened Markdown files start in Read mode, Split editor + preview mode, or full-width Edit mode."))}</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-smart-html-paste" ${cfg.smart_html_paste !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.smart_html_paste", null, "Smart HTML Paste (convert rich clipboard HTML to GFM Markdown)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.smart_html_paste_desc", null, "Sanitizes pasted HTML (tables, headings, lists, links, emphasis, code) and converts it cleanly to GFM Markdown. Use Ctrl+Shift+V anytime to paste plain text."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-typewriter" ${cfg.typewriter_scroll ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.typewriter_scroll", null, "Typewriter scrolling in editor"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.typewriter_scroll_desc", null, "Gently keeps the active cursor line vertically centered while typing in Split or Edit mode."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-wikilinks" ${cfg.enable_wikilinks ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.wikilinks", null, "Enable [[Wiki-Links]] syntax"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.wikilinks_desc", null, "Resolves [[Note]] / [[Note|Label]] links to local Markdown files (standard Markdown Backlinks are always available under Outline)."))}</div>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-assets-folder"><span>${escapeHtml(tStr("caelmark.prefs.assets_folder", null, "Pasted Image Folder"))}</span></label>
          <input class="ws-filter-input cael-ltr-isolate" dir="ltr" id="pref-assets-folder" type="text" value="${escapeHtml(cfg.image_assets_folder || "assets")}" maxlength="48" spellcheck="false">
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.assets_folder_desc", null, "Single relative subfolder name next to the current Markdown file (letters, digits, -, _, .; no slashes)."))}</div>
          <div class="prefs-notice" id="pref-assets-feedback" role="status" aria-atomic="true"></div>
        </div>
      `;
    } else if (prefsTab === "behavior") {
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-open-tabs" ${cfg.open_in_tabs !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.open_in_tabs", null, "Open files in tabs (single-window mode)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.open_in_tabs_desc", { manager: fileManagerLabel }, `When enabled, opening a Markdown file from ${fileManagerLabel} opens it as a new tab in the running CaelMark window. Disable to launch a separate window per file.`))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-bg-tabs" ${cfg.open_middle_click_in_background !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.bg_tabs", null, "Open middle-clicked links in background tabs"))}</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-always-tabs" ${cfg.always_show_tab_bar ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.always_show_tabs", null, "Always show tab bar (even with one tab)"))}</span>
          </label>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-restore-session" ${cfg.restore_session !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.restore_session", null, "Restore previous tabs on startup"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.restore_session_desc", null, "Reopens your open tabs and active tab when launching CaelMark without a file argument. Disabling clears saved session tabs."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-remember-scroll" ${cfg.remember_scroll_position !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.remember_scroll", null, "Remember scroll position per file"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.remember_scroll_desc", null, "Saves your reading position for each Markdown file so reopening it resumes where you left off. Disabling clears saved positions."))}</div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-title-bar-path"><span>${escapeHtml(tStr("caelmark.prefs.title_bar_path", null, "Title Bar File Path"))}</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-title-bar-path">
            <button class="seg-btn ${cfg.title_bar_path === "hidden" ? "active" : ""}" data-pref-tb-path="hidden" type="button" aria-pressed="${cfg.title_bar_path === "hidden" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.title_bar_hidden", null, "Hidden"))}</button>
            <button class="seg-btn ${(cfg.title_bar_path || "filename") === "filename" ? "active" : ""}" data-pref-tb-path="filename" type="button" aria-pressed="${(cfg.title_bar_path || "filename") === "filename" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.title_bar_filename", null, "Filename"))}</button>
            <button class="seg-btn ${cfg.title_bar_path === "full_path" ? "active" : ""}" data-pref-tb-path="full_path" type="button" aria-pressed="${cfg.title_bar_path === "full_path" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.title_bar_full_path", null, "Full Path"))}</button>
          </div>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.title_bar_path_desc", null, "Choose whether the window title bar shows the filename, full file path, or hides it."))}</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-pin" ${cfg.always_on_top ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.keep_on_top", null, "Keep window Always on Top (Ctrl+Shift+P)"))}</span>
          </label>
        </div>
      `;
    } else if (prefsTab === "performance") {
      const eviction = cfg.inactive_tab_eviction || "auto";
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-webview-gpu" ${cfg.webview_gpu_acceleration ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.webview_gpu", null, "WebView hardware acceleration (GPU, takes effect on restart)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.webview_gpu_desc", null, "Off by default to skip the WebView GPU process and save about 60–150 MB of RAM. Enable if smooth scrolling or large diagrams feel sluggish on high-refresh displays."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-backdrop-blur" ${cfg.modal_backdrop_blur ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.backdrop_blur", null, "Modal backdrop blur effect"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.backdrop_blur_desc", null, "Off by default to avoid expensive CPU software Gaussian blur behind Command Palette, Preferences, and About dialogs when GPU acceleration is disabled."))}</div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-tab-eviction"><span>${escapeHtml(tStr("caelmark.prefs.tab_eviction", null, "Unload Inactive Tab Renders"))}</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-tab-eviction">
            <button class="seg-btn ${eviction === "off" ? "active" : ""}" data-pref-tab-eviction="off" type="button" aria-pressed="${eviction === "off" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.eviction_off", null, "Off"))}</button>
            <button class="seg-btn ${eviction === "auto" ? "active" : ""}" data-pref-tab-eviction="auto" type="button" aria-pressed="${eviction === "auto" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.eviction_auto", null, "Auto"))}</button>
            <button class="seg-btn ${eviction === "aggressive" ? "active" : ""}" data-pref-tab-eviction="aggressive" type="button" aria-pressed="${eviction === "aggressive" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.eviction_aggressive", null, "Aggressive"))}</button>
          </div>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.tab_eviction_desc", null, "Reclaims Rust memory from inactive clean tabs and re-renders them when you switch back. Auto keeps up to 5 recent tabs (~64 MB); Aggressive unloads clean tabs immediately on switch. Unsaved or untitled tabs are never unloaded."))}</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-show-metrics" ${cfg.show_metrics ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.show_metrics", null, "Show performance metrics in status bar (RAM, render time, file size)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.show_metrics_desc", null, "Displays file size, Rust Markdown render time, and live App + WebView private working set RAM. Off by default with zero background polling."))}</div>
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
            <span>${escapeHtml(tStr("caelmark.prefs.block_remote", null, "Strict Offline Mode (block remote https:// images)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.block_remote_desc", null, "Blocks remote network image requests in Content Security Policy so documents cannot phone home or load tracking pixels. Only local workspace images will render."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-confirm-ext" ${cfg.confirm_external_links ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.confirm_external", null, "Confirm before opening external links"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.confirm_external_desc", null, "Prompts with the exact URL before launching http://, https://, or mailto: links in your browser or email client."))}</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-ephemeral" ${cfg.ephemeral_webview !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.ephemeral", null, "Ephemeral WebView session (Incognito, takes effect on restart)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.ephemeral_desc", null, "Keeps cookies, web storage, and HTTP cache in memory instead of persisting them across sessions. The WebView runtime still keeps a minimal local metadata directory; enabling this clears prior persistent cache folders."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-clear-disable-persist" checked>
            <span>${escapeHtml(tStr("caelmark.prefs.clear_disable_persist", null, "Also turn off session restore & scroll memory (prevents re-saving open tabs)"))}</span>
          </label>
          <div class="prefs-actions-row">
            <button class="about-btn" id="pref-clear-history" type="button">${escapeHtml(tStr("caelmark.prefs.clear_history", null, "Clear All Reading History & Recent Files"))}</button>
          </div>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.clear_history_desc", null, "Clears recent files, per-file scroll memory, saved session tabs, and in-window back/forward navigation history."))}</div>
        </div>
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-open-safe-files" ${openSafe ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.open_safe_files", null, "Open allowlisted non-Markdown files in their default app"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.open_safe_files_desc", { manager: fileManagerLabel }, `When disabled, clicking any local non-Markdown file reveals it in ${fileManagerLabel} instead of launching it.`))}</div>
        </div>
        <div class="prefs-row">
          <label class="prefs-row-label" for="pref-allowed-exts"><span>${escapeHtml(tStr("caelmark.prefs.allowed_exts", null, "Allowed File Extensions"))}</span></label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.allowed_exts_desc", { manager: fileManagerLabel }, `Comma- or whitespace-separated extensions opened directly when enabled above. Executable, script, shortcut, and macro extensions (such as exe, ps1, bat, lnk, sh, desktop) are always blocked and reveal in ${fileManagerLabel}.`))}</div>
          <textarea class="prefs-textarea cael-ltr-isolate" dir="ltr" id="pref-allowed-exts" spellcheck="false" ${openSafe ? "" : "disabled"}>${escapeHtml(allowedExts.join(", "))}</textarea>
          <div class="prefs-actions-row">
            <button class="about-btn about-btn-primary" id="pref-save-exts" type="button" ${openSafe ? "" : "disabled"}>${escapeHtml(tStr("caelmark.prefs.apply_exts", null, "Apply Extensions"))}</button>
            <button class="about-btn" id="pref-reset-exts" type="button" ${openSafe ? "" : "disabled"}>${escapeHtml(tStr("caelmark.prefs.reset_exts", null, "Reset to Defaults"))}</button>
          </div>
          <div class="prefs-notice" id="pref-ext-feedback" role="status" aria-atomic="true"></div>
        </div>
      `;
    } else if (prefsTab === "print") {
      const printScale = safeInt(print.font_scale, 100);
      panelHtml = `
        <div class="prefs-row">
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-light" ${print.force_light !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.print_light", null, "Print using Light Theme (recommended for paper/PDF)"))}</span>
          </label>
          <div class="prefs-desc">${escapeHtml(tStr("caelmark.prefs.print_light_desc", null, "Prints crisp dark text and full color on a white page even when viewing in Dark Mode. Uncheck to print using your active dark theme background."))}</div>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-wrap" ${print.wrap_code !== false ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.print_wrap", null, "Wrap Long Code Lines on Print"))}</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-fm" ${print.include_frontmatter ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.print_frontmatter", null, "Include YAML Frontmatter on Print"))}</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-cover" ${print.frontmatter_cover ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.print_cover", null, "Print Frontmatter Header / Cover (title, author, date)"))}</span>
          </label>
          <label class="pop-check">
            <input type="checkbox" id="pref-pr-pagenums" ${print.page_numbers ? "checked" : ""}>
            <span>${escapeHtml(tStr("caelmark.prefs.print_page_nums", null, "Print Page Numbers (page / total)"))}</span>
          </label>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-print-scale"><span>${escapeHtml(tStr("caelmark.prefs.print_scale", null, "Print Font Scale"))}</span><span dir="ltr">${escapeHtml(fmtNum(printScale))}%</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-print-scale">
            <button class="seg-btn" id="pref-pr-scale-dec" type="button" aria-label="Decrease print font scale">−</button>
            <button class="seg-btn" id="pref-pr-scale-reset" type="button" aria-label="Reset print font scale to 100%" dir="ltr">${escapeHtml(fmtNum(100))}%</button>
            <button class="seg-btn" id="pref-pr-scale-inc" type="button" aria-label="Increase print font scale">+</button>
          </div>
        </div>
        <div class="prefs-row">
          <div class="prefs-row-label" id="lbl-page-margins"><span>${escapeHtml(tStr("caelmark.prefs.print_margins", null, "Page Margins"))}</span></div>
          <div class="seg-group three" role="group" aria-labelledby="lbl-page-margins">
            <button class="seg-btn ${(print.margins || "normal") === "compact" ? "active" : ""}" data-pref-margin="compact" type="button" aria-pressed="${(print.margins || "normal") === "compact" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.margin_compact", null, "Compact"))}</button>
            <button class="seg-btn ${(print.margins || "normal") === "normal" ? "active" : ""}" data-pref-margin="normal" type="button" aria-pressed="${(print.margins || "normal") === "normal" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.margin_normal", null, "Normal"))}</button>
            <button class="seg-btn ${(print.margins || "normal") === "wide" ? "active" : ""}" data-pref-margin="wide" type="button" aria-pressed="${(print.margins || "normal") === "wide" ? "true" : "false"}">${escapeHtml(tStr("caelmark.prefs.margin_wide", null, "Wide"))}</button>
          </div>
        </div>
      `;
    } else if (prefsTab === "windows") {
      const assocDesc = isWindows
        ? tStr(
            "caelmark.prefs.assoc_desc_windows",
            null,
            "Registers .md, .markdown, .mdown, and .mkd under your per-user Windows registry (HKCU) without requiring Administrator permission.",
          )
        : tStr(
            "caelmark.prefs.assoc_desc_linux",
            null,
            "Installs a per-user desktop entry at ~/.local/share/applications/caelmark.desktop and associates Markdown MIME types via xdg-mime.",
          );
      const assocStatus = state.is_associated
        ? `${tStr("caelmark.empty.registered", null, "Registered")} ✓`
        : tStr("caelmark.empty.not_registered", null, "Not registered");
      panelHtml = `
        <div class="prefs-row">
          <div class="prefs-row-label"><span>${escapeHtml(tStr("caelmark.prefs.default_md_app", null, "Default Markdown App"))}</span><span>${escapeHtml(assocStatus)}</span></div>
          <div class="prefs-desc">${escapeHtml(assocDesc)}</div>
          <div class="prefs-actions-row">
            <button class="about-btn about-btn-primary" id="pref-assoc" type="button">${escapeHtml(state.is_associated ? tStr("caelmark.empty.unregister", null, "Unregister") : tStr("caelmark.prefs.register_app", null, "Register CaelMark"))}</button>
            ${isWindows ? `<button class="about-btn" id="pref-default-apps" type="button">${escapeHtml(tStr("caelmark.prefs.open_windows_defaults", null, "Open Windows Default Apps…"))}</button>` : ""}
          </div>
        </div>
      `;
    } else if (prefsTab === "language") {
      // Populated strictly via safe DOM APIs (createElement / textContent) after modal mount.
      panelHtml = "";
    }

    modal.innerHTML = `
      <div class="prefs-card">
        <div class="prefs-header">
          <h2 id="prefs-modal-title">${escapeHtml(tStr("common.prefs.title", null, "Preferences"))}</h2>
          <button class="tb-btn" id="prefs-close" title="Close (Esc)" aria-label="${escapeHtml(tStr("common.a11y.close_preferences", null, "Close preferences"))}" type="button">✕</button>
        </div>
        <div class="prefs-body">
          <nav class="prefs-nav" aria-label="${escapeHtml(tStr("common.a11y.pref_sections", null, "Preference sections"))}">${navHtml}</nav>
          <div class="prefs-panel">${panelHtml}</div>
        </div>
      </div>
    `;
    if (prefsTab === "appearance") {
      const accentMount = modal.querySelector("#pref-accent-mount");
      if (
        accentMount &&
        window.CaelUI &&
        typeof window.CaelUI.buildAccentPrefsSection === "function"
      ) {
        activeAccentPrefsApi = window.CaelUI.buildAccentPrefsSection({
          accentLight: cfg.accent_light || "default",
          accentDark: cfg.accent_dark || "default",
          effectiveTheme: effectiveTheme(),
          onChange: (mode, value) => {
            const key = mode === "dark" ? "accent_dark" : "accent_light";
            updateConfig({ [key]: value });
            if (state.has_mermaid) {
              setTimeout(() => renderMermaid(), 60);
            }
          },
        });
        accentMount.replaceWith(activeAccentPrefsApi.element);
      }
    }
    if (prefsTab === "language") {
      const panelEl = modal.querySelector(".prefs-panel");
      if (panelEl) {
        const i18nPayload = window.CaelI18n?.getPayload?.() || state.i18n || {};
        const configLanguage = String(i18nPayload.config_language ?? cfg.language ?? "system");
        const systemLocale = String(i18nPayload.system_locale ?? "en-US");
        const availableLocales = Array.isArray(i18nPayload.available_locales)
          ? i18nPayload.available_locales
          : [];
        const localesDirDisplay = String(i18nPayload.locales_dir_display ?? "");
        const sharedLocalesDirDisplay = String(i18nPayload.shared_locales_dir_display ?? "");
        const loadWarnings = Array.isArray(i18nPayload.load_warnings)
          ? i18nPayload.load_warnings
          : [];

        const row = document.createElement("div");
        row.className = "prefs-row";

        const label = document.createElement("label");
        label.className = "prefs-row-label";
        label.setAttribute("for", "pref-language-select");
        const labelSpan = document.createElement("span");
        labelSpan.textContent = tStr("common.prefs.language.label", null, "Display language");
        label.appendChild(labelSpan);
        row.appendChild(label);

        const select = document.createElement("select");
        select.id = "pref-language-select";
        select.className = "pop-select";
        select.setAttribute("data-pref-language", "select");

        const resolvedSystemName = resolveLocaleNativeName(availableLocales, systemLocale);
        const sysOpt = document.createElement("option");
        sysOpt.value = "system";
        sysOpt.textContent = tStr(
          "common.prefs.language.system_default",
          { locale: resolvedSystemName },
          `System default (${resolvedSystemName})`,
        );
        select.appendChild(sysOpt);

        const customBadge = tStr("common.prefs.language.badge_custom", null, "Custom");
        const modifiedBadge = tStr("common.prefs.language.badge_modified", null, "Modified");
        const orderedLocales = availableLocales
          .filter((entry) => entry && typeof entry.code === "string")
          .map((entry) => {
            const nativeName = String(entry.native_name || entry.name || entry.code);
            let suffix = "";
            if (entry.source === "custom") suffix = ` (${customBadge})`;
            else if (entry.source === "modified") suffix = ` (${modifiedBadge})`;
            return { entry, label: `${nativeName}${suffix}` };
          })
          .sort((a, b) => {
            const cmp = collator
              ? collator.compare(a.label, b.label)
              : a.label.localeCompare(b.label);
            return cmp !== 0 ? cmp : a.entry.code.localeCompare(b.entry.code);
          });
        let matchedValue = "system";
        for (const { entry, label: optLabel } of orderedLocales) {
          const opt = document.createElement("option");
          opt.value = entry.code;
          opt.textContent = optLabel;
          if (entry.code.toLowerCase() === configLanguage.toLowerCase()) {
            matchedValue = entry.code;
          }
          select.appendChild(opt);
        }
        select.value = matchedValue;
        row.appendChild(select);

        const desc = document.createElement("div");
        desc.className = "prefs-desc";
        desc.textContent = tStr(
          "common.prefs.language.description",
          null,
          "Changes apply immediately. Drop customized .json catalogs into your locales folder to override or add languages.",
        );
        row.appendChild(desc);

        const appendDir = (dirText) => {
          const wrap = document.createElement("div");
          wrap.className = "prefs-desc prefs-dir-path";
          const codeEl = document.createElement("code");
          codeEl.className = "cael-ltr-isolate";
          codeEl.setAttribute("dir", "ltr");
          codeEl.textContent = dirText;
          wrap.appendChild(codeEl);
          row.appendChild(wrap);
        };
        if (localesDirDisplay) appendDir(localesDirDisplay);
        if (sharedLocalesDirDisplay && sharedLocalesDirDisplay !== localesDirDisplay) {
          appendDir(sharedLocalesDirDisplay);
        }

        const actions = document.createElement("div");
        actions.className = "prefs-actions-row";
        const addBtn = (id, key, fallback) => {
          const btn = document.createElement("button");
          btn.id = id;
          btn.className = "about-btn";
          btn.type = "button";
          btn.textContent = tStr(key, null, fallback);
          actions.appendChild(btn);
        };
        addBtn("btn-lang-open-folder", "common.prefs.language.open_folder", "Open Locales Folder");
        addBtn(
          "btn-lang-export-template",
          "common.prefs.language.export_template",
          "Export Translation Template…",
        );
        addBtn(
          "btn-lang-export-current",
          "common.prefs.language.export_current",
          "Export Current Locale…",
        );
        addBtn("btn-lang-reload", "common.prefs.language.reload", "Reload Locales");
        row.appendChild(actions);

        if (loadWarnings.length > 0) {
          const warnBox = document.createElement("div");
          warnBox.className = "prefs-notice warn";
          warnBox.setAttribute("role", "status");
          const warnTitle = document.createElement("strong");
          warnTitle.textContent = tStr(
            "common.prefs.language.warnings_title",
            null,
            "Locale warnings",
          );
          warnBox.appendChild(warnTitle);
          const list = document.createElement("ul");
          list.className = "prefs-lang-warnings";
          for (const w of loadWarnings) {
            if (!w || typeof w !== "object") continue;
            const li = document.createElement("li");
            if (typeof w.file === "string" && w.file) {
              const fileEl = document.createElement("span");
              fileEl.className = "cael-ltr-isolate";
              fileEl.setAttribute("dir", "ltr");
              fileEl.textContent = w.file;
              li.appendChild(fileEl);
              li.appendChild(document.createTextNode(": "));
            }
            li.appendChild(document.createTextNode(String(w.message || "")));
            list.appendChild(li);
          }
          warnBox.appendChild(list);
          row.appendChild(warnBox);
        }

        panelEl.appendChild(row);
      }
    }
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
        const label = btn.textContent?.trim() || "";
        updateConfig({ theme: btn.getAttribute("data-theme-mode") });
        renderPrefsModal();
        announce(`Theme mode: ${label}`);
      });
    });
    modal.querySelector("#pref-color-theme")?.addEventListener("change", (e) => {
      const themeId = e.target.value;
      const label = e.target.selectedOptions?.[0]?.textContent?.trim() || themeId;
      const themeLink = document.getElementById("theme-css");
      if (themeLink) {
        themeLink.href = `/theme.css?id=${encodeURIComponent(themeId)}&v=${Date.now()}`;
      }
      updateConfig({ color_theme: themeId });
      announce(`Color theme: ${label}`);
      if (state.has_mermaid) {
        setTimeout(() => renderMermaid(), 60);
      }
    });
    modal.querySelector("#btn-themes-open-folder")?.addEventListener("click", () => {
      postIpc("open_themes_folder");
    });
    modal.querySelector("#btn-themes-export")?.addEventListener("click", () => {
      const themeId =
        modal.querySelector("#pref-color-theme")?.value || cfg.color_theme || "default";
      postIpc("export_theme", { theme_id: themeId });
    });
    modal.querySelector("#btn-themes-reload")?.addEventListener("click", () => {
      postIpc("reload_themes");
    });
    modal.querySelector("#pref-boost-contrast")?.addEventListener("change", (e) => {
      updateConfig({ boost_ui_contrast: e.target.checked });
      announce(e.target.checked ? "Boost UI Contrast enabled" : "Boost UI Contrast disabled");
    });
    modal.querySelector("#pref-match-titlebar")?.addEventListener("change", (e) => {
      updateConfig({ match_titlebar_color: e.target.checked });
    });
    modal.querySelector("#pref-mica")?.addEventListener("change", (e) => {
      updateConfig({ mica_backdrop: e.target.checked });
    });

    // Reading events
    modal.querySelector("#pref-ui-font")?.addEventListener("change", (e) => {
      updateConfig({ ui_font: e.target.value });
    });
    modal.querySelector("#pref-body-font")?.addEventListener("change", (e) => {
      updateConfig({ body_font: e.target.value });
    });
    modal.querySelector("#pref-code-font")?.addEventListener("change", (e) => {
      updateConfig({ code_font: e.target.value });
      if (sourceMode) {
        if (rawMarkdownLoaded) renderSourceView();
        else ensureRawMarkdown(() => renderSourceView());
      }
    });
    modal.querySelector("#btn-fonts-open-folder")?.addEventListener("click", () => {
      postIpc("open_fonts_folder");
    });
    modal.querySelector("#btn-fonts-reload")?.addEventListener("click", () => {
      postIpc("reload_fonts");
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
        const width = btn.getAttribute("data-pref-width");
        const labels = {
          narrow: "Narrow",
          standard: "Standard",
          wide: "Wide",
          full: "Full",
        };
        updateConfig({ reading_width: width });
        renderPrefsModal();
        announce(`Reading width: ${labels[width] || width || ""}`);
      });
    });
    modal.querySelector("#pref-source-wrap")?.addEventListener("change", (e) => {
      const nextWrap = e.target.checked;
      updateConfig({ source_wrap: nextWrap });
      if (editorTextarea) {
        editorTextarea.classList.toggle("nowrap", !nextWrap);
        const wrapBtn = document.getElementById("ed-btn-wrap");
        if (wrapBtn) {
          wrapBtn.classList.toggle("active", nextWrap);
          wrapBtn.setAttribute("aria-pressed", nextWrap ? "true" : "false");
        }
        updateEditorGutterFast();
        updateEditorStatus();
      }
      if (sourceMode) {
        if (rawMarkdownLoaded) renderSourceView();
        else ensureRawMarkdown(() => renderSourceView());
      }
    });

    // Behavior events
    modal.querySelectorAll("[data-pref-view-mode]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const label = btn.textContent?.trim() || "";
        updateConfig({ view_mode: btn.getAttribute("data-pref-view-mode") });
        renderPrefsModal();
        announce(`Default view mode: ${label}`);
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
    modal.querySelectorAll("[data-pref-tb-path]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const label = btn.textContent?.trim() || "";
        updateConfig({ title_bar_path: btn.getAttribute("data-pref-tb-path") });
        renderPrefsModal();
        announce(`Title bar file path: ${label}`);
      });
    });
    modal.querySelector("#pref-show-metrics")?.addEventListener("change", (e) => {
      updateConfig({ show_metrics: e.target.checked });
    });
    modal.querySelector("#pref-webview-gpu")?.addEventListener("change", (e) => {
      updateConfig({ webview_gpu_acceleration: e.target.checked });
    });
    modal.querySelector("#pref-backdrop-blur")?.addEventListener("change", (e) => {
      updateConfig({ modal_backdrop_blur: e.target.checked });
    });
    modal.querySelectorAll("[data-pref-tab-eviction]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const label = btn.textContent?.trim() || "";
        updateConfig({ inactive_tab_eviction: btn.getAttribute("data-pref-tab-eviction") });
        renderPrefsModal();
        announce(`Unload inactive tab renders: ${label}`);
      });
    });
    modal.querySelector("#pref-smart-html-paste")?.addEventListener("change", (e) => {
      updateConfig({ smart_html_paste: e.target.checked });
      announce(e.target.checked ? "Smart HTML Paste enabled" : "Smart HTML Paste disabled");
    });
    modal.querySelector("#pref-typewriter")?.addEventListener("change", (e) => {
      updateConfig({ typewriter_scroll: e.target.checked });
      updateEditorStatus();
    });
    modal.querySelector("#pref-wikilinks")?.addEventListener("change", (e) => {
      updateConfig({ enable_wikilinks: e.target.checked });
    });
    modal.querySelector("#pref-assets-folder")?.addEventListener("change", (e) => {
      const raw = String(e.target.value || "").trim();
      const reserved = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\.|$)/i;
      let sanitized = "assets";
      if (raw && !raw.includes("/") && !raw.includes("\\") && !raw.includes("..")) {
        const filtered = raw.slice(0, 128).replace(/[^a-zA-Z0-9._-]/g, "");
        let a = 0;
        let b = filtered.length;
        while (a < b && filtered[a] === ".") a++;
        while (b > a && filtered[b - 1] === ".") b--;
        const cleaned = filtered.slice(a, b).slice(0, 48);
        if (cleaned && !cleaned.includes("..") && !reserved.test(cleaned)) {
          sanitized = cleaned;
        }
      }
      e.target.value = sanitized;
      updateConfig({ image_assets_folder: sanitized });
      const fb = modal.querySelector("#pref-assets-feedback");
      if (fb) {
        if (raw !== sanitized) {
          const msg = `Adjusted invalid folder name to "${sanitized}" (single subfolder without slashes or reserved names).`;
          fb.className = "prefs-notice warn";
          fb.textContent = msg;
        } else {
          const msg = `Saved image folder "${sanitized}".`;
          fb.className = "prefs-notice";
          fb.textContent = msg;
        }
      }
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
    modal.querySelector("#pref-ephemeral")?.addEventListener("change", (e) => {
      updateConfig({ ephemeral_webview: e.target.checked });
    });
    modal.querySelector("#pref-clear-history")?.addEventListener("click", () => {
      const disablePersist = !!modal.querySelector("#pref-clear-disable-persist")?.checked;
      postIpc("clear_reading_history", { disable_persistence: disablePersist });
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
          const msg = `${notes.join(" ")} Saved ${cleaned.length} allowed extension(s).`;
          fb.className = "prefs-notice warn";
          fb.textContent = msg;
        } else {
          const msg = `Saved ${cleaned.length} allowed extension(s).`;
          fb.className = "prefs-notice";
          fb.textContent = msg;
        }
      }
    });
    modal.querySelector("#pref-reset-exts")?.addEventListener("click", () => {
      const defs = [...(state.default_safe_extensions || [])];
      updateConfig({ allowed_file_extensions: defs });
      linkPreviewCache.clear();
      renderPrefsModal();
      const fb = modal.querySelector("#pref-ext-feedback");
      const msg = `Restored ${defs.length} default extensions.`;
      if (fb) {
        fb.className = "prefs-notice";
        fb.textContent = msg;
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
    modal.querySelector("#pref-pr-cover")?.addEventListener("change", (e) => {
      updateConfig({ print: { frontmatter_cover: e.target.checked } });
    });
    modal.querySelector("#pref-pr-pagenums")?.addEventListener("change", (e) => {
      updateConfig({ print: { page_numbers: e.target.checked } });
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
        const label = btn.textContent?.trim() || "";
        updateConfig({ print: { margins: btn.getAttribute("data-pref-margin") } });
        renderPrefsModal();
        announce(`Print page margins: ${label}`);
      });
    });

    // Windows events
    modal.querySelector("#pref-assoc")?.addEventListener("click", () => {
      postIpc("toggle_association");
    });
    modal.querySelector("#pref-default-apps")?.addEventListener("click", () => {
      postIpc("open_default_apps");
    });

    // Language events
    modal.querySelector("#pref-language-select")?.addEventListener("change", (e) => {
      const nextLang = e.target.value || "system";
      state.config.language = nextLang;
      postIpc("set_language", { language: nextLang });
    });
    modal.querySelector("#btn-lang-open-folder")?.addEventListener("click", () => {
      postIpc("open_locales_folder");
    });
    modal.querySelector("#btn-lang-export-template")?.addEventListener("click", () => {
      postIpc("export_locale_template", { mode: "english" });
    });
    modal.querySelector("#btn-lang-export-current")?.addEventListener("click", () => {
      postIpc("export_locale_template", { mode: "current" });
    });
    modal.querySelector("#btn-lang-reload")?.addEventListener("click", () => {
      postIpc("reload_locales");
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

  const UPDATE_UI_COOLDOWN_MAX_SECS = 30;
  let updateCheckInFlight = false;
  let updateCooldownUntil = 0;
  let updateCooldownTimer = 0;
  let lastUpdateResult = null;

  function stopUpdateCooldownTimer() {
    if (updateCooldownTimer) {
      clearInterval(updateCooldownTimer);
      updateCooldownTimer = 0;
    }
  }

  function syncUpdateButtonState(modal) {
    if (!modal) return;
    const btn = modal.querySelector("#btn-check-updates");
    if (!btn) return;
    if (updateCheckInFlight) {
      stopUpdateCooldownTimer();
      btn.disabled = true;
      btn.textContent = tStr("common.about.checking", null, "Checking…");
      return;
    }
    const remMs = updateCooldownUntil - Date.now();
    if (remMs > 0) {
      const remSecs = Math.ceil(remMs / 1000);
      btn.disabled = true;
      btn.textContent = tStr(
        "common.about.checked_wait",
        { seconds: fmtNum(remSecs) },
        `Checked (wait ${remSecs}s)`,
      );
      if (!updateCooldownTimer) {
        updateCooldownTimer = setInterval(() => {
          const openModal = document.getElementById("about-modal");
          if (!openModal || openModal.classList.contains("hidden")) {
            stopUpdateCooldownTimer();
            return;
          }
          syncUpdateButtonState(openModal);
        }, 1000);
      }
      return;
    }
    stopUpdateCooldownTimer();
    btn.disabled = false;
    btn.textContent = tStr("common.about.check_updates", null, "Check for Updates…");
  }

  function renderUpdateStatus(modal, res) {
    const statusBox = modal.querySelector("#about-update-status");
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
        <span>${escapeHtml(res.message || tStr("common.about.update_available", null, "Update available."))}</span>
        <div><button class="about-btn about-btn-primary" id="btn-open-release" type="button" title="${escapeHtml(res.release_url)}">${escapeHtml(tStr("common.about.view_release", null, "View Release on GitHub"))}</button></div>
      `;
      statusBox.querySelector("#btn-open-release")?.addEventListener("click", () => {
        postIpc("open_external", { url: res.release_url });
      });
    } else {
      statusBox.textContent =
        res.message || tStr("common.about.update_finished", null, "Update check finished.");
    }
  }

  function closeAboutModal() {
    stopUpdateCooldownTimer();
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

    const ver = escapeHtml(state.app_version || "0.19.0");
    const repoUrl = typeof state.repo_url === "string" ? state.repo_url : "";
    const mitUrl = "https://opensource.org/license/mit";
    const oflUrl = "https://openfontlicense.org/";
    const oflLinkHtml = `<a class="about-license-link" id="link-about-ofl" href="${oflUrl}" title="${oflUrl}">SIL OFL 1.1</a>`;
    const fontsCreditHtml = escapeHtml(
      tStr("common.about.fonts_credit", null, "Fonts: Atkinson Hyperlegible ({license})"),
    ).replace("{license}", oflLinkHtml);
    modal.innerHTML = `
      <div class="about-card">
        <div class="about-header">
          <div class="about-title-row">
            <img class="about-icon" src="/icon-128.png" alt="">
            <h2 class="about-title" id="about-modal-title">CaelMark</h2>
            <span class="about-version cael-ltr-isolate" dir="ltr">v${ver}</span>
          </div>
          <button class="tb-btn" id="about-close" type="button" title="Close (Esc)" aria-label="${escapeHtml(tStr("common.a11y.close_about", null, "Close about dialog"))}">✕</button>
        </div>
        <p class="about-desc">${escapeHtml(tStr("caelmark.app.description", null, "Fast, offline Markdown viewer and editor with live split preview, syntax highlighting, math equations, diagrams, diff, link audit, slide deck, and PDF/HTML export."))}</p>
        <div class="about-actions">
          <button class="about-btn about-btn-primary" id="btn-check-updates" type="button">${escapeHtml(tStr("common.about.check_updates", null, "Check for Updates…"))}</button>
          <button class="about-btn" id="btn-about-repo" type="button" title="${escapeHtml(repoUrl)}">${escapeHtml(tStr("common.about.github_repo", null, "GitHub Repository"))}</button>
        </div>
        <div class="about-update-status hidden" id="about-update-status" role="status" aria-atomic="true"></div>
        <div class="about-credits">
          <a class="about-license-link" id="link-about-license" href="${mitUrl}" title="${mitUrl}">${escapeHtml(tStr("common.about.mit_license", null, "MIT License"))}</a> · ${fontsCreditHtml}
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
    modal.querySelector("#link-about-license")?.addEventListener("click", (e) => {
      e.preventDefault();
      postIpc("open_external", { url: "https://opensource.org/license/mit" });
    });
    modal.querySelector("#link-about-ofl")?.addEventListener("click", (e) => {
      e.preventDefault();
      postIpc("open_external", { url: "https://openfontlicense.org/" });
    });
    modal.querySelector("#btn-check-updates")?.addEventListener("click", () => {
      if (updateCheckInFlight || Date.now() < updateCooldownUntil) return;
      updateCheckInFlight = true;
      syncUpdateButtonState(modal);
      const statusBox = modal.querySelector("#about-update-status");
      if (statusBox) {
        statusBox.className = "about-update-status";
        statusBox.textContent = tStr(
          "common.about.checking_github",
          null,
          "Checking GitHub Releases…",
        );
      }
      postIpc("check_updates");
    });

    if (updateCheckInFlight) {
      const statusBox = modal.querySelector("#about-update-status");
      if (statusBox) {
        statusBox.className = "about-update-status";
        statusBox.textContent = tStr(
          "common.about.checking_github",
          null,
          "Checking GitHub Releases…",
        );
      }
    } else if (lastUpdateResult) {
      renderUpdateStatus(modal, lastUpdateResult);
    }
    syncUpdateButtonState(modal);

    const canFocusUpdate = !updateCheckInFlight && Date.now() >= updateCooldownUntil;
    activateModal(modal, canFocusUpdate ? "#btn-check-updates" : "#about-close");
  }

  window.__caelmarkUpdateResult = (res) => {
    if (res?.status !== "in_progress") {
      updateCheckInFlight = false;
    }
    if (res && res.status !== "in_progress") {
      lastUpdateResult = res;
      if (res.status !== "not_configured") {
        const rawRetry = Math.trunc(Number(res.retry_after_secs));
        const uiSecs = Math.min(
          UPDATE_UI_COOLDOWN_MAX_SECS,
          Math.max(5, Number.isFinite(rawRetry) ? rawRetry : UPDATE_UI_COOLDOWN_MAX_SECS),
        );
        updateCooldownUntil = Date.now() + uiSecs * 1000;
      }
    }
    const modal = document.getElementById("about-modal");
    if (!modal || modal.classList.contains("hidden")) return;
    if (res) {
      renderUpdateStatus(modal, res);
    }
    syncUpdateButtonState(modal);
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
      const fileBadge = tStr("caelmark.palette.badge_file", null, "File");
      flattenWorkspaceFiles(workspaceTree.nodes).forEach((f) => {
        seenFilePaths.add(f.path.toLowerCase());
        candidates.push({
          badge: fileBadge,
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
      const recentBadge = tStr("caelmark.palette.badge_recent", null, "Recent");
      (cfg.recent_files || []).forEach((p) => {
        if (seenFilePaths.has(p.toLowerCase())) return;
        const name = p.split(/[\\/]/).pop() || p;
        candidates.push({
          badge: recentBadge,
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
          title: tStr("caelmark.palette.cmd_new_doc", null, "New Untitled Document"),
          sub: "Ctrl+N",
          restoreFocus: false,
          fn: () => openNewUntitledDocument(),
        },
        {
          title: tStr("caelmark.menu.open_file", null, "Open File…"),
          sub: "Ctrl+O",
          restoreFocus: true,
          fn: () => postIpc("open_file_dialog", editorPayloadFields()),
        },
        {
          title: tStr("caelmark.menu.new_tab", null, "New Tab"),
          sub: "Ctrl+T",
          restoreFocus: false,
          fn: () =>
            postIpc("new_tab", { from_scroll_y: currentScrollY(), ...editorPayloadFields() }),
        },
      ];
      if (tabs.length >= 2) {
        const active = tabs.find((t) => t.active);
        if (active) {
          cmds.push({
            title: tStr("caelmark.palette.cmd_close_tab", null, "Close Active Tab"),
            sub: "Ctrl+W",
            restoreFocus: false,
            fn: () => postIpc("close_tab", { id: active.id, ...editorPayloadFields() }),
          });
        }
      }
      if (!state.is_empty) {
        cmds.push(
          {
            title: tStr("caelmark.menu.save", null, "Save"),
            sub: "Ctrl+S",
            restoreFocus: true,
            fn: () => saveCurrentDocument(false),
          },
          {
            title: tStr("caelmark.menu.save_as", null, "Save As…"),
            sub: "Ctrl+Shift+S",
            restoreFocus: true,
            fn: () => saveCurrentDocument(true),
          },
          {
            title: tStr(
              "caelmark.palette.cmd_cycle_mode",
              null,
              "Cycle View Mode (Read / Split / Edit)",
            ),
            sub: "Ctrl+E",
            restoreFocus: false,
            fn: () => cycleViewMode(),
          },
          {
            title: tStr("caelmark.palette.cmd_mode_read", null, "View Mode: Read"),
            sub:
              viewMode === "read" ? tStr("caelmark.menu.active_check", null, "Active") : "Ctrl+E",
            restoreFocus: true,
            fn: () => setViewMode("read"),
          },
          {
            title: tStr(
              "caelmark.palette.cmd_mode_split",
              null,
              "View Mode: Split (Editor + Preview)",
            ),
            sub:
              viewMode === "split" ? tStr("caelmark.menu.active_check", null, "Active") : "Ctrl+E",
            restoreFocus: false,
            fn: () => setViewMode("split"),
          },
          {
            title: tStr("caelmark.palette.cmd_mode_edit", null, "View Mode: Edit"),
            sub:
              viewMode === "edit" ? tStr("caelmark.menu.active_check", null, "Active") : "Ctrl+E",
            restoreFocus: false,
            fn: () => setViewMode("edit"),
          },
          {
            title: tStr("caelmark.palette.cmd_find_replace", null, "Find & Replace in Editor…"),
            sub: "Ctrl+H",
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              openEditorFindBar(true);
            },
          },
          {
            title: tStr("caelmark.palette.cmd_toggle_outline", null, "Toggle Outline / TOC"),
            sub: "Ctrl+Shift+O",
            restoreFocus: true,
            fn: () => toggleToc(),
          },
          {
            title: tStr("caelmark.palette.cmd_toggle_files", null, "Toggle Workspace Files"),
            sub: "Ctrl+Shift+E",
            restoreFocus: true,
            fn: () => toggleFilesSidebar(),
          },
          {
            title: tStr("caelmark.palette.cmd_search_workspace", null, "Search in Workspace…"),
            sub: "Ctrl+Shift+F",
            restoreFocus: false,
            fn: () => openWorkspaceSearch(),
          },
          {
            title: tStr("caelmark.palette.cmd_check_links", null, "Check Links & Images"),
            sub: "Ctrl+Shift+L",
            restoreFocus: false,
            fn: () => openLinksAudit(),
          },
          {
            title: zenMode
              ? tStr("caelmark.palette.cmd_exit_zen", null, "Exit Focus / Zen Mode")
              : tStr("caelmark.palette.cmd_enter_zen", null, "Enter Focus / Zen Mode"),
            sub: "Ctrl+Alt+Z",
            restoreFocus: true,
            fn: () => toggleZenMode(),
          },
          {
            title: state.config.show_metrics
              ? tStr("caelmark.palette.cmd_hide_metrics", null, "Hide Performance Metrics")
              : tStr("caelmark.palette.cmd_show_metrics", null, "Show Performance Metrics"),
            sub: "RAM · Render · Size",
            restoreFocus: true,
            fn: () => updateConfig({ show_metrics: !state.config.show_metrics }),
          },
          {
            title: "Title Bar Path: Filename",
            sub:
              (state.config.title_bar_path || "filename") === "filename" ? "Active" : "Title bar",
            restoreFocus: true,
            fn: () => updateConfig({ title_bar_path: "filename" }),
          },
          {
            title: "Title Bar Path: Full Path",
            sub: state.config.title_bar_path === "full_path" ? "Active" : "Title bar",
            restoreFocus: true,
            fn: () => updateConfig({ title_bar_path: "full_path" }),
          },
          {
            title: "Title Bar Path: Hidden",
            sub: state.config.title_bar_path === "hidden" ? "Active" : "Title bar",
            restoreFocus: true,
            fn: () => updateConfig({ title_bar_path: "hidden" }),
          },
          {
            title: editorTabMovesFocus
              ? tStr(
                  "caelmark.palette.cmd_tab_indent",
                  null,
                  "Editor Tab Key: Indent Text (Disable Move Focus)",
                )
              : tStr(
                  "caelmark.palette.cmd_tab_move_focus",
                  null,
                  "Editor Tab Key: Move Focus (Accessibility)",
                ),
            sub: "Ctrl+M",
            restoreFocus: true,
            fn: () => {
              editorTabMovesFocus = !editorTabMovesFocus;
              editorEscArmed = false;
              const msg = editorTabMovesFocus
                ? tStr("caelmark.toast.tab_moves_focus", null, "Tab key moves focus")
                : tStr("caelmark.toast.tab_indents_text", null, "Tab key indents text");
              showToast(msg);
            },
          },
          {
            title: state.config.boost_ui_contrast
              ? tStr(
                  "caelmark.palette.cmd_disable_contrast",
                  null,
                  "Disable Boost UI Contrast (WCAG 2.1 AA)",
                )
              : tStr(
                  "caelmark.palette.cmd_enable_contrast",
                  null,
                  "Enable Boost UI Contrast (WCAG 2.1 AA)",
                ),
            sub: tStr("caelmark.prefs.appearance", null, "Appearance"),
            restoreFocus: true,
            fn: () => updateConfig({ boost_ui_contrast: !state.config.boost_ui_contrast }),
          },
          {
            title: state.config.typewriter_scroll
              ? tStr(
                  "caelmark.palette.cmd_disable_typewriter",
                  null,
                  "Disable Typewriter Scrolling",
                )
              : tStr("caelmark.palette.cmd_enable_typewriter", null, "Enable Typewriter Scrolling"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: true,
            fn: () => {
              updateConfig({ typewriter_scroll: !state.config.typewriter_scroll });
              updateEditorStatus();
            },
          },
          {
            title: tStr("caelmark.menu.present_slides", null, "Present as Slides"),
            sub: "Shift+F5",
            restoreFocus: false,
            fn: () => openSlideDeck(),
          },
          {
            title: tStr("caelmark.menu.compare", null, "Compare…"),
            sub: "Diff Overlay",
            restoreFocus: false,
            fn: () =>
              requestDiffModal("compare", { baselineKind: state.dirty ? "unsaved" : "git_head" }),
          },
          {
            title: tStr("caelmark.palette.cmd_diff_git", null, "Diff vs. Git HEAD"),
            sub: "Compare",
            restoreFocus: false,
            fn: () => requestDiffModal("compare", { baselineKind: "git_head" }),
          },
          {
            title: tStr("caelmark.palette.cmd_diff_unsaved", null, "View Unsaved Changes Diff…"),
            sub: state.dirty ? "Modified" : "Clean",
            restoreFocus: false,
            fn: () => requestDiffModal("unsaved"),
          },
          {
            title: tStr("caelmark.palette.cmd_insert_table", null, "Insert Markdown Table"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              insertEditorTable();
            },
          },
          {
            title: tStr(
              "caelmark.palette.cmd_format_table",
              null,
              "Format Markdown Table at Cursor",
            ),
            sub: "Alt+Shift+F",
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              formatMarkdownTableAtCursor();
            },
          },
          {
            title: tStr("caelmark.palette.cmd_table_add_row", null, "Table: Add Row"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              mutateTableAtCursor("add_row");
            },
          },
          {
            title: tStr("caelmark.palette.cmd_table_del_row", null, "Table: Delete Row"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              mutateTableAtCursor("del_row");
            },
          },
          {
            title: tStr("caelmark.palette.cmd_table_add_col", null, "Table: Add Column"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              mutateTableAtCursor("add_col");
            },
          },
          {
            title: tStr("caelmark.palette.cmd_table_del_col", null, "Table: Delete Column"),
            sub: tStr("caelmark.prefs.editor", null, "Editor"),
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              mutateTableAtCursor("del_col");
            },
          },
          {
            title: "Format Markdown",
            sub: "Document",
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              formatEntireMarkdownDocument();
            },
          },
          {
            title: "Insert GitHub Alert ([!NOTE])",
            sub: "Editor",
            restoreFocus: false,
            fn: () => {
              if (viewMode === "read") setViewMode("split", { skipFocus: true });
              insertEditorAlert("NOTE");
            },
          },
          {
            title: "Copy as Rich Text (HTML)",
            sub: "Clipboard",
            restoreFocus: true,
            fn: () => copyAsRichText(),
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
            title: "Export Portable HTML (Inline Images)…",
            sub: "Self-contained HTML",
            restoreFocus: true,
            fn: () => postIpc("export_portable_html", editorPayloadFields()),
          },
          {
            title: "Print / Save as PDF…",
            sub: "Ctrl+P",
            restoreFocus: true,
            fn: () => setTimeout(() => triggerPrint(), 30),
          },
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
        },
      );

      const cmdBadge = tStr("common.palette.badge_cmd", null, "Cmd");
      cmds.forEach((c) => {
        candidates.push({
          badge: cmdBadge,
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
      const themesList = orderThemes(
        state.themes && state.themes.length > 0
          ? state.themes
          : [{ id: "default", name: "Default", is_user: false }],
      );
      const activeLabel = tStr("caelmark.menu.active_check", null, "Active");
      themesList.forEach((t) => {
        const active = (cfg.color_theme || "default") === t.id;
        const displayName = themeDisplayName(t);
        candidates.push({
          badge: "Theme",
          title: `Theme: ${displayName}`,
          sub: active ? activeLabel : t.id,
          kind: "theme",
          run: () => {
            const themeLink = document.getElementById("theme-css");
            if (themeLink) {
              themeLink.href = `/theme.css?id=${encodeURIComponent(t.id)}&v=${Date.now()}`;
            }
            updateConfig({ color_theme: t.id });
            if (state.has_mermaid) {
              setTimeout(() => renderMermaid(), 60);
            }
            closeCommandPalette(true);
            announce(`Color theme: ${displayName}`);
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
      list.innerHTML = `<div class="palette-empty">${escapeHtml(tStr("common.palette.no_results", null, "No matching results."))}</div>`;
      input.removeAttribute("aria-activedescendant");
      if (status)
        status.textContent = tStr("common.palette.no_results_status", null, "No matching results");
      return;
    }

    list.innerHTML = paletteFilteredItems
      .map((item, idx) => {
        const selected = idx === paletteSelectedIndex;
        return `<button class="palette-item ${selected ? "selected" : ""}" id="pal-opt-${idx}" type="button" role="option" tabindex="-1" aria-selected="${selected ? "true" : "false"}" data-pal-idx="${idx}">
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
      status.textContent = tStr(
        "common.palette.result_count",
        { count: paletteFilteredItems.length },
        `${paletteFilteredItems.length} ${paletteFilteredItems.length === 1 ? "result" : "results"}`,
      );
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
          <input id="palette-input" type="text" placeholder="${escapeHtml(tStr("common.palette.placeholder", null, "Type to search commands, themes, or headings…"))}" value="${escapeHtml(initialPrefix)}" autocomplete="off" spellcheck="false" role="combobox" aria-label="${escapeHtml(tStr("common.a11y.command_palette", null, "Command palette"))}" aria-expanded="true" aria-controls="palette-list" aria-autocomplete="list">
          <div class="palette-hint" aria-hidden="true">
            <span><code>#</code> ${escapeHtml(tStr("common.palette.hint_headings", null, "headings"))}</span>
            <span><code>@</code> ${escapeHtml(tStr("common.palette.hint_themes", null, "themes"))}</span>
            <span><code>&gt;</code> ${escapeHtml(tStr("common.palette.hint_commands", null, "commands"))}</span>
            <span><code>Ctrl+Enter</code> open file in new tab</span>
          </div>
        </div>
        <div class="palette-list" id="palette-list" role="listbox" aria-label="${escapeHtml(tStr("common.a11y.command_palette_results", null, "Command palette results"))}"></div>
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
        const appDialog = document.getElementById("app-dialog-modal");
        if (appDialog && !appDialog.classList.contains("hidden")) {
          resolveAppDialog(activeAppDialogCancelId);
          return;
        }
        const copyNotice = document.getElementById("copy-notice-modal");
        if (copyNotice && !copyNotice.classList.contains("hidden")) {
          closeCopyNoticeModal();
          return;
        }
        const slideDeck = document.getElementById("slide-deck");
        if (slideDeck && !slideDeck.classList.contains("hidden")) {
          if (slideDeckGrid) {
            slideDeckGrid = false;
            renderSlideDeck();
          } else {
            closeSlideDeck();
          }
          return;
        }
        const diffModal = document.getElementById("diff-modal");
        if (diffModal && !diffModal.classList.contains("hidden")) {
          closeDiffModal();
          return;
        }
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
        if (zenMode) {
          setZenMode(false);
          return;
        }
      }
      if (activeModalEl) {
        if (activeModalEl.id === "slide-deck") {
          const total = slideDeckSlides.length;
          if (e.key === "g" || e.key === "G") {
            e.preventDefault();
            slideDeckGrid = !slideDeckGrid;
            renderSlideDeck();
          } else if (e.key === "n" || e.key === "N") {
            e.preventDefault();
            slideDeckShowNotes = !slideDeckShowNotes;
            renderSlideDeck();
          } else if (!slideDeckGrid && total > 0) {
            const dirSign = isRtl() ? -1 : 1;
            let delta = 0;
            if (e.key === "ArrowRight") {
              delta = dirSign;
            } else if (e.key === "ArrowLeft") {
              delta = -dirSign;
            } else if (e.key === " " || e.key === "PageDown") {
              delta = 1;
            } else if (e.key === "PageUp") {
              delta = -1;
            }
            if (delta !== 0) {
              e.preventDefault();
              const nextIdx = slideDeckIndex + delta;
              if (nextIdx >= 0 && nextIdx < total) {
                slideDeckIndex = nextIdx;
                renderSlideDeck();
              }
            } else if (e.key === "Home") {
              e.preventDefault();
              slideDeckIndex = 0;
              renderSlideDeck();
            } else if (e.key === "End") {
              e.preventDefault();
              slideDeckIndex = total - 1;
              renderSlideDeck();
            }
          }
        }
        return;
      }
      const inEditor = Boolean(editorTextarea && document.activeElement === editorTextarea);
      const inEditorArea =
        inEditor ||
        Boolean(
          editorFindBar &&
            document.activeElement instanceof Node &&
            editorFindBar.contains(document.activeElement),
        );
      const inEditable =
        e.target instanceof HTMLElement &&
        Boolean(e.target.closest("input, textarea, select, [contenteditable]"));
      if (e.key === "F6" && !e.ctrlKey && !e.altKey && !e.metaKey) {
        e.preventDefault();
        const isVisiblyLaidOut = (el) =>
          !!(el && el.getClientRects && el.getClientRects().length > 0);
        const regions = [];
        const tb = document.getElementById("toolbar");
        if (
          !zenMode &&
          tb &&
          !document.body.classList.contains("toolbar-hidden") &&
          isVisiblyLaidOut(tb)
        ) {
          const btn = tb.querySelector("button:not([disabled])");
          if (btn) regions.push({ el: btn, label: "Toolbar" });
        }
        const sb = document.getElementById("toc-sidebar");
        if (!zenMode && sb && !sb.classList.contains("closed") && isVisiblyLaidOut(sb)) {
          const focusEl = sb.querySelector('[tabindex="0"], button, input');
          if (focusEl) regions.push({ el: focusEl, label: "Sidebar" });
        }
        if (editorTextarea && viewMode !== "read" && isVisiblyLaidOut(editorTextarea)) {
          regions.push({ el: editorTextarea, label: "Editor" });
        }
        const rp = document.getElementById("reader-pane");
        if (rp && viewMode !== "edit" && !state.is_empty && isVisiblyLaidOut(rp)) {
          regions.push({ el: rp, label: "Preview" });
        }
        const es = document.getElementById("empty-state");
        if (es && state.is_empty && isVisiblyLaidOut(es)) {
          regions.push({ el: es, label: "Start page" });
        }
        const sbar = document.getElementById("status-bar");
        if (!zenMode && sbar && !sbar.classList.contains("hidden") && isVisiblyLaidOut(sbar)) {
          const sbtn = sbar.querySelector("button:not(.hidden):not([disabled])");
          if (sbtn) regions.push({ el: sbtn, label: "Status bar" });
        }
        if (regions.length > 0) {
          const cur = document.activeElement;
          const curIdx = regions.findIndex(
            (r) =>
              r.el === cur ||
              (r.el.closest &&
                cur &&
                r.el
                  .closest(
                    "#toolbar, #toc-sidebar, #editor-pane, #reader-pane, #empty-state, #status-bar",
                  )
                  ?.contains(cur)),
          );
          const delta = e.shiftKey ? -1 : 1;
          const next = regions[(curIdx + delta + regions.length) % regions.length];
          next.el.focus({ preventScroll: true });
          announce(next.label);
        }
        return;
      }
      if (ctrl && !e.shiftKey && key === "m" && !state.is_empty && viewMode !== "read") {
        e.preventDefault();
        editorTabMovesFocus = !editorTabMovesFocus;
        editorEscArmed = false;
        const msg = editorTabMovesFocus
          ? tStr("caelmark.toast.tab_moves_focus", null, "Tab key moves focus")
          : tStr("caelmark.toast.tab_indents_text", null, "Tab key indents text");
        showToast(msg);
        return;
      }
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
      if (inEditor && ctrl && e.shiftKey && key === "v") {
        forcePlainPaste = true;
        if (forcePlainPasteTimer) clearTimeout(forcePlainPasteTimer);
        forcePlainPasteTimer = setTimeout(() => {
          forcePlainPaste = false;
          forcePlainPasteTimer = 0;
        }, 500);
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
        const slideDeck = document.getElementById("slide-deck");
        if (slideDeck && !slideDeck.classList.contains("hidden")) {
          if (slideDeckGrid) {
            slideDeckGrid = false;
            renderSlideDeck();
          } else {
            closeSlideDeck();
          }
          return;
        }
        const diffModal = document.getElementById("diff-modal");
        if (diffModal && !diffModal.classList.contains("hidden")) {
          closeDiffModal();
          return;
        }
        const palette = document.getElementById("palette-modal");
        if (palette && !palette.classList.contains("hidden")) {
          closeCommandPalette(true);
        } else {
          openCommandPalette();
        }
        return;
      }
      if (ctrl && e.shiftKey && key === "f" && !state.is_empty) {
        e.preventDefault();
        openWorkspaceSearch();
        return;
      }
      if (ctrl && e.shiftKey && key === "l" && !state.is_empty) {
        e.preventDefault();
        toggleSidebarTab("links");
        return;
      }
      if (e.ctrlKey && e.altKey && !e.shiftKey && key === "z" && !state.is_empty) {
        e.preventDefault();
        toggleZenMode();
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
      if (e.key === "F5" && e.shiftKey && !e.ctrlKey && !e.altKey && !state.is_empty) {
        e.preventDefault();
        openSlideDeck();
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
          stepZoom(e.deltaY < 0 ? 10 : -10, { debounceIpc: true });
        }
      },
      { passive: false },
    );
  }

  const rawBlockSigMap = new WeakMap();

  function hashStringPair(str) {
    let h1 = 0x811c9dc5;
    let h2 = 0x01000193;
    for (let i = 0; i < str.length; i++) {
      const c = str.charCodeAt(i);
      h1 ^= c;
      h1 = Math.imul(h1, 0x01000193) >>> 0;
      h2 ^= (c + i) & 0xffff;
      h2 = Math.imul(h2, 0x85ebca6b) >>> 0;
    }
    return `${h1.toString(16)}:${h2.toString(16)}:${str.length}`;
  }

  function computeNodeSignature(node) {
    if (node.nodeType === Node.ELEMENT_NODE) {
      // Compact 64-bit pair hash instead of retaining full `outerHTML` strings in memory.
      const normalized = node.outerHTML.replace(/\sdata-sourcepos="[^"]*"/g, "");
      return `E:${hashStringPair(normalized)}`;
    }
    return `N:${node.nodeType}:${hashStringPair(node.nodeValue || "")}`;
  }

  function tryReuseAndSync(oldNode, newNode, oldSigFn, newSig) {
    if (oldSigFn(oldNode) !== newSig) return false;
    if (oldNode.nodeType !== Node.ELEMENT_NODE || newNode.nodeType !== Node.ELEMENT_NODE) {
      return true;
    }
    const liveTarget =
      oldNode.classList.contains("table-wrap") && oldNode.firstElementChild
        ? oldNode.firstElementChild
        : oldNode;
    const liveSpEls = liveTarget.querySelectorAll("[data-sourcepos]");
    const freshSpEls = newNode.querySelectorAll("[data-sourcepos]");
    if (liveSpEls.length !== freshSpEls.length) {
      return false;
    }
    const freshSp = newNode.getAttribute("data-sourcepos");
    if (freshSp !== liveTarget.getAttribute("data-sourcepos")) {
      if (freshSp === null) liveTarget.removeAttribute("data-sourcepos");
      else liveTarget.setAttribute("data-sourcepos", freshSp);
    }
    for (let i = 0; i < liveSpEls.length; i++) {
      const nextVal = freshSpEls[i].getAttribute("data-sourcepos");
      if (nextVal !== null && liveSpEls[i].getAttribute("data-sourcepos") !== nextVal) {
        liveSpEls[i].setAttribute("data-sourcepos", nextVal);
      }
    }
    return true;
  }

  function patchDocumentContent(docContent, htmlBody) {
    const tpl = document.createElement("template");
    tpl.innerHTML = htmlBody;
    const oldNodes = Array.from(docContent.childNodes);
    const newNodes = Array.from(tpl.content.childNodes);
    const newSigCache = new Array(newNodes.length);

    const getNewSig = (idx) => {
      if (newSigCache[idx] === undefined) {
        newSigCache[idx] = computeNodeSignature(newNodes[idx]);
      }
      return newSigCache[idx];
    };

    const getOldSig = (node) => {
      let cached = rawBlockSigMap.get(node);
      if (cached === undefined) {
        cached = computeNodeSignature(node);
        rawBlockSigMap.set(node, cached);
      }
      return cached;
    };

    let head = 0;
    while (
      head < oldNodes.length &&
      head < newNodes.length &&
      tryReuseAndSync(oldNodes[head], newNodes[head], getOldSig, getNewSig(head))
    ) {
      head++;
    }

    let oldTail = oldNodes.length;
    let newTail = newNodes.length;
    while (
      oldTail > head &&
      newTail > head &&
      tryReuseAndSync(
        oldNodes[oldTail - 1],
        newNodes[newTail - 1],
        getOldSig,
        getNewSig(newTail - 1),
      )
    ) {
      oldTail--;
      newTail--;
    }

    if (head === oldTail && head === newTail) {
      return [];
    }

    const anchor = oldTail < oldNodes.length ? oldNodes[oldTail] : null;
    for (let i = head; i < oldTail; i++) {
      oldNodes[i].remove();
    }
    const inserted = [];
    const frag = document.createDocumentFragment();
    for (let i = head; i < newTail; i++) {
      const node = newNodes[i];
      rawBlockSigMap.set(node, getNewSig(i));
      inserted.push(node);
      frag.appendChild(node);
    }
    docContent.insertBefore(frag, anchor);
    return inserted;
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
    if (typeof payload.remote_image_count === "number") {
      state.remote_image_count = payload.remote_image_count;
    }
    if (typeof payload.word_count === "number") {
      state.word_count = payload.word_count;
    }
    if (typeof payload.reading_minutes === "number") {
      state.reading_minutes = payload.reading_minutes;
    }
    if (typeof payload.file_bytes === "number") {
      state.file_bytes = payload.file_bytes;
    }
    if (typeof payload.render_time_us === "number") {
      state.render_time_us = payload.render_time_us;
    }

    const htmlBody = payload.html_body || "";
    if (htmlBody.includes('class="sy-')) {
      ensureSyntaxCssLoaded();
    }
    const docContent = document.getElementById("doc-content");
    let focusedTaskLine = null;
    if (
      docContent &&
      document.activeElement instanceof HTMLElement &&
      docContent.contains(document.activeElement) &&
      document.activeElement.matches("input.task-list-item-checkbox[data-task-line]")
    ) {
      focusedTaskLine = document.activeElement.getAttribute("data-task-line");
    }
    let insertedNodes = [];
    if (docContent) {
      if (viewMode === "split") lockScrollSync("editor");
      insertedNodes = patchDocumentContent(docContent, htmlBody);
    }
    invalidateSourceposCache();
    renderFrontmatter();
    const nextTocSig = JSON.stringify(state.toc || []);
    const sidebar = document.getElementById("toc-sidebar");
    const editingWsFilter =
      document.activeElement instanceof HTMLElement && document.activeElement.id === "ws-filter";
    if (
      nextTocSig !== lastTocSignature &&
      !editingWsFilter &&
      sidebar &&
      (state.config.sidebar_tab || "outline") === "outline"
    ) {
      lastTocSignature = nextTocSig;
      renderToc();
    } else if (nextTocSig !== lastTocSignature) {
      lastTocSignature = nextTocSig;
    }
    renderDocStats();
    if (insertedNodes.length > 0) {
      enhanceHeadingAnchors(insertedNodes);
      enhanceCodeBlocks(insertedNodes);
      enhanceTaskCheckboxes(insertedNodes);
      localizeMarkdownAlerts(insertedNodes);
      applyDocumentContentBidi(insertedNodes);
      wrapResponsiveTables(insertedNodes);
      markZoomableMedia(insertedNodes);
    }
    if (focusedTaskLine && docContent) {
      const nextCb = docContent.querySelector(
        `input.task-list-item-checkbox[data-task-line="${focusedTaskLine}"]`,
      );
      if (nextCb instanceof HTMLElement) {
        nextCb.focus({ preventScroll: true });
      }
    }
    renderRemoteImagesBanner();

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
      if (findRehighlightTimer) clearTimeout(findRehighlightTimer);
      findRehighlightTimer = setTimeout(() => {
        findRehighlightTimer = 0;
        const bar = document.getElementById("find-bar");
        if (bar && !bar.classList.contains("hidden")) {
          runFind(document.getElementById("find-input")?.value || "");
        }
      }, 250);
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
      backlinksList = null;
      renderConflictBanner();
      renderStatusBar();
      updateDocumentTitle();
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
    if (editModeFlushTimer) {
      clearTimeout(editModeFlushTimer);
      editModeFlushTimer = 0;
    }
    if (typeof payload.raw_markdown === "string") {
      state.raw_markdown = payload.raw_markdown;
      rawMarkdownLoaded = true;
      if (editorInitialized) {
        savedBaselineLf = normalizeLf(payload.raw_markdown);
      }
    } else {
      state.raw_markdown = "";
      rawMarkdownLoaded = false;
    }
    const nextLf =
      typeof payload.raw_markdown === "string" ? normalizeLf(payload.raw_markdown) : "";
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
    if (sourceMode) {
      if (rawMarkdownLoaded) renderSourceView();
      else ensureRawMarkdown(() => renderSourceView());
    }
    if (editorInitialized && editorTextarea && payload.force_update_editor) {
      const selStart = editorTextarea.selectionStart;
      const selEnd = editorTextarea.selectionEnd;
      const prevScroll = editorTextarea.scrollTop;
      editorTextarea.value = nextLf;
      editorTextarea.setSelectionRange(
        Math.min(selStart, nextLf.length),
        Math.min(selEnd, nextLf.length),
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
    activeAccentPrefsApi?.sync({ effectiveTheme: next || effectiveTheme() });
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

  window.__caelmarkUserFonts = (payload) => {
    if (!payload || typeof payload !== "object") return;
    cachedUserFonts = payload;
    syncUserFontFaces(cachedUserFonts.faces);
    const prefs = document.getElementById("prefs-modal");
    if (prefs && !prefs.classList.contains("hidden") && prefsTab === "reading") {
      renderPrefsModal();
    }
  };

  window.__caelmarkThemesReloaded = (payload) => {
    if (!payload || typeof payload !== "object") return;
    if (Array.isArray(payload.themes)) state.themes = payload.themes;
    state.theme_warnings = Array.isArray(payload.warnings) ? payload.warnings : [];
    const activeTheme = state.config?.color_theme || "default";
    const themeLink = document.getElementById("theme-css");
    if (themeLink) {
      themeLink.href = `/theme.css?id=${encodeURIComponent(activeTheme)}&v=${Date.now()}`;
    }
    const customLink = document.getElementById("custom-css");
    if (customLink) {
      customLink.href = `/custom.css?v=${Date.now()}`;
    }
    window.CaelUI?.clearAccentPreviewCss?.();
    if (state.has_mermaid) {
      setTimeout(() => renderMermaid(), 60);
    }
    const prefs = document.getElementById("prefs-modal");
    if (prefs && !prefs.classList.contains("hidden") && prefsTab === "appearance") {
      renderPrefsModal();
      const status = document.getElementById("pref-themes-status");
      if (status) {
        status.textContent = tStr("common.prefs.theme.reloaded", null, "Themes reloaded.");
      }
    }
  };

  window.__caelmarkAccentCssUpdated = (css) => {
    if (typeof css !== "string") return;
    let styleEl = document.getElementById("user-accent-css");
    if (!styleEl) {
      styleEl = document.createElement("style");
      styleEl.id = "user-accent-css";
      const customLink = document.getElementById("custom-css");
      if (customLink && customLink.parentNode) {
        customLink.parentNode.insertBefore(styleEl, customLink);
      } else {
        document.head.appendChild(styleEl);
      }
    }
    styleEl.textContent = css;
    window.CaelUI?.clearAccentPreviewCss?.();
    activeAccentPrefsApi?.sync({
      accentLight: state.config?.accent_light || "default",
      accentDark: state.config?.accent_dark || "default",
      effectiveTheme: effectiveTheme(),
    });
    if (state.has_mermaid) {
      setTimeout(() => renderMermaid(), 60);
    }
  };

  window.__caelmarkThemeStatus = (message) => {
    if (typeof message !== "string") return;
    const status = document.getElementById("pref-themes-status");
    if (status) {
      status.textContent = stripFontControlChars(message.replace(BIDI_CONTROL_FONT_RE, ""));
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
    if (linkPreviewCache.size >= 128 && !linkPreviewCache.has(payload.href)) {
      const oldestKey = linkPreviewCache.keys().next().value;
      if (oldestKey !== undefined) linkPreviewCache.delete(oldestKey);
    }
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

  window.__caelmarkRawMarkdown = (payload) => {
    if (!payload) return;
    if (payload.tab_id !== activeTabId() || payload.seq !== rawMarkdownReqSeq) return;
    if (typeof payload.raw_markdown === "string") {
      state.raw_markdown = payload.raw_markdown;
      rawMarkdownLoaded = true;
    }
    if (typeof payload.saved_baseline_lf === "string") {
      savedBaselineLf = normalizeLf(payload.saved_baseline_lf);
    }
    if (typeof payload.dirty === "boolean") {
      state.dirty = payload.dirty;
    }
    const cbs = rawMarkdownCallbacks.splice(0, rawMarkdownCallbacks.length);
    for (const fn of cbs) {
      try {
        fn();
      } catch (_) {}
    }
  };

  window.__caelmarkShowDialog = (spec) => {
    openAppDialog(spec);
  };

  window.__caelmarkHistoryCleared = (payload) => {
    state.config.recent_files = [];
    if (payload && typeof payload.restore_session === "boolean") {
      state.config.restore_session = payload.restore_session;
    }
    if (payload && typeof payload.remember_scroll_position === "boolean") {
      state.config.remember_scroll_position = payload.remember_scroll_position;
    }
    state.can_back = false;
    state.can_forward = false;
    renderToolbar();
    if (state.is_empty) {
      renderEmptyState();
    }
    if (activePopover && activePopover.kind === "menu_file") {
      openPopover("menu_file", activePopover.anchorId);
    }
    const prefs = document.getElementById("prefs-modal");
    if (prefs && !prefs.classList.contains("hidden")) {
      renderPrefsModal();
    }
    if (payload && payload.message) {
      showToast(payload.message);
    }
  };

  window.__caelmarkJumpToLine = (lineNum, findQuery) => {
    jumpToLine(lineNum, findQuery || "");
  };

  window.__caelmarkTaskToggled = (payload) => {
    if (!payload) return;
    // Invalidate any in-flight preview response rendered before this task toggle.
    previewReqSeq++;
    if (typeof payload.raw_markdown === "string") {
      state.raw_markdown = payload.raw_markdown;
      rawMarkdownLoaded = true;
    }
    if (typeof payload.saved_baseline_lf === "string") {
      savedBaselineLf = normalizeLf(payload.saved_baseline_lf);
    }
    if (typeof payload.dirty === "boolean") {
      state.dirty = payload.dirty;
    }
    if (editorInitialized && editorTextarea && typeof payload.raw_markdown === "string") {
      const nextLf = normalizeLf(payload.raw_markdown);
      if (editorTextarea.value !== nextLf) {
        editorTextarea.value = nextLf;
        updateEditorGutterFast();
        updateEditorStatus();
      }
    }
    patchPreviewDom(payload, true);
    updateDocumentTitle();
    renderToolbar();
    renderTabBar();
    if (sourceMode) {
      if (rawMarkdownLoaded) renderSourceView();
      else ensureRawMarkdown(() => renderSourceView());
    }
  };

  window.__caelmarkInsertImage = (relPath) => {
    if (!relPath || !editorTextarea) return;
    const alt = "image";
    const md = `![${alt}](${relPath})`;
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    replaceEditorRange(start, end, md, start + 2, start + 2 + alt.length);
    showToast(tStr("caelmark.toast.saved_image", { path: relPath }, `Saved image to ${relPath}`));
  };

  window.__caelmarkInsertImages = (relPaths, skipped = 0) => {
    if (!Array.isArray(relPaths) || relPaths.length === 0 || !editorTextarea) return;
    if (relPaths.length === 1 && !skipped) {
      window.__caelmarkInsertImage(relPaths[0]);
      return;
    }
    const md = relPaths.map((p) => `![image](${p})`).join("\n");
    const start = editorTextarea.selectionStart;
    const end = editorTextarea.selectionEnd;
    replaceEditorRange(start, end, md, start + md.length, start + md.length);
    const note = skipped > 0 ? ` (${skipped} skipped)` : "";
    const imagesLabel = tStr(
      "caelmark.count.images",
      { count: relPaths.length },
      `${relPaths.length} ${relPaths.length === 1 ? "image" : "images"}`,
    );
    showToast(
      `${tStr("caelmark.toast.inserted_images", { images: imagesLabel }, `Inserted ${imagesLabel}`)}${note}`,
    );
  };

  window.__caelmarkSlideNotes = (payload) => {
    if (!payload || !Array.isArray(payload.notes)) return;
    slideDeckNotes = payload.notes;
    const deck = document.getElementById("slide-deck");
    if (deck && !deck.classList.contains("hidden") && slideDeckShowNotes) {
      renderSlideDeck();
    }
  };

  window.__caelmarkDiffResult = (payload) => {
    openDiffModal(payload);
  };

  window.__caelmarkDiffFilePicked = (info) => {
    if (!info || !info.path) return;
    diffState.compareFilePath = info.path;
    diffState.compareFileName = info.name || info.path;
    requestDiffModal("compare", { preserve: true, baselineKind: "file" });
  };

  window.__caelmarkWorkspaceSearch = (payload) => {
    if (!payload || payload.seq !== wsSearchSeq) return;
    wsSearchLoading = false;
    wsSearchResult = payload.result || null;
    const box = document.getElementById("ws-search-results");
    if (box) renderWorkspaceSearchResults(box);
    if (wsSearchResult) {
      const n = safeInt(wsSearchResult.total_matches, 0);
      const files = Array.isArray(wsSearchResult.files) ? wsSearchResult.files.length : 0;
      announce(
        n === 0
          ? `No matches found for ${wsSearchResult.query || ""}`
          : `${n}${wsSearchResult.truncated ? " plus" : ""} ${n === 1 ? "match" : "matches"} in ${files} ${files === 1 ? "file" : "files"}`,
      );
    }
  };

  window.__caelmarkCompletionTargets = (payload) => {
    acTargetsLoading = false;
    acTargetsLoaded = true;
    if (!payload) return;
    acTargets = {
      files: Array.isArray(payload.files) ? payload.files : [],
      images: Array.isArray(payload.images) ? payload.images : [],
    };
    if (acContext && (acContext.kind === "file" || acContext.kind === "image")) {
      refreshAutocomplete();
    }
  };

  window.__caelmarkFileHeadings = (payload) => {
    if (!payload || payload.seq !== acHeadingSeq || !payload.target_path) return;
    const list = Array.isArray(payload.headings) ? payload.headings : [];
    acHeadingCache.set(payload.target_path, list);
    if (acContext && acContext.kind === "anchor" && acContext.filePart === payload.target_path) {
      refreshAutocomplete();
    }
  };

  window.__caelmarkHtmlPasteConverted = (payload) => {
    if (!payload || !pendingHtmlPaste || payload.seq !== pendingHtmlPaste.seq) return;
    const req = pendingHtmlPaste;
    pendingHtmlPaste = null;
    if (!editorTextarea || editorTextarea.value !== req.snapshot) return;
    const converted =
      payload.ok && typeof payload.markdown === "string" && payload.markdown.trim().length > 0
        ? payload.markdown
        : req.plainFallback;
    if (!converted) return;
    replaceEditorRange(
      req.start,
      req.end,
      converted,
      req.start + converted.length,
      req.start + converted.length,
    );
    if (payload.ok && payload.markdown && payload.markdown.trim().length > 0) {
      announce("Pasted formatted Markdown");
    }
  };

  window.__caelmarkAuditResult = (payload) => {
    if (!payload || payload.request_id !== linkAuditReqId) return;
    linkAuditLoading = false;
    linkAuditReport = payload.report || null;
    const box = document.getElementById("links-audit-results");
    if (box) renderLinkAuditResults(box);
    if (linkAuditReport) {
      const n = Array.isArray(linkAuditReport.findings) ? linkAuditReport.findings.length : 0;
      announce(
        n === 0
          ? "Link audit complete: no broken links or missing images found"
          : `Link audit complete: ${n} ${n === 1 ? "issue" : "issues"} found`,
      );
    }
  };

  window.__caelmarkBacklinks = (hits) => {
    backlinksLoading = false;
    backlinksList = Array.isArray(hits) ? hits : [];
    const wrap = document.getElementById("backlinks-section");
    if (wrap) renderBacklinksContent(wrap);
  };

  window.__caelmarkMetrics = (metrics) => {
    latestMemMetrics = metrics || null;
    updateStatusBarMetrics();
  };

  window.__caelmarkToast = (message) => {
    showToast(message);
  };

  window.__caelmarkWorkspaceTree = (tree) => {
    workspaceTree = tree;
    workspaceLoaded = true;
    workspaceLoading = false;

    if (tree && tree.root_path && state.file_path) {
      let rootTrim = tree.root_path;
      while (rootTrim.endsWith("/") || rootTrim.endsWith("\\")) {
        rootTrim = rootTrim.slice(0, -1);
      }
      const rootLower = rootTrim.toLowerCase();
      const fileLower = state.file_path.toLowerCase();
      if (fileLower.startsWith(rootLower)) {
        let rel = state.file_path.slice(tree.root_path.length);
        while (rel.startsWith("/") || rel.startsWith("\\")) {
          rel = rel.slice(1);
        }
        rel = rel.replace(/\\/g, "/");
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
        rootEl.innerHTML = `<span>${escapeHtml(tree.root_name || tStr("caelmark.sidebar.workspace_fallback", null, "Workspace"))}</span>${badgeHtml}`;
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
    updateStatusBarMetrics();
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

  window.__caelmarkI18nUpdated = (payload) => {
    if (!payload || typeof payload !== "object") return;
    state.i18n = payload;
    if (typeof payload.config_language === "string") {
      state.config.language = payload.config_language;
    }
    if (window.CaelI18n && typeof window.CaelI18n.init === "function") {
      window.CaelI18n.init(payload);
    } else {
      const dir =
        String(payload.dir || "")
          .trim()
          .toLowerCase() === "rtl"
          ? "rtl"
          : "ltr";
      if (typeof payload.active_locale === "string" && payload.active_locale) {
        document.documentElement.lang = payload.active_locale;
      }
      document.documentElement.dir = dir;
    }

    updateDocumentTitle();
    renderToolbar();
    renderTabBar();
    renderStatusBar();
    lastRemoteBannerCount = -1;
    renderRemoteImagesBanner();
    renderConflictBanner();

    if (state.is_empty) {
      renderEmptyState();
    } else {
      const skipLink = document.getElementById("skip-link");
      if (skipLink) {
        skipLink.textContent =
          viewMode === "edit"
            ? "Skip to Markdown editor"
            : tStr("caelmark.a11y.skip_to_document", null, "Skip to document content");
      }
      // Refresh find bar placeholders/labels in place without clearing query or focus.
      const findInput = document.getElementById("find-input");
      if (findInput) {
        findInput.setAttribute(
          "placeholder",
          tStr("caelmark.find.placeholder", null, "Find in page…"),
        );
        findInput.setAttribute(
          "aria-label",
          tStr("caelmark.a11y.find_in_page", null, "Find in page"),
        );
      }
      const findPrev = document.getElementById("find-prev");
      if (findPrev) {
        findPrev.setAttribute(
          "title",
          tStr("caelmark.find.prev_title", null, "Previous (Shift+Enter)"),
        );
        findPrev.setAttribute(
          "aria-label",
          tStr("caelmark.a11y.previous_match", null, "Previous match"),
        );
      }
      const findNext = document.getElementById("find-next");
      if (findNext) {
        findNext.setAttribute("title", tStr("caelmark.find.next_title", null, "Next (Enter)"));
        findNext.setAttribute("aria-label", tStr("caelmark.a11y.next_match", null, "Next match"));
      }
      const findClose = document.getElementById("find-close");
      if (findClose) {
        findClose.setAttribute("title", tStr("caelmark.find.close_title", null, "Close (Esc)"));
        findClose.setAttribute(
          "aria-label",
          tStr("caelmark.a11y.close_find_bar", null, "Close find bar"),
        );
      }
      // Refresh editor find bar chrome in place without touching #editor-textarea.
      if (editorFindBar) {
        const edFindIn = editorFindBar.querySelector("#ed-find-input");
        if (edFindIn)
          edFindIn.setAttribute("placeholder", tStr("caelmark.find.placeholder", null, "Find…"));
        const edRepIn = editorFindBar.querySelector("#ed-replace-input");
        if (edRepIn)
          edRepIn.setAttribute(
            "placeholder",
            tStr("caelmark.find.replace_placeholder", null, "Replace…"),
          );
        const edCase = editorFindBar.querySelector("#ed-find-case");
        if (edCase) {
          const mc = tStr("caelmark.a11y.match_case", null, "Match case");
          edCase.setAttribute("title", mc);
          edCase.setAttribute("aria-label", mc);
        }
        const edPrev = editorFindBar.querySelector("#ed-find-prev");
        if (edPrev) {
          edPrev.setAttribute("title", tStr("caelmark.find.prev_title", null, "Previous match"));
          edPrev.setAttribute(
            "aria-label",
            tStr("caelmark.a11y.previous_match", null, "Previous match"),
          );
        }
        const edNext = editorFindBar.querySelector("#ed-find-next");
        if (edNext) {
          edNext.setAttribute("title", tStr("caelmark.find.next_title", null, "Next match"));
          edNext.setAttribute("aria-label", tStr("caelmark.a11y.next_match", null, "Next match"));
        }
        const edClose = editorFindBar.querySelector("#ed-find-close");
        if (edClose) {
          edClose.setAttribute("title", tStr("caelmark.find.close_title", null, "Close (Esc)"));
          edClose.setAttribute(
            "aria-label",
            tStr("caelmark.a11y.close_find_bar", null, "Close find and replace"),
          );
        }
        const edRepOne = editorFindBar.querySelector("#ed-replace-one");
        if (edRepOne) edRepOne.textContent = tStr("caelmark.find.replace", null, "Replace");
        const edRepAll = editorFindBar.querySelector("#ed-replace-all");
        if (edRepAll) edRepAll.textContent = tStr("caelmark.find.replace_all", null, "Replace All");
      }

      // Preserve active sidebar filter/search focus across re-render.
      const activeEl = document.activeElement;
      const savedSidebarFocus =
        activeEl instanceof HTMLInputElement &&
        (activeEl.id === "ws-filter" || activeEl.id === "ws-search-input")
          ? { id: activeEl.id, start: activeEl.selectionStart, end: activeEl.selectionEnd }
          : null;
      renderToc();
      if (savedSidebarFocus) {
        const restored = document.getElementById(savedSidebarFocus.id);
        if (restored instanceof HTMLInputElement) {
          restored.focus({ preventScroll: true });
          if (
            typeof savedSidebarFocus.start === "number" &&
            typeof savedSidebarFocus.end === "number"
          ) {
            restored.setSelectionRange(savedSidebarFocus.start, savedSidebarFocus.end);
          }
        }
      }

      renderFrontmatter();
      localizeMarkdownAlerts();
      applyDocumentContentBidi();
      if (sourceMode && rawMarkdownLoaded) {
        renderSourceView();
      }
    }

    if (activePopover) {
      const savedPopReturnAnchorId = popoverReturnAnchorId;
      const savedPopReturnFocus = popoverReturnFocus;
      openPopover(activePopover.kind, activePopover.anchorId, false);
      popoverReturnAnchorId = savedPopReturnAnchorId;
      popoverReturnFocus = savedPopReturnFocus;
    }
    const prefsModal = document.getElementById("prefs-modal");
    if (prefsModal && !prefsModal.classList.contains("hidden")) {
      renderPrefsModal(false);
    }
    const aboutModal = document.getElementById("about-modal");
    if (aboutModal && !aboutModal.classList.contains("hidden")) {
      const desc = aboutModal.querySelector(".about-desc");
      if (desc) {
        desc.textContent = tStr(
          "caelmark.app.description",
          null,
          "Fast, offline Markdown viewer and editor with live split preview, syntax highlighting, math equations, diagrams, diff, link audit, slide deck, and PDF/HTML export.",
        );
      }
      const closeBtn = aboutModal.querySelector("#about-close");
      if (closeBtn)
        closeBtn.setAttribute(
          "aria-label",
          tStr("common.a11y.close_about", null, "Close about dialog"),
        );
      const repoBtn = aboutModal.querySelector("#btn-about-repo");
      if (repoBtn)
        repoBtn.textContent = tStr("common.about.github_repo", null, "GitHub Repository");
      const licLink = aboutModal.querySelector("#link-about-license");
      if (licLink) licLink.textContent = tStr("common.about.mit_license", null, "MIT License");
      syncUpdateButtonState(aboutModal);
      if (updateCheckInFlight) {
        const statusBox = aboutModal.querySelector("#about-update-status");
        if (statusBox) {
          statusBox.className = "about-update-status";
          statusBox.textContent = tStr(
            "common.about.checking_github",
            null,
            "Checking GitHub Releases…",
          );
        }
      } else if (lastUpdateResult) {
        renderUpdateStatus(aboutModal, lastUpdateResult);
      }
    }
    const paletteModal = document.getElementById("palette-modal");
    if (paletteModal && !paletteModal.classList.contains("hidden")) {
      const palInput = paletteModal.querySelector("#palette-input");
      if (palInput) {
        palInput.setAttribute(
          "placeholder",
          tStr("common.palette.placeholder", null, "Type to search commands, themes, or headings…"),
        );
        palInput.setAttribute(
          "aria-label",
          tStr("common.a11y.command_palette", null, "Command palette"),
        );
      }
      const palList = paletteModal.querySelector("#palette-list");
      if (palList) {
        palList.setAttribute(
          "aria-label",
          tStr("common.a11y.command_palette_results", null, "Command palette results"),
        );
      }
      renderPaletteResults();
    }
    const slideDeck = document.getElementById("slide-deck");
    if (slideDeck && !slideDeck.classList.contains("hidden")) {
      renderSlideDeck();
    }
    scheduleStatusBarAlignment();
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
          }),
        );
      } catch (_) {}
    }
  });

  // Boot
  applyConfigStyles();
  renderToolbar();
  renderTabBar();
  renderStatusBar();
  syncMetricsPolling();
  document.addEventListener("visibilitychange", () => syncMetricsPolling());
  wireShortcuts();
  wireContextMenu();
  wireSidebarResizer();
  document.getElementById("skip-link")?.addEventListener("click", (e) => {
    e.preventDefault();
    if (state.is_empty) {
      document.getElementById("empty-state")?.focus({ preventScroll: true });
      return;
    }
    if (viewMode === "edit" && editorTextarea) {
      editorTextarea.focus({ preventScroll: true });
      return;
    }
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
    // Seed pre-enhancement block signatures only when booting straight into Split/Edit mode
    // (Read mode stays zero-overhead; switching Read->Split triggers a fresh sourcepos render).
    if (viewMode !== "read") {
      const bootDocEl = document.getElementById("doc-content");
      if (bootDocEl) {
        for (const child of bootDocEl.childNodes) {
          rawBlockSigMap.set(child, computeNodeSignature(child));
        }
      }
    }
    enhanceHeadingAnchors();
    enhanceCodeBlocks();
    enhanceTaskCheckboxes();
    localizeMarkdownAlerts();
    applyDocumentContentBidi();
    wrapResponsiveTables();
    markZoomableMedia();
    wireDocumentLinks();
    wireTocScrollSpy();
    if (state.has_math) renderMath();
    if (state.has_mermaid && !isExportPdfMode) renderMermaid();
    if (state.external_conflict) renderConflictBanner();
    renderRemoteImagesBanner();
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
      try {
        const bootParams = new URLSearchParams(window.location.search);
        const lineParam = safeInt(bootParams.get("line"), 0);
        const qParam = bootParams.get("q") || "";
        if (lineParam > 0 || qParam) {
          requestAnimationFrame(() => {
            jumpToLine(lineParam, qParam);
          });
        } else if (window.location.hash) {
          const targetId = window.location.hash.slice(1);
          requestAnimationFrame(() => {
            scrollToAnchor(targetId, false);
          });
        } else {
          const scrollParam = bootParams.get("scroll");
          if (scrollParam !== null) {
            const y = Number(scrollParam);
            const pane = document.getElementById("reader-pane");
            if (pane && Number.isFinite(y) && y > 0) {
              requestAnimationFrame(() => {
                pane.scrollTop = y;
              });
            }
          }
        }
      } catch (_) {}
    }
  }

  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      postIpc("app_ready");
    });
  });

  // Headless CLI `--export-pdf` readiness handshake: waits for KaTeX, Mermaid, fonts, and images.
  try {
    const bootQs = new URLSearchParams(window.location.search);
    if (bootQs.get("export_pdf") === "1") {
      const waitTasks = [];
      if (document.fonts?.ready) {
        waitTasks.push(document.fonts.ready.catch(() => {}));
      }
      if (state.has_mermaid && window.mermaid) {
        const forceLight = (state.config.print || {}).force_light !== false;
        waitTasks.push(renderMermaid(forceLight ? "default" : undefined).catch(() => {}));
      }
      const imgs = Array.from(document.querySelectorAll("#doc-content img"));
      for (const img of imgs) {
        if (!img.complete) {
          waitTasks.push(
            new Promise((resolve) => {
              img.addEventListener("load", resolve, { once: true });
              img.addEventListener("error", resolve, { once: true });
              setTimeout(resolve, 4000);
            }),
          );
        }
      }
      Promise.all(waitTasks).then(() => {
        requestAnimationFrame(() => {
          requestAnimationFrame(() => {
            postIpc("pdf_export_ready");
          });
        });
      });
    }
  } catch (_) {}
})();
