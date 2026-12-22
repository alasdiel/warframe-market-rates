(() => {
  "use strict";

  const API_BASE =
    typeof window !== "undefined" && window.__WFM_API_BASE__
      ? String(window.__WFM_API_BASE__).replace(/\/+$/, "")
      : "";

  function apiUrl(path) {
    const clean = String(path || "").replace(/^\.?\//, "");
    return API_BASE ? `${API_BASE}/${clean}` : `./${clean}`;
  }

  const STARTER_PRIME_SETS = [
    "wisp_prime_set",
    "gauss_prime_set",
    "glaive_prime_set",
    "nikana_prime_set",
    "mesa_prime_set",
  ];

  const STATIC_PINS_KEY = "wfm_static_pins";
  const STATIC_PRESETS_KEY = "wfm_static_presets";
  const STATIC_TRADE_LOG_KEY = "wfm_static_trade_log";

  const MOD_COSTS = {
    common: { endoPerUnit: 10, creditsPerUnit: 483 },
    uncommon: { endoPerUnit: 20, creditsPerUnit: 966 },
    rare: { endoPerUnit: 30, creditsPerUnit: 1449 },
    legendary: { endoPerUnit: 40, creditsPerUnit: 1932 },
  };

  const state = {
    activeTab: "farm",
    activeFarmMode: "missions",
    farm: [],
    farmRelics: [],
    ownedMap: new Map(),
    activeScannerSubTab: "scanner",
    selectedPresetId: null,
    staticMode: false,
    staticMeta: null,
    staticTrades: null,
    staticWatchlistBase: [],
    staticCatalog: null,
    staticItemsCache: new Map(),
    catalogTagsMap: new Map(),
    analyticsCache: {
      ingame: { ducats: null, endo: null, relics: null },
      online: { ducats: null, endo: null, relics: null },
      all: { ducats: null, endo: null, relics: null },
    },
    health: {
      ok: true,
      rps: 1.5,
      user_agent: "",
      catalog_count: 0,
    },
    watchlist: [],
    watchlistMap: new Map(),
    spreads: [],
    arbitrage: [],
    valuations: [],
    presets: [],
    tradeLog: {
      trades: [],
      summary: {
        total_trades: 0,
        total_units: 0,
        total_cost_plat: 0,
        total_revenue_plat: 0,
        total_profit_plat: 0,
        avg_roi_pct: 0,
        win_rate_pct: 0,
      },
    },
    catalysts: {
      occurrences: [],
      statuses: [],
    },
    stream: {
      state: "stopped",
      activeSubscriptions: 0,
      eventSource: null,
      refreshTimer: null,
    },
    requests: {
      farm: { id: 0, ctrl: null },
      spreads: { id: 0, ctrl: null },
      arbitrage: { id: 0, ctrl: null },
      valuations: { id: 0, ctrl: null },
      inspectorOrders: { id: 0, ctrl: null },
      inspectorStats: { id: 0, ctrl: null },
      catalog: { id: 0, ctrl: null },
      tradeAutocomplete: { id: 0, ctrl: null },
    },
    expandedSets: new Set(),
    scanBusy: false,
    scanAbortController: null,
    scanTimer: null,
    inspector: {
      open: false,
      triggerEl: null,
      urlName: null,
      itemName: null,
      rank: -1,
      subtype: null,
      amberStars: null,
      cyanStars: null,
      variantLabel: null,
      avg90d: null,
      vs90d: null,
      trendDelta: null,
      recurrenceHints: [],
      status: "ingame",
      window: "90days",
      orders: [],
      fetchedAt: null,
    },
  };

  const els = {
    tabCountFarm: document.getElementById("tab-count-farm"),
    viewFarm: document.getElementById("view-farm"),
    farmSubtabButtons: Array.from(document.querySelectorAll("[data-farm-mode]")),
    farmSyncDropsBtn: document.getElementById("farm-sync-drops-btn"),
    farmScanAllBtn: document.getElementById("farm-scan-all-btn"),
    farmSeed90dBtn: document.getElementById("farm-seed-90d-btn"),
    farmCountLabel: document.getElementById("farm-count-label"),
    farmStatus: document.getElementById("farm-status"),
    farmCategory: document.getElementById("farm-category"),
    farmTableWrap: document.getElementById("farm-table-wrap"),
    farmThead: document.getElementById("farm-thead"),
    farmTbody: document.getElementById("farm-tbody"),
    spreadBudget: document.getElementById("spread-budget"),
    inspectorOwnedDec: document.getElementById("inspector-owned-dec"),
    inspectorOwnedVal: document.getElementById("inspector-owned-val"),
    inspectorOwnedInc: document.getElementById("inspector-owned-inc"),
    liveStreamPill: document.getElementById("live-stream-pill"),
    liveStreamStatus: document.getElementById("live-stream-status"),
    liveStreamBtn: document.getElementById("live-stream-btn"),
    liveStreamBtnLabel: document.getElementById("live-stream-btn-label"),
    healthRps: document.getElementById("health-rps"),
    healthCatalog: document.getElementById("health-catalog"),
    refreshCatalogBtn: document.getElementById("refresh-catalog-btn"),
    toastRegion: document.getElementById("toast-region"),
    workspaceLayout: document.getElementById("workspace-layout"),

    tabButtons: Array.from(document.querySelectorAll(".tab-btn")),
    tabCountSpreads: document.getElementById("tab-count-spreads"),
    tabCountArbitrage: document.getElementById("tab-count-arbitrage"),
    tabCountValuations: document.getElementById("tab-count-valuations"),
    tabCountTrades: document.getElementById("tab-count-trades"),
    tabCountWatchlist: document.getElementById("tab-count-watchlist"),
    tabCountCatalysts: document.getElementById("tab-count-catalysts"),

    viewSpreads: document.getElementById("view-spreads"),
    viewArbitrage: document.getElementById("view-arbitrage"),
    viewValuations: document.getElementById("view-valuations"),
    viewTrades: document.getElementById("view-trades"),
    viewScanner: document.getElementById("view-scanner"),
    viewCatalysts: document.getElementById("view-catalysts"),

    subtabButtons: Array.from(document.querySelectorAll("[data-scanner-subtab]")),
    subtabScanner: document.getElementById("subtab-scanner"),
    subtabWatchlist: document.getElementById("subtab-watchlist"),
    subviewScanner: document.getElementById("subview-scanner"),
    subviewWatchlist: document.getElementById("subview-watchlist"),

    // Spreads
    spreadStatus: document.getElementById("spread-status"),
    spreadQty: document.getElementById("spread-qty"),
    spreadMinProfit: document.getElementById("spread-min-profit"),
    spreadMinRoi: document.getElementById("spread-min-roi"),
    spreadMinOrders: document.getElementById("spread-min-orders"),
    spreadTag: document.getElementById("spread-tag"),
    spreadQuery: document.getElementById("spread-query"),
    spreadSort: document.getElementById("spread-sort"),
    spreadWatchlistOnly: document.getElementById("spread-watchlist-only"),
    spreadFiltersToggle: document.getElementById("spread-filters-toggle"),
    spreadFiltersReset: document.getElementById("spread-filters-reset"),
    spreadAdvancedFilters: document.getElementById("spread-advanced-filters"),
    spreadsSummary: document.getElementById("spreads-summary"),
    exportSpreadsCsvBtn: document.getElementById("export-spreads-csv-btn"),
    exportSpreadsJsonBtn: document.getElementById("export-spreads-json-btn"),
    spreadsEmpty: document.getElementById("spreads-empty"),
    spreadsTableWrap: document.getElementById("spreads-table-wrap"),
    spreadsTbody: document.getElementById("spreads-tbody"),

    // Arbitrage
    arbStatus: document.getElementById("arb-status"),
    arbMinProfit: document.getElementById("arb-min-profit"),
    arbMinRoi: document.getElementById("arb-min-roi"),
    arbQuery: document.getElementById("arb-query"),
    arbSort: document.getElementById("arb-sort"),
    arbIncludeIncomplete: document.getElementById("arb-include-incomplete"),
    arbWatchlistOnly: document.getElementById("arb-watchlist-only"),
    arbitrageSummary: document.getElementById("arbitrage-summary"),
    exportArbCsvBtn: document.getElementById("export-arb-csv-btn"),
    exportArbJsonBtn: document.getElementById("export-arb-json-btn"),
    arbitrageEmpty: document.getElementById("arbitrage-empty"),
    arbitrageTableWrap: document.getElementById("arbitrage-table-wrap"),
    arbitrageTbody: document.getElementById("arbitrage-tbody"),

    // Valuations
    valKindTabs: document.getElementById("val-kind-tabs"),
    valKindButtons: Array.from(document.querySelectorAll("#val-kind-tabs [data-val-kind]")),
    valKind: document.getElementById("val-kind"),
    valStatus: document.getElementById("val-status"),
    valRarityField: document.getElementById("val-rarity-field"),
    valRarity: document.getElementById("val-rarity"),
    valMinProfitField: document.getElementById("val-min-profit-field"),
    valMinProfit: document.getElementById("val-min-profit"),
    valEndoCostField: document.getElementById("val-endo-cost-field"),
    valEndoCost: document.getElementById("val-endo-cost"),
    valQuery: document.getElementById("val-query"),
    valWatchlistWrap: document.getElementById("val-watchlist-wrap"),
    valWatchlistOnly: document.getElementById("val-watchlist-only"),
    valuationsSummary: document.getElementById("valuations-summary"),
    valuationsEmpty: document.getElementById("valuations-empty"),
    valuationsTableWrap: document.getElementById("valuations-table-wrap"),
    valuationsThead: document.getElementById("valuations-thead"),
    valuationsTbody: document.getElementById("valuations-tbody"),

    // Trade Log
    tradesModeNote: document.getElementById("trades-mode-note"),
    tradeSumProfit: document.getElementById("trade-sum-profit"),
    tradeSumRoi: document.getElementById("trade-sum-roi"),
    tradeSumWinrate: document.getElementById("trade-sum-winrate"),
    tradeSumCount: document.getElementById("trade-sum-count"),
    tradeLogForm: document.getElementById("trade-log-form"),
    tradeUrlName: document.getElementById("trade-url-name"),
    tradeItemDropdown: document.getElementById("trade-item-dropdown"),
    tradeItemHint: document.getElementById("trade-item-hint"),
    tradeVariantLabel: document.getElementById("trade-variant-label"),
    tradeStrategy: document.getElementById("trade-strategy"),
    tradeBuyPlat: document.getElementById("trade-buy-plat"),
    tradeSellPlat: document.getElementById("trade-sell-plat"),
    tradeQuantity: document.getElementById("trade-quantity"),
    tradeNotes: document.getElementById("trade-notes"),
    tradeFormPreview: document.getElementById("trade-form-preview"),
    tradesEmpty: document.getElementById("trades-empty"),
    tradesTableWrap: document.getElementById("trades-table-wrap"),
    tradeLogTbody: document.getElementById("trade-log-tbody"),

    // Scanner & Presets
    presetPills: document.getElementById("preset-pills"),
    presetNameInput: document.getElementById("preset-name-input"),
    savePresetBtn: document.getElementById("save-preset-btn"),
    scanForm: document.getElementById("scan-form"),
    scanMode: document.getElementById("scan-mode"),
    scanTagField: document.getElementById("scan-tag-field"),
    scanTag: document.getElementById("scan-tag"),
    scanQueryField: document.getElementById("scan-query-field"),
    scanQuery: document.getElementById("scan-query"),
    scanItemsField: document.getElementById("scan-items-field"),
    scanItemsInput: document.getElementById("scan-items-input"),
    scanLimit: document.getElementById("scan-limit"),
    scanMaxTargets: document.getElementById("scan-max-targets"),
    scanTtl: document.getElementById("scan-ttl"),
    scanSetsOnlyWrap: document.getElementById("scan-sets-only-wrap"),
    scanSetsOnly: document.getElementById("scan-sets-only"),
    scanIncludeParts: document.getElementById("scan-include-parts"),
    scanIncludeStats: document.getElementById("scan-include-stats"),
    scanForceRefresh: document.getElementById("scan-force-refresh"),
    scanEtaBadge: document.getElementById("scan-eta-badge"),
    scanEtaDetail: document.getElementById("scan-eta-detail"),
    runScanBtn: document.getElementById("run-scan-btn"),
    runScanLabel: document.getElementById("run-scan-label"),
    cancelScanBtn: document.getElementById("cancel-scan-btn"),

    scanReport: document.getElementById("scan-report"),
    reportDuration: document.getElementById("report-duration"),
    reportAlert: document.getElementById("report-alert"),
    reportMetrics: document.getElementById("report-metrics"),
    reportErrorsWrap: document.getElementById("report-errors-wrap"),
    reportErrorsList: document.getElementById("report-errors-list"),

    exportWatchlistBtn: document.getElementById("export-watchlist-btn"),
    importWatchlistBtn: document.getElementById("import-watchlist-btn"),
    importWatchlistFile: document.getElementById("import-watchlist-file"),
    importWatchlistText: document.getElementById("import-watchlist-text"),
    importWatchlistTextBtn: document.getElementById("import-watchlist-text-btn"),
    pinStarterSetsBtn: document.getElementById("pin-starter-sets-btn"),
    catalogSearchInput: document.getElementById("catalog-search-input"),
    catalogSearchTag: document.getElementById("catalog-search-tag"),
    catalogSetsOnly: document.getElementById("catalog-sets-only"),
    catalogResultsWrap: document.getElementById("catalog-results-wrap"),
    catalogResultsList: document.getElementById("catalog-results-list"),
    watchlistCountLabel: document.getElementById("watchlist-count-label"),
    watchlistEmpty: document.getElementById("watchlist-empty"),
    watchlistTableWrap: document.getElementById("watchlist-table-wrap"),
    watchlistTbody: document.getElementById("watchlist-tbody"),

    // Catalysts
    catalystsSummaryBadge: document.getElementById("catalysts-summary-badge"),
    catalystsStatus: document.getElementById("catalysts-status"),
    syncCatalystsBtn: document.getElementById("sync-catalysts-btn"),
    catalystsStatusTbody: document.getElementById("catalysts-status-tbody"),
    catalystForm: document.getElementById("catalyst-form"),
    catKey: document.getElementById("cat-key"),
    catTitle: document.getElementById("cat-title"),
    catCategory: document.getElementById("cat-category"),
    catStartedAt: document.getElementById("cat-started-at"),
    catEndedAt: document.getElementById("cat-ended-at"),
    catTags: document.getElementById("cat-tags"),
    catSlugs: document.getElementById("cat-slugs"),
    catNotes: document.getElementById("cat-notes"),
    catSubmitBtn: document.getElementById("cat-submit-btn"),
    catalystsManualWrap: document.getElementById("catalysts-manual-wrap"),
    catalystsManualList: document.getElementById("catalysts-manual-list"),

    // Inspector
    inspectorPanel: document.getElementById("inspector-panel"),
    inspectorTitle: document.getElementById("inspector-title"),
    inspectorSlug: document.getElementById("inspector-slug"),
    inspectorVariant: document.getElementById("inspector-variant"),
    inspectorMetaBadges: document.getElementById("inspector-meta-badges"),
    inspectorCloseBtn: document.getElementById("inspector-close-btn"),
    inspectorFetchedAt: document.getElementById("inspector-fetched-at"),
    inspectorLogTradeBtn: document.getElementById("inspector-log-trade-btn"),
    inspectorPinBtn: document.getElementById("inspector-pin-btn"),
    inspectorRefreshBtn: document.getElementById("inspector-refresh-btn"),
    inspectorBookMeta: document.getElementById("inspector-book-meta"),
    inspectorBuysTbody: document.getElementById("inspector-buys-tbody"),
    inspectorSellsTbody: document.getElementById("inspector-sells-tbody"),
    inspectorRankCalcSection: document.getElementById("inspector-rank-calc-section"),
    calcRankPair: document.getElementById("calc-rank-pair"),
    calcModRarity: document.getElementById("calc-mod-rarity"),
    calcEndoCost: document.getElementById("calc-endo-cost"),
    calcPrices: document.getElementById("calc-prices"),
    calcEndo: document.getElementById("calc-endo"),
    calcCredits: document.getElementById("calc-credits"),
    calcNetMargin: document.getElementById("calc-net-margin"),
    calcPlatPerEndo: document.getElementById("calc-plat-per-endo"),
    calcNote: document.getElementById("calc-note"),
    inspectorWindow: document.getElementById("inspector-window"),
    inspectorRank: document.getElementById("inspector-rank"),
    inspectorStatsRefreshBtn: document.getElementById("inspector-stats-refresh-btn"),
    statMedian: document.getElementById("stat-median"),
    statAvg: document.getElementById("stat-avg"),
    statRange: document.getElementById("stat-range"),
    statVol: document.getElementById("stat-vol"),
    statChange: document.getElementById("stat-change"),
    trendChartSvg: document.getElementById("trend-chart-svg"),
    inspectorStatsNote: document.getElementById("inspector-stats-note"),
  };

  function esc(value) {
    return String(value ?? "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function fmtNum(v, digits = 0) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "n/a";
    const num = Number(v);
    return digits > 0 ? num.toFixed(digits).replace(/\.0$/, "") : String(Math.round(num));
  }

  function fmtInt(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "n/a";
    return Math.round(Number(v)).toLocaleString();
  }

  function fmtPlat(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "n/a";
    return `${Math.round(Number(v))}p`;
  }

  function fmtSignedPlat(v) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "n/a";
    const n = Math.round(Number(v));
    return `${n > 0 ? "+" : ""}${n}p`;
  }

  function fmtPct(v, signed = false) {
    if (v === null || v === undefined || Number.isNaN(Number(v))) return "n/a";
    const n = Number(v);
    const prefix = signed && n > 0 ? "+" : "";
    return `${prefix}${n.toFixed(1)}%`;
  }

  function fmtTimeAgo(epochSec) {
    if (!epochSec) return "Never";
    const diff = Math.max(0, Math.floor(Date.now() / 1000) - Number(epochSec));
    if (diff < 60) return `${diff}s ago`;
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return `${Math.floor(diff / 86400)}d ago`;
  }

  function capitalizeWord(s) {
    const t = String(s || "").trim();
    if (!t) return "";
    return t.charAt(0).toUpperCase() + t.slice(1).toLowerCase();
  }

  function prefersReducedMotion() {
    return (
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    );
  }

  function beginRequest(key) {
    const slot = state.requests[key];
    if (slot.ctrl) {
      slot.ctrl.abort();
    }
    slot.id += 1;
    const ctrl = new AbortController();
    slot.ctrl = ctrl;
    return { id: slot.id, signal: ctrl.signal };
  }

  function isCurrentRequest(key, id) {
    return state.requests[key]?.id === id;
  }

  function abortRequest(key) {
    const slot = state.requests[key];
    if (!slot) return;
    if (slot.ctrl) {
      slot.ctrl.abort();
      slot.ctrl = null;
    }
    slot.id += 1;
  }

  const toastCleanupFns = new WeakMap();

  function removeToast(toast) {
    if (!toast) return;
    const cleanup = toastCleanupFns.get(toast);
    if (cleanup) cleanup();
    if (toast.isConnected) toast.remove();
  }

  function setStatus(msg, tone = "normal", options = {}) {
    const text = String(msg || "").trim();
    if (!text || !els.toastRegion) return;

    const safeTone = tone === "error" ? "error" : tone === "success" ? "success" : "normal";
    const lastToast = els.toastRegion.lastElementChild;
    if (lastToast && lastToast.dataset.msg === text && lastToast.dataset.tone === safeTone) {
      return;
    }

    while (els.toastRegion.children.length >= 4) {
      const oldestNonError = Array.from(els.toastRegion.children).find(
        (el) => el.dataset.tone !== "error"
      );
      removeToast(oldestNonError || els.toastRegion.firstElementChild);
    }

    const toast = document.createElement("div");
    toast.className = `toast is-${safeTone}`;
    toast.setAttribute("role", safeTone === "error" ? "alert" : "status");
    toast.setAttribute("aria-live", safeTone === "error" ? "assertive" : "polite");
    toast.dataset.msg = text;
    toast.dataset.tone = safeTone;

    const msgEl = document.createElement("p");
    msgEl.className = "toast-msg";
    msgEl.textContent = text;

    const closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "toast-close";
    closeBtn.setAttribute("aria-label", "Dismiss notification");
    closeBtn.innerHTML = `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M4 4L12 12M12 4L4 12" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" /></svg>`;

    toast.appendChild(msgEl);
    toast.appendChild(closeBtn);

    let durationMs = null;
    if (typeof options.durationMs === "number" && Number.isFinite(options.durationMs) && options.durationMs >= 0) {
      durationMs = options.durationMs;
    } else if (safeTone !== "error") {
      durationMs = 4500;
    }

    let timerId = null;
    let remaining = durationMs ?? 0;
    let startedAt = 0;
    let paused = false;

    const dismiss = () => removeToast(toast);

    const startTimer = () => {
      if (durationMs === null) return;
      clearTimeout(timerId);
      startedAt = Date.now();
      timerId = setTimeout(dismiss, remaining);
    };

    const pauseTimer = () => {
      if (durationMs === null || paused || timerId === null) return;
      clearTimeout(timerId);
      timerId = null;
      remaining = Math.max(0, remaining - (Date.now() - startedAt));
      paused = true;
    };

    const resumeTimer = () => {
      if (durationMs === null || !paused) return;
      paused = false;
      if (remaining <= 0) dismiss();
      else startTimer();
    };

    toastCleanupFns.set(toast, () => {
      clearTimeout(timerId);
      timerId = null;
    });

    closeBtn.addEventListener("click", dismiss);
    if (durationMs !== null) {
      toast.addEventListener("mouseenter", pauseTimer);
      toast.addEventListener("mouseleave", resumeTimer);
      toast.addEventListener("focusin", pauseTimer);
      toast.addEventListener("focusout", (e) => {
        if (!toast.contains(e.relatedTarget)) {
          resumeTimer();
        }
      });
      startTimer();
    }

    els.toastRegion.appendChild(toast);
  }

  async function apiJson(url, opts = {}) {
    const res = await fetch(url, opts);
    const text = await res.text();
    let body = {};
    if (text) {
      try {
        body = JSON.parse(text);
      } catch {
        body = { error: text };
      }
    }
    if (!res.ok) {
      const err = new Error(body.error || `Request failed (HTTP ${res.status})`);
      err.status = res.status;
      err.code = body.code || null;
      err.retryAfterSeconds =
        body.retry_after_seconds !== undefined && body.retry_after_seconds !== null
          ? Number(body.retry_after_seconds)
          : null;
      throw err;
    }
    return body;
  }

  function pinIconSvg(pinned) {
    if (pinned) {
      return `<svg class="btn-icon" width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M8 1.5L10 5.6L14.5 6.2L11.2 9.4L12 13.9L8 11.8L4 13.9L4.8 9.4L1.5 6.2L6 5.6L8 1.5Z"/></svg>`;
    }
    return `<svg class="btn-icon" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M8 1.5L10 5.6L14.5 6.2L11.2 9.4L12 13.9L8 11.8L4 13.9L4.8 9.4L1.5 6.2L6 5.6L8 1.5Z" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>`;
  }

  function chevronSvg() {
    return `<svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M6 3.5L10.5 8L6 12.5" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  }

  // P1.4 Pure Client-Side Whisper Formatter & Clipboard Helper
  function formatWhisper({ side, ingameName, itemName, platinum, rank, subtype, amberStars, cyanStars }) {
    const variantParts = [];
    if (rank !== null && rank !== undefined && rank !== "" && Number(rank) >= 0) {
      variantParts.push(`rank ${Number(rank)}`);
    }
    if (subtype) {
      const sub = capitalizeWord(subtype);
      if (sub) variantParts.push(sub);
    }
    const hasAmber = amberStars !== null && amberStars !== undefined && amberStars !== "";
    const hasCyan = cyanStars !== null && cyanStars !== undefined && cyanStars !== "";
    if (hasAmber || hasCyan) {
      variantParts.push(`${Number(amberStars ?? 0)}A / ${Number(cyanStars ?? 0)}C`);
    }
    const suffix = variantParts.length > 0 ? ` (${variantParts.join(", ")})` : "";
    const verb = side === "buy" ? "sell" : "buy";
    return `/w ${ingameName} Hi! I want to ${verb}: "${itemName}${suffix}" for ${Math.round(Number(platinum))} platinum. (warframe.market)`;
  }

  async function copyTextToClipboard(text, btnEl = null) {
    let copied = false;
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      try {
        await navigator.clipboard.writeText(text);
        copied = true;
      } catch {
        copied = false;
      }
    }
    if (!copied) {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.position = "fixed";
      ta.style.left = "-9999px";
      ta.style.top = "-9999px";
      document.body.appendChild(ta);
      ta.select();
      try {
        copied = document.execCommand("copy");
      } catch {
        copied = false;
      } finally {
        document.body.removeChild(ta);
      }
    }
    if (copied) {
      if (btnEl) {
        const orig = btnEl.dataset.origLabel || btnEl.textContent;
        btnEl.dataset.origLabel = orig;
        btnEl.textContent = "Copied";
        setTimeout(() => {
          if (btnEl.isConnected) btnEl.textContent = orig;
        }, 1600);
      }
      setStatus(`Copied whisper: ${text}`, "success");
    } else {
      setStatus("Clipboard write blocked. Copy manually from order details.", "error");
    }
    return copied;
  }

  async function downloadBlob(blob, filename) {
    if (typeof window !== "undefined" && window.__TAURI__?.core?.invoke) {
      const content = await blob.text();
      const savedPath = await window.__TAURI__.core.invoke("save_export_file", {
        filename,
        content,
      });
      return savedPath;
    }
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    return null;
  }

  function csvEscape(val) {
    if (val === null || val === undefined) return "";
    const s = String(val);
    if (/[",\n\r]/.test(s)) {
      return `"${s.replace(/"/g, '""')}"`;
    }
    return s;
  }

  function staticSpreadsToCsv(rows) {
    const header = [
      "url_name",
      "item_name",
      "variant_label",
      "rank",
      "subtype",
      "amber_stars",
      "cyan_stars",
      "best_buy",
      "best_sell",
      "spread_plat",
      "executable_spread_plat",
      "roi_pct",
      "buy_order_count",
      "sell_order_count",
      "buy_quantity",
      "sell_quantity",
      "volume_48h",
      "avg_price_48h",
      "avg_price_90d",
      "price_vs_90d_pct",
      "outlier_warning",
      "fetched_at",
    ].join(",");
    const lines = rows.map((op) =>
      [
        op.url_name,
        op.item_name,
        op.variant_label ?? "",
        op.rank,
        op.subtype ?? "",
        op.amber_stars ?? "",
        op.cyan_stars ?? "",
        op.best_buy,
        op.best_sell,
        op.spread_plat,
        op.executable_spread_plat,
        op.roi_pct,
        op.buy_order_count,
        op.sell_order_count,
        op.buy_quantity,
        op.sell_quantity,
        op.volume_48h ?? "",
        op.avg_price_48h ?? "",
        op.avg_price_90d ?? "",
        op.price_vs_90d_pct ?? "",
        Boolean(op.outlier_warning),
        op.fetched_at ?? "",
      ]
        .map(csvEscape)
        .join(",")
    );
    return `${[header, ...lines].join("\n")}\n`;
  }

  function staticArbitrageToCsv(rows) {
    const header = [
      "set_url_name",
      "set_name",
      "complete",
      "parts_buy_cost_plat",
      "parts_bid_cost_plat",
      "set_best_sell",
      "set_best_buy",
      "profit_plat",
      "roi_pct",
      "instant_profit_plat",
      "instant_roi_pct",
      "missing_parts",
      "parts_summary",
      "fetched_at",
    ].join(",");
    const lines = rows.map((op) => {
      const missing = Array.isArray(op.missing_parts) ? op.missing_parts.join("; ") : "";
      const summary = Array.isArray(op.parts)
        ? op.parts
            .map((p) => `${p.quantity}x ${p.part_url_name}:${p.unit_min_sell_plat ?? "missing"}`)
            .join("; ")
        : "";
      return [
        op.set_url_name,
        op.set_name,
        Boolean(op.complete),
        op.parts_buy_cost_plat ?? "",
        op.parts_bid_cost_plat ?? "",
        op.set_best_sell ?? "",
        op.set_best_buy ?? "",
        op.profit_plat ?? "",
        op.roi_pct ?? "",
        op.instant_profit_plat ?? "",
        op.instant_roi_pct ?? "",
        missing,
        summary,
        op.fetched_at ?? "",
      ]
        .map(csvEscape)
        .join(",");
    });
    return `${[header, ...lines].join("\n")}\n`;
  }

  // LocalStorage Helpers for Static Mode
  function readJsonStorage(key, fallback) {
    try {
      const raw = window.localStorage.getItem(key);
      if (!raw) return fallback;
      return JSON.parse(raw);
    } catch {
      return fallback;
    }
  }

  function writeJsonStorage(key, value) {
    try {
      window.localStorage.setItem(key, JSON.stringify(value));
    } catch {
      // Ignore storage quota/privacy errors in static mode.
    }
  }

  function readStaticPins() {
    const parsed = readJsonStorage(STATIC_PINS_KEY, null);
    return {
      added: parsed && typeof parsed.added === "object" && parsed.added ? parsed.added : {},
      removed: Array.isArray(parsed?.removed) ? parsed.removed : [],
    };
  }

  function writeStaticPins(pins) {
    writeJsonStorage(STATIC_PINS_KEY, pins);
  }

  function mergeStaticWatchlist() {
    const pins = readStaticPins();
    const removedSet = new Set(pins.removed);
    const bySlug = new Map();

    for (const item of state.staticWatchlistBase) {
      if (removedSet.has(item.url_name)) continue;
      bySlug.set(item.url_name, item);
    }

    const catalogBySlug = new Map();
    if (Array.isArray(state.staticCatalog)) {
      for (const c of state.staticCatalog) {
        catalogBySlug.set(c.url_name, c);
      }
    }

    for (const [slug, category] of Object.entries(pins.added)) {
      if (removedSet.has(slug) || bySlug.has(slug)) continue;
      const cat = catalogBySlug.get(slug);
      const tags = Array.isArray(cat?.tags) ? cat.tags : [];
      bySlug.set(slug, {
        url_name: slug,
        item_name: cat?.item_name || slug,
        category: category || "custom",
        tags,
        is_set: tags.some((t) => String(t).toLowerCase() === "set") || slug.endsWith("_set"),
        added_at: Math.floor(Date.now() / 1000),
        last_scanned_at: null,
        order_count: 0,
      });
    }

    return Array.from(bySlug.values());
  }

  function getItemTags(urlName) {
    const fromWatch = state.watchlistMap.get(urlName)?.tags;
    if (Array.isArray(fromWatch) && fromWatch.length > 0) return fromWatch;
    const fromSpread = state.spreads.find((s) => s.url_name === urlName)?.tags;
    if (Array.isArray(fromSpread) && fromSpread.length > 0) return fromSpread;
    const fromCatalogMap = state.catalogTagsMap.get(urlName);
    if (Array.isArray(fromCatalogMap) && fromCatalogMap.length > 0) return fromCatalogMap;
    if (Array.isArray(state.staticCatalog)) {
      const cat = state.staticCatalog.find((c) => c.url_name === urlName);
      if (Array.isArray(cat?.tags)) return cat.tags;
    }
    return [];
  }

  function applyStaticModeUi(meta) {
    els.healthRps.textContent = `Snapshot · ${fmtTimeAgo(meta.generated_at)}`;
    els.healthCatalog.textContent = `${state.health.catalog_count.toLocaleString()} catalog items`;

    els.refreshCatalogBtn.disabled = true;
    const refreshSpan = els.refreshCatalogBtn.querySelector("span");
    if (refreshSpan) refreshSpan.textContent = "Static Snapshot";
    els.refreshCatalogBtn.title =
      "GitHub Pages static snapshot mode. Run cargo run -p wfm-web locally for live refreshes.";

    els.liveStreamBtn.disabled = true;
    els.liveStreamBtnLabel.textContent = "Live Stream";
    els.liveStreamStatus.textContent = "Live Stream: Static";
    els.liveStreamPill.classList.remove("is-connected", "is-connecting", "is-error");

    els.runScanBtn.disabled = true;
    els.cancelScanBtn.hidden = true;
    els.runScanLabel.textContent = "Static Snapshot (Read-Only)";
    els.scanEtaBadge.textContent = "GitHub Pages Snapshot";
    els.scanEtaDetail.textContent =
      "Pre-scanned via GitHub Actions. Run cargo run -p wfm-web locally for live on-demand scans.";

    els.syncCatalystsBtn.disabled = true;
    els.catSubmitBtn.disabled = true;
    els.catalystsStatus.textContent = "Static snapshot baseline (read-only).";
    els.tradesModeNote.textContent = "Browser localStorage ledger";

    els.inspectorRefreshBtn.hidden = true;
    els.inspectorStatsRefreshBtn.hidden = true;

    if (meta.last_scan_report) {
      renderScanReport(meta.last_scan_report);
    }
    setStatus(
      `Viewing static snapshot generated ${fmtTimeAgo(meta.generated_at)} (${Number(
        meta.scanned_items_count ?? 0
      )} items).`,
      "normal"
    );
  }

  // Health & Catalysts Upfront Load
  async function loadHealth() {
    try {
      const data = await apiJson(apiUrl("./api/health"));
      state.staticMode = false;
      state.health.ok = Boolean(data.ok);
      state.health.rps = Number(data.rps) > 0 ? Number(data.rps) : 1.5;
      state.health.catalog_count = Number(data.catalog_count ?? 0);
      els.healthRps.textContent = `${state.health.rps.toFixed(1).replace(/\.0$/, "")} req/s`;
      els.healthCatalog.textContent = `${state.health.catalog_count.toLocaleString()} catalog items`;
      els.tradesModeNote.textContent = "SQLite portfolio ledger";
      updateScanEta();
      return;
    } catch (err) {
      if (API_BASE) {
        state.staticMode = false;
        state.health.ok = false;
        els.healthRps.textContent = "Backend offline";
        setStatus(`Desktop backend connection error (${API_BASE}): ${err.message}`, "error");
        return;
      }
      // No live backend detected — try static GitHub Pages snapshot.
    }

    try {
      const meta = await apiJson("./snapshot/meta.json");
      state.staticMode = true;
      state.staticMeta = meta;
      state.health.ok = Boolean(meta.ok);
      state.health.rps = Number(meta.rps) > 0 ? Number(meta.rps) : 1.5;
      state.health.catalog_count = Number(meta.catalog_count ?? 0);

      const [trades, watchlist] = await Promise.all([
        apiJson("./snapshot/trades.json"),
        apiJson("./snapshot/watchlist.json"),
      ]);
      state.staticTrades = trades;
      state.staticWatchlistBase = Array.isArray(watchlist) ? watchlist : [];
      applyStaticModeUi(meta);
    } catch (err) {
      setStatus(`Health check warning: ${err.message}`, "error");
    }
  }

  async function refreshCatalog() {
    if (state.staticMode) return false;
    els.refreshCatalogBtn.disabled = true;
    setStatus("Refreshing full catalog from warframe.market v2...");
    try {
      const res = await apiJson(apiUrl("./api/items/refresh"), { method: "POST" });
      setStatus(
        `Catalog updated: ${Number(res.saved ?? 0).toLocaleString()} items saved locally.`,
        "success"
      );
      await loadHealth();
      if (els.catalogSearchInput.value.trim()) {
        await searchCatalog();
      }
      return true;
    } catch (err) {
      setStatus(`Catalog refresh failed: ${err.message}`, "error");
      return false;
    } finally {
      els.refreshCatalogBtn.disabled = false;
    }
  }

  // Tabs
  function switchScannerSubTab(subName) {
    const target = subName === "watchlist" ? "watchlist" : "scanner";
    state.activeScannerSubTab = target;
    for (const btn of els.subtabButtons) {
      const active = btn.dataset.scannerSubtab === target;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("tabindex", active ? "0" : "-1");
    }
    if (els.subviewScanner) els.subviewScanner.hidden = target !== "scanner";
    if (els.subviewWatchlist) els.subviewWatchlist.hidden = target !== "watchlist";
    if (target === "watchlist") {
      loadWatchlist();
    } else {
      loadPresets();
      updateScanEta();
    }
  }

  function switchTab(tabName, scannerSubTab = null) {
    state.activeTab = tabName;
    for (const btn of els.tabButtons) {
      const active = btn.dataset.tab === tabName;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("tabindex", active ? "0" : "-1");
    }
    if (els.viewFarm) els.viewFarm.hidden = tabName !== "farm";
    els.viewSpreads.hidden = tabName !== "spreads";
    els.viewArbitrage.hidden = tabName !== "arbitrage";
    els.viewValuations.hidden = tabName !== "valuations";
    els.viewTrades.hidden = tabName !== "trades";
    els.viewScanner.hidden = tabName !== "scanner";
    els.viewCatalysts.hidden = tabName !== "catalysts";

    if (tabName === "farm") loadFarm();
    if (tabName === "spreads") loadSpreads();
    if (tabName === "arbitrage") loadArbitrage();
    if (tabName === "valuations") loadValuations();
    if (tabName === "trades") loadTradeLog();
    if (tabName === "scanner") {
      const targetSub = scannerSubTab || state.activeScannerSubTab || "scanner";
      switchScannerSubTab(targetSub);
      if (targetSub === "scanner") {
        loadWatchlist();
      }
    }
    if (tabName === "catalysts") {
      loadCatalysts();
    }
  }

  // Watchlist
  async function loadWatchlist() {
    try {
      const items = state.staticMode
        ? mergeStaticWatchlist()
        : await apiJson(apiUrl("./api/watchlist/items"));
      state.watchlist = Array.isArray(items) ? items : [];
      state.watchlistMap.clear();
      for (const item of state.watchlist) {
        state.watchlistMap.set(item.url_name, item);
      }
      els.tabCountWatchlist.textContent = String(state.watchlist.length);
      els.watchlistCountLabel.textContent = `${state.watchlist.length} pinned`;
      renderWatchlist();
      updateInspectorPinButton();
      updateScanEta();
    } catch (err) {
      setStatus(`Could not load watchlist: ${err.message}`, "error");
    }
  }

  function renderWatchlist() {
    const hasItems = state.watchlist.length > 0;
    els.watchlistEmpty.hidden = hasItems;
    els.watchlistTableWrap.hidden = !hasItems;
    if (!hasItems) {
      els.watchlistTbody.innerHTML = "";
      return;
    }

    els.watchlistTbody.innerHTML = state.watchlist
      .map((item) => {
        const displayName = item.item_name || item.url_name;
        const typeLabel = item.is_set ? "Prime Set" : item.category || "Item";
        const badgeCls = item.is_set ? "badge badge-accent" : "badge";
        return `
          <tr class="trade-row" data-url="${esc(item.url_name)}" data-name="${esc(displayName)}">
            <td>
              <div class="item-cell">
                <div class="item-name-line">
                  <button type="button" class="item-title-btn" data-inspect-url="${esc(item.url_name)}" data-inspect-name="${esc(displayName)}">${esc(displayName)}</button>
                </div>
                <span class="item-slug-line">${esc(item.url_name)}</span>
              </div>
            </td>
            <td><span class="${badgeCls}">${esc(typeLabel)}</span></td>
            <td class="num tabular">${esc(item.order_count ?? 0)}</td>
            <td class="tabular">${esc(fmtTimeAgo(item.last_scanned_at))}</td>
            <td class="col-action">
              <div class="action-pair">
                <button type="button" class="btn btn-ghost btn-sm" data-inspect-url="${esc(item.url_name)}" data-inspect-name="${esc(displayName)}">Inspect</button>
                <button type="button" class="btn btn-ghost btn-sm" data-unpin-url="${esc(item.url_name)}">Remove</button>
              </div>
            </td>
          </tr>
        `;
      })
      .join("");
    syncSelectedTableRows();
  }

  async function toggleWatchlistPin(urlName, category = "custom") {
    const pinned = state.watchlistMap.has(urlName);
    const focusedPinUrl =
      document.activeElement &&
      document.activeElement.dataset &&
      (document.activeElement.dataset.pinUrl || document.activeElement.dataset.unpinUrl)
        ? document.activeElement.dataset.pinUrl || document.activeElement.dataset.unpinUrl
        : null;
    const focusedOnInspectorPin = document.activeElement === els.inspectorPinBtn;
    try {
      if (state.staticMode) {
        const pins = readStaticPins();
        const removedSet = new Set(pins.removed);
        if (pinned) {
          delete pins.added[urlName];
          removedSet.add(urlName);
          pins.removed = Array.from(removedSet);
          writeStaticPins(pins);
          setStatus(`Removed ${urlName} from local browser watchlist.`, "normal");
        } else {
          removedSet.delete(urlName);
          pins.removed = Array.from(removedSet);
          if (!state.staticWatchlistBase.some((i) => i.url_name === urlName)) {
            pins.added[urlName] = category;
          }
          writeStaticPins(pins);
          setStatus(`Pinned ${urlName} to local browser watchlist.`, "success");
        }
      } else if (pinned) {
        await apiJson(apiUrl(`./api/watchlist/items/${encodeURIComponent(urlName)}`), { method: "DELETE" });
        setStatus(`Removed ${urlName} from watchlist.`, "normal");
      } else {
        await apiJson(apiUrl("./api/watchlist/items"), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ url_name: urlName, category }),
        });
        setStatus(`Pinned ${urlName} to watchlist.`, "success");
      }
      await loadWatchlist();
      if (state.activeTab === "spreads") await loadSpreads();
      if (state.activeTab === "arbitrage") await loadArbitrage();
      if (state.activeTab === "valuations") await loadValuations();
      if (els.catalogSearchInput.value.trim()) await searchCatalog();
      if (focusedOnInspectorPin && els.inspectorPinBtn) {
        els.inspectorPinBtn.focus({ preventScroll: true });
      } else if (focusedPinUrl) {
        const safeUrl = typeof CSS !== "undefined" && CSS.escape ? CSS.escape(focusedPinUrl) : focusedPinUrl;
        const restoreBtn = document.querySelector(
          `[data-pin-url="${safeUrl}"], [data-unpin-url="${safeUrl}"]`
        );
        if (restoreBtn) restoreBtn.focus({ preventScroll: true });
      }
    } catch (err) {
      setStatus(`Watchlist update failed: ${err.message}`, "error");
    }
  }

  async function pinStarterPrimeSets() {
    els.pinStarterSetsBtn.disabled = true;
    setStatus("Pinning starter Prime sets to watchlist...");
    try {
      if (state.staticMode) {
        const pins = readStaticPins();
        const removedSet = new Set(pins.removed);
        let added = 0;
        for (const slug of STARTER_PRIME_SETS) {
          if (!state.watchlistMap.has(slug)) {
            removedSet.delete(slug);
            if (!state.staticWatchlistBase.some((i) => i.url_name === slug)) {
              pins.added[slug] = "prime_set";
            }
            added += 1;
          }
        }
        pins.removed = Array.from(removedSet);
        writeStaticPins(pins);
        await loadWatchlist();
        setStatus(
          added > 0
            ? `Pinned ${added} starter Prime sets in your browser.`
            : "Starter Prime sets are already pinned on your watchlist.",
          "success"
        );
        return;
      }

      if (state.health.catalog_count === 0) {
        const ok = await refreshCatalog();
        if (!ok) return;
      }
      let added = 0;
      for (const slug of STARTER_PRIME_SETS) {
        if (!state.watchlistMap.has(slug)) {
          await apiJson(apiUrl("./api/watchlist/items"), {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ url_name: slug, category: "prime_set" }),
          });
          added += 1;
        }
      }
      await loadWatchlist();
      setStatus(
        added > 0
          ? `Pinned ${added} starter Prime sets. Click Run On-Demand Scan to fetch live prices.`
          : "Starter Prime sets are already pinned on your watchlist.",
        "success"
      );
    } catch (err) {
      setStatus(`Could not pin starter sets: ${err.message}`, "error");
    } finally {
      els.pinStarterSetsBtn.disabled = false;
    }
  }

  // P1.3 Watchlist Export & Import (never triggers scan)
  async function exportWatchlist() {
    try {
      let bundle;
      if (state.staticMode) {
        bundle = {
          version: 1,
          exported_at: Math.floor(Date.now() / 1000),
          items: state.watchlist.map((w) => ({
            url_name: w.url_name,
            category: w.category || "custom",
            added_at: Number(w.added_at || Math.floor(Date.now() / 1000)),
          })),
        };
      } else {
        bundle = await apiJson(apiUrl("./api/watchlist/export"));
      }
      const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: "application/json" });
      const savedPath = await downloadBlob(blob, "wfm-watchlist.json");
      const count = Array.isArray(bundle.items) ? bundle.items.length : 0;
      setStatus(
        savedPath
          ? `Saved wfm-watchlist.json (${count} items) to ${savedPath}`
          : `Exported ${count} watchlist items.`,
        "success"
      );
    } catch (err) {
      setStatus(`Watchlist export failed: ${err.message}`, "error");
    }
  }

  function normalizeWatchlistImportInput(rawText) {
    const trimmed = String(rawText || "").trim();
    if (!trimmed) throw new Error("Watchlist input is empty.");
    try {
      const parsed = JSON.parse(trimmed);
      if (Array.isArray(parsed)) return parsed;
      if (parsed && typeof parsed === "object" && Array.isArray(parsed.items)) return parsed;
      throw new Error("Expected JSON array or { items: [...] } bundle.");
    } catch (e) {
      if (trimmed.startsWith("{") || trimmed.startsWith("[")) throw e;
      return trimmed
        .split(/[\s,]+/)
        .map((s) => s.trim())
        .filter(Boolean);
    }
  }

  async function importWatchlistPayload(payload) {
    try {
      if (state.staticMode) {
        if (state.staticCatalog === null) {
          try {
            state.staticCatalog = await apiJson("./snapshot/catalog.json");
          } catch {
            state.staticCatalog = [];
          }
        }
        const rawItems = Array.isArray(payload)
          ? payload
          : Array.isArray(payload?.items)
          ? payload.items
          : [];
        const catalogSet =
          Array.isArray(state.staticCatalog) && state.staticCatalog.length > 0
            ? new Set(state.staticCatalog.map((c) => c.url_name))
            : null;

        const seen = new Set();
        const pins = readStaticPins();
        const removedSet = new Set(pins.removed);
        let added = 0;
        let skippedDuplicates = 0;
        const unknownSlugs = [];

        for (const entry of rawItems) {
          const slug = String(typeof entry === "string" ? entry : entry?.url_name || "").trim();
          if (!slug || seen.has(slug)) continue;
          seen.add(slug);

          if (state.watchlistMap.has(slug)) {
            skippedDuplicates += 1;
            continue;
          }
          if (catalogSet && !catalogSet.has(slug)) {
            unknownSlugs.push(slug);
            continue;
          }
          if (!catalogSet) {
            unknownSlugs.push(slug);
          }

          const category =
            typeof entry === "object" && entry?.category ? String(entry.category) : "custom";
          removedSet.delete(slug);
          if (!state.staticWatchlistBase.some((i) => i.url_name === slug)) {
            pins.added[slug] = category;
          }
          added += 1;
        }
        pins.removed = Array.from(removedSet);
        writeStaticPins(pins);
        await loadWatchlist();
        setStatus(
          `Imported watchlist locally: ${added} added, ${skippedDuplicates} duplicates skipped${
            unknownSlugs.length ? `, ${unknownSlugs.length} unknown` : ""
          }.`,
          "success"
        );
        return;
      }

      const report = await apiJson(apiUrl("./api/watchlist/import"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      await loadWatchlist();
      setStatus(
        `Imported watchlist: ${report.added} added, ${report.skipped_duplicates} duplicates skipped${
          report.unknown_slugs?.length ? `, ${report.unknown_slugs.length} unknown` : ""
        }.`,
        "success"
      );
    } catch (err) {
      setStatus(`Watchlist import failed: ${err.message}`, "error");
    }
  }

  // P3.2 Recurrence Badges Helper
  function renderRecurrenceBadges(hints, maxCount = 2) {
    if (!Array.isArray(hints) || hints.length === 0) return "";
    return hints
      .slice(0, maxCount)
      .map((h) => {
        const phase = String(h.phase || "unknown").toLowerCase();
        let cls = "badge";
        let phaseText = "";
        if (phase === "overdue") {
          cls = "badge badge-warning";
          phaseText = " (Overdue)";
        } else if (phase === "approaching") {
          cls = "badge badge-warning";
          phaseText = " (Approaching)";
        } else if (phase === "post_event_trough") {
          cls = "badge badge-profit";
        }
        const label = `${h.title || h.catalyst_key} · ${h.days_since_last}d${phaseText}`;
        return `<span class="${cls}" title="${esc(label)}">${esc(label)}</span>`;
      })
      .join("");
  }

  function cmpOptNumDesc(a, b) {
    const aOk = a !== null && a !== undefined;
    const bOk = b !== null && b !== undefined;
    if (aOk && bOk) return Number(b) - Number(a);
    if (aOk) return -1;
    if (bOk) return 1;
    return 0;
  }

  function getMultiUnitMetric(op, qty) {
    if (qty <= 1 || !Array.isArray(op?.multi_unit)) return null;
    return op.multi_unit.find((m) => Number(m.qty) === qty) || null;
  }

  function filterStaticSpreads() {
    const status = els.spreadStatus.value || "ingame";
    const qty = Math.max(1, Number(els.spreadQty.value || 1));
    const minProfit = Number(els.spreadMinProfit.value || 0);
    const minRoi = Number(els.spreadMinRoi.value || 0);
    const minOrders = Math.max(1, Number(els.spreadMinOrders.value || 1));
    const tag = els.spreadTag.value.trim().toLowerCase();
    const q = els.spreadQuery.value.trim().toLowerCase();
    const watchlistOnly = els.spreadWatchlistOnly.checked;
    const sort = els.spreadSort.value || "profit";

    const raw = state.staticTrades?.[status]?.spreads || [];
    const filtered = raw.filter((op) => {
      if (watchlistOnly && !state.watchlistMap.has(op.url_name)) return false;
      if (tag && !(Array.isArray(op.tags) && op.tags.some((t) => String(t).toLowerCase() === tag))) {
        return false;
      }
      if (
        q &&
        !String(op.item_name || "").toLowerCase().includes(q) &&
        !String(op.url_name || "").toLowerCase().includes(q)
      ) {
        return false;
      }
      if (Number(op.buy_order_count || 0) < minOrders || Number(op.sell_order_count || 0) < minOrders) {
        return false;
      }
      if (qty > 1) {
        const mu = getMultiUnitMetric(op, qty);
        if (!mu || !mu.available || mu.avg_spread_per_unit === null || mu.avg_spread_per_unit === undefined) {
          return false;
        }
        const unitAvg = Number(mu.avg_spread_per_unit);
        const unitRoi = Number(op.best_buy) > 0 ? (unitAvg / Number(op.best_buy)) * 100 : 0;
        if (unitAvg < minProfit || unitRoi < minRoi) return false;
      } else {
        if (Number(op.spread_plat) < minProfit || Number(op.roi_pct) < minRoi) return false;
      }
      return true;
    });

    filtered.sort((a, b) => {
      let primary = 0;
      if (qty > 1) {
        const muA = getMultiUnitMetric(a, qty);
        const muB = getMultiUnitMetric(b, qty);
        if (sort === "roi") {
          const roiA = Number(a.best_buy) > 0 ? (Number(muA?.avg_spread_per_unit || 0) / Number(a.best_buy)) * 100 : 0;
          const roiB = Number(b.best_buy) > 0 ? (Number(muB?.avg_spread_per_unit || 0) / Number(b.best_buy)) * 100 : 0;
          primary = roiB - roiA;
        } else if (sort === "liquidity") {
          primary = Number(b.liquidity_score) - Number(a.liquidity_score);
        } else if (sort === "volume") {
          primary = Number(b.volume_48h || 0) - Number(a.volume_48h || 0);
        } else {
          primary =
            Number(muB?.slippage_adjusted_spread_plat || 0) -
            Number(muA?.slippage_adjusted_spread_plat || 0);
        }
      } else if (sort === "roi") {
        primary = Number(b.roi_pct) - Number(a.roi_pct);
      } else if (sort === "liquidity") {
        primary = Number(b.liquidity_score) - Number(a.liquidity_score);
      } else if (sort === "volume") {
        primary = Number(b.volume_48h || 0) - Number(a.volume_48h || 0);
      } else {
        primary = Number(b.spread_plat) - Number(a.spread_plat);
      }
      return (
        primary ||
        Number(b.roi_pct) - Number(a.roi_pct) ||
        Number(b.sell_order_count || 0) - Number(a.sell_order_count || 0) ||
        String(a.url_name).localeCompare(String(b.url_name)) ||
        Number(a.rank ?? -1) - Number(b.rank ?? -1)
      );
    });

    return filtered.slice(0, 50);
  }

  function parseOptRowNum(val) {
    return val !== undefined && val !== "" ? Number(val) : null;
  }

  function isInspectorRowMatch(row, compareVariant) {
    if (!state.inspector.open || !state.inspector.urlName) return false;
    if (row.dataset.url !== state.inspector.urlName) return false;
    if (!compareVariant) return true;
    const rowRank = row.dataset.rank !== undefined && row.dataset.rank !== "" ? Number(row.dataset.rank) : -1;
    const rowSubtype = row.dataset.subtype || null;
    const rowAmber = parseOptRowNum(row.dataset.amber);
    const rowCyan = parseOptRowNum(row.dataset.cyan);
    return (
      rowRank === state.inspector.rank &&
      rowSubtype === (state.inspector.subtype ?? null) &&
      rowAmber === state.inspector.amberStars &&
      rowCyan === state.inspector.cyanStars
    );
  }

  function syncSelectedTableRows() {
    const variantRows = document.querySelectorAll("tr[data-spread-inspect], tr[data-val-inspect]");
    for (const row of variantRows) {
      const selected = isInspectorRowMatch(row, true);
      row.classList.toggle("is-selected", selected);
      const titleBtn = row.querySelector(".item-title-btn");
      if (titleBtn) {
        if (selected) titleBtn.setAttribute("aria-current", "true");
        else titleBtn.removeAttribute("aria-current");
      }
    }
    const slugRows = document.querySelectorAll(
      "tr[data-arb-inspect], tr[data-trade-inspect], #watchlist-tbody tr[data-url]"
    );
    for (const row of slugRows) {
      const selected = isInspectorRowMatch(row, false);
      row.classList.toggle("is-selected", selected);
      const titleBtn = row.querySelector(".item-title-btn");
      if (titleBtn) {
        if (selected) titleBtn.setAttribute("aria-current", "true");
        else titleBtn.removeAttribute("aria-current");
      }
    }
  }

  function updateTableEmptyState(
    emptyEl,
    { activeFilters, filteredHeading, staticHeading, staticDesc, defaultHeading, defaultDesc, resetAction }
  ) {
    const heading = emptyEl.querySelector("h3");
    const desc = emptyEl.querySelector("p");
    const actions = emptyEl.querySelector(".empty-actions");
    const resetBtn = emptyEl.querySelector(`[data-action="${resetAction}"]`);
    const defaultBtns = actions
      ? Array.from(actions.children).filter((b) => b.dataset.action !== resetAction)
      : [];

    if (activeFilters) {
      if (heading) heading.textContent = filteredHeading;
      if (desc) desc.textContent = "Adjust or reset your active filters to see cached opportunities.";
      if (actions) actions.hidden = false;
      if (resetBtn) resetBtn.hidden = false;
      for (const b of defaultBtns) b.hidden = true;
    } else if (state.staticMode) {
      if (heading) heading.textContent = staticHeading;
      if (desc) desc.textContent = staticDesc;
      if (actions) actions.hidden = true;
      if (resetBtn) resetBtn.hidden = true;
    } else {
      if (heading) heading.textContent = defaultHeading;
      if (desc) desc.textContent = defaultDesc;
      if (actions) actions.hidden = false;
      if (resetBtn) resetBtn.hidden = true;
      for (const b of defaultBtns) b.hidden = false;
    }
  }

  function renderWatchCell(urlName, category = "custom", itemName = "") {
    const pinned = state.watchlistMap.has(urlName);
    const labelName = itemName || urlName;
    return `
      <td class="col-action">
        <button
          type="button"
          class="btn btn-sm ${pinned ? "btn-pinned" : "btn-ghost"}"
          data-pin-url="${esc(urlName)}"
          data-pin-category="${esc(category)}"
          aria-label="${esc(pinned ? `Remove ${labelName} from watchlist` : `Pin ${labelName} to watchlist`)}"
        >
          ${pinIconSvg(pinned)}
          <span>${pinned ? "Pinned" : "Pin"}</span>
        </button>
      </td>
    `;
  }

  // Spreads
  function countActiveSecondarySpreadFilters() {
    let count = 0;
    if (els.spreadQty.value !== "1") count += 1;
    if (Number(els.spreadMinProfit.value === "" ? 0 : els.spreadMinProfit.value) !== 1) count += 1;
    if (Number(els.spreadMinRoi.value === "" ? 0 : els.spreadMinRoi.value) !== 0) count += 1;
    if (Number(els.spreadMinOrders.value === "" ? 1 : els.spreadMinOrders.value) !== 1) count += 1;
    if (els.spreadTag.value !== "") count += 1;
    return count;
  }

  function hasActiveSpreadFilters() {
    return (
      els.spreadStatus.value !== "ingame" ||
      els.spreadQty.value !== "1" ||
      Number(els.spreadMinProfit.value === "" ? 0 : els.spreadMinProfit.value) !== 1 ||
      Number(els.spreadMinRoi.value === "" ? 0 : els.spreadMinRoi.value) !== 0 ||
      Number(els.spreadMinOrders.value === "" ? 1 : els.spreadMinOrders.value) !== 1 ||
      els.spreadTag.value !== "" ||
      els.spreadQuery.value.trim() !== "" ||
      els.spreadWatchlistOnly.checked
    );
  }

  function updateSpreadFilterBadge() {
    const n = countActiveSecondarySpreadFilters();
    if (els.spreadFiltersToggle) {
      els.spreadFiltersToggle.textContent = n > 0 ? `Filters (${n})` : "Filters";
    }
    if (els.spreadFiltersReset) {
      els.spreadFiltersReset.hidden = !hasActiveSpreadFilters();
    }
  }

  function resetSpreadFilters() {
    els.spreadStatus.value = "ingame";
    els.spreadSort.value = "profit";
    els.spreadQty.value = "1";
    els.spreadMinProfit.value = "1";
    els.spreadMinRoi.value = "0";
    els.spreadMinOrders.value = "1";
    els.spreadTag.value = "";
    els.spreadQuery.value = "";
    els.spreadWatchlistOnly.checked = false;
    updateSpreadFilterBadge();
    loadSpreads();
  }

  async function loadSpreads() {
    updateSpreadFilterBadge();
    if (state.staticMode) {
      abortRequest("spreads");
      els.spreadsTableWrap.classList.remove("is-loading");
      els.spreadsTableWrap.removeAttribute("aria-busy");
      state.spreads = filterStaticSpreads();
      els.tabCountSpreads.textContent = String(state.spreads.length);
      const qty = Math.max(1, Number(els.spreadQty.value || 1));
      els.spreadsSummary.textContent = `${state.spreads.length} opportunities (${els.spreadStatus.value}${
        qty > 1 ? `, ${qty}x depth` : ""
      })`;
      renderSpreads();
      return;
    }

    const { id, signal } = beginRequest("spreads");
    els.spreadsTableWrap.classList.add("is-loading");
    els.spreadsTableWrap.setAttribute("aria-busy", "true");

    const qs = new URLSearchParams({
      status: els.spreadStatus.value,
      qty: els.spreadQty.value || "1",
      min_profit: els.spreadMinProfit.value || "0",
      min_roi: els.spreadMinRoi.value || "0",
      min_orders: els.spreadMinOrders.value || "1",
      tag: els.spreadTag.value,
      q: els.spreadQuery.value.trim(),
      watchlist_only: els.spreadWatchlistOnly.checked ? "true" : "false",
      sort: els.spreadSort.value,
      limit: "50",
    });

    try {
      const data = await apiJson(apiUrl(`./api/trades/spreads?${qs}`), { signal });
      if (!isCurrentRequest("spreads", id)) return;
      const maxBuy = els.spreadBudget ? Number(els.spreadBudget.value || 0) : 0;
      const rawSpreads = Array.isArray(data.opportunities) ? data.opportunities : [];
      state.spreads = maxBuy > 0 ? rawSpreads.filter((op) => Number(op.best_buy || 0) <= maxBuy) : rawSpreads;
      els.tabCountSpreads.textContent = String(state.spreads.length);
      const qty = Math.max(1, Number(els.spreadQty.value || 1));
      els.spreadsSummary.textContent = `${state.spreads.length} opportunities (${data.status || els.spreadStatus.value}${
        qty > 1 ? `, ${qty}x depth` : ""
      }${maxBuy > 0 ? `, <= ${maxBuy}p buy` : ""})`;
      renderSpreads();
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (!isCurrentRequest("spreads", id)) return;
      setStatus(`Failed to load spread flips: ${err.message}`, "error");
    } finally {
      if (isCurrentRequest("spreads", id)) {
        els.spreadsTableWrap.classList.remove("is-loading");
        els.spreadsTableWrap.removeAttribute("aria-busy");
      }
    }
  }

  function renderSpreads() {
    const hasRows = state.spreads.length > 0;
    els.spreadsEmpty.hidden = hasRows;
    els.spreadsTableWrap.hidden = !hasRows;
    if (!hasRows) {
      els.spreadsTbody.innerHTML = "";
      updateTableEmptyState(els.spreadsEmpty, {
        activeFilters: hasActiveSpreadFilters(),
        filteredHeading: "No opportunities match your current filters",
        staticHeading: "No entries available in this static snapshot",
        staticDesc: "This static snapshot does not contain spread opportunities for the default scope.",
        defaultHeading: "No spread opportunities cached yet",
        defaultDesc:
          "Local trade rankings are computed from cached warframe.market order books without background polling. Start with a quick catalog refresh or scan your first Prime set batch.",
        resetAction: "reset-spread-filters",
      });
      return;
    }

    const qty = Math.max(1, Number(els.spreadQty.value || 1));

    els.spreadsTbody.innerHTML = state.spreads
      .map((op) => {
        const pinned = state.watchlistMap.has(op.url_name);

        const variantBadge = op.variant_label
          ? `<span class="badge badge-accent">${esc(op.variant_label)}</span>`
          : "";
        const outlierBadge = op.outlier_warning
          ? `<span class="badge badge-warning" title="Best ask is >30% below second ask">Outlier</span>`
          : "";
        const recurrenceBadges = renderRecurrenceBadges(op.recurrence_hints, 1);

        const mu = qty > 1 ? getMultiUnitMetric(op, qty) : null;
        const spreadVal = mu && mu.available ? mu.slippage_adjusted_spread_plat : op.spread_plat;
        const execVal = mu && mu.available ? mu.executable_spread_plat : op.executable_spread_plat;
        const roiVal =
          mu && mu.available && Number(op.best_buy) > 0
            ? (Number(mu.avg_spread_per_unit) / Number(op.best_buy)) * 100
            : op.roi_pct;
        const slipNote =
          mu && mu.available
            ? `<span class="sub-cell-note tabular">${esc(fmtNum(mu.avg_spread_per_unit, 1))}p/u · slip ${esc(
                fmtPlat(mu.total_slippage_plat)
              )}</span>`
            : "";

        const execCls = execVal > 0 ? "val-profit" : execVal < 0 ? "val-loss" : "val-muted";
        const volText = op.volume_48h !== null && op.volume_48h !== undefined ? fmtNum(op.volume_48h) : "n/a";
        const avg90 = op.avg_price_90d;
        const vs90 = op.price_vs_90d_pct;
        const vs90Cls =
          vs90 !== null && vs90 !== undefined
            ? Number(vs90) <= -10
              ? "val-profit"
              : Number(vs90) >= 15
              ? "val-loss"
              : ""
            : "val-muted";
        let avg90Summary = "";
        if (avg90 !== null && avg90 !== undefined) {
          const avg90Str = `${fmtNum(avg90, 1)}p`;
          if (vs90 !== null && vs90 !== undefined) {
            avg90Summary = ` · 90d ${esc(avg90Str)} (<span class="${vs90Cls}">${esc(fmtPct(vs90, true))}</span>)`;
          } else {
            avg90Summary = ` · 90d ${esc(avg90Str)}`;
          }
        }

        const rowTint =
          vs90 !== null && vs90 !== undefined
            ? Number(vs90) <= -5
              ? "tint-cheap"
              : Number(vs90) >= 10
              ? "tint-high"
              : ""
            : "";

        return `
          <tr
            class="trade-row ${rowTint}"
            data-spread-inspect="true"
            data-url="${esc(op.url_name)}"
            data-name="${esc(op.item_name)}"
            data-rank="${esc(op.rank)}"
            data-subtype="${esc(op.subtype ?? "")}"
            data-amber="${esc(op.amber_stars ?? "")}"
            data-cyan="${esc(op.cyan_stars ?? "")}"
            data-variant="${esc(op.variant_label ?? "")}"
          >
            <td>
              <div class="item-cell">
                <div class="item-name-line">
                  <button type="button" class="item-title-btn">${esc(op.item_name)}</button>
                  ${variantBadge}
                  ${outlierBadge}
                  ${recurrenceBadges}
                </div>
                <span class="item-slug-line">${esc(op.url_name)}${avg90Summary}</span>
              </div>
            </td>
            <td class="num tabular">${esc(fmtPlat(op.best_buy))}<span class="sub-cell-note tabular">Ask ${esc(
          fmtPlat(op.best_sell)
        )}</span></td>
            <td class="num tabular val-profit">${esc(fmtSignedPlat(spreadVal))}${slipNote}<span class="sub-cell-note tabular ${execCls}">Exec ${esc(
          fmtSignedPlat(execVal)
        )}</span></td>
            <td class="num tabular val-profit">${esc(fmtPct(roiVal))}</td>
            <td class="num tabular">${esc(op.buy_order_count)} / ${esc(op.sell_order_count)}</td>
            <td class="num tabular">${esc(volText)}</td>
            <td class="col-action">
              <button
                type="button"
                class="btn btn-sm ${pinned ? "btn-pinned" : "btn-ghost"}"
                data-pin-url="${esc(op.url_name)}"
                aria-label="${esc(pinned ? `Remove ${op.item_name} from watchlist` : `Pin ${op.item_name} to watchlist`)}"
              >
                ${pinIconSvg(pinned)}
                <span>${pinned ? "Pinned" : "Pin"}</span>
              </button>
            </td>
          </tr>
        `;
      })
      .join("");
    syncSelectedTableRows();
  }

  function filterStaticArbitrage() {
    const status = els.arbStatus.value || "ingame";
    const minProfit = Number(els.arbMinProfit.value || 0);
    const minRoi = Number(els.arbMinRoi.value || 0);
    const includeIncomplete = els.arbIncludeIncomplete.checked;
    const q = els.arbQuery.value.trim().toLowerCase();
    const watchlistOnly = els.arbWatchlistOnly.checked;
    const sort = els.arbSort.value || "profit";

    const raw = state.staticTrades?.[status]?.arbitrage || [];
    const filtered = raw.filter((op) => {
      if (watchlistOnly && !state.watchlistMap.has(op.set_url_name)) return false;
      if (
        q &&
        !String(op.set_name || "").toLowerCase().includes(q) &&
        !String(op.set_url_name || "").toLowerCase().includes(q)
      ) {
        return false;
      }
      if (op.complete) {
        if (sort === "instant_profit") {
          return (
            op.instant_profit_plat !== null &&
            op.instant_profit_plat !== undefined &&
            Number(op.instant_profit_plat) >= minProfit &&
            op.instant_roi_pct !== null &&
            op.instant_roi_pct !== undefined &&
            Number(op.instant_roi_pct) >= minRoi
          );
        }
        return (
          op.profit_plat !== null &&
          op.profit_plat !== undefined &&
          Number(op.profit_plat) >= minProfit &&
          op.roi_pct !== null &&
          op.roi_pct !== undefined &&
          Number(op.roi_pct) >= minRoi
        );
      }
      return includeIncomplete;
    });

    filtered.sort((a, b) => {
      if (a.complete !== b.complete) return a.complete ? -1 : 1;
      let primary = 0;
      if (sort === "roi") {
        primary =
          cmpOptNumDesc(a.roi_pct, b.roi_pct) || cmpOptNumDesc(a.profit_plat, b.profit_plat);
      } else if (sort === "instant_profit") {
        primary =
          cmpOptNumDesc(a.instant_profit_plat, b.instant_profit_plat) ||
          cmpOptNumDesc(a.instant_roi_pct, b.instant_roi_pct);
      } else {
        primary =
          cmpOptNumDesc(a.profit_plat, b.profit_plat) || cmpOptNumDesc(a.roi_pct, b.roi_pct);
      }
      return (
        primary ||
        cmpOptNumDesc(a.instant_profit_plat, b.instant_profit_plat) ||
        cmpOptNumDesc(a.profit_plat, b.profit_plat) ||
        String(a.set_url_name).localeCompare(String(b.set_url_name))
      );
    });

    return filtered.slice(0, 50);
  }

  // Arbitrage
  function hasActiveArbitrageFilters() {
    return (
      els.arbStatus.value !== "ingame" ||
      Number(els.arbMinProfit.value === "" ? 0 : els.arbMinProfit.value) !== 1 ||
      Number(els.arbMinRoi.value === "" ? 0 : els.arbMinRoi.value) !== 0 ||
      els.arbQuery.value.trim() !== "" ||
      els.arbWatchlistOnly.checked ||
      els.arbIncludeIncomplete.checked
    );
  }

  function resetArbitrageFilters() {
    els.arbStatus.value = "ingame";
    els.arbMinProfit.value = "1";
    els.arbMinRoi.value = "0";
    els.arbQuery.value = "";
    els.arbSort.value = "profit";
    els.arbIncludeIncomplete.checked = false;
    els.arbWatchlistOnly.checked = false;
    loadArbitrage();
  }

  async function loadArbitrage() {
    if (state.staticMode) {
      abortRequest("arbitrage");
      els.arbitrageTableWrap.classList.remove("is-loading");
      els.arbitrageTableWrap.removeAttribute("aria-busy");
      state.arbitrage = filterStaticArbitrage();
      els.tabCountArbitrage.textContent = String(state.arbitrage.length);
      els.arbitrageSummary.textContent = `${state.arbitrage.length} sets (${els.arbStatus.value})`;
      renderArbitrage();
      return;
    }

    const { id, signal } = beginRequest("arbitrage");
    els.arbitrageTableWrap.classList.add("is-loading");
    els.arbitrageTableWrap.setAttribute("aria-busy", "true");

    const qs = new URLSearchParams({
      status: els.arbStatus.value,
      min_profit: els.arbMinProfit.value || "0",
      min_roi: els.arbMinRoi.value || "0",
      include_incomplete: els.arbIncludeIncomplete.checked ? "true" : "false",
      q: els.arbQuery.value.trim(),
      watchlist_only: els.arbWatchlistOnly.checked ? "true" : "false",
      sort: els.arbSort.value,
      limit: "50",
    });

    try {
      const data = await apiJson(apiUrl(`./api/trades/arbitrage?${qs}`), { signal });
      if (!isCurrentRequest("arbitrage", id)) return;
      state.arbitrage = Array.isArray(data.opportunities) ? data.opportunities : [];
      els.tabCountArbitrage.textContent = String(state.arbitrage.length);
      els.arbitrageSummary.textContent = `${state.arbitrage.length} sets (${data.status || els.arbStatus.value})`;
      renderArbitrage();
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (!isCurrentRequest("arbitrage", id)) return;
      setStatus(`Failed to load Prime set arbitrage: ${err.message}`, "error");
    } finally {
      if (isCurrentRequest("arbitrage", id)) {
        els.arbitrageTableWrap.classList.remove("is-loading");
        els.arbitrageTableWrap.removeAttribute("aria-busy");
      }
    }
  }

  function renderArbitrage() {
    const hasRows = state.arbitrage.length > 0;
    els.arbitrageEmpty.hidden = hasRows;
    els.arbitrageTableWrap.hidden = !hasRows;
    if (!hasRows) {
      els.arbitrageTbody.innerHTML = "";
      updateTableEmptyState(els.arbitrageEmpty, {
        activeFilters: hasActiveArbitrageFilters(),
        filteredHeading: "No Prime set arbitrage routes match your current filters",
        staticHeading: "No entries available in this static snapshot",
        staticDesc: "This static snapshot does not contain Prime set arbitrage routes for the default scope.",
        defaultHeading: "No Prime set arbitrage routes match",
        defaultDesc:
          "Arbitrage requires cached recipes and live order books for both the set and every constituent part. Scan a batch of Prime sets with part expansion enabled.",
        resetAction: "reset-arb-filters",
      });
      return;
    }

    const rowsHtml = [];
    for (const op of state.arbitrage) {
      const pinned = state.watchlistMap.has(op.set_url_name);
      const expanded = state.expandedSets.has(op.set_url_name);

      const missingBadge = !op.complete
        ? `<span class="badge badge-loss">${esc(op.missing_parts.length)} missing</span>`
        : "";
      const instantBadge =
        op.instant_profit_plat !== null && op.instant_profit_plat !== undefined && op.instant_profit_plat > 0
          ? `<span class="badge badge-profit">Instant</span>`
          : "";
      const recurrenceBadges = renderRecurrenceBadges(op.recurrence_hints, 1);

      const profitCls = op.profit_plat > 0 ? "val-profit" : op.profit_plat < 0 ? "val-loss" : "val-muted";
      const instantCls =
        op.instant_profit_plat > 0 ? "val-profit" : op.instant_profit_plat < 0 ? "val-loss" : "val-muted";

      rowsHtml.push(`
        <tr
          class="trade-row"
          data-arb-inspect="true"
          data-url="${esc(op.set_url_name)}"
          data-name="${esc(op.set_name)}"
        >
          <td>
            <div class="arb-set-cell">
              <button
                type="button"
                class="expand-btn"
                aria-expanded="${expanded ? "true" : "false"}"
                aria-label="Toggle parts breakdown for ${esc(op.set_name)}"
                data-toggle-set="${esc(op.set_url_name)}"
              >
                ${chevronSvg()}
              </button>
              <div class="item-cell">
                <div class="item-name-line">
                  <button type="button" class="item-title-btn">${esc(op.set_name)}</button>
                  ${missingBadge}
                  ${instantBadge}
                  ${recurrenceBadges}
                </div>
                <span class="item-slug-line">${esc(op.set_url_name)}</span>
              </div>
            </div>
          </td>
          <td class="num tabular">${esc(fmtPlat(op.parts_buy_cost_plat))}</td>
          <td class="num tabular">${esc(fmtPlat(op.set_best_sell))}</td>
          <td class="num tabular ${profitCls}">${esc(fmtSignedPlat(op.profit_plat))}</td>
          <td class="num tabular ${profitCls}">${esc(fmtPct(op.roi_pct))}</td>
          <td class="num tabular">${esc(fmtPlat(op.set_best_buy))}</td>
          <td class="num tabular ${instantCls}">${esc(fmtSignedPlat(op.instant_profit_plat))}</td>
          <td class="col-action">
            <button
              type="button"
              class="btn btn-sm ${pinned ? "btn-pinned" : "btn-ghost"}"
              data-pin-url="${esc(op.set_url_name)}"
              data-pin-category="prime_set"
              aria-label="${esc(pinned ? `Remove ${op.set_name} from watchlist` : `Pin ${op.set_name} to watchlist`)}"
            >
              ${pinIconSvg(pinned)}
              <span>${pinned ? "Pinned" : "Pin"}</span>
            </button>
          </td>
        </tr>
      `);

      if (expanded) {
        const partItems = (op.parts || [])
          .map((part) => {
            const unitText = part.available
              ? `${part.quantity} x ${fmtPlat(part.unit_min_sell_plat)} = ${fmtPlat(part.total_cost_plat)} (${part.available_sell_qty} avail)`
              : `Need ${part.quantity}, ${part.available_sell_qty} avail`;
            const statusPill = part.available
              ? ""
              : `<span class="badge badge-loss">Missing</span>`;
            const copyBtn = part.available
              ? `<button type="button" class="btn btn-ghost btn-sm copy-whisper-btn" data-copy-part-url="${esc(part.part_url_name)}" data-copy-part-name="${esc(part.part_name)}">Copy</button>`
              : "";
            return `
              <li class="part-line">
                <button
                  type="button"
                  class="part-link"
                  data-inspect-url="${esc(part.part_url_name)}"
                  data-inspect-name="${esc(part.part_name)}"
                >
                  ${esc(part.quantity)}x ${esc(part.part_name)}
                </button>
                <div class="part-actions">
                  <span class="part-price tabular">${esc(unitText)} ${statusPill}</span>
                  ${copyBtn}
                </div>
              </li>
            `;
          })
          .join("");

        rowsHtml.push(`
          <tr class="arb-breakdown-row">
            <td colspan="8">
              <ul class="parts-breakdown-list">${partItems}</ul>
            </td>
          </tr>
        `);
      }
    }

    els.arbitrageTbody.innerHTML = rowsHtml.join("");
    syncSelectedTableRows();
  }

  // P1.3 Trade CSV / JSON Exports
  async function exportTrades(kind, format) {
    try {
      if (state.staticMode) {
        const rows = kind === "arbitrage" ? state.arbitrage : state.spreads;
        const content =
          format === "csv"
            ? kind === "arbitrage"
              ? staticArbitrageToCsv(rows)
              : staticSpreadsToCsv(rows)
            : JSON.stringify(rows, null, 2);
        const mime = format === "csv" ? "text/csv;charset=utf-8" : "application/json";
        const savedPath = await downloadBlob(
          new Blob([content], { type: mime }),
          `wfm-${kind}.${format}`
        );
        setStatus(
          savedPath
            ? `Saved wfm-${kind}.${format} to ${savedPath}`
            : `Exported ${rows.length} ${kind} rows (${format.toUpperCase()}).`,
          "success"
        );
        return;
      }

      const qs = new URLSearchParams({ kind, format, limit: "200" });
      if (kind === "spreads") {
        qs.set("status", els.spreadStatus.value);
        qs.set("qty", els.spreadQty.value || "1");
        qs.set("min_profit", els.spreadMinProfit.value || "0");
        qs.set("min_roi", els.spreadMinRoi.value || "0");
        qs.set("min_orders", els.spreadMinOrders.value || "1");
        if (els.spreadTag.value) qs.set("tag", els.spreadTag.value);
        if (els.spreadQuery.value.trim()) qs.set("q", els.spreadQuery.value.trim());
        qs.set("watchlist_only", els.spreadWatchlistOnly.checked ? "true" : "false");
        qs.set("sort", els.spreadSort.value);
      } else {
        qs.set("status", els.arbStatus.value);
        qs.set("min_profit", els.arbMinProfit.value || "0");
        qs.set("min_roi", els.arbMinRoi.value || "0");
        qs.set("include_incomplete", els.arbIncludeIncomplete.checked ? "true" : "false");
        if (els.arbQuery.value.trim()) qs.set("q", els.arbQuery.value.trim());
        qs.set("watchlist_only", els.arbWatchlistOnly.checked ? "true" : "false");
        qs.set("sort", els.arbSort.value);
      }

      const res = await fetch(apiUrl(`./api/export/trades?${qs}`));
      if (!res.ok) {
        const txt = await res.text();
        let msg = `Export failed (HTTP ${res.status})`;
        try {
          msg = JSON.parse(txt).error || msg;
        } catch {
          if (txt) msg = txt;
        }
        throw new Error(msg);
      }
      const blob = await res.blob();
      const savedPath = await downloadBlob(blob, `wfm-${kind}.${format}`);
      setStatus(
        savedPath
          ? `Saved wfm-${kind}.${format} to ${savedPath}`
          : `Exported ${kind} snapshot (${format.toUpperCase()}).`,
        "success"
      );
    } catch (err) {
      setStatus(`Export failed: ${err.message}`, "error");
    }
  }

  // P2.1 Valuations View
  function syncValuationFields() {
    const isRank = els.valKind.value === "rank_upgrades";
    els.valRarityField.hidden = !isRank;
    els.valMinProfitField.hidden = !isRank;
    els.valEndoCostField.hidden = !isRank;
  }

  function hasActiveValuationFilters(kind) {
    return (
      els.valStatus.value !== "ingame" ||
      els.valQuery.value.trim() !== "" ||
      els.valWatchlistOnly.checked ||
      (kind === "rank_upgrades" &&
        (els.valRarity.value !== "" ||
          Number(els.valMinProfit.value === "" ? 0 : els.valMinProfit.value) !== 1 ||
          Number(els.valEndoCost.value === "" ? 0 : els.valEndoCost.value) !== 0))
    );
  }

  function resetValuationFilters() {
    els.valStatus.value = "ingame";
    els.valRarity.value = "";
    els.valMinProfit.value = "1";
    els.valEndoCost.value = "0";
    els.valQuery.value = "";
    els.valWatchlistOnly.checked = false;
    syncValuationFields();
    loadValuations();
  }

  function selectValuationKind(kind, focusBtn = false) {
    els.valKind.value = kind;
    for (const btn of els.valKindButtons) {
      const active = btn.dataset.valKind === kind;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("tabindex", active ? "0" : "-1");
      if (active && focusBtn) btn.focus();
    }
    syncValuationFields();
    loadValuations();
  }

  async function loadValuations() {
    syncValuationFields();
    const kind = els.valKind.value || "ducats";
    const status = els.valStatus.value || "ingame";
    const q = els.valQuery.value.trim().toLowerCase();
    const wlOnly = els.valWatchlistOnly.checked;

    if (state.staticMode) {
      abortRequest("valuations");
      els.valuationsTableWrap.classList.remove("is-loading");
      els.valuationsTableWrap.removeAttribute("aria-busy");
      const scopeData = state.staticTrades?.[status] || {};
      let rows = [];
      if (kind === "ducats") rows = Array.isArray(scopeData.ducats) ? scopeData.ducats : [];
      else if (kind === "endo") rows = Array.isArray(scopeData.endo) ? scopeData.endo : [];
      else if (kind === "relics") rows = Array.isArray(scopeData.relics) ? scopeData.relics : [];
      else if (kind === "rank_upgrades") {
        const endoCost = Math.max(0, Number(els.valEndoCost.value || 0));
        const minProfit = Number(els.valMinProfit.value || 0);
        const rarity = els.valRarity.value;
        const base = Array.isArray(scopeData.rank_upgrades) ? scopeData.rank_upgrades : [];
        rows = base
          .map((r) => {
            const netMargin =
              Number(r.gross_margin_plat) - (Number(r.endo_cost || 0) / 1000) * endoCost;
            return { ...r, net_margin_plat: netMargin };
          })
          .filter((r) => {
            if (rarity && r.rarity !== rarity) return false;
            if (r.net_margin_plat < minProfit) return false;
            return true;
          });
      }
      if (wlOnly) {
        rows = rows.filter((r) => state.watchlistMap.has(r.url_name));
      }
      if (q) {
        rows = rows.filter(
          (r) =>
            String(r.item_name || "").toLowerCase().includes(q) ||
            String(r.url_name || "").toLowerCase().includes(q)
        );
      }

      state.valuations = rows;
      els.tabCountValuations.textContent = String(rows.length);
      els.valuationsSummary.textContent = `${rows.length} entries (${status})`;
      renderValuations(kind);
      return;
    }

    const { id, signal } = beginRequest("valuations");
    els.valuationsTableWrap.classList.add("is-loading");
    els.valuationsTableWrap.setAttribute("aria-busy", "true");

    try {
      let rows = [];
      if (kind === "rank_upgrades") {
        const qs = new URLSearchParams({
          status,
          min_profit: els.valMinProfit.value || "0",
          endo_plat_per_1k: els.valEndoCost.value || "0",
          rarity: els.valRarity.value,
          q: els.valQuery.value.trim(),
          watchlist_only: wlOnly ? "true" : "false",
          limit: "50",
        });
        const data = await apiJson(apiUrl(`./api/trades/rank-upgrades?${qs}`), { signal });
        if (!isCurrentRequest("valuations", id)) return;
        rows = Array.isArray(data.opportunities) ? data.opportunities : [];
      } else {
        const qs = new URLSearchParams({ status, limit: "500" });
        const data = await apiJson(apiUrl(`./api/analytics/${kind}?${qs}`), { signal });
        if (!isCurrentRequest("valuations", id)) return;
        const allRows = Array.isArray(data.entries) ? data.entries : [];
        if (!state.analyticsCache[status]) {
          state.analyticsCache[status] = { ducats: null, endo: null, relics: null };
        }
        if (kind === "ducats" || kind === "endo" || kind === "relics") {
          state.analyticsCache[status][kind] = allRows;
        }
        rows = allRows;
        if (wlOnly) {
          rows = rows.filter((r) => state.watchlistMap.has(r.url_name));
        }
        if (q) {
          rows = rows.filter(
            (r) =>
              String(r.item_name || "").toLowerCase().includes(q) ||
              String(r.url_name || "").toLowerCase().includes(q)
          );
        }
      }

      state.valuations = rows;
      els.tabCountValuations.textContent = String(rows.length);
      els.valuationsSummary.textContent = `${rows.length} entries (${status})`;
      renderValuations(kind);
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (!isCurrentRequest("valuations", id)) return;
      setStatus(`Failed to load valuations: ${err.message}`, "error");
    } finally {
      if (isCurrentRequest("valuations", id)) {
        els.valuationsTableWrap.classList.remove("is-loading");
        els.valuationsTableWrap.removeAttribute("aria-busy");
      }
    }
  }

  function renderValuations(kind) {
    const rows = state.valuations;
    const hasRows = rows.length > 0;
    els.valuationsEmpty.hidden = hasRows;
    els.valuationsTableWrap.hidden = !hasRows;

    if (!hasRows) {
      els.valuationsThead.innerHTML = "";
      els.valuationsTbody.innerHTML = "";
      updateTableEmptyState(els.valuationsEmpty, {
        activeFilters: hasActiveValuationFilters(kind),
        filteredHeading: "No valuation entries match your current filters",
        staticHeading: "No entries available in this static snapshot",
        staticDesc:
          "This static snapshot does not contain valuation entries for this calculator in the default scope.",
        defaultHeading: "No valuation entries match",
        defaultDesc:
          "Valuations derive from cached set recipes, Prime parts, relics, Ayatan sculptures, and ranked mods. Run an on-demand scan for the relevant category first.",
        resetAction: "reset-val-filters",
      });
      return;
    }

    if (kind === "ducats") {
      els.valuationsThead.innerHTML = `
        <tr>
          <th scope="col">Prime Part</th>
          <th scope="col" class="num">Ducats</th>
          <th scope="col" class="num">Best Ask</th>
          <th scope="col" class="num">Ducats / Plat</th>
          <th scope="col" class="num">Plat / 100d</th>
          <th scope="col" class="num">Sell Depth</th>
          <th scope="col" class="col-action">Watch</th>
        </tr>
      `;
      els.valuationsTbody.innerHTML = rows
        .map(
          (r) => `
          <tr class="trade-row" data-val-inspect="true" data-url="${esc(r.url_name)}" data-name="${esc(r.item_name)}">
            <td>
              <div class="item-cell">
                <div class="item-name-line"><button type="button" class="item-title-btn">${esc(r.item_name)}</button></div>
                <span class="item-slug-line">${esc(r.url_name)}</span>
              </div>
            </td>
            <td class="num tabular">${esc(r.ducats)}</td>
            <td class="num tabular">${esc(fmtPlat(r.best_sell_plat))}</td>
            <td class="num tabular val-profit">${esc(fmtNum(r.ducats_per_plat, 1))}</td>
            <td class="num tabular">${esc(fmtNum(r.plat_per_100_ducats, 1))}p</td>
            <td class="num tabular">${esc(r.sell_order_count)} (${esc(r.sell_quantity)}u)</td>
            ${renderWatchCell(r.url_name, "custom", r.item_name)}
          </tr>
        `
        )
        .join("");
    } else if (kind === "endo") {
      els.valuationsThead.innerHTML = `
        <tr>
          <th scope="col">Ayatan Sculpture</th>
          <th scope="col" class="num">Endo Yield</th>
          <th scope="col" class="num">Best Ask</th>
          <th scope="col" class="num">Endo / Plat</th>
          <th scope="col" class="num">Plat / 1k Endo</th>
          <th scope="col" class="num">Sell Depth</th>
          <th scope="col" class="col-action">Watch</th>
        </tr>
      `;
      els.valuationsTbody.innerHTML = rows
        .map(
          (r) => `
          <tr
            class="trade-row"
            data-val-inspect="true"
            data-url="${esc(r.url_name)}"
            data-name="${esc(r.item_name)}"
            data-amber="${esc(r.amber_stars)}"
            data-cyan="${esc(r.cyan_stars)}"
            data-variant="${esc(r.variant_label)}"
          >
            <td>
              <div class="item-cell">
                <div class="item-name-line">
                  <button type="button" class="item-title-btn">${esc(r.item_name)}</button>
                  <span class="badge badge-accent">${esc(r.variant_label)}</span>
                </div>
                <span class="item-slug-line">${esc(r.url_name)}</span>
              </div>
            </td>
            <td class="num tabular">${esc(fmtInt(r.endo_yield))}</td>
            <td class="num tabular">${esc(fmtPlat(r.best_sell_plat))}</td>
            <td class="num tabular val-profit">${esc(fmtNum(r.endo_per_plat, 1))}</td>
            <td class="num tabular">${esc(fmtNum(r.plat_per_1k_endo, 1))}p</td>
            <td class="num tabular">${esc(r.sell_order_count)} (${esc(r.sell_quantity)}u)</td>
            ${renderWatchCell(r.url_name, "custom", r.item_name)}
          </tr>
        `
        )
        .join("");
    } else if (kind === "relics") {
      els.valuationsThead.innerHTML = `
        <tr>
          <th scope="col">Void Relic</th>
          <th scope="col" class="num">Intact Ask</th>
          <th scope="col" class="num">Radiant Ask</th>
          <th scope="col" class="num">Refine Spread</th>
          <th scope="col" class="num">Instant Spread</th>
          <th scope="col" class="num">Plat / 100 Traces</th>
          <th scope="col" class="num">Depth (I/R)</th>
          <th scope="col" class="col-action">Watch</th>
        </tr>
      `;
      els.valuationsTbody.innerHTML = rows
        .map((r) => {
          const spCls = r.refinement_spread_plat > 0 ? "val-profit" : r.refinement_spread_plat < 0 ? "val-loss" : "";
          const instCls =
            r.instant_refinement_spread_plat > 0
              ? "val-profit"
              : r.instant_refinement_spread_plat < 0
              ? "val-loss"
              : "val-muted";
          return `
            <tr class="trade-row" data-val-inspect="true" data-url="${esc(r.url_name)}" data-name="${esc(r.item_name)}" data-subtype="radiant" data-variant="Radiant">
              <td>
                <div class="item-cell">
                  <div class="item-name-line"><button type="button" class="item-title-btn">${esc(r.item_name)}</button></div>
                  <span class="item-slug-line">${esc(r.url_name)}</span>
                </div>
              </td>
              <td class="num tabular">${esc(fmtPlat(r.intact_best_sell))}</td>
              <td class="num tabular">${esc(fmtPlat(r.radiant_best_sell))}</td>
              <td class="num tabular ${spCls}">${esc(fmtSignedPlat(r.refinement_spread_plat))}</td>
              <td class="num tabular ${instCls}">${esc(fmtSignedPlat(r.instant_refinement_spread_plat))}</td>
              <td class="num tabular">${esc(fmtNum(r.plat_per_100_traces, 1))}p</td>
              <td class="num tabular">${esc(r.intact_sell_count)} / ${esc(r.radiant_sell_count)}</td>
              ${renderWatchCell(r.url_name, "custom", r.item_name)}
            </tr>
          `;
        })
        .join("");
    } else {
      els.valuationsThead.innerHTML = `
        <tr>
          <th scope="col">Mod &amp; Rarity</th>
          <th scope="col" class="num">R0 Ask</th>
          <th scope="col" class="num">Max Ask</th>
          <th scope="col" class="num">Gross</th>
          <th scope="col" class="num">Endo / Credits</th>
          <th scope="col" class="num">Net Margin</th>
          <th scope="col" class="num">Plat / 1k Endo</th>
          <th scope="col" class="col-action">Watch</th>
        </tr>
      `;
      els.valuationsTbody.innerHTML = rows
        .map((r) => {
          const netCls = r.net_margin_plat > 0 ? "val-profit" : r.net_margin_plat < 0 ? "val-loss" : "";
          return `
            <tr
              class="trade-row"
              data-val-inspect="true"
              data-url="${esc(r.url_name)}"
              data-name="${esc(r.item_name)}"
              data-rank="${esc(r.max_rank)}"
              data-variant="Rank ${esc(r.max_rank)}"
            >
              <td>
                <div class="item-cell">
                  <div class="item-name-line">
                    <button type="button" class="item-title-btn">${esc(r.item_name)}</button>
                    <span class="badge badge-accent">${esc(capitalizeWord(r.rarity))} · R${esc(r.max_rank)}</span>
                  </div>
                  <span class="item-slug-line">${esc(r.url_name)}</span>
                </div>
              </td>
              <td class="num tabular">${esc(fmtPlat(r.rank_0_buy))}</td>
              <td class="num tabular">${esc(fmtPlat(r.rank_max_sell))}</td>
              <td class="num tabular">${esc(fmtSignedPlat(r.gross_margin_plat))}</td>
              <td class="num tabular">${esc(fmtInt(r.endo_cost))}<span class="sub-cell-note tabular">${esc(fmtInt(r.credit_cost))} cr</span></td>
              <td class="num tabular ${netCls}">${esc(fmtNum(r.net_margin_plat, 1))}p</td>
              <td class="num tabular val-profit">${esc(fmtNum(r.plat_per_1k_endo, 2))}p</td>
              ${renderWatchCell(r.url_name, "custom", r.item_name)}
            </tr>
          `;
        })
        .join("");
    }
    syncSelectedTableRows();
  }

  // P1.2 Presets
  function readScannerFormRequest() {
    const mode = els.scanMode.value;
    const urlNames = els.scanItemsInput.value
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    return {
      mode,
      url_names: mode === "items" ? urlNames : [],
      tag: mode === "category" && els.scanTag.value ? els.scanTag.value : null,
      sets_only: mode === "category" ? els.scanSetsOnly.checked : false,
      query: mode === "category" && els.scanQuery.value.trim() ? els.scanQuery.value.trim() : null,
      limit: Math.min(50, Math.max(1, Number(els.scanLimit.value || 15))),
      max_targets: Math.min(100, Math.max(1, Number(els.scanMaxTargets.value || 50))),
      include_set_parts: els.scanIncludeParts.checked,
      include_stats: els.scanIncludeStats.checked,
      ttl_seconds: Math.max(0, Number(els.scanTtl.value || 300)),
      force_refresh: els.scanForceRefresh.checked,
    };
  }

  function applyRequestToScanForm(req) {
    if (!req) return;
    els.scanMode.value = req.mode || "category";
    els.scanTag.value = req.tag || "";
    els.scanQuery.value = req.query || "";
    els.scanItemsInput.value = Array.isArray(req.url_names) ? req.url_names.join(", ") : "";
    els.scanLimit.value = String(req.limit ?? 15);
    els.scanMaxTargets.value = String(req.max_targets ?? 50);
    els.scanTtl.value = String(req.ttl_seconds ?? 300);
    els.scanSetsOnly.checked = Boolean(req.sets_only);
    els.scanIncludeParts.checked = req.include_set_parts !== false;
    els.scanIncludeStats.checked = Boolean(req.include_stats);
    els.scanForceRefresh.checked = Boolean(req.force_refresh);
    syncScanModeFields();
  }

  async function loadPresets() {
    try {
      if (state.staticMode) {
        const stored = readJsonStorage(STATIC_PRESETS_KEY, []);
        state.presets = Array.isArray(stored) ? stored : [];
      } else {
        const list = await apiJson(apiUrl("./api/presets"));
        state.presets = Array.isArray(list) ? list : [];
      }
      renderPresets();
    } catch (err) {
      setStatus(`Could not load presets: ${err.message}`, "error");
    }
  }

  function renderPresets() {
    if (!state.presets.length) {
      els.presetPills.innerHTML = `<span class="meta-text">No saved presets yet.</span>`;
      return;
    }
    els.presetPills.innerHTML = state.presets
      .map((p) => {
        const selected = String(state.selectedPresetId) === String(p.id);
        return `
        <span class="preset-pill-group">
          <button
            type="button"
            class="preset-pill-btn ${selected ? "is-selected" : ""}"
            data-load-preset-id="${esc(p.id)}"
            aria-pressed="${selected ? "true" : "false"}"
          >${esc(p.name)}</button>
          <button type="button" class="preset-pill-del" data-del-preset-id="${esc(p.id)}" aria-label="Delete preset ${esc(p.name)}">×</button>
        </span>
      `;
      })
      .join("");
  }

  async function saveCurrentPreset() {
    const name = els.presetNameInput.value.trim();
    if (!name) {
      setStatus("Enter a preset name before saving.", "error");
      els.presetNameInput.focus();
      return;
    }
    const request = readScannerFormRequest();
    try {
      if (state.staticMode) {
        const list = readJsonStorage(STATIC_PRESETS_KEY, []);
        const next = Array.isArray(list) ? [...list] : [];
        const existingIdx = next.findIndex((p) => p.name === name);
        const entry = {
          id: existingIdx >= 0 ? next[existingIdx].id : Date.now(),
          name,
          request,
          created_at: Math.floor(Date.now() / 1000),
        };
        if (existingIdx >= 0) next[existingIdx] = entry;
        else next.unshift(entry);
        writeJsonStorage(STATIC_PRESETS_KEY, next);
        state.presets = next;
        renderPresets();
      } else {
        await apiJson(apiUrl("./api/presets"), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ name, request }),
        });
        await loadPresets();
      }
      els.presetNameInput.value = "";
      setStatus(`Saved scan preset "${name}".`, "success");
    } catch (err) {
      setStatus(`Could not save preset: ${err.message}`, "error");
    }
  }

  async function deletePreset(id) {
    try {
      if (String(state.selectedPresetId) === String(id)) {
        state.selectedPresetId = null;
      }
      if (state.staticMode) {
        const next = state.presets.filter((p) => String(p.id) !== String(id));
        writeJsonStorage(STATIC_PRESETS_KEY, next);
        state.presets = next;
        renderPresets();
      } else {
        await apiJson(apiUrl(`./api/presets/${encodeURIComponent(id)}`), { method: "DELETE" });
        await loadPresets();
      }
      setStatus("Deleted scan preset.", "normal");
    } catch (err) {
      setStatus(`Could not delete preset: ${err.message}`, "error");
    }
  }

  // P1.2 Realized Trade Log
  const tradeAC = {
    items: [],
    activeIndex: -1,
    timer: null,
  };

  function closeTradeDropdown() {
    if (!els.tradeItemDropdown) return;
    els.tradeItemDropdown.hidden = true;
    els.tradeItemDropdown.innerHTML = "";
    els.tradeUrlName.setAttribute("aria-expanded", "false");
    els.tradeUrlName.removeAttribute("aria-activedescendant");
    tradeAC.items = [];
    tradeAC.activeIndex = -1;
  }

  function selectTradeAutocompleteItem(item) {
    if (!item) return;
    els.tradeUrlName.value = item.url_name;
    if (els.tradeItemHint) {
      els.tradeItemHint.textContent = item.item_name || "";
    }
    closeTradeDropdown();
  }

  function updateTradeDropdownHighlight(nextIdx) {
    if (!tradeAC.items.length) return;
    const len = tradeAC.items.length;
    const clamped = ((nextIdx % len) + len) % len;
    tradeAC.activeIndex = clamped;
    const options = Array.from(els.tradeItemDropdown.querySelectorAll("[data-ac-idx]"));
    for (const opt of options) {
      const idx = Number(opt.dataset.acIdx);
      const active = idx === clamped;
      opt.classList.toggle("is-active", active);
      opt.setAttribute("aria-selected", active ? "true" : "false");
      if (active) {
        if (opt.id) els.tradeUrlName.setAttribute("aria-activedescendant", opt.id);
        opt.scrollIntoView({ block: "nearest" });
      }
    }
  }

  function renderTradeDropdown(items) {
    if (!Array.isArray(items) || items.length === 0) {
      closeTradeDropdown();
      return;
    }
    tradeAC.items = items;
    tradeAC.activeIndex = -1;
    els.tradeUrlName.removeAttribute("aria-activedescendant");
    els.tradeItemDropdown.innerHTML = items
      .map(
        (item, idx) => `
        <li role="presentation">
          <button
            type="button"
            id="trade-ac-opt-${idx}"
            role="option"
            class="autocomplete-option"
            data-ac-idx="${idx}"
            aria-selected="false"
          >
            <span class="ac-name">${esc(item.item_name || item.url_name)}</span>
            <code class="slug-code">${esc(item.url_name)}</code>
          </button>
        </li>
      `
      )
      .join("");
    els.tradeItemDropdown.hidden = false;
    els.tradeUrlName.setAttribute("aria-expanded", "true");
  }

  async function queryTradeAutocomplete() {
    const q = els.tradeUrlName.value.trim();
    if (!q) {
      abortRequest("tradeAutocomplete");
      closeTradeDropdown();
      return;
    }

    const { id, signal } = beginRequest("tradeAutocomplete");
    try {
      let items = [];
      if (state.staticMode) {
        if (state.staticCatalog === null) {
          try {
            const loaded = await apiJson("./snapshot/catalog.json", { signal });
            if (!isCurrentRequest("tradeAutocomplete", id)) return;
            state.staticCatalog = Array.isArray(loaded) ? loaded : [];
          } catch (err) {
            if (err?.name === "AbortError") throw err;
            state.staticCatalog = [];
          }
        }
        const ql = q.toLowerCase();
        items = (Array.isArray(state.staticCatalog) ? state.staticCatalog : [])
          .filter(
            (item) =>
              String(item.item_name || "").toLowerCase().includes(ql) ||
              String(item.url_name || "").toLowerCase().includes(ql)
          )
          .slice(0, 8);
      } else {
        const qs = new URLSearchParams({ q, limit: "8" });
        const data = await apiJson(apiUrl(`./api/items?${qs}`), { signal });
        if (!isCurrentRequest("tradeAutocomplete", id)) return;
        items = Array.isArray(data) ? data.slice(0, 8) : [];
      }
      if (!isCurrentRequest("tradeAutocomplete", id)) return;
      renderTradeDropdown(items);
    } catch (err) {
      if (err?.name === "AbortError") return;
      closeTradeDropdown();
    }
  }

  function updateTradeFormPreview() {
    if (!els.tradeFormPreview) return;
    const buyRaw = els.tradeBuyPlat.value.trim();
    const sellRaw = els.tradeSellPlat.value.trim();
    if (buyRaw === "" || sellRaw === "") {
      els.tradeFormPreview.textContent = "Enter buy & sell prices";
      els.tradeFormPreview.className = "meta-text tabular";
      return;
    }
    const buy = Number(buyRaw);
    const sell = Number(sellRaw);
    const qty = Math.max(1, Math.round(Number(els.tradeQuantity.value || 1)));
    if (Number.isNaN(buy) || buy < 0 || Number.isNaN(sell) || sell < 0) {
      els.tradeFormPreview.textContent = "Enter valid non-negative prices";
      els.tradeFormPreview.className = "meta-text tabular val-loss";
      return;
    }
    const profit = (sell - buy) * qty;
    const roi = buy > 0 ? ((sell - buy) / buy) * 100 : 0;
    const cls = profit > 0 ? "val-profit" : profit < 0 ? "val-loss" : "";
    els.tradeFormPreview.textContent = `Preview: ${fmtSignedPlat(profit)} (${fmtPct(roi, true)} ROI)`;
    els.tradeFormPreview.className = `meta-text tabular ${cls}`.trim();
  }

  function computeStaticPortfolioSummary(trades) {
    let totalUnits = 0;
    let totalCost = 0;
    let totalRev = 0;
    let totalProfit = 0;
    let wins = 0;
    for (const t of trades) {
      const qty = Number(t.quantity || 1);
      const buy = Number(t.buy_plat || 0);
      const sell = Number(t.sell_plat || 0);
      const profit = (sell - buy) * qty;
      totalUnits += qty;
      totalCost += buy * qty;
      totalRev += sell * qty;
      totalProfit += profit;
      if (profit > 0) wins += 1;
    }
    return {
      total_trades: trades.length,
      total_units: totalUnits,
      total_cost_plat: totalCost,
      total_revenue_plat: totalRev,
      total_profit_plat: totalProfit,
      avg_roi_pct: totalCost > 0 ? (totalProfit / totalCost) * 100 : 0,
      win_rate_pct: trades.length > 0 ? (wins / trades.length) * 100 : 0,
    };
  }

  async function loadTradeLog() {
    try {
      if (state.staticMode) {
        const trades = readJsonStorage(STATIC_TRADE_LOG_KEY, []);
        const list = Array.isArray(trades) ? trades : [];
        state.tradeLog = {
          trades: list,
          summary: computeStaticPortfolioSummary(list),
        };
      } else {
        const data = await apiJson(apiUrl("./api/portfolio/trades"));
        state.tradeLog = {
          trades: Array.isArray(data.trades) ? data.trades : [],
          summary: data.summary || state.tradeLog.summary,
        };
      }
      renderTradeLog();
    } catch (err) {
      setStatus(`Failed to load trade log: ${err.message}`, "error");
    }
  }

  function renderTradeLog() {
    const s = state.tradeLog.summary || {};
    const trades = state.tradeLog.trades || [];
    els.tabCountTrades.textContent = String(s.total_trades ?? trades.length);

    els.tradeSumProfit.textContent = fmtSignedPlat(s.total_profit_plat ?? 0);
    els.tradeSumProfit.className = `tabular ${
      (s.total_profit_plat ?? 0) > 0 ? "val-profit" : (s.total_profit_plat ?? 0) < 0 ? "val-loss" : ""
    }`;
    els.tradeSumRoi.textContent = fmtPct(s.avg_roi_pct ?? 0);
    els.tradeSumWinrate.textContent = fmtPct(s.win_rate_pct ?? 0);
    els.tradeSumCount.textContent = String(s.total_trades ?? trades.length);

    const hasRows = trades.length > 0;
    els.tradesEmpty.hidden = hasRows;
    els.tradesTableWrap.hidden = !hasRows;
    if (!hasRows) {
      els.tradeLogTbody.innerHTML = "";
      return;
    }

    els.tradeLogTbody.innerHTML = trades
      .map((t) => {
        const name = t.item_name || t.url_name;
        const variantBadge = t.variant_label
          ? `<span class="badge badge-accent">${esc(t.variant_label)}</span>`
          : "";
        const profitCls = t.profit_plat > 0 ? "val-profit" : t.profit_plat < 0 ? "val-loss" : "val-muted";
        return `
          <tr
            class="trade-row"
            data-trade-inspect="true"
            data-url="${esc(t.url_name)}"
            data-name="${esc(name)}"
          >
            <td>
              <div class="item-cell">
                <div class="item-name-line">
                  <button type="button" class="item-title-btn">${esc(name)}</button>
                  ${variantBadge}
                </div>
                <span class="item-slug-line">${esc(t.url_name)}${t.notes ? ` · ${esc(t.notes)}` : ""}</span>
              </div>
            </td>
            <td><span class="badge">${esc(capitalizeWord(t.strategy || "spread"))}</span></td>
            <td class="num tabular">${esc(fmtPlat(t.buy_plat))}</td>
            <td class="num tabular">${esc(fmtPlat(t.sell_plat))}</td>
            <td class="num tabular">${esc(t.quantity)}</td>
            <td class="num tabular ${profitCls}">${esc(fmtSignedPlat(t.profit_plat))}</td>
            <td class="num tabular ${profitCls}">${esc(fmtPct(t.roi_pct))}</td>
            <td class="tabular">${esc(fmtTimeAgo(t.closed_at))}</td>
            <td class="col-action">
              <button type="button" class="btn btn-ghost btn-sm" data-del-trade-id="${esc(t.id)}">Delete</button>
            </td>
          </tr>
        `;
      })
      .join("");
    syncSelectedTableRows();
  }

  async function submitTradeLog(e) {
    e.preventDefault();
    abortRequest("tradeAutocomplete");
    closeTradeDropdown();

    const urlName = els.tradeUrlName.value.trim();
    const variantLabel = els.tradeVariantLabel.value.trim() || null;
    const strategy = els.tradeStrategy.value || "spread";
    const buyRaw = els.tradeBuyPlat.value.trim();
    const sellRaw = els.tradeSellPlat.value.trim();
    const quantity = Math.max(1, Math.round(Number(els.tradeQuantity.value || 1)));
    const notes = els.tradeNotes.value.trim() || null;

    if (!urlName) {
      setStatus("Item slug is required.", "error");
      els.tradeUrlName.focus();
      return;
    }
    if (buyRaw === "") {
      setStatus("Buy price is required.", "error");
      els.tradeBuyPlat.focus();
      return;
    }
    if (sellRaw === "") {
      setStatus("Sell price is required.", "error");
      els.tradeSellPlat.focus();
      return;
    }

    const buyPlat = Number(buyRaw);
    const sellPlat = Number(sellRaw);
    if (Number.isNaN(buyPlat) || buyPlat < 0 || Number.isNaN(sellPlat) || sellPlat < 0 || quantity <= 0) {
      setStatus("Enter valid non-negative platinum prices and quantity >= 1.", "error");
      return;
    }

    try {
      if (state.staticMode) {
        const profitPlat = (sellPlat - buyPlat) * quantity;
        const roiPct = buyPlat > 0 ? ((sellPlat - buyPlat) / buyPlat) * 100 : 0;
        const cat = Array.isArray(state.staticCatalog)
          ? state.staticCatalog.find((c) => c.url_name === urlName)
          : null;
        const entry = {
          id: Date.now(),
          url_name: urlName,
          item_name: cat?.item_name || state.watchlistMap.get(urlName)?.item_name || null,
          variant_label: variantLabel,
          strategy,
          buy_plat: buyPlat,
          sell_plat: sellPlat,
          quantity,
          profit_plat: profitPlat,
          roi_pct: roiPct,
          notes,
          closed_at: Math.floor(Date.now() / 1000),
        };
        const existing = readJsonStorage(STATIC_TRADE_LOG_KEY, []);
        const next = Array.isArray(existing) ? [entry, ...existing] : [entry];
        writeJsonStorage(STATIC_TRADE_LOG_KEY, next);
      } else {
        await apiJson(apiUrl("./api/portfolio/trades"), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            url_name: urlName,
            variant_label: variantLabel,
            strategy,
            buy_plat: Math.round(buyPlat),
            sell_plat: Math.round(sellPlat),
            quantity,
            notes,
          }),
        });
      }
      els.tradeUrlName.value = "";
      els.tradeVariantLabel.value = "";
      els.tradeBuyPlat.value = "";
      els.tradeSellPlat.value = "";
      els.tradeQuantity.value = "1";
      els.tradeNotes.value = "";
      if (els.tradeItemHint) els.tradeItemHint.textContent = "";
      updateTradeFormPreview();
      await loadTradeLog();
      setStatus(`Logged trade for ${urlName}.`, "success");
    } catch (err) {
      setStatus(`Failed to log trade: ${err.message}`, "error");
    }
  }

  async function deleteTradeLog(id) {
    try {
      if (state.staticMode) {
        const next = (state.tradeLog.trades || []).filter((t) => String(t.id) !== String(id));
        writeJsonStorage(STATIC_TRADE_LOG_KEY, next);
      } else {
        await apiJson(apiUrl(`./api/portfolio/trades/${encodeURIComponent(id)}`), { method: "DELETE" });
      }
      await loadTradeLog();
      setStatus("Deleted trade entry.", "normal");
    } catch (err) {
      setStatus(`Failed to delete trade: ${err.message}`, "error");
    }
  }

  // Catalog Search & On-Demand Scanner
  async function searchCatalog() {
    const q = els.catalogSearchInput.value.trim();
    const tag = els.catalogSearchTag.value;
    const setsOnly = els.catalogSetsOnly.checked;

    if (!q && !tag && !setsOnly) {
      abortRequest("catalog");
      els.catalogResultsWrap.hidden = true;
      els.catalogResultsList.innerHTML = "";
      return;
    }

    const { id, signal } = beginRequest("catalog");
    const qs = new URLSearchParams({
      q,
      limit: "25",
      tag,
      sets_only: setsOnly ? "true" : "false",
    });

    try {
      let items;
      if (state.staticMode) {
        if (!Array.isArray(state.staticCatalog)) {
          const loaded = await apiJson("./snapshot/catalog.json", { signal });
          if (!isCurrentRequest("catalog", id)) return;
          state.staticCatalog = loaded;
        }
        const ql = q.toLowerCase();
        const tagL = tag.toLowerCase();
        items = state.staticCatalog
          .filter((item) => {
            if (
              ql &&
              !String(item.item_name || "").toLowerCase().includes(ql) &&
              !String(item.url_name || "").toLowerCase().includes(ql)
            ) {
              return false;
            }
            if (
              tagL &&
              !(Array.isArray(item.tags) && item.tags.some((t) => String(t).toLowerCase() === tagL))
            ) {
              return false;
            }
            if (setsOnly) {
              const isSet =
                (Array.isArray(item.tags) &&
                  item.tags.some((t) => String(t).toLowerCase() === "set")) ||
                String(item.url_name || "").endsWith("_set");
              if (!isSet) return false;
            }
            return true;
          })
          .slice(0, 25);
      } else {
        items = await apiJson(apiUrl(`./api/items?${qs}`), { signal });
        if (!isCurrentRequest("catalog", id)) return;
        if (Array.isArray(items)) {
          for (const item of items) {
            if (item && item.url_name) {
              state.catalogTagsMap.set(item.url_name, Array.isArray(item.tags) ? item.tags : []);
            }
          }
        }
      }
      if (!isCurrentRequest("catalog", id)) return;
      els.catalogResultsWrap.hidden = false;
      if (!Array.isArray(items) || items.length === 0) {
        els.catalogResultsList.innerHTML = `<li><span class="meta-text">No matching items in local catalog. Try Refresh Catalog if empty.</span></li>`;
        return;
      }

      els.catalogResultsList.innerHTML = items
        .map((item) => {
          const pinned = state.watchlistMap.has(item.url_name);
          const isSet = Array.isArray(item.tags) && item.tags.includes("set");
          return `
            <li>
              <div class="catalog-item-meta">
                <strong>${esc(item.item_name)}</strong>
                <code class="slug-code">${esc(item.url_name)}</code>
                ${isSet ? `<span class="badge badge-accent">Set</span>` : ""}
              </div>
              <div class="catalog-item-actions">
                <button type="button" class="btn btn-ghost btn-sm" data-inspect-url="${esc(item.url_name)}" data-inspect-name="${esc(item.item_name)}">Inspect</button>
                <button type="button" class="btn btn-sm ${pinned ? "btn-pinned" : "btn-secondary"}" data-pin-url="${esc(item.url_name)}" data-pin-category="${isSet ? "prime_set" : "custom"}">
                  ${pinIconSvg(pinned)}
                  <span>${pinned ? "Pinned" : "Pin"}</span>
                </button>
              </div>
            </li>
          `;
        })
        .join("");
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (!isCurrentRequest("catalog", id)) return;
      setStatus(`Catalog search error: ${err.message}`, "error");
    }
  }

  function syncScanModeFields() {
    const mode = els.scanMode.value;
    els.scanTagField.hidden = mode !== "category";
    els.scanQueryField.hidden = mode !== "category";
    els.scanSetsOnlyWrap.hidden = mode !== "category";
    els.scanItemsField.hidden = mode !== "items";
    updateScanEta();
  }

  function estimateScanMetrics(req) {
    const rps = Math.max(0.5, state.health.rps || 1.5);
    const limit = Math.min(50, Math.max(1, Number(req.limit || 15)));
    const maxTargets = Math.min(100, Math.max(1, Number(req.max_targets || 50)));
    const includeParts = req.include_set_parts !== false;
    const includeStats = Boolean(req.include_stats);

    let seedCount = limit;
    if (req.mode === "watchlist") {
      seedCount = Math.min(state.watchlist.length || 0, limit);
    } else if (req.mode === "items") {
      seedCount = Math.min(Array.isArray(req.url_names) ? req.url_names.length : 0, limit);
    }

    const estTargets = includeParts ? Math.min(maxTargets, seedCount * 4) : Math.min(maxTargets, seedCount);
    const callsPerTarget = includeStats ? 2 : 1;
    const estCalls = estTargets * callsPerTarget + (includeParts ? Math.min(seedCount, 10) : 0);
    const estSeconds = Math.ceil(estCalls / rps);
    return { rps, seedCount, estTargets, estSeconds };
  }

  function updateScanEta() {
    if (state.staticMode) {
      els.scanEtaBadge.textContent = "GitHub Pages Snapshot";
      els.scanEtaDetail.textContent =
        "Pre-scanned via GitHub Actions. Run cargo run -p wfm-web locally for live on-demand scans.";
      return;
    }
    const mode = els.scanMode.value;
    const slugs = els.scanItemsInput.value
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const { rps, seedCount, estTargets, estSeconds } = estimateScanMetrics({
      mode,
      url_names: slugs,
      limit: els.scanLimit.value || 15,
      max_targets: els.scanMaxTargets.value || 50,
      include_set_parts: els.scanIncludeParts.checked,
      include_stats: els.scanIncludeStats.checked,
    });

    els.scanEtaBadge.textContent = `Est. ~${estSeconds}s at ${rps.toFixed(1).replace(/\.0$/, "")} req/s`;
    if (!state.scanBusy) {
      els.scanEtaDetail.textContent =
        seedCount === 0 && mode !== "category"
          ? "Add items first or switch to Category mode."
          : `Up to ${estTargets} items (reuses ${els.scanTtl.value || 300}s cache).`;
    }
  }

  async function executeScan(payload) {
    if (state.staticMode || state.scanBusy) return null;
    state.scanBusy = true;
    const controller = new AbortController();
    state.scanAbortController = controller;

    const { estSeconds } = estimateScanMetrics(payload);
    const startedAt = Date.now();

    els.runScanBtn.disabled = true;
    els.cancelScanBtn.hidden = false;
    els.runScanLabel.textContent = "Scanning market… 0s";
    els.scanEtaDetail.textContent = `Elapsed 0s / est. ~${estSeconds}s`;
    setStatus("Running polite on-demand scan against warframe.market...");

    clearInterval(state.scanTimer);
    state.scanTimer = setInterval(() => {
      const elapsed = Math.floor((Date.now() - startedAt) / 1000);
      els.runScanLabel.textContent = `Scanning market… ${elapsed}s`;
      els.scanEtaDetail.textContent = `Elapsed ${elapsed}s / est. ~${estSeconds}s`;
    }, 1000);

    try {
      const report = await apiJson(apiUrl("./api/scan"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
        signal: controller.signal,
      });
      state.analyticsCache = {
        ingame: { ducats: null, endo: null, relics: null },
        online: { ducats: null, endo: null, relics: null },
        all: { ducats: null, endo: null, relics: null },
      };
      renderScanReport(report);
      await loadWatchlist();
      await loadFarm();
      await loadSpreads();
      await loadArbitrage();
      if (state.activeTab === "valuations") await loadValuations();
      if (state.inspector.open && state.inspector.urlName) {
        ensureInspectorAnalyticsCache(state.inspector.status || "ingame", state.inspector.urlName);
      }

      if (report.aborted_rate_limited) {
        setStatus("Scan paused early due to warframe.market HTTP 429 rate limit.", "error");
      } else {
        setStatus(
          `Scan complete: ${report.fetched_from_api} fetched, ${report.served_from_cache} cached (${(report.duration_ms / 1000).toFixed(1)}s).`,
          "success"
        );
      }
      return report;
    } catch (err) {
      if (err?.name === "AbortError") {
        setStatus("Scan cancelled in browser (active server item will finish cleanly).", "normal");
        return null;
      }
      const baseMsg =
        err.status === 409
          ? "Another scan is already running. Wait for it to finish before starting a new batch."
          : err.message;
      const retryNote =
        err.retryAfterSeconds && Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0
          ? ` Retry in ${Math.ceil(err.retryAfterSeconds)}s.`
          : "";
      const msg = `${baseMsg}${retryNote}`;
      setStatus(err.code === "local_rate_limited" ? msg : `Scan failed: ${msg}`, "error");
      els.scanReport.hidden = false;
      els.reportAlert.hidden = false;
      els.reportAlert.classList.add("is-danger");
      els.reportAlert.textContent = msg;
      return null;
    } finally {
      clearInterval(state.scanTimer);
      state.scanTimer = null;
      state.scanAbortController = null;
      state.scanBusy = false;
      els.runScanBtn.disabled = false;
      els.cancelScanBtn.hidden = true;
      els.runScanLabel.textContent = "Run On-Demand Scan";
      updateScanEta();
    }
  }

  function renderScanReport(report) {
    els.scanReport.hidden = false;
    els.reportDuration.textContent = `${(Number(report.duration_ms || 0) / 1000).toFixed(1)}s`;

    const alerts = [];
    let danger = false;
    if (report.aborted_rate_limited) {
      danger = true;
      alerts.push(
        "Halted immediately on HTTP 429 rate limit from warframe.market. Cached items already fetched were preserved; wait a minute before retrying with Force Refresh off."
      );
    }
    if (report.truncated_to_max_targets) {
      alerts.push(
        `Expanded set parts exceeded Max Targets and were capped at ${report.expanded_targets} targets to keep runtime polite.`
      );
    }
    if (alerts.length > 0) {
      els.reportAlert.hidden = false;
      els.reportAlert.classList.toggle("is-danger", danger);
      els.reportAlert.textContent = alerts.join(" ");
    } else {
      els.reportAlert.hidden = true;
      els.reportAlert.textContent = "";
    }

    const metrics = [
      ["Seed Items", report.requested_items ?? 0],
      ["Expanded Targets", report.expanded_targets ?? 0],
      ["Fetched Live", report.fetched_from_api ?? 0],
      ["Served Cached", report.served_from_cache ?? 0],
      ["Sets Resolved", report.sets_resolved ?? 0],
    ];
    els.reportMetrics.innerHTML = metrics
      .map(
        ([label, val]) => `
          <div class="report-metric-item">
            <dt>${esc(label)}</dt>
            <dd>${esc(val)}</dd>
          </div>
        `
      )
      .join("");

    const errors = Array.isArray(report.errors) ? report.errors : [];
    els.reportErrorsWrap.hidden = errors.length === 0;
    if (errors.length > 0) {
      els.reportErrorsList.innerHTML = errors
        .map(
          (e) => `
            <li>
              <code class="slug-code">${esc(e.url_name)}</code>
              <span class="badge badge-warning">${esc(e.stage)}</span>
              <span>${esc(e.error)}</span>
            </li>
          `
        )
        .join("");
    } else {
      els.reportErrorsList.innerHTML = "";
    }
  }

  async function quickScanPrimeSample() {
    setStatus("Checking catalog and scanning 10 Prime sets...");
    if (state.health.catalog_count === 0) {
      const ok = await refreshCatalog();
      if (!ok) return;
    }
    const report = await executeScan({
      mode: "category",
      tag: "prime",
      sets_only: true,
      limit: 10,
      max_targets: 50,
      include_set_parts: true,
      include_stats: false,
      ttl_seconds: 300,
      force_refresh: false,
    });
    if (report && state.activeTab === "scanner") {
      renderScanReport(report);
    }
  }

  // P3.1 Catalysts & Overdue Risk Engine
  async function loadCatalysts() {
    try {
      const data = state.staticMode
        ? await apiJson("./snapshot/catalysts.json")
        : await apiJson(apiUrl("./api/catalysts"));
      state.catalysts = {
        occurrences: Array.isArray(data.occurrences) ? data.occurrences : [],
        statuses: Array.isArray(data.statuses) ? data.statuses : [],
      };
      renderCatalysts();
    } catch {
      // Static snapshots built before P3.1 may omit catalysts.json; keep empty gracefully.
      state.catalysts = { occurrences: [], statuses: [] };
      renderCatalysts();
    }
  }

  function renderCatalysts() {
    const statuses = state.catalysts.statuses || [];
    const occurrences = state.catalysts.occurrences || [];
    const overdueCount = statuses.filter(
      (s) => s.phase === "overdue" || s.phase === "approaching"
    ).length;

    els.catalystsSummaryBadge.textContent = overdueCount > 0
      ? `${overdueCount} overdue/approaching · ${statuses.length} tracked`
      : `${statuses.length} tracked`;

    if (els.tabCountCatalysts) {
      els.tabCountCatalysts.textContent = String(overdueCount > 0 ? overdueCount : statuses.length);
    }

    if (statuses.length === 0) {
      els.catalystsStatusTbody.innerHTML = `<tr><td colspan="6" class="val-muted">No catalyst history available.</td></tr>`;
    } else {
      els.catalystsStatusTbody.innerHTML = statuses
        .map((s) => {
          let phaseCls = "badge";
          let phaseLabel = "Unknown";
          if (s.phase === "overdue") {
            phaseCls = "badge badge-warning";
            phaseLabel = "Overdue";
          } else if (s.phase === "approaching") {
            phaseCls = "badge badge-warning";
            phaseLabel = "Approaching";
          } else if (s.phase === "mid_cycle") {
            phaseCls = "badge";
            phaseLabel = "Mid-Cycle";
          } else if (s.phase === "post_event_trough") {
            phaseCls = "badge badge-profit";
            phaseLabel = "Post-Event Trough";
          }
          const matText =
            s.cycle_maturity !== null && s.cycle_maturity !== undefined
              ? `${Number(s.cycle_maturity).toFixed(2)}x`
              : "n/a";
          const medText =
            s.median_interval_days !== null && s.median_interval_days !== undefined
              ? `${s.median_interval_days}d`
              : "n/a";
          return `
            <tr>
              <td>
                <div class="item-cell">
                  <strong>${esc(s.title)}</strong>
                  <span class="item-slug-line">${esc(s.catalyst_key)}</span>
                </div>
              </td>
              <td>${esc(capitalizeWord(String(s.category || "").replace(/_/g, " ")))}</td>
              <td class="num tabular">${esc(s.days_since_last)}d</td>
              <td class="num tabular">${esc(medText)}</td>
              <td class="num tabular">${esc(matText)}</td>
              <td><span class="${phaseCls}">${esc(phaseLabel)}</span></td>
            </tr>
          `;
        })
        .join("");
    }

    const manualRows = occurrences.filter((o) => o.source === "manual");
    els.catalystsManualWrap.hidden = manualRows.length === 0;
    els.catalystsManualList.innerHTML = manualRows
      .map(
        (o) => `
        <li>
          <div class="catalog-item-meta">
            <strong>${esc(o.title)}</strong>
            <code class="slug-code">${esc(o.catalyst_key)}</code>
            <span class="meta-text tabular">${esc(o.started_at.slice(0, 10))}${
              o.ended_at ? ` to ${esc(o.ended_at.slice(0, 10))}` : ""
            }</span>
          </div>
          <div class="catalog-item-actions">
            ${
              state.staticMode
                ? ""
                : `<button type="button" class="btn btn-ghost btn-sm" data-del-catalyst-id="${esc(o.id)}">Delete</button>`
            }
          </div>
        </li>
      `
      )
      .join("");
  }

  async function refreshCatalysts() {
    if (state.staticMode) return;
    els.syncCatalystsBtn.disabled = true;
    els.catalystsStatus.textContent = "Syncing off-WFM worldstate & patch feeds...";
    try {
      const res = await apiJson(apiUrl("./api/catalysts/refresh"), { method: "POST" });
      await loadCatalysts();
      renderSpreads();
      renderArbitrage();
      const warnings = Array.isArray(res?.warnings) && res.warnings.length > 0
        ? ` (${res.warnings.join("; ")})`
        : "";
      els.catalystsStatus.textContent = `Worldstate sync complete${warnings}.`;
      setStatus(`Catalysts synced cleanly${warnings}.`, "success");
    } catch (err) {
      els.catalystsStatus.textContent = `Sync failed: ${err.message}`;
      setStatus(`Catalyst sync failed: ${err.message}`, "error");
    } finally {
      els.syncCatalystsBtn.disabled = false;
    }
  }

  async function submitCatalystForm(e) {
    e.preventDefault();
    if (state.staticMode) return;
    const splitList = (val) =>
      String(val || "")
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);

    const payload = {
      catalyst_key: els.catKey.value.trim(),
      title: els.catTitle.value.trim(),
      category: els.catCategory.value,
      started_at: els.catStartedAt.value.trim(),
      ended_at: els.catEndedAt.value.trim() || null,
      target_tags: splitList(els.catTags.value),
      target_slugs: splitList(els.catSlugs.value),
      notes: els.catNotes.value.trim() || null,
    };

    try {
      await apiJson(apiUrl("./api/catalysts"), {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      els.catNotes.value = "";
      await loadCatalysts();
      renderSpreads();
      renderArbitrage();
      els.catalystsStatus.textContent = `Added manual catalyst occurrence for ${payload.title}.`;
      setStatus(`Added manual catalyst: ${payload.title}.`, "success");
    } catch (err) {
      els.catalystsStatus.textContent = `Add failed: ${err.message}`;
      setStatus(`Could not add catalyst: ${err.message}`, "error");
    }
  }

  async function deleteCatalyst(id) {
    if (state.staticMode) return;
    try {
      await apiJson(apiUrl(`./api/catalysts/${encodeURIComponent(id)}`), { method: "DELETE" });
      await loadCatalysts();
      renderSpreads();
      renderArbitrage();
      setStatus("Deleted manual catalyst occurrence.", "normal");
    } catch (err) {
      setStatus(`Could not delete catalyst: ${err.message}`, "error");
    }
  }

  // P2.3 Opt-In Passive WebSocket Live-Book Stream via SSE
  function updateLiveStreamUi(statusObj) {
    const st = String(statusObj?.state || "stopped").toLowerCase();
    state.stream.state = st;
    const count = Number(
      statusObj?.active_subscriptions ??
        statusObj?.subscribed_count ??
        (Array.isArray(statusObj?.subscriptions) ? statusObj.subscriptions.length : 0)
    );
    state.stream.activeSubscriptions = count;

    els.liveStreamPill.classList.remove("is-connected", "is-connecting", "is-error");
    if (st === "connected") {
      els.liveStreamPill.classList.add("is-connected");
      els.liveStreamStatus.textContent = `Live Stream: On (${count})`;
      els.liveStreamBtnLabel.textContent = "Stop Stream";
    } else if (st === "connecting") {
      els.liveStreamPill.classList.add("is-connecting");
      els.liveStreamStatus.textContent = "Live Stream: Connecting";
      els.liveStreamBtnLabel.textContent = "Stop Stream";
    } else {
      els.liveStreamStatus.textContent = statusObj?.last_error
        ? `Live Stream: ${statusObj.last_error}`
        : "Live Stream: Off";
      if (statusObj?.last_error) els.liveStreamPill.classList.add("is-error");
      els.liveStreamBtnLabel.textContent = "Live Stream";
    }
  }

  function closeStreamEventSource() {
    if (state.stream.eventSource) {
      state.stream.eventSource.close();
      state.stream.eventSource = null;
    }
  }

  function openStreamEventSource() {
    if (state.staticMode) return;
    closeStreamEventSource();
    const es = new EventSource(apiUrl("./api/stream/events"));
    state.stream.eventSource = es;

    const handleDelta = (ev) => {
      try {
        const data = JSON.parse(ev.data);
        if (data?.status) updateLiveStreamUi(data.status);
        const slug = data?.url_name || data?.slug;
        if (state.inspector.open && slug && state.inspector.urlName === slug) {
          loadInspectorOrders(false);
        }
        clearTimeout(state.stream.refreshTimer);
        state.stream.refreshTimer = setTimeout(() => {
          if (state.activeTab === "spreads") loadSpreads();
          else if (state.activeTab === "arbitrage") loadArbitrage();
          else if (state.activeTab === "valuations") loadValuations();
        }, 350);
      } catch {
        // Ignore malformed SSE frame.
      }
    };

    const handleStatus = (ev) => {
      try {
        const data = JSON.parse(ev.data);
        updateLiveStreamUi(data?.status || data);
      } catch {
        // Ignore malformed status frame.
      }
    };

    es.addEventListener("order_delta", handleDelta);
    es.addEventListener("status", handleStatus);
    es.onmessage = handleDelta;
    es.onerror = () => {
      if (state.stream.state === "stopped") {
        closeStreamEventSource();
      }
    };
  }

  async function syncStreamStatusOnInit() {
    if (state.staticMode) return;
    try {
      const st = await apiJson(apiUrl("./api/stream/status"));
      updateLiveStreamUi(st);
      const s = String(st?.state || "stopped").toLowerCase();
      if (s === "connected" || s === "connecting") {
        openStreamEventSource();
      }
    } catch {
      // Stream endpoint optional/unavailable; stay cleanly stopped.
    }
  }

  async function toggleLiveStream() {
    if (state.staticMode) return;
    els.liveStreamBtn.disabled = true;
    const active = state.stream.state === "connected" || state.stream.state === "connecting";
    try {
      if (active) {
        const st = await apiJson(apiUrl("./api/stream/stop"), { method: "POST" });
        closeStreamEventSource();
        updateLiveStreamUi(st);
        setStatus("Live WebSocket stream stopped.", "normal");
      } else {
        const targets = [];
        if (state.inspector.open && state.inspector.urlName) targets.push(state.inspector.urlName);
        for (const w of state.watchlist) {
          if (!targets.includes(w.url_name)) targets.push(w.url_name);
        }
        const st = await apiJson(apiUrl("./api/stream/start"), {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(targets.length > 0 ? { url_names: targets } : {}),
        });
        updateLiveStreamUi(st);
        openStreamEventSource();
        setStatus("Live WebSocket book stream started.", "success");
      }
    } catch (err) {
      els.liveStreamPill.classList.add("is-error");
      els.liveStreamStatus.textContent = `Live Stream: ${err.message}`;
      setStatus(`Live stream error: ${err.message}`, "error");
    } finally {
      els.liveStreamBtn.disabled = false;
    }
  }

  // Inspector
  function updateInspectorPinButton() {
    if (!state.inspector.urlName) return;
    const pinned = state.watchlistMap.has(state.inspector.urlName);
    els.inspectorPinBtn.innerHTML = `${pinIconSvg(pinned)}<span>${pinned ? "Pinned" : "Pin"}</span>`;
    els.inspectorPinBtn.className = `btn ${pinned ? "btn-pinned" : "btn-secondary"}`;
  }

  function closeInspector() {
    state.inspector.open = false;
    abortRequest("inspectorOrders");
    abortRequest("inspectorStats");
    els.inspectorRefreshBtn.disabled = false;
    els.inspectorStatsRefreshBtn.disabled = false;
    els.inspectorPanel.hidden = true;
    els.workspaceLayout.classList.remove("has-inspector");
    syncSelectedTableRows();

    const trigger = state.inspector.triggerEl;
    if (trigger && trigger.isConnected && !trigger.closest("[hidden]")) {
      trigger.focus();
    } else {
      const visibleHeading = Array.from(
        document.querySelectorAll(".workspace-main h2[tabindex='-1']")
      ).find((h2) => !h2.closest("[hidden]"));
      if (visibleHeading) {
        visibleHeading.focus();
      } else {
        const activeTabBtn = els.tabButtons.find((b) => b.classList.contains("is-active"));
        if (activeTabBtn) activeTabBtn.focus();
      }
    }
    state.inspector.triggerEl = null;
  }

  function inferModRarityClient(urlName, itemName, tags) {
    const tagList = (Array.isArray(tags) ? tags : []).map((t) => String(t).toLowerCase());
    if (tagList.some((t) => ["legendary", "primed", "umbral", "archon"].includes(t))) return "legendary";
    if (tagList.some((t) => ["rare", "galvanized", "corrupted", "nightmare"].includes(t))) return "rare";
    if (tagList.includes("uncommon")) return "uncommon";
    if (tagList.includes("common")) return "common";
    const name = String(itemName || urlName || "");
    if (/^(primed|umbral|archon)\b/i.test(name)) return "legendary";
    if (/^galvanized\b/i.test(name)) return "rare";
    return "rare";
  }

  function isArcaneItem(urlName, tags) {
    const tagList = (Array.isArray(tags) ? tags : []).map((t) => String(t).toLowerCase());
    if (tagList.some((t) => t === "arcane_enhancement" || t === "arcane")) return true;
    return String(urlName || "").toLowerCase().includes("arcane_");
  }

  function renderInspectorMetaBadges() {
    const badges = [];
    const { avg90d, trendDelta, recurrenceHints, urlName } = state.inspector;

    if (avg90d !== null && avg90d !== undefined) {
      badges.push(`<span class="badge tabular">90d Avg ${esc(fmtNum(avg90d, 1))}p</span>`);
    }
    if (trendDelta !== null && trendDelta !== undefined) {
      const cls = Number(trendDelta) > 0 ? "badge badge-profit" : Number(trendDelta) < 0 ? "badge badge-loss" : "badge";
      badges.push(`<span class="${cls} tabular">Trend Δ ${esc(fmtPct(trendDelta, true))}</span>`);
    }

    // Match recurrence hints (from row or from state.catalysts.statuses)
    let hints = Array.isArray(recurrenceHints) ? recurrenceHints : [];
    if (hints.length === 0 && state.catalysts.statuses.length > 0) {
      const tags = getItemTags(urlName).map((t) => String(t).toLowerCase());
      hints = state.catalysts.statuses.filter((s) => {
        const slugMatch = Array.isArray(s.target_slugs) && s.target_slugs.includes(urlName);
        const tagMatch =
          Array.isArray(s.target_tags) &&
          s.target_tags.some((t) => tags.includes(String(t).toLowerCase()));
        return slugMatch || tagMatch;
      });
    }
    if (hints.length > 0) {
      badges.push(renderRecurrenceBadges(hints, 2));
    }

    // Valuation hints from static/cached scope if loaded
    const scope = state.inspector.status || "ingame";
    const scopeData = state.staticTrades?.[scope] || state.analyticsCache?.[scope];
    if (scopeData) {
      const ducat = (scopeData.ducats || []).find((d) => d.url_name === urlName);
      if (ducat) {
        badges.push(
          `<span class="badge tabular">${esc(ducat.ducats)} Ducats · ${esc(fmtNum(ducat.ducats_per_plat, 1))} d/p</span>`
        );
      }
      const ayatan = (scopeData.endo || []).find(
        (e) =>
          e.url_name === urlName &&
          (state.inspector.amberStars === null || Number(e.amber_stars) === state.inspector.amberStars) &&
          (state.inspector.cyanStars === null || Number(e.cyan_stars) === state.inspector.cyanStars)
      );
      if (ayatan) {
        badges.push(
          `<span class="badge tabular">${esc(fmtInt(ayatan.endo_yield))} Endo · ${esc(fmtNum(ayatan.endo_per_plat, 1))} e/p</span>`
        );
      }
      const relic = (scopeData.relics || []).find((r) => r.url_name === urlName);
      if (relic) {
        badges.push(
          `<span class="badge tabular">Refinement ${esc(fmtSignedPlat(relic.refinement_spread_plat))}</span>`
        );
      }
    }

    if (badges.length > 0) {
      els.inspectorMetaBadges.hidden = false;
      els.inspectorMetaBadges.innerHTML = badges.join("");
    } else {
      els.inspectorMetaBadges.hidden = true;
      els.inspectorMetaBadges.innerHTML = "";
    }
  }

  function updateInspectorRankCalculator() {
    const urlName = state.inspector.urlName;
    const orders = state.inspector.orders || [];
    const tags = getItemTags(urlName);
    const hasRankedOrders = orders.some((o) => Number(o.rank ?? -1) >= 0);
    const distinctRanks = new Set(
      orders.map((o) => Number(o.rank ?? -1)).filter((r) => r >= 0)
    );
    const isModEligible =
      !isArcaneItem(urlName, tags) &&
      state.inspector.subtype === null &&
      state.inspector.amberStars === null &&
      state.inspector.cyanStars === null &&
      (state.inspector.rank >= 0 || distinctRanks.size > 1 || (hasRankedOrders && tags.includes("mod")));

    els.inspectorRankCalcSection.hidden = !isModEligible;
    if (!isModEligible) return;

    const positiveRanks = Array.from(distinctRanks).filter((r) => r > 0);
    const maxRank = positiveRanks.length > 0 ? Math.max(...positiveRanks) : 10;
    els.calcRankPair.textContent = `R0 → R${maxRank}`;

    const validSingle = orders.filter(
      (o) => o.visible !== false && Number(o.platinum) > 0 && Number(o.quantity) > 0 && Number(o.per_trade || 1) <= 1
    );
    const r0Sells = validSingle
      .filter((o) => o.order_type === "sell" && Number(o.rank) === 0)
      .sort((a, b) => a.platinum - b.platinum);
    const rMaxSells = validSingle
      .filter((o) => o.order_type === "sell" && Number(o.rank) === maxRank)
      .sort((a, b) => a.platinum - b.platinum);
    const rMaxBuys = validSingle
      .filter((o) => o.order_type === "buy" && Number(o.rank) === maxRank)
      .sort((a, b) => b.platinum - a.platinum);

    const rarity = els.calcModRarity.value || "rare";
    const endoCostPer1k = Math.max(0, Number(els.calcEndoCost.value || 0));
    const costTable = MOD_COSTS[rarity] || MOD_COSTS.rare;
    const factor = (1 << Math.min(10, Math.max(0, maxRank))) - 1;
    const endo = costTable.endoPerUnit * factor;
    const credits = costTable.creditsPerUnit * factor;

    els.calcEndo.textContent = fmtInt(endo);
    els.calcCredits.textContent = fmtInt(credits);

    if (r0Sells.length === 0 || rMaxSells.length === 0) {
      els.calcPrices.textContent = "n/a";
      els.calcNetMargin.textContent = "n/a";
      els.calcNetMargin.className = "tabular";
      els.calcPlatPerEndo.textContent = "n/a";
      els.calcNote.textContent = `Need both Rank 0 and Rank ${maxRank} sell asks in loaded order book.`;
      return;
    }

    const r0Buy = Number(r0Sells[0].platinum);
    const rMaxSell = Number(rMaxSells[0].platinum);
    const grossMargin = rMaxSell - r0Buy;
    const netMargin = grossMargin - (endo / 1000) * endoCostPer1k;
    const platPer1kEndo = endo > 0 ? grossMargin / (endo / 1000) : 0;

    els.calcPrices.textContent = `${r0Buy}p → ${rMaxSell}p`;
    els.calcNetMargin.textContent = `${fmtNum(netMargin, 1)}p`;
    els.calcNetMargin.className = `tabular ${
      netMargin > 0 ? "val-profit" : netMargin < 0 ? "val-loss" : ""
    }`;
    els.calcPlatPerEndo.textContent = `${fmtNum(platPer1kEndo, 2)}p`;

    const instantText =
      rMaxBuys.length > 0
        ? `Instant R${maxRank} bid: ${rMaxBuys[0].platinum}p (gross ${fmtSignedPlat(
            Number(rMaxBuys[0].platinum) - r0Buy
          )}).`
        : "No R-max instant buy bids cached.";
    els.calcNote.textContent = `Gross ${fmtSignedPlat(grossMargin)} before Endo cost. ${instantText}`;
  }

  function ensureInspectorAnalyticsCache(scope, urlName) {
    if (state.staticMode) return;
    const normScope = scope || "ingame";
    if (!state.analyticsCache[normScope]) {
      state.analyticsCache[normScope] = { ducats: null, endo: null, relics: null };
    }
    const missingKinds = ["ducats", "endo", "relics"].filter(
      (k) => !Array.isArray(state.analyticsCache[normScope][k])
    );
    if (missingKinds.length === 0) return;

    Promise.all(
      missingKinds.map(async (kind) => {
        try {
          const qs = new URLSearchParams({ status: normScope, limit: "200" });
          const data = await apiJson(apiUrl(`./api/analytics/${kind}?${qs}`));
          state.analyticsCache[normScope][kind] = Array.isArray(data.entries) ? data.entries : [];
        } catch {
          // Ignore optional analytics badge fetch errors.
        }
      })
    ).then(() => {
      if (state.inspector.open && state.inspector.urlName === urlName) {
        renderInspectorMetaBadges();
      }
    });
  }

  async function openInspector({
    urlName,
    itemName,
    rank = -1,
    subtype = null,
    amberStars = null,
    cyanStars = null,
    variantLabel = null,
    avg90d = null,
    vs90d = null,
    trendDelta = null,
    recurrenceHints = null,
    refreshOrders = false,
    triggerEl = null,
  }) {
    const spreadMatch = state.spreads.find(
      (s) =>
        s.url_name === urlName &&
        Number(s.rank ?? -1) === Number(rank ?? -1) &&
        (s.subtype ?? null) === (subtype || null)
    );
    const arbMatch = state.arbitrage.find((a) => a.set_url_name === urlName);

    const activeEl =
      document.activeElement && document.activeElement !== document.body
        ? document.activeElement
        : null;
    state.inspector.open = true;
    state.inspector.triggerEl = triggerEl || activeEl;
    state.inspector.urlName = urlName;
    state.inspector.itemName = itemName || urlName;
    state.inspector.rank = Number(rank ?? -1);
    state.inspector.subtype = subtype || null;
    state.inspector.amberStars =
      amberStars !== "" && amberStars !== null && amberStars !== undefined ? Number(amberStars) : null;
    state.inspector.cyanStars =
      cyanStars !== "" && cyanStars !== null && cyanStars !== undefined ? Number(cyanStars) : null;
    state.inspector.variantLabel = variantLabel || null;
    state.inspector.avg90d = avg90d ?? spreadMatch?.avg_price_90d ?? null;
    state.inspector.vs90d = vs90d ?? spreadMatch?.price_vs_90d_pct ?? null;
    state.inspector.trendDelta = trendDelta ?? spreadMatch?.trend_delta_pct ?? null;
    state.inspector.recurrenceHints =
      recurrenceHints ?? spreadMatch?.recurrence_hints ?? arbMatch?.recurrence_hints ?? [];
    state.inspector.status =
      state.activeTab === "arbitrage"
        ? els.arbStatus.value
        : state.activeTab === "valuations"
        ? els.valStatus.value
        : els.spreadStatus.value;

    // Immediate skeleton clear before awaiting orders/stats
    state.inspector.orders = [];
    state.inspector.fetchedAt = null;
    const loadingRowHtml = `<tr class="loading-row"><td colspan="4" class="loading-cell">Loading orders...</td></tr>`;
    els.inspectorBuysTbody.innerHTML = loadingRowHtml;
    els.inspectorSellsTbody.innerHTML = loadingRowHtml;
    els.inspectorBookMeta.textContent = "Loading...";
    els.inspectorFetchedAt.textContent = "Loading snapshot...";
    els.inspectorRankCalcSection.hidden = true;
    els.inspectorRank.hidden = true;
    els.inspectorRank.innerHTML = "";
    els.statMedian.textContent = "...";
    els.statAvg.textContent = "...";
    els.statRange.textContent = "...";
    els.statVol.textContent = "...";
    els.statChange.textContent = "...";
    els.statChange.className = "tabular";
    els.inspectorStatsNote.textContent = "Loading price history...";
    renderSvgChart([], "Loading price history...");

    els.calcModRarity.value = inferModRarityClient(urlName, itemName, getItemTags(urlName));

    els.inspectorPanel.hidden = false;
    els.workspaceLayout.classList.add("has-inspector");
    els.inspectorTitle.textContent = state.inspector.itemName;
    els.inspectorSlug.textContent = urlName;
    if (state.inspector.variantLabel) {
      els.inspectorVariant.hidden = false;
      els.inspectorVariant.textContent = state.inspector.variantLabel;
    } else {
      els.inspectorVariant.hidden = true;
      els.inspectorVariant.textContent = "";
    }
    syncInspectorOwnedUi();
    renderInspectorMetaBadges();
    ensureInspectorAnalyticsCache(state.inspector.status, urlName);
    updateInspectorPinButton();
    syncSelectedTableRows();

    if (
      typeof window !== "undefined" &&
      typeof window.matchMedia === "function" &&
      window.matchMedia("(max-width: 1080px)").matches
    ) {
      els.inspectorPanel.scrollIntoView({
        behavior: prefersReducedMotion() ? "auto" : "smooth",
        block: "start",
      });
    }
    els.inspectorTitle.focus({ preventScroll: true });

    await Promise.all([loadInspectorOrders(refreshOrders), loadInspectorStats(false)]);
  }

  async function loadStaticItemBundle(urlName, { signal } = {}) {
    if (state.staticItemsCache.has(urlName)) {
      return state.staticItemsCache.get(urlName);
    }
    const bundle = await apiJson(`./snapshot/items/${encodeURIComponent(urlName)}.json`, { signal });
    if (signal?.aborted) {
      const err = new Error("Aborted");
      err.name = "AbortError";
      throw err;
    }
    state.staticItemsCache.set(urlName, bundle);
    return bundle;
  }

  function orderMatchesStatus(order, scope) {
    if (scope === "all") return true;
    if (scope === "online") {
      return order.user_status === "ingame" || order.user_status === "online";
    }
    return order.user_status === "ingame";
  }

  async function loadOrdersForSlug(urlName, scope, refresh = false, { signal } = {}) {
    if (state.staticMode) {
      const bundle = await loadStaticItemBundle(urlName, { signal });
      return {
        fetched_at: bundle.fetched_at ?? null,
        orders: (Array.isArray(bundle.orders) ? bundle.orders : []).filter((o) =>
          orderMatchesStatus(o, scope)
        ),
      };
    }
    const qs = new URLSearchParams({
      status: scope || "ingame",
      refresh: refresh ? "true" : "false",
    });
    return apiJson(apiUrl(`./api/orders/${encodeURIComponent(urlName)}?${qs}`), { signal });
  }

  async function loadInspectorOrders(refresh = false) {
    const expectedUrl = state.inspector.urlName;
    if (!expectedUrl) return;
    const { id, signal } = beginRequest("inspectorOrders");
    els.inspectorRefreshBtn.disabled = true;

    try {
      let data;
      try {
        data = await loadOrdersForSlug(
          expectedUrl,
          state.inspector.status || "ingame",
          refresh,
          { signal }
        );
      } catch (err) {
        if (err?.name === "AbortError") return;
        if (state.staticMode && err.status === 404) {
          if (
            !isCurrentRequest("inspectorOrders", id) ||
            !state.inspector.open ||
            state.inspector.urlName !== expectedUrl
          ) {
            return;
          }
          state.inspector.orders = [];
          state.inspector.fetchedAt = null;
          els.inspectorFetchedAt.textContent = "Not included in this static snapshot";
          renderOrderBook();
          updateInspectorRankCalculator();
          return;
        }
        throw err;
      }

      if (
        !isCurrentRequest("inspectorOrders", id) ||
        !state.inspector.open ||
        state.inspector.urlName !== expectedUrl
      ) {
        return;
      }

      state.inspector.orders = Array.isArray(data.orders) ? data.orders : [];
      state.inspector.fetchedAt = data.fetched_at ?? null;
      els.inspectorFetchedAt.textContent = state.inspector.fetchedAt
        ? `Snapshot ${fmtTimeAgo(state.inspector.fetchedAt)}`
        : "No cached order snapshot";
      renderOrderBook();
      updateInspectorRankCalculator();
      if (refresh && !state.staticMode) {
        if (state.activeTab === "farm") loadFarm();
        else if (state.activeTab === "spreads") loadSpreads();
        else if (state.activeTab === "arbitrage") loadArbitrage();
        else if (state.activeTab === "valuations") loadValuations();
      }
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (
        !isCurrentRequest("inspectorOrders", id) ||
        !state.inspector.open ||
        state.inspector.urlName !== expectedUrl
      ) {
        return;
      }
      const retryNote =
        err.retryAfterSeconds && Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0
          ? ` (retry in ${Math.ceil(err.retryAfterSeconds)}s)`
          : "";
      const errText = `${err.message}${retryNote}`;
      els.inspectorFetchedAt.textContent = `Order load error: ${errText}`;
      setStatus(`Order refresh failed: ${errText}`, "error");
      const errRowHtml = `<tr><td colspan="4" class="empty-cell val-loss">Failed to load orders: ${esc(errText)} <button type="button" class="btn btn-ghost btn-sm" data-action="retry-inspector-orders">Retry</button></td></tr>`;
      els.inspectorBuysTbody.innerHTML = errRowHtml;
      els.inspectorSellsTbody.innerHTML = errRowHtml;
    } finally {
      if (isCurrentRequest("inspectorOrders", id)) {
        els.inspectorRefreshBtn.disabled = false;
      }
    }
  }

  function orderMatchesInspectorVariant(order) {
    if (state.inspector.rank >= 0 && Number(order.rank ?? -1) !== state.inspector.rank) {
      return false;
    }
    if (state.inspector.subtype && (order.subtype || null) !== state.inspector.subtype) {
      return false;
    }
    if (
      state.inspector.amberStars !== null &&
      Number(order.amber_stars ?? -1) !== state.inspector.amberStars
    ) {
      return false;
    }
    if (
      state.inspector.cyanStars !== null &&
      Number(order.cyan_stars ?? -1) !== state.inspector.cyanStars
    ) {
      return false;
    }
    return true;
  }

  function renderOrderBook() {
    let orders = state.inspector.orders;
    const hasSpecificVariant =
      state.inspector.rank >= 0 ||
      state.inspector.subtype !== null ||
      state.inspector.amberStars !== null ||
      state.inspector.cyanStars !== null;

    if (hasSpecificVariant) {
      orders = orders.filter(orderMatchesInspectorVariant);
    }

    const buys = orders
      .filter((o) => o.order_type === "buy")
      .sort((a, b) => b.platinum - a.platinum)
      .slice(0, 10);
    const sells = orders
      .filter((o) => o.order_type === "sell")
      .sort((a, b) => a.platinum - b.platinum)
      .slice(0, 10);

    els.inspectorBookMeta.textContent = `${buys.length} bids / ${sells.length} asks (${state.inspector.status})`;

    const renderRows = (list, side, emptyLabel) => {
      if (list.length === 0) {
        return `<tr><td colspan="4" class="val-muted">${esc(emptyLabel)}</td></tr>`;
      }
      return list
        .map((o) => {
          const statusCls =
            o.user_status === "ingame"
              ? "is-ingame"
              : o.user_status === "online"
              ? "is-online"
              : "";
          const statusShort =
            o.user_status === "ingame" ? "IG" : o.user_status === "online" ? "ON" : "OFF";
          const perTrade = o.per_trade > 1 ? ` (min ${o.per_trade})` : "";
          const whisper = formatWhisper({
            side,
            ingameName: o.ingame_name,
            itemName: state.inspector.itemName || state.inspector.urlName,
            platinum: o.platinum,
            rank: o.rank,
            subtype: o.subtype,
            amberStars: o.amber_stars,
            cyanStars: o.cyan_stars,
          });
          return `
            <tr>
              <td>
                <div class="trader-cell">
                  <span class="status-tag ${statusCls}">${esc(statusShort)}</span>
                  <span class="trader-name" title="${esc(o.ingame_name)}">${esc(o.ingame_name)}</span>
                </div>
              </td>
              <td class="num tabular">${esc(o.quantity)}${esc(perTrade)}</td>
              <td class="num tabular">${esc(fmtPlat(o.platinum))}</td>
              <td class="col-action">
                <button type="button" class="btn btn-ghost btn-sm copy-whisper-btn" data-copy-whisper="${esc(whisper)}">Copy</button>
              </td>
            </tr>
          `;
        })
        .join("");
    };

    els.inspectorBuysTbody.innerHTML = renderRows(buys, "buy", "No matching buy bids");
    els.inspectorSellsTbody.innerHTML = renderRows(sells, "sell", "No matching sell asks");
  }

  async function loadInspectorStats(refresh = false) {
    const expectedUrl = state.inspector.urlName;
    if (!expectedUrl) return;
    const { id, signal } = beginRequest("inspectorStats");
    els.inspectorStatsRefreshBtn.disabled = true;

    try {
      let data;
      if (state.staticMode) {
        try {
          const bundle = await loadStaticItemBundle(expectedUrl, { signal });
          if (
            !isCurrentRequest("inspectorStats", id) ||
            !state.inspector.open ||
            state.inspector.urlName !== expectedUrl
          ) {
            return;
          }
          const win = els.inspectorWindow.value;
          let ranks = [];
          let statsMap = {};
          if (win === "48hours") {
            ranks = Array.isArray(bundle.available_ranks_48h) ? bundle.available_ranks_48h : [];
            statsMap = bundle.stats_48hours || {};
          } else if (win === "365days") {
            ranks = Array.isArray(bundle.available_ranks_365d) ? bundle.available_ranks_365d : [];
            statsMap = bundle.stats_365days || {};
          } else if (win === "all") {
            ranks = Array.isArray(bundle.available_ranks_all) ? bundle.available_ranks_all : [];
            statsMap = bundle.stats_all || {};
          } else {
            ranks = Array.isArray(bundle.available_ranks_90d) ? bundle.available_ranks_90d : [];
            statsMap = bundle.stats_90days || {};
          }
          const requestedRank = String(state.inspector.rank >= 0 ? state.inspector.rank : -1);
          let entry = statsMap[requestedRank];
          if (!entry && ranks.length > 0) {
            entry = statsMap[String(ranks[ranks.length - 1])];
          }
          data = {
            available_ranks: ranks,
            summary: entry?.summary || { series: { mod_rank: Number(requestedRank) } },
            points: Array.isArray(entry?.points) ? entry.points : [],
          };
        } catch (err) {
          if (err?.name === "AbortError") return;
          if (err.status === 404) {
            if (
              !isCurrentRequest("inspectorStats", id) ||
              !state.inspector.open ||
              state.inspector.urlName !== expectedUrl
            ) {
              return;
            }
            els.inspectorRank.hidden = true;
            els.inspectorRank.innerHTML = "";
            renderSvgChart([]);
            els.inspectorStatsNote.textContent = "Not included in this static snapshot.";
            return;
          }
          throw err;
        }
      } else {
        const qs = new URLSearchParams({
          source: "closed",
          window: els.inspectorWindow.value,
          order_type: "closed",
          mod_rank: String(state.inspector.rank >= 0 ? state.inspector.rank : -1),
          refresh: refresh ? "true" : "false",
        });
        data = await apiJson(apiUrl(`./api/stats/${encodeURIComponent(expectedUrl)}?${qs}`), {
          signal,
        });
      }

      if (
        !isCurrentRequest("inspectorStats", id) ||
        !state.inspector.open ||
        state.inspector.urlName !== expectedUrl
      ) {
        return;
      }

      const ranks = Array.isArray(data.available_ranks) ? data.available_ranks : [];
      const activeRank = data.summary?.series?.mod_rank ?? state.inspector.rank;
      if (ranks.length > 1) {
        els.inspectorRank.hidden = false;
        els.inspectorRank.innerHTML = ranks
          .map(
            (r) =>
              `<option value="${esc(r)}" ${r === activeRank ? "selected" : ""}>${
                r < 0 ? "Base" : `Rank ${r}`
              }</option>`
          )
          .join("");
      } else {
        els.inspectorRank.hidden = true;
        els.inspectorRank.innerHTML = "";
      }

      const s = data.summary || {};
      els.statMedian.textContent =
        s.latest_median !== null && s.latest_median !== undefined ? `${fmtNum(s.latest_median, 1)}p` : "n/a";
      els.statAvg.textContent =
        s.latest_avg !== null && s.latest_avg !== undefined ? `${fmtNum(s.latest_avg, 1)}p` : "n/a";
      els.statRange.textContent =
        s.latest_min !== null && s.latest_max !== null && s.latest_min !== undefined
          ? `${fmtNum(s.latest_min)}-${fmtNum(s.latest_max)}p`
          : "n/a";
      els.statVol.textContent = String(s.total_volume ?? 0);
      els.statChange.textContent = fmtPct(s.change_pct, true);
      els.statChange.className = `tabular ${
        s.change_pct > 0 ? "val-profit" : s.change_pct < 0 ? "val-loss" : ""
      }`;

      if (
        (els.inspectorWindow.value === "90days" || els.inspectorWindow.value === "all") &&
        state.inspector.avg90d === null &&
        s.latest_avg !== null &&
        s.latest_avg !== undefined
      ) {
        state.inspector.avg90d = s.latest_avg;
        renderInspectorMetaBadges();
      }

      const pts = Array.isArray(data.points) ? data.points : [];
      renderSvgChart(pts);
      els.inspectorStatsNote.textContent = pts.length
        ? `${pts.length} closed intervals (${(s.start_date || "").slice(0, 10)} to ${(s.end_date || "").slice(0, 10)})`
        : "No closed trade statistics cached yet.";
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (
        !isCurrentRequest("inspectorStats", id) ||
        !state.inspector.open ||
        state.inspector.urlName !== expectedUrl
      ) {
        return;
      }
      renderSvgChart([]);
      els.inspectorStatsNote.textContent = `Stats unavailable: ${err.message}`;
      if (refresh) {
        setStatus(`Stats sync failed: ${err.message}`, "error");
      }
    } finally {
      if (isCurrentRequest("inspectorStats", id)) {
        els.inspectorStatsRefreshBtn.disabled = false;
      }
    }
  }

  function renderSvgChart(points, emptyMessage = "No closed price history points available.") {
    const svg = els.trendChartSvg;
    const W = 420;
    const H = 200;
    if (!points || points.length === 0) {
      svg.innerHTML = `<text x="20" y="34" fill="#928b80" font-size="13" font-family="sans-serif">${esc(emptyMessage)}</text>`;
      return;
    }

    const pad = { top: 20, right: 14, bottom: 28, left: 44 };
    const plotW = W - pad.left - pad.right;
    const plotH = H - pad.top - pad.bottom;

    const medians = points.map((p) => Number(p.median ?? p.avg_price ?? 0));
    const avgs = points.map((p) => Number(p.avg_price ?? p.median ?? 0));
    const vols = points.map((p) => Number(p.volume ?? 0));

    let minP = Math.min(...medians, ...avgs);
    let maxP = Math.max(...medians, ...avgs);
    if (minP === maxP) {
      minP = Math.max(0, minP - 1);
      maxP += 1;
    }
    const pPad = (maxP - minP) * 0.1;
    minP = Math.max(0, minP - pPad);
    maxP += pPad;
    const maxV = Math.max(1, ...vols);

    const xAt = (i) =>
      points.length === 1 ? pad.left + plotW / 2 : pad.left + (i / (points.length - 1)) * plotW;
    const yAt = (v) => pad.top + plotH - ((v - minP) / (maxP - minP)) * plotH;

    const parts = [];
    for (let i = 0; i <= 3; i++) {
      const val = minP + (i / 3) * (maxP - minP);
      const y = yAt(val).toFixed(1);
      parts.push(`<line x1="${pad.left}" y1="${y}" x2="${W - pad.right}" y2="${y}" stroke="#2b303a" stroke-width="1" />`);
      parts.push(`<text x="4" y="${Number(y) + 4}" fill="#928b80" font-size="12" font-family="sans-serif">${esc(fmtNum(val, 0))}p</text>`);
    }

    const barW = Math.max(2, plotW / Math.max(points.length, 1) - 1.5);
    for (let i = 0; i < points.length; i++) {
      const h = (vols[i] / maxV) * (plotH * 0.28);
      const x = (xAt(i) - barW / 2).toFixed(1);
      const y = (pad.top + plotH - h).toFixed(1);
      parts.push(`<rect x="${x}" y="${y}" width="${barW.toFixed(1)}" height="${h.toFixed(1)}" fill="#565e6b" />`);
    }

    const firstDate = (points[0].datetime || "").slice(0, 10);
    const lastDate = (points[points.length - 1].datetime || "").slice(0, 10);

    // P3.2 Subtle Vertical Catalyst/Patch Event Markers inside [firstDate, lastDate]
    const urlName = state.inspector.urlName;
    const occurrences = state.catalysts.occurrences || [];
    if (urlName && occurrences.length > 0 && firstDate && lastDate) {
      const firstMs = Date.parse(`${firstDate}T00:00:00Z`);
      const lastMs = Date.parse(`${lastDate}T00:00:00Z`);
      if (!Number.isNaN(firstMs) && !Number.isNaN(lastMs) && lastMs > firstMs) {
        const tags = getItemTags(urlName).map((t) => String(t).toLowerCase());
        const seenMarkers = new Set();
        let markerIdx = 0;
        for (const occ of occurrences) {
          const slugMatch = Array.isArray(occ.target_slugs) && occ.target_slugs.includes(urlName);
          const tagMatch =
            Array.isArray(occ.target_tags) &&
            occ.target_tags.some((t) => tags.includes(String(t).toLowerCase()));
          if (!slugMatch && !tagMatch) continue;
          const occDate = String(occ.started_at || "").slice(0, 10);
          const occMs = Date.parse(`${occDate}T00:00:00Z`);
          if (Number.isNaN(occMs) || occMs < firstMs || occMs > lastMs) continue;
          const dedupeKey = `${occ.catalyst_key}:${occDate}`;
          if (seenMarkers.has(dedupeKey)) continue;
          seenMarkers.add(dedupeKey);

          const mx = pad.left + ((occMs - firstMs) / (lastMs - firstMs)) * plotW;
          const anchor = mx > W - pad.right - 90 ? "end" : "start";
          const labelX = anchor === "end" ? mx - 3 : mx + 3;
          const labelY = pad.top + 11 + (markerIdx % 2) * 14;
          const shortTitle = String(occ.title || occ.catalyst_key).replace(/^Operation:\s*/i, "");
          const labelText = `${shortTitle.slice(0, 14)} ${occDate.slice(5)}`;
          parts.push(
            `<line x1="${mx.toFixed(1)}" y1="${pad.top}" x2="${mx.toFixed(1)}" y2="${(pad.top + plotH).toFixed(1)}" stroke="#e7b04f" stroke-width="1" stroke-dasharray="3 3" opacity="0.65" />`
          );
          parts.push(
            `<text x="${labelX.toFixed(1)}" y="${labelY}" text-anchor="${anchor}" fill="#e7b04f" font-size="12" font-family="sans-serif">${esc(labelText)}</text>`
          );
          markerIdx += 1;
          if (markerIdx >= 4) break;
        }
      }
    }

    const avgPath = avgs
      .map((v, i) => `${i === 0 ? "M" : "L"}${xAt(i).toFixed(1)} ${yAt(v).toFixed(1)}`)
      .join(" ");
    parts.push(`<path d="${avgPath}" fill="none" stroke="#b6afa4" stroke-width="1.5" stroke-dasharray="4 3" />`);

    const medPath = medians
      .map((v, i) => `${i === 0 ? "M" : "L"}${xAt(i).toFixed(1)} ${yAt(v).toFixed(1)}`)
      .join(" ");
    parts.push(`<path d="${medPath}" fill="none" stroke="#e2a84b" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" />`);

    parts.push(`<text x="${pad.left}" y="${H - 6}" fill="#928b80" font-size="12" font-family="sans-serif">${esc(firstDate)}</text>`);
    parts.push(`<text x="${W - pad.right}" y="${H - 6}" text-anchor="end" fill="#928b80" font-size="12" font-family="sans-serif">${esc(lastDate)}</text>`);

    svg.innerHTML = parts.join("");
  }

  function prefillTradeLogFromInspector() {
    if (!state.inspector.urlName) return;
    let orders = state.inspector.orders || [];
    const hasSpecificVariant =
      state.inspector.rank >= 0 ||
      state.inspector.subtype !== null ||
      state.inspector.amberStars !== null ||
      state.inspector.cyanStars !== null;
    if (hasSpecificVariant) {
      orders = orders.filter(orderMatchesInspectorVariant);
    }
    const topBuy = orders
      .filter((o) => o.order_type === "buy")
      .sort((a, b) => b.platinum - a.platinum)[0];
    const topSell = orders
      .filter((o) => o.order_type === "sell")
      .sort((a, b) => a.platinum - b.platinum)[0];

    els.tradeUrlName.value = state.inspector.urlName;
    if (els.tradeItemHint) {
      els.tradeItemHint.textContent = state.inspector.itemName || "";
    }
    els.tradeVariantLabel.value = state.inspector.variantLabel || "";
    els.tradeStrategy.value = state.activeTab === "arbitrage" ? "arbitrage" : "spread";
    els.tradeBuyPlat.value = topBuy ? String(topBuy.platinum) : "";
    els.tradeSellPlat.value = topSell ? String(topSell.platinum) : "";
    els.tradeQuantity.value = "1";
    closeTradeDropdown();
    updateTradeFormPreview();
    switchTab("trades");
    els.tradeBuyPlat.focus();
  }

  async function copyPartWhisper(partUrl, partName, btnEl) {
    try {
      const scope = els.arbStatus.value || "ingame";
      const data = await loadOrdersForSlug(partUrl, scope, false);
      const sells = (Array.isArray(data.orders) ? data.orders : [])
        .filter(
          (o) =>
            o.order_type === "sell" &&
            o.visible !== false &&
            Number(o.platinum) > 0 &&
            Number(o.quantity) > 0 &&
            Number(o.per_trade || 1) <= 1
        )
        .sort((a, b) => a.platinum - b.platinum);

      if (sells.length === 0) {
        setStatus(`No cached seller orders available for ${partName}.`, "error");
        return;
      }
      const best = sells[0];
      const whisper = formatWhisper({
        side: "sell",
        ingameName: best.ingame_name,
        itemName: partName,
        platinum: best.platinum,
        rank: best.rank,
        subtype: best.subtype,
        amberStars: best.amber_stars,
        cyanStars: best.cyan_stars,
      });
      await copyTextToClipboard(whisper, btnEl);
    } catch (err) {
      setStatus(`Could not build whisper for ${partName}: ${err.message}`, "error");
    }
  }

  // Event Wiring
  function wireTablistKeyboard(buttons, onSelect) {
    for (const btn of buttons) {
      btn.addEventListener("keydown", (e) => {
        const idx = buttons.indexOf(btn);
        let nextIdx = -1;
        if (e.key === "ArrowRight") nextIdx = (idx + 1) % buttons.length;
        else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + buttons.length) % buttons.length;
        else if (e.key === "Home") nextIdx = 0;
        else if (e.key === "End") nextIdx = buttons.length - 1;
        if (nextIdx >= 0) {
          e.preventDefault();
          const target = buttons[nextIdx];
          target.focus();
          onSelect(target);
        }
      });
    }
  }

  const armedDeleteTimers = new Map();

  function disarmAllDeletes() {
    for (const [btn, timerId] of armedDeleteTimers.entries()) {
      clearTimeout(timerId);
      if (btn.isConnected) {
        btn.textContent = btn.dataset.origLabel || "Delete";
        delete btn.dataset.confirmArmed;
        btn.classList.remove("btn-danger-confirm");
      }
    }
    armedDeleteTimers.clear();
  }

  function handleTwoStepDelete(btn, onConfirm) {
    if (btn.dataset.confirmArmed === "true") {
      const timerId = armedDeleteTimers.get(btn);
      if (timerId) clearTimeout(timerId);
      armedDeleteTimers.delete(btn);
      btn.textContent = btn.dataset.origLabel || "Delete";
      delete btn.dataset.confirmArmed;
      btn.classList.remove("btn-danger-confirm");
      onConfirm();
      return;
    }
    disarmAllDeletes();
    btn.dataset.origLabel = btn.textContent;
    btn.dataset.confirmArmed = "true";
    btn.textContent = "Confirm?";
    btn.classList.add("btn-danger-confirm");
    const timerId = setTimeout(() => {
      armedDeleteTimers.delete(btn);
      if (btn.isConnected) {
        btn.textContent = btn.dataset.origLabel || "Delete";
        delete btn.dataset.confirmArmed;
        btn.classList.remove("btn-danger-confirm");
      }
    }, 4000);
    armedDeleteTimers.set(btn, timerId);
  }

  els.refreshCatalogBtn.addEventListener("click", refreshCatalog);
  els.liveStreamBtn.addEventListener("click", toggleLiveStream);

  for (const btn of els.tabButtons) {
    btn.addEventListener("click", () => switchTab(btn.dataset.tab));
  }
  wireTablistKeyboard(els.tabButtons, (target) => switchTab(target.dataset.tab));

  for (const btn of els.subtabButtons) {
    btn.addEventListener("click", () => switchScannerSubTab(btn.dataset.scannerSubtab));
  }
  wireTablistKeyboard(els.subtabButtons, (target) =>
    switchScannerSubTab(target.dataset.scannerSubtab)
  );

  if (els.spreadFiltersToggle && els.spreadAdvancedFilters) {
    els.spreadFiltersToggle.addEventListener("click", () => {
      const expanded = els.spreadFiltersToggle.getAttribute("aria-expanded") === "true";
      els.spreadFiltersToggle.setAttribute("aria-expanded", expanded ? "false" : "true");
      els.spreadAdvancedFilters.hidden = expanded;
    });
  }
  if (els.spreadFiltersReset) {
    els.spreadFiltersReset.addEventListener("click", resetSpreadFilters);
  }

  let spreadFilterTimer = null;
  for (const el of [
    els.spreadStatus,
    els.spreadQty,
    els.spreadMinProfit,
    els.spreadMinRoi,
    els.spreadMinOrders,
    els.spreadTag,
    els.spreadSort,
    els.spreadWatchlistOnly,
  ]) {
    el.addEventListener("change", loadSpreads);
  }
  for (const el of [els.spreadMinProfit, els.spreadMinRoi, els.spreadMinOrders]) {
    el.addEventListener("input", updateSpreadFilterBadge);
  }
  els.spreadQuery.addEventListener("input", () => {
    updateSpreadFilterBadge();
    clearTimeout(spreadFilterTimer);
    spreadFilterTimer = setTimeout(loadSpreads, 180);
  });
  els.exportSpreadsCsvBtn.addEventListener("click", () => exportTrades("spreads", "csv"));
  els.exportSpreadsJsonBtn.addEventListener("click", () => exportTrades("spreads", "json"));

  let arbFilterTimer = null;
  for (const el of [
    els.arbStatus,
    els.arbMinProfit,
    els.arbMinRoi,
    els.arbSort,
    els.arbIncludeIncomplete,
    els.arbWatchlistOnly,
  ]) {
    el.addEventListener("change", loadArbitrage);
  }
  els.arbQuery.addEventListener("input", () => {
    clearTimeout(arbFilterTimer);
    arbFilterTimer = setTimeout(loadArbitrage, 180);
  });
  els.exportArbCsvBtn.addEventListener("click", () => exportTrades("arbitrage", "csv"));
  els.exportArbJsonBtn.addEventListener("click", () => exportTrades("arbitrage", "json"));

  for (const btn of els.valKindButtons) {
    btn.addEventListener("click", () => selectValuationKind(btn.dataset.valKind));
  }
  wireTablistKeyboard(els.valKindButtons, (target) =>
    selectValuationKind(target.dataset.valKind, true)
  );

  let valFilterTimer = null;
  for (const el of [
    els.valStatus,
    els.valRarity,
    els.valMinProfit,
    els.valEndoCost,
    els.valWatchlistOnly,
  ]) {
    el.addEventListener("change", loadValuations);
  }
  els.valQuery.addEventListener("input", () => {
    clearTimeout(valFilterTimer);
    valFilterTimer = setTimeout(loadValuations, 180);
  });

  // Trade Log Autocomplete & Live Preview
  els.tradeUrlName.addEventListener("input", () => {
    if (els.tradeItemHint) els.tradeItemHint.textContent = "";
    clearTimeout(tradeAC.timer);
    tradeAC.timer = setTimeout(queryTradeAutocomplete, 150);
  });
  els.tradeUrlName.addEventListener("keydown", (e) => {
    if (!els.tradeItemDropdown || els.tradeItemDropdown.hidden) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      updateTradeDropdownHighlight(tradeAC.activeIndex < 0 ? 0 : tradeAC.activeIndex + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      updateTradeDropdownHighlight(
        tradeAC.activeIndex <= 0 ? tradeAC.items.length - 1 : tradeAC.activeIndex - 1
      );
    } else if (e.key === "Enter") {
      if (tradeAC.activeIndex >= 0 && tradeAC.items[tradeAC.activeIndex]) {
        e.preventDefault();
        selectTradeAutocompleteItem(tradeAC.items[tradeAC.activeIndex]);
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closeTradeDropdown();
    }
  });
  if (els.tradeItemDropdown) {
    els.tradeItemDropdown.addEventListener("mousedown", (e) => {
      const opt = e.target.closest("[data-ac-idx]");
      if (opt) {
        e.preventDefault();
        selectTradeAutocompleteItem(tradeAC.items[Number(opt.dataset.acIdx)]);
      }
    });
    els.tradeItemDropdown.addEventListener("click", (e) => {
      const opt = e.target.closest("[data-ac-idx]");
      if (opt) {
        selectTradeAutocompleteItem(tradeAC.items[Number(opt.dataset.acIdx)]);
      }
    });
  }
  for (const el of [els.tradeBuyPlat, els.tradeSellPlat, els.tradeQuantity]) {
    el.addEventListener("input", updateTradeFormPreview);
  }
  els.tradeLogForm.addEventListener("submit", submitTradeLog);
  els.savePresetBtn.addEventListener("click", saveCurrentPreset);

  els.exportWatchlistBtn.addEventListener("click", exportWatchlist);
  els.importWatchlistBtn.addEventListener("click", () => els.importWatchlistFile.click());
  els.importWatchlistFile.addEventListener("change", async () => {
    const file = els.importWatchlistFile.files?.[0];
    els.importWatchlistFile.value = "";
    if (!file) return;
    try {
      const text = await file.text();
      const payload = normalizeWatchlistImportInput(text);
      await importWatchlistPayload(payload);
    } catch (err) {
      setStatus(`Watchlist import failed: ${err.message}`, "error");
    }
  });
  els.importWatchlistTextBtn.addEventListener("click", async () => {
    try {
      const payload = normalizeWatchlistImportInput(els.importWatchlistText.value);
      await importWatchlistPayload(payload);
      els.importWatchlistText.value = "";
    } catch (err) {
      setStatus(`Watchlist import failed: ${err.message}`, "error");
    }
  });

  els.syncCatalystsBtn.addEventListener("click", refreshCatalysts);
  els.catalystForm.addEventListener("submit", submitCatalystForm);

  // Table & List Delegated Clicks / Keydowns
  function handleDelegatedActivation(e) {
    const copyWhisperBtn = e.target.closest("[data-copy-whisper]");
    if (copyWhisperBtn) {
      e.stopPropagation();
      copyTextToClipboard(copyWhisperBtn.dataset.copyWhisper, copyWhisperBtn);
      return;
    }

    const copyPartBtn = e.target.closest("[data-copy-part-url]");
    if (copyPartBtn) {
      e.stopPropagation();
      copyPartWhisper(
        copyPartBtn.dataset.copyPartUrl,
        copyPartBtn.dataset.copyPartName || copyPartBtn.dataset.copyPartUrl,
        copyPartBtn
      );
      return;
    }

    const loadPresetBtn = e.target.closest("[data-load-preset-id]");
    if (loadPresetBtn) {
      const preset = state.presets.find(
        (p) => String(p.id) === String(loadPresetBtn.dataset.loadPresetId)
      );
      if (preset) {
        state.selectedPresetId = String(preset.id);
        applyRequestToScanForm(preset.request);
        for (const btn of els.presetPills.querySelectorAll("[data-load-preset-id]")) {
          const isSel = String(btn.dataset.loadPresetId) === state.selectedPresetId;
          btn.classList.toggle("is-selected", isSel);
          btn.setAttribute("aria-pressed", isSel ? "true" : "false");
        }
        setStatus(
          `Loaded preset "${preset.name}". Review ETA and click Run On-Demand Scan to execute.`,
          "normal"
        );
      }
      return;
    }

    const delPresetBtn = e.target.closest("[data-del-preset-id]");
    if (delPresetBtn) {
      e.stopPropagation();
      handleTwoStepDelete(delPresetBtn, () => deletePreset(delPresetBtn.dataset.delPresetId));
      return;
    }

    const delTradeBtn = e.target.closest("[data-del-trade-id]");
    if (delTradeBtn) {
      e.stopPropagation();
      handleTwoStepDelete(delTradeBtn, () => deleteTradeLog(delTradeBtn.dataset.delTradeId));
      return;
    }

    const delCatBtn = e.target.closest("[data-del-catalyst-id]");
    if (delCatBtn) {
      e.stopPropagation();
      handleTwoStepDelete(delCatBtn, () => deleteCatalyst(delCatBtn.dataset.delCatalystId));
      return;
    }

    const pinBtn = e.target.closest("[data-pin-url]");
    if (pinBtn) {
      e.stopPropagation();
      toggleWatchlistPin(pinBtn.dataset.pinUrl, pinBtn.dataset.pinCategory || "custom");
      return;
    }

    const unpinBtn = e.target.closest("[data-unpin-url]");
    if (unpinBtn) {
      e.stopPropagation();
      toggleWatchlistPin(unpinBtn.dataset.unpinUrl);
      return;
    }

    const retryOrdersBtn = e.target.closest("[data-action='retry-inspector-orders']");
    if (retryOrdersBtn) {
      e.stopPropagation();
      loadInspectorOrders(true);
      return;
    }

    const toggleSetBtn = e.target.closest("[data-toggle-set]");
    if (toggleSetBtn) {
      e.stopPropagation();
      const slug = toggleSetBtn.dataset.toggleSet;
      if (state.expandedSets.has(slug)) state.expandedSets.delete(slug);
      else state.expandedSets.add(slug);
      renderArbitrage();
      const safeSlug = typeof CSS !== "undefined" && CSS.escape ? CSS.escape(slug) : slug;
      const restored = document.querySelector(`[data-toggle-set="${safeSlug}"]`);
      if (restored) restored.focus({ preventScroll: true });
      return;
    }

    const inspectBtn = e.target.closest("[data-inspect-url]");
    if (inspectBtn) {
      e.stopPropagation();
      openInspector({
        urlName: inspectBtn.dataset.inspectUrl,
        itemName: inspectBtn.dataset.inspectName || inspectBtn.dataset.inspectUrl,
        triggerEl: inspectBtn,
      });
      return;
    }

    const spreadRow = e.target.closest("tr[data-spread-inspect]");
    if (spreadRow) {
      openInspector({
        urlName: spreadRow.dataset.url,
        itemName: spreadRow.dataset.name,
        rank: Number(spreadRow.dataset.rank ?? -1),
        subtype: spreadRow.dataset.subtype || null,
        amberStars: spreadRow.dataset.amber,
        cyanStars: spreadRow.dataset.cyan,
        variantLabel: spreadRow.dataset.variant || null,
        triggerEl: e.target.closest("button") || spreadRow.querySelector(".item-title-btn"),
      });
      return;
    }

    const arbRow = e.target.closest("tr[data-arb-inspect]");
    if (arbRow) {
      openInspector({
        urlName: arbRow.dataset.url,
        itemName: arbRow.dataset.name,
        triggerEl: e.target.closest("button") || arbRow.querySelector(".item-title-btn"),
      });
      return;
    }

    const valRow = e.target.closest("tr[data-val-inspect]");
    if (valRow) {
      openInspector({
        urlName: valRow.dataset.url,
        itemName: valRow.dataset.name,
        rank: valRow.dataset.rank !== undefined ? Number(valRow.dataset.rank) : -1,
        subtype: valRow.dataset.subtype || null,
        amberStars: valRow.dataset.amber,
        cyanStars: valRow.dataset.cyan,
        variantLabel: valRow.dataset.variant || null,
        triggerEl: e.target.closest("button") || valRow.querySelector(".item-title-btn"),
      });
      return;
    }

    const tradeRow = e.target.closest("tr[data-trade-inspect]");
    if (tradeRow) {
      openInspector({
        urlName: tradeRow.dataset.url,
        itemName: tradeRow.dataset.name,
        triggerEl: e.target.closest("button") || tradeRow.querySelector(".item-title-btn"),
      });
      return;
    }

    const watchRow = e.target.closest("#watchlist-tbody tr[data-url]");
    if (watchRow) {
      openInspector({
        urlName: watchRow.dataset.url,
        itemName: watchRow.dataset.name,
        triggerEl: e.target.closest("button") || watchRow.querySelector(".item-title-btn"),
      });
    }
  }

  document.addEventListener("pointerdown", (e) => {
    if (!e.target.closest(".autocomplete-wrap") && els.tradeItemDropdown && !els.tradeItemDropdown.hidden) {
      closeTradeDropdown();
    }
  });

  document.addEventListener("click", (e) => {
    if (!e.target.closest(".autocomplete-wrap") && els.tradeItemDropdown && !els.tradeItemDropdown.hidden) {
      closeTradeDropdown();
    }
    if (!e.target.closest("[data-del-preset-id], [data-del-trade-id], [data-del-catalyst-id]")) {
      disarmAllDeletes();
    }

    const actionBtn = e.target.closest("[data-action]");
    if (actionBtn) {
      const act = actionBtn.dataset.action;
      if (act === "refresh-catalog") refreshCatalog();
      if (act === "goto-scanner") switchTab("scanner", "scanner");
      if (act === "quick-scan-prime") quickScanPrimeSample();
      if (act === "pin-starter-sets") pinStarterPrimeSets();
      if (act === "reset-spread-filters") resetSpreadFilters();
      if (act === "reset-arb-filters") resetArbitrageFilters();
      if (act === "reset-val-filters") resetValuationFilters();
      return;
    }
    handleDelegatedActivation(e);
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      if (els.tradeItemDropdown && !els.tradeItemDropdown.hidden) {
        closeTradeDropdown();
        return;
      }
      if (document.querySelector('[data-confirm-armed="true"]')) {
        disarmAllDeletes();
        return;
      }
      if (state.inspector.open) {
        closeInspector();
      }
    }
  });

  // Scanner & Watchlist Events
  for (const el of [
    els.scanMode,
    els.scanLimit,
    els.scanMaxTargets,
    els.scanIncludeParts,
    els.scanIncludeStats,
    els.scanTtl,
    els.scanItemsInput,
  ]) {
    el.addEventListener("input", syncScanModeFields);
    el.addEventListener("change", syncScanModeFields);
  }

  if (els.cancelScanBtn) {
    els.cancelScanBtn.addEventListener("click", () => {
      if (state.scanAbortController) {
        state.scanAbortController.abort();
      }
    });
  }

  els.scanForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const payload = readScannerFormRequest();
    if (payload.mode === "items" && payload.url_names.length === 0) {
      setStatus("Enter at least one item slug before scanning Selected Items.", "error");
      els.scanItemsInput.focus();
      return;
    }
    if (payload.mode === "watchlist" && state.watchlist.length === 0) {
      setStatus("Your watchlist is empty. Pin items or switch Scan Source to Category.", "error");
      return;
    }
    await executeScan(payload);
  });

  els.pinStarterSetsBtn.addEventListener("click", pinStarterPrimeSets);

  let catalogTimer = null;
  els.catalogSearchInput.addEventListener("input", () => {
    clearTimeout(catalogTimer);
    catalogTimer = setTimeout(searchCatalog, 180);
  });
  els.catalogSearchTag.addEventListener("change", searchCatalog);
  els.catalogSetsOnly.addEventListener("change", searchCatalog);

  // Inspector Events
  els.inspectorCloseBtn.addEventListener("click", closeInspector);
  els.inspectorLogTradeBtn.addEventListener("click", prefillTradeLogFromInspector);
  els.inspectorRefreshBtn.addEventListener("click", () => loadInspectorOrders(true));
  els.inspectorPinBtn.addEventListener("click", () => {
    if (state.inspector.urlName) {
      toggleWatchlistPin(state.inspector.urlName);
    }
  });
  els.calcModRarity.addEventListener("change", updateInspectorRankCalculator);
  els.calcEndoCost.addEventListener("input", updateInspectorRankCalculator);
  els.inspectorWindow.addEventListener("change", () => loadInspectorStats(false));
  els.inspectorRank.addEventListener("change", () => {
    const nextRank = Number(els.inspectorRank.value);
    state.inspector.rank = nextRank;
    if (nextRank >= 0) {
      state.inspector.variantLabel = `Rank ${nextRank}`;
      els.inspectorVariant.hidden = false;
      els.inspectorVariant.textContent = state.inspector.variantLabel;
    } else {
      state.inspector.variantLabel = null;
      els.inspectorVariant.hidden = true;
      els.inspectorVariant.textContent = "";
    }
    renderOrderBook();
    updateInspectorRankCalculator();
    syncSelectedTableRows();
    loadInspectorStats(false);
  });
  els.inspectorStatsRefreshBtn.addEventListener("click", () => loadInspectorStats(true));

  // B2 Farm-First & Local Owned Inventory (zero memory reading)
  function syncInspectorOwnedUi() {
    if (!els.inspectorOwnedVal) return;
    const slug = state.inspector.urlName;
    const qty = slug ? Number(state.ownedMap.get(slug) || 0) : 0;
    els.inspectorOwnedVal.textContent = `Own ${qty}`;
  }

  async function loadOwned() {
    if (state.staticMode) return;
    try {
      const items = await apiJson(apiUrl("./api/owned"));
      const map = new Map();
      if (Array.isArray(items)) {
        for (const it of items) {
          if (it && it.url_name && Number(it.quantity) > 0) {
            map.set(it.url_name, Number(it.quantity));
          }
        }
      }
      state.ownedMap = map;
      syncInspectorOwnedUi();
    } catch {
      // Optional local inventory table; non-blocking.
    }
  }

  async function adjustOwned(delta) {
    const slug = state.inspector.urlName;
    if (!slug || state.staticMode) return;
    const prev = Number(state.ownedMap.get(slug) || 0);
    const next = Math.max(0, prev + delta);
    try {
      const saved = await apiJson(apiUrl(`./api/owned/${encodeURIComponent(slug)}`), {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ quantity: next }),
      });
      if (Number(saved.quantity) > 0) {
        state.ownedMap.set(slug, Number(saved.quantity));
      } else {
        state.ownedMap.delete(slug);
      }
      syncInspectorOwnedUi();
      setStatus(`Owned ${state.inspector.itemName || slug}: ${saved.quantity}`, "normal");
    } catch (err) {
      setStatus(`Failed to update owned count: ${err.message}`, "error");
    }
  }

  async function loadFarm() {
    if (!els.viewFarm || !els.farmTbody) return;
    if (state.staticMode) {
      els.farmThead.innerHTML = `<tr><th scope="col">Farm</th></tr>`;
      els.farmTbody.innerHTML = `<tr><td class="empty-cell">Farm EV requires live local SQLite data. Run the desktop app or local server.</td></tr>`;
      if (els.farmCountLabel) els.farmCountLabel.textContent = "Static mode";
      return;
    }
    const status = els.farmStatus ? els.farmStatus.value : "ingame";
    const { id, signal } = beginRequest("farm");
    try {
      if (state.activeFarmMode === "relics") {
        const data = await apiJson(apiUrl(`./api/farm/relics?status=${encodeURIComponent(status)}`), { signal });
        if (!isCurrentRequest("farm", id)) return;
        state.farmRelics = Array.isArray(data.items) ? data.items : [];
        if (els.tabCountFarm) els.tabCountFarm.textContent = String(state.farmRelics.length);
        renderFarmRelics();
      } else {
        const data = await apiJson(apiUrl(`./api/farm?status=${encodeURIComponent(status)}`), { signal });
        if (!isCurrentRequest("farm", id)) return;
        state.farm = Array.isArray(data.items) ? data.items : [];
        if (els.tabCountFarm) els.tabCountFarm.textContent = String(state.farm.length);
        renderFarm();
      }
    } catch (err) {
      if (err?.name === "AbortError") return;
      if (!isCurrentRequest("farm", id)) return;
      setStatus(`Failed to load farm data: ${err.message}`, "error");
    }
  }

  function renderFarm() {
    if (!els.farmThead || !els.farmTbody) return;
    const cat = els.farmCategory ? els.farmCategory.value : "";
    const list = state.farm.filter((f) => !cat || f.category === cat);
    if (els.farmCountLabel) els.farmCountLabel.textContent = `${list.length} sources`;
    els.farmThead.innerHTML = `
      <tr>
        <th scope="col">Source</th>
        <th scope="col">Mode</th>
        <th scope="col" class="num">Est. p/hr</th>
        <th scope="col" class="num">Pace</th>
        <th scope="col" class="num">vs 90d avg</th>
        <th scope="col">Cached drops</th>
      </tr>
    `;
    els.farmTbody.innerHTML = list
      .map((f) => {
        const vs90 = f.avg_vs_90d_pct;
        const tint =
          vs90 !== null && vs90 !== undefined
            ? vs90 <= -5
              ? "tint-cheap"
              : vs90 >= 10
              ? "tint-high"
              : ""
            : "";
        const vs90Cls = vs90 !== null && vs90 !== undefined ? (vs90 <= -5 ? "val-profit" : vs90 >= 10 ? "val-loss" : "") : "val-muted";
        const pphText = f.est_plat_per_hr !== null && f.est_plat_per_hr !== undefined ? `${fmtNum(f.est_plat_per_hr, 0)} p/hr` : "Scan needed";
        const dropsSummary = (f.drops || [])
          .map((d) => `${esc(d.item_name)}${d.best_sell_plat !== null ? ` (${esc(d.best_sell_plat)}p)` : ""}`)
          .join(" · ");
        return `
          <tr class="trade-row ${tint}" data-inspect-url="${esc((f.drops && f.drops[0] && f.drops[0].url_name) || "")}" data-inspect-name="${esc((f.drops && f.drops[0] && f.drops[0].item_name) || f.name)}">
            <td><div class="farm-source-cell"><strong>${esc(f.name)}</strong><span class="badge badge-accent">0p</span></div></td>
            <td>${esc(f.mode)}</td>
            <td class="num tabular ${f.est_plat_per_hr !== null ? "val-profit" : "val-muted"}">${esc(pphText)}</td>
            <td class="num tabular">${esc(f.pace_label)}</td>
            <td class="num tabular ${vs90Cls}">${vs90 !== null && vs90 !== undefined ? esc(fmtPct(vs90, true)) : "n/a"}</td>
            <td class="meta-text">${dropsSummary}</td>
          </tr>
        `;
      })
      .join("");
  }

  function renderFarmRelics() {
    if (!els.farmThead || !els.farmTbody) return;
    const cat = els.farmCategory ? els.farmCategory.value : "";
    const list = state.farmRelics.filter((r) => !cat || r.era.toLowerCase() === cat.toLowerCase());
    if (els.farmCountLabel) els.farmCountLabel.textContent = `${list.length} relics`;
    els.farmThead.innerHTML = `
      <tr>
        <th scope="col">Relic</th>
        <th scope="col" class="num">Intact sell</th>
        <th scope="col" class="num">Rad avg drop</th>
        <th scope="col" class="num">Diff</th>
        <th scope="col">Best option</th>
        <th scope="col">Drops</th>
      </tr>
    `;
    if (list.length === 0) {
      els.farmTbody.innerHTML = `<tr><td colspan="6" class="empty-cell">No live relic drop table cached yet. Click <strong>Sync Drops</strong> to pull current unvaulted relics from DE's public drop tables.</td></tr>`;
      return;
    }
    els.farmTbody.innerHTML = list
      .map((r) => {
        const diffCls = r.diff_plat !== null ? (r.diff_plat >= 10 ? "val-profit" : r.diff_plat < 0 ? "val-loss" : "") : "val-muted";
        const dropsSummary = (r.drops || [])
          .map((d) => `${esc(d.item_name)}${d.best_sell_plat !== null ? ` (${esc(d.best_sell_plat)}p)` : ""}`)
          .join(" · ");
        return `
          <tr class="trade-row" data-inspect-url="${esc(r.url_name)}" data-inspect-name="${esc(r.name)} Relic">
            <td><strong>${esc(r.name)}</strong></td>
            <td class="num tabular">${r.intact_best_sell_plat !== null ? `${esc(r.intact_best_sell_plat)}p` : "n/a"}</td>
            <td class="num tabular">${r.radiant_ev_plat !== null ? `${esc(fmtNum(r.radiant_ev_plat, 1))}p` : "n/a"}</td>
            <td class="num tabular ${diffCls}">${r.diff_plat !== null ? `${r.diff_plat >= 0 ? "+" : ""}${esc(fmtNum(r.diff_plat, 1))}p` : "n/a"}</td>
            <td class="${r.recommendation === "Crack Rad" ? "val-profit" : "val-muted"}">${esc(r.recommendation)}</td>
            <td class="meta-text">${dropsSummary}</td>
          </tr>
        `;
      })
      .join("");
  }

  for (const btn of els.farmSubtabButtons) {
    btn.addEventListener("click", () => {
      state.activeFarmMode = btn.dataset.farmMode || "missions";
      for (const b of els.farmSubtabButtons) {
        const active = b === btn;
        b.classList.toggle("is-active", active);
        b.setAttribute("aria-selected", active ? "true" : "false");
        b.setAttribute("tabindex", active ? "0" : "-1");
      }
      if (els.farmCategory) {
        if (state.activeFarmMode === "relics") {
          els.farmCategory.innerHTML = `<option value="">All eras</option><option value="Axi">Axi</option><option value="Neo">Neo</option><option value="Meso">Meso</option>`;
        } else {
          els.farmCategory.innerHTML = `<option value="">All</option><option value="mission">Relic runs</option><option value="arcane">Arcanes</option><option value="mod">Mods</option>`;
        }
      }
      loadFarm();
    });
  }
  async function scanAllFarmItems({ includeStats = false, ttlSeconds = 600, triggerBtn = null, idleLabel = "Scan Farms" } = {}) {
    if (state.staticMode || state.scanBusy) return;
    const slugSet = new Set();
    if (state.farm.length === 0) {
      await loadFarm();
    }
    for (const f of state.farm || []) {
      for (const d of f.drops || []) {
        if (d.url_name) slugSet.add(d.url_name);
      }
    }
    if (state.farmRelics.length === 0) {
      try {
        const status = els.farmStatus ? els.farmStatus.value : "ingame";
        const relicsData = await apiJson(apiUrl(`./api/farm/relics?status=${encodeURIComponent(status)}`));
        state.farmRelics = Array.isArray(relicsData.items) ? relicsData.items : [];
      } catch {
        // Non-blocking: still scan mission drops.
      }
    }
    for (const r of state.farmRelics || []) {
      if (r.url_name) slugSet.add(r.url_name);
      for (const d of r.drops || []) {
        if (d.url_name) slugSet.add(d.url_name);
      }
    }
    const urlNames = Array.from(slugSet);
    if (urlNames.length === 0) {
      setStatus("No farm items available to scan.", "normal");
      return;
    }
    if (els.farmScanAllBtn) els.farmScanAllBtn.disabled = true;
    if (els.farmSeed90dBtn) els.farmSeed90dBtn.disabled = true;
    if (triggerBtn) triggerBtn.textContent = includeStats ? "Seeding…" : "Scanning…";
    try {
      await executeScan({
        mode: "items",
        url_names: urlNames,
        include_set_parts: false,
        include_stats: includeStats,
        ttl_seconds: ttlSeconds,
        force_refresh: false,
      });
    } finally {
      if (els.farmScanAllBtn) els.farmScanAllBtn.disabled = false;
      if (els.farmSeed90dBtn) els.farmSeed90dBtn.disabled = false;
      if (triggerBtn) triggerBtn.textContent = idleLabel;
    }
  }

  if (els.farmSyncDropsBtn) {
    els.farmSyncDropsBtn.addEventListener("click", async () => {
      if (state.staticMode) return;
      els.farmSyncDropsBtn.disabled = true;
      els.farmSyncDropsBtn.textContent = "Syncing…";
      setStatus("Fetching current unvaulted DE drop tables...");
      try {
        const report = await apiJson(apiUrl("./api/farm/refresh-drops"), { method: "POST" });
        state.farm = [];
        state.farmRelics = [];
        await loadFarm();
        setStatus(
          `Synced ${report.mission_sources} relic missions and ${report.active_relics} unvaulted relics.`,
          "success"
        );
      } catch (err) {
        const retryNote =
          err.retryAfterSeconds && Number.isFinite(err.retryAfterSeconds) && err.retryAfterSeconds > 0
            ? ` Retry in ${Math.ceil(err.retryAfterSeconds)}s.`
            : "";
        setStatus(`Drop sync failed: ${err.message}${retryNote}`, "error");
      } finally {
        els.farmSyncDropsBtn.disabled = false;
        els.farmSyncDropsBtn.textContent = "Sync Drops";
      }
    });
  }
  if (els.farmScanAllBtn) {
    els.farmScanAllBtn.addEventListener("click", () =>
      scanAllFarmItems({
        includeStats: false,
        ttlSeconds: 600,
        triggerBtn: els.farmScanAllBtn,
        idleLabel: "Scan Farms",
      })
    );
  }
  if (els.farmSeed90dBtn) {
    els.farmSeed90dBtn.addEventListener("click", () =>
      scanAllFarmItems({
        includeStats: true,
        ttlSeconds: 3600,
        triggerBtn: els.farmSeed90dBtn,
        idleLabel: "Seed 90d",
      })
    );
  }
  if (els.farmStatus) els.farmStatus.addEventListener("change", loadFarm);
  if (els.farmCategory) {
    els.farmCategory.addEventListener("change", () => {
      if (state.activeFarmMode === "relics") renderFarmRelics();
      else renderFarm();
    });
  }
  if (els.spreadBudget) els.spreadBudget.addEventListener("change", loadSpreads);
  if (els.inspectorOwnedDec) els.inspectorOwnedDec.addEventListener("click", () => adjustOwned(-1));
  if (els.inspectorOwnedInc) els.inspectorOwnedInc.addEventListener("click", () => adjustOwned(1));

  // Initial Load
  async function init() {
    syncScanModeFields();
    syncValuationFields();
    updateSpreadFilterBadge();
    updateTradeFormPreview();
    renderSvgChart([]);
    await loadHealth();
    if (!state.staticMode && !state.health.ok) {
      return;
    }
    await Promise.all([
      loadOwned(),
      loadWatchlist(),
      loadCatalysts(),
      loadPresets(),
      loadTradeLog(),
      syncStreamStatusOnInit(),
    ]);
    await Promise.all([loadFarm(), loadSpreads(), loadArbitrage(), loadValuations()]);
  }

  init();
})();
