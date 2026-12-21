(() => {
  "use strict";

  const STARTER_PRIME_SETS = [
    "wisp_prime_set",
    "gauss_prime_set",
    "glaive_prime_set",
    "nikana_prime_set",
    "mesa_prime_set",
  ];

  const STATIC_PINS_KEY = "wfm_static_pins";

  const state = {
    activeTab: "spreads",
    staticMode: false,
    staticMeta: null,
    staticTrades: null,
    staticWatchlistBase: [],
    staticCatalog: null,
    staticItemsCache: new Map(),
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
    expandedSets: new Set(),
    scanBusy: false,
    inspector: {
      open: false,
      urlName: null,
      itemName: null,
      rank: -1,
      subtype: null,
      amberStars: null,
      cyanStars: null,
      variantLabel: null,
      status: "ingame",
      window: "90days",
      orders: [],
      fetchedAt: null,
    },
  };

  const els = {
    healthRps: document.getElementById("health-rps"),
    healthCatalog: document.getElementById("health-catalog"),
    refreshCatalogBtn: document.getElementById("refresh-catalog-btn"),
    globalStatus: document.getElementById("global-status"),
    workspaceLayout: document.getElementById("workspace-layout"),

    tabButtons: Array.from(document.querySelectorAll(".tab-btn")),
    tabCountSpreads: document.getElementById("tab-count-spreads"),
    tabCountArbitrage: document.getElementById("tab-count-arbitrage"),
    tabCountWatchlist: document.getElementById("tab-count-watchlist"),

    viewSpreads: document.getElementById("view-spreads"),
    viewArbitrage: document.getElementById("view-arbitrage"),
    viewScanner: document.getElementById("view-scanner"),

    // Spreads
    spreadStatus: document.getElementById("spread-status"),
    spreadMinProfit: document.getElementById("spread-min-profit"),
    spreadMinRoi: document.getElementById("spread-min-roi"),
    spreadMinOrders: document.getElementById("spread-min-orders"),
    spreadTag: document.getElementById("spread-tag"),
    spreadQuery: document.getElementById("spread-query"),
    spreadSort: document.getElementById("spread-sort"),
    spreadWatchlistOnly: document.getElementById("spread-watchlist-only"),
    spreadsSummary: document.getElementById("spreads-summary"),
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
    arbitrageEmpty: document.getElementById("arbitrage-empty"),
    arbitrageTableWrap: document.getElementById("arbitrage-table-wrap"),
    arbitrageTbody: document.getElementById("arbitrage-tbody"),

    // Scanner & Watchlist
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

    scanReport: document.getElementById("scan-report"),
    reportDuration: document.getElementById("report-duration"),
    reportAlert: document.getElementById("report-alert"),
    reportMetrics: document.getElementById("report-metrics"),
    reportErrorsWrap: document.getElementById("report-errors-wrap"),
    reportErrorsList: document.getElementById("report-errors-list"),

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

    // Inspector
    inspectorPanel: document.getElementById("inspector-panel"),
    inspectorTitle: document.getElementById("inspector-title"),
    inspectorSlug: document.getElementById("inspector-slug"),
    inspectorVariant: document.getElementById("inspector-variant"),
    inspectorCloseBtn: document.getElementById("inspector-close-btn"),
    inspectorFetchedAt: document.getElementById("inspector-fetched-at"),
    inspectorPinBtn: document.getElementById("inspector-pin-btn"),
    inspectorRefreshBtn: document.getElementById("inspector-refresh-btn"),
    inspectorBookMeta: document.getElementById("inspector-book-meta"),
    inspectorBuysTbody: document.getElementById("inspector-buys-tbody"),
    inspectorSellsTbody: document.getElementById("inspector-sells-tbody"),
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

  function setStatus(msg, tone = "normal") {
    els.globalStatus.textContent = msg || "";
    els.globalStatus.classList.remove("is-error", "is-success");
    if (tone === "error") els.globalStatus.classList.add("is-error");
    if (tone === "success") els.globalStatus.classList.add("is-success");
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

  function readStaticPins() {
    try {
      const raw = window.localStorage.getItem(STATIC_PINS_KEY);
      if (!raw) return { added: {}, removed: [] };
      const parsed = JSON.parse(raw);
      return {
        added: parsed && typeof parsed.added === "object" && parsed.added ? parsed.added : {},
        removed: Array.isArray(parsed?.removed) ? parsed.removed : [],
      };
    } catch {
      return { added: {}, removed: [] };
    }
  }

  function writeStaticPins(pins) {
    try {
      window.localStorage.setItem(STATIC_PINS_KEY, JSON.stringify(pins));
    } catch {
      // Ignore storage quota/privacy errors in static mode.
    }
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
        is_set: tags.some((t) => t.toLowerCase() === "set") || slug.endsWith("_set"),
        added_at: Math.floor(Date.now() / 1000),
        last_scanned_at: null,
        order_count: 0,
      });
    }

    return Array.from(bySlug.values());
  }

  function applyStaticModeUi(meta) {
    els.healthRps.textContent = `Snapshot · ${fmtTimeAgo(meta.generated_at)}`;
    els.healthCatalog.textContent = `${state.health.catalog_count.toLocaleString()} catalog items`;

    els.refreshCatalogBtn.disabled = true;
    const refreshSpan = els.refreshCatalogBtn.querySelector("span");
    if (refreshSpan) refreshSpan.textContent = "Static Snapshot";
    els.refreshCatalogBtn.title = "GitHub Pages static snapshot mode. Run cargo run -p wfm-web locally for live refreshes.";

    els.runScanBtn.disabled = true;
    els.runScanLabel.textContent = "Static Snapshot (Read-Only)";
    els.scanEtaBadge.textContent = "GitHub Pages Snapshot";
    els.scanEtaDetail.textContent =
      "Pre-scanned via GitHub Actions. Run cargo run -p wfm-web locally for live on-demand scans.";

    els.inspectorRefreshBtn.hidden = true;
    els.inspectorStatsRefreshBtn.hidden = true;

    if (meta.last_scan_report) {
      renderScanReport(meta.last_scan_report);
    }
    setStatus(
      `Viewing static snapshot generated ${fmtTimeAgo(meta.generated_at)} (${Number(meta.scanned_items_count ?? 0)} items).`,
      "normal"
    );
  }

  // Health
  async function loadHealth() {
    try {
      const data = await apiJson("./api/health");
      state.staticMode = false;
      state.health.ok = Boolean(data.ok);
      state.health.rps = Number(data.rps) > 0 ? Number(data.rps) : 1.5;
      state.health.catalog_count = Number(data.catalog_count ?? 0);
      els.healthRps.textContent = `${state.health.rps.toFixed(1).replace(/\.0$/, "")} req/s`;
      els.healthCatalog.textContent = `${state.health.catalog_count.toLocaleString()} catalog items`;
      updateScanEta();
      return;
    } catch {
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
    if (state.staticMode) return;
    els.refreshCatalogBtn.disabled = true;
    setStatus("Refreshing full catalog from warframe.market v2...");
    try {
      const res = await apiJson("./api/items/refresh", { method: "POST" });
      setStatus(`Catalog updated: ${Number(res.saved ?? 0).toLocaleString()} items saved locally.`, "success");
      await loadHealth();
      if (els.catalogSearchInput.value.trim()) {
        await searchCatalog();
      }
    } catch (err) {
      setStatus(`Catalog refresh failed: ${err.message}`, "error");
    } finally {
      els.refreshCatalogBtn.disabled = false;
    }
  }

  // Tabs
  function switchTab(tabName) {
    state.activeTab = tabName;
    for (const btn of els.tabButtons) {
      const active = btn.dataset.tab === tabName;
      btn.classList.toggle("is-active", active);
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("tabindex", active ? "0" : "-1");
    }
    els.viewSpreads.hidden = tabName !== "spreads";
    els.viewArbitrage.hidden = tabName !== "arbitrage";
    els.viewScanner.hidden = tabName !== "scanner";

    if (tabName === "spreads") loadSpreads();
    if (tabName === "arbitrage") loadArbitrage();
    if (tabName === "scanner") {
      loadWatchlist();
      updateScanEta();
    }
  }

  // Watchlist
  async function loadWatchlist() {
    try {
      const items = state.staticMode
        ? mergeStaticWatchlist()
        : await apiJson("./api/watchlist/items");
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
          <tr class="trade-row" tabindex="0" data-url="${esc(item.url_name)}" data-name="${esc(displayName)}">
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
  }

  async function toggleWatchlistPin(urlName, category = "custom") {
    const pinned = state.watchlistMap.has(urlName);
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
        await apiJson(`./api/watchlist/items/${encodeURIComponent(urlName)}`, { method: "DELETE" });
        setStatus(`Removed ${urlName} from watchlist.`, "normal");
      } else {
        await apiJson("./api/watchlist/items", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ url_name: urlName, category }),
        });
        setStatus(`Pinned ${urlName} to watchlist.`, "success");
      }
      await loadWatchlist();
      if (state.activeTab === "spreads") loadSpreads();
      if (state.activeTab === "arbitrage") loadArbitrage();
      if (els.catalogSearchInput.value.trim()) await searchCatalog();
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
        await refreshCatalog();
      }
      let added = 0;
      for (const slug of STARTER_PRIME_SETS) {
        if (!state.watchlistMap.has(slug)) {
          await apiJson("./api/watchlist/items", {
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

  function cmpOptNumDesc(a, b) {
    const aOk = a !== null && a !== undefined;
    const bOk = b !== null && b !== undefined;
    if (aOk && bOk) return Number(b) - Number(a);
    if (aOk) return -1;
    if (bOk) return 1;
    return 0;
  }

  function filterStaticSpreads() {
    const status = els.spreadStatus.value || "ingame";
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
      if (Number(op.spread_plat) < minProfit || Number(op.roi_pct) < minRoi) return false;
      return true;
    });

    filtered.sort((a, b) => {
      let primary = 0;
      if (sort === "roi") primary = Number(b.roi_pct) - Number(a.roi_pct);
      else if (sort === "liquidity") primary = Number(b.liquidity_score) - Number(a.liquidity_score);
      else if (sort === "volume") primary = Number(b.volume_48h || 0) - Number(a.volume_48h || 0);
      else primary = Number(b.spread_plat) - Number(a.spread_plat);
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

  // Spreads
  async function loadSpreads() {
    if (state.staticMode) {
      state.spreads = filterStaticSpreads();
      els.tabCountSpreads.textContent = String(state.spreads.length);
      els.spreadsSummary.textContent = `${state.spreads.length} opportunities (${els.spreadStatus.value})`;
      renderSpreads();
      return;
    }

    const qs = new URLSearchParams({
      status: els.spreadStatus.value,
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
      const data = await apiJson(`./api/trades/spreads?${qs}`);
      state.spreads = Array.isArray(data.opportunities) ? data.opportunities : [];
      els.tabCountSpreads.textContent = String(state.spreads.length);
      els.spreadsSummary.textContent = `${state.spreads.length} opportunities (${data.status || els.spreadStatus.value})`;
      renderSpreads();
    } catch (err) {
      setStatus(`Failed to load spread flips: ${err.message}`, "error");
    }
  }

  function renderSpreads() {
    const hasRows = state.spreads.length > 0;
    els.spreadsEmpty.hidden = hasRows;
    els.spreadsTableWrap.hidden = !hasRows;
    if (!hasRows) {
      els.spreadsTbody.innerHTML = "";
      if (state.staticMode) {
        const heading = els.spreadsEmpty.querySelector("h3");
        const desc = els.spreadsEmpty.querySelector("p");
        const actions = els.spreadsEmpty.querySelector(".empty-actions");
        if (heading) heading.textContent = "No spread opportunities match these filters";
        if (desc) desc.textContent = "Try lowering Min Profit, switching Trader Status, or turning off Watchlist only.";
        if (actions) actions.hidden = true;
      }
      return;
    }

    els.spreadsTbody.innerHTML = state.spreads
      .map((op) => {
        const pinned = state.watchlistMap.has(op.url_name);
        const selected =
          state.inspector.open &&
          state.inspector.urlName === op.url_name &&
          state.inspector.rank === Number(op.rank ?? -1) &&
          (state.inspector.subtype ?? null) === (op.subtype ?? null);

        const variantBadge = op.variant_label
          ? `<span class="badge badge-accent">${esc(op.variant_label)}</span>`
          : "";
        const outlierBadge = op.outlier_warning
          ? `<span class="badge badge-warning" title="Best ask is >30% below second ask">Outlier</span>`
          : "";
        const execCls = op.executable_spread_plat > 0 ? "val-profit" : "val-muted";
        const volText = op.volume_48h !== null && op.volume_48h !== undefined ? fmtNum(op.volume_48h) : "n/a";

        return `
          <tr
            class="trade-row ${selected ? "is-selected" : ""}"
            tabindex="0"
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
                </div>
                <span class="item-slug-line">${esc(op.url_name)}</span>
              </div>
            </td>
            <td class="num tabular">${esc(fmtPlat(op.best_buy))}</td>
            <td class="num tabular">${esc(fmtPlat(op.best_sell))}</td>
            <td class="num tabular val-profit">${esc(fmtSignedPlat(op.spread_plat))}</td>
            <td class="num tabular ${execCls}">${esc(fmtSignedPlat(op.executable_spread_plat))}</td>
            <td class="num tabular val-profit">${esc(fmtPct(op.roi_pct))}</td>
            <td class="num tabular">${esc(op.buy_order_count)} / ${esc(op.sell_order_count)}</td>
            <td class="num tabular">${esc(volText)}</td>
            <td class="col-action">
              <button
                type="button"
                class="btn btn-sm ${pinned ? "btn-pinned" : "btn-ghost"}"
                data-pin-url="${esc(op.url_name)}"
                aria-label="${pinned ? "Remove from watchlist" : "Pin to watchlist"}"
              >
                ${pinIconSvg(pinned)}
                <span>${pinned ? "Pinned" : "Pin"}</span>
              </button>
            </td>
          </tr>
        `;
      })
      .join("");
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
  async function loadArbitrage() {
    if (state.staticMode) {
      state.arbitrage = filterStaticArbitrage();
      els.tabCountArbitrage.textContent = String(state.arbitrage.length);
      els.arbitrageSummary.textContent = `${state.arbitrage.length} sets (${els.arbStatus.value})`;
      renderArbitrage();
      return;
    }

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
      const data = await apiJson(`./api/trades/arbitrage?${qs}`);
      state.arbitrage = Array.isArray(data.opportunities) ? data.opportunities : [];
      els.tabCountArbitrage.textContent = String(state.arbitrage.length);
      els.arbitrageSummary.textContent = `${state.arbitrage.length} sets (${data.status || els.arbStatus.value})`;
      renderArbitrage();
    } catch (err) {
      setStatus(`Failed to load Prime set arbitrage: ${err.message}`, "error");
    }
  }

  function renderArbitrage() {
    const hasRows = state.arbitrage.length > 0;
    els.arbitrageEmpty.hidden = hasRows;
    els.arbitrageTableWrap.hidden = !hasRows;
    if (!hasRows) {
      els.arbitrageTbody.innerHTML = "";
      if (state.staticMode) {
        const heading = els.arbitrageEmpty.querySelector("h3");
        const desc = els.arbitrageEmpty.querySelector("p");
        const actions = els.arbitrageEmpty.querySelector(".empty-actions");
        if (heading) heading.textContent = "No Prime set arbitrage routes match these filters";
        if (desc) desc.textContent = "Try lowering Min Profit, enabling Include incomplete, or switching Trader Status.";
        if (actions) actions.hidden = true;
      }
      return;
    }

    const rowsHtml = [];
    for (const op of state.arbitrage) {
      const pinned = state.watchlistMap.has(op.set_url_name);
      const expanded = state.expandedSets.has(op.set_url_name);
      const selected = state.inspector.open && state.inspector.urlName === op.set_url_name;

      const missingBadge = !op.complete
        ? `<span class="badge badge-loss">${esc(op.missing_parts.length)} missing</span>`
        : "";
      const instantBadge =
        op.instant_profit_plat !== null && op.instant_profit_plat !== undefined && op.instant_profit_plat > 0
          ? `<span class="badge badge-profit">Instant</span>`
          : "";

      const profitCls = op.profit_plat > 0 ? "val-profit" : op.profit_plat < 0 ? "val-loss" : "val-muted";
      const instantCls =
        op.instant_profit_plat > 0 ? "val-profit" : op.instant_profit_plat < 0 ? "val-loss" : "val-muted";

      rowsHtml.push(`
        <tr
          class="trade-row ${selected ? "is-selected" : ""}"
          tabindex="0"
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
              aria-label="${pinned ? "Remove from watchlist" : "Pin to watchlist"}"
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
                <span class="part-price tabular">${esc(unitText)} ${statusPill}</span>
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
  }

  // Catalog Search & On-Demand Scanner
  async function searchCatalog() {
    const q = els.catalogSearchInput.value.trim();
    const tag = els.catalogSearchTag.value;
    const setsOnly = els.catalogSetsOnly.checked;

    if (!q && !tag && !setsOnly) {
      els.catalogResultsWrap.hidden = true;
      els.catalogResultsList.innerHTML = "";
      return;
    }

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
          state.staticCatalog = await apiJson("./snapshot/catalog.json");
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
        items = await apiJson(`./api/items?${qs}`);
      }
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

  function updateScanEta() {
    if (state.staticMode) {
      els.scanEtaBadge.textContent = "GitHub Pages Snapshot";
      els.scanEtaDetail.textContent =
        "Pre-scanned via GitHub Actions. Run cargo run -p wfm-web locally for live on-demand scans.";
      return;
    }
    const mode = els.scanMode.value;
    const rps = Math.max(0.5, state.health.rps || 1.5);
    const limit = Math.min(50, Math.max(1, Number(els.scanLimit.value || 15)));
    const maxTargets = Math.min(100, Math.max(1, Number(els.scanMaxTargets.value || 50)));
    const includeParts = els.scanIncludeParts.checked;
    const includeStats = els.scanIncludeStats.checked;

    let seedCount = limit;
    if (mode === "watchlist") {
      seedCount = Math.min(state.watchlist.length || 0, limit);
    } else if (mode === "items") {
      const slugs = els.scanItemsInput.value
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      seedCount = Math.min(slugs.length, limit);
    }

    const estTargets = includeParts ? Math.min(maxTargets, seedCount * 4) : Math.min(maxTargets, seedCount);
    const callsPerTarget = includeStats ? 2 : 1;
    const estCalls = estTargets * callsPerTarget + (includeParts ? Math.min(seedCount, 10) : 0);
    const estSeconds = Math.ceil(estCalls / rps);

    els.scanEtaBadge.textContent = `Est. ~${estSeconds}s at ${rps.toFixed(1).replace(/\.0$/, "")} req/s`;
    els.scanEtaDetail.textContent =
      seedCount === 0 && mode !== "category"
        ? "Add items first or switch to Category mode."
        : `Up to ${estTargets} expanded targets (TTL ${els.scanTtl.value || 300}s cache).`;
  }

  async function executeScan(payload) {
    if (state.staticMode || state.scanBusy) return null;
    state.scanBusy = true;
    els.runScanBtn.disabled = true;
    els.runScanLabel.textContent = "Scanning market...";
    setStatus("Running polite on-demand scan against warframe.market...");

    try {
      const report = await apiJson("./api/scan", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      renderScanReport(report);
      await loadWatchlist();
      await loadSpreads();
      await loadArbitrage();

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
      if (err.status === 409) {
        setStatus("Another scan is already running. Wait for it to finish before starting a new batch.", "error");
      } else {
        setStatus(`Scan failed: ${err.message}`, "error");
      }
      return null;
    } finally {
      state.scanBusy = false;
      els.runScanBtn.disabled = false;
      els.runScanLabel.textContent = "Run On-Demand Scan";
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
      await refreshCatalog();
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

  // Inspector
  function updateInspectorPinButton() {
    if (!state.inspector.urlName) return;
    const pinned = state.watchlistMap.has(state.inspector.urlName);
    els.inspectorPinBtn.innerHTML = `${pinIconSvg(pinned)}<span>${pinned ? "Pinned" : "Pin"}</span>`;
    els.inspectorPinBtn.className = `btn ${pinned ? "btn-pinned" : "btn-secondary"}`;
  }

  function closeInspector() {
    state.inspector.open = false;
    els.inspectorPanel.hidden = true;
    els.workspaceLayout.classList.remove("has-inspector");
    renderSpreads();
    renderArbitrage();
  }

  async function openInspector({
    urlName,
    itemName,
    rank = -1,
    subtype = null,
    amberStars = null,
    cyanStars = null,
    variantLabel = null,
    refreshOrders = false,
  }) {
    state.inspector.open = true;
    state.inspector.urlName = urlName;
    state.inspector.itemName = itemName || urlName;
    state.inspector.rank = Number(rank ?? -1);
    state.inspector.subtype = subtype || null;
    state.inspector.amberStars = amberStars !== "" && amberStars !== null && amberStars !== undefined ? Number(amberStars) : null;
    state.inspector.cyanStars = cyanStars !== "" && cyanStars !== null && cyanStars !== undefined ? Number(cyanStars) : null;
    state.inspector.variantLabel = variantLabel || null;
    state.inspector.status =
      state.activeTab === "arbitrage" ? els.arbStatus.value : els.spreadStatus.value;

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
    updateInspectorPinButton();
    renderSpreads();
    renderArbitrage();

    await Promise.all([
      loadInspectorOrders(refreshOrders),
      loadInspectorStats(false),
    ]);
  }

  async function loadStaticItemBundle(urlName) {
    if (state.staticItemsCache.has(urlName)) {
      return state.staticItemsCache.get(urlName);
    }
    const bundle = await apiJson(`./snapshot/items/${encodeURIComponent(urlName)}.json`);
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

  async function loadInspectorOrders(refresh = false) {
    if (!state.inspector.urlName) return;
    els.inspectorRefreshBtn.disabled = true;

    try {
      let data;
      if (state.staticMode) {
        try {
          const bundle = await loadStaticItemBundle(state.inspector.urlName);
          const scope = state.inspector.status || "ingame";
          data = {
            fetched_at: bundle.fetched_at ?? null,
            orders: (Array.isArray(bundle.orders) ? bundle.orders : []).filter((o) =>
              orderMatchesStatus(o, scope)
            ),
          };
        } catch (err) {
          if (err.status === 404) {
            state.inspector.orders = [];
            state.inspector.fetchedAt = null;
            els.inspectorFetchedAt.textContent = "Not included in this static snapshot";
            renderOrderBook();
            return;
          }
          throw err;
        }
      } else {
        const qs = new URLSearchParams({
          status: state.inspector.status || "ingame",
          refresh: refresh ? "true" : "false",
        });
        data = await apiJson(`./api/orders/${encodeURIComponent(state.inspector.urlName)}?${qs}`);
      }
      state.inspector.orders = Array.isArray(data.orders) ? data.orders : [];
      state.inspector.fetchedAt = data.fetched_at ?? null;
      els.inspectorFetchedAt.textContent = state.inspector.fetchedAt
        ? `Snapshot ${fmtTimeAgo(state.inspector.fetchedAt)}`
        : "No cached order snapshot";
      renderOrderBook();
    } catch (err) {
      els.inspectorFetchedAt.textContent = `Order load error: ${err.message}`;
      els.inspectorBuysTbody.innerHTML = "";
      els.inspectorSellsTbody.innerHTML = "";
    } finally {
      els.inspectorRefreshBtn.disabled = false;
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

    const renderRows = (list, emptyLabel) => {
      if (list.length === 0) {
        return `<tr><td colspan="3" class="val-muted">${esc(emptyLabel)}</td></tr>`;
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
            </tr>
          `;
        })
        .join("");
    };

    els.inspectorBuysTbody.innerHTML = renderRows(buys, "No matching buy bids");
    els.inspectorSellsTbody.innerHTML = renderRows(sells, "No matching sell asks");
  }

  async function loadInspectorStats(refresh = false) {
    if (!state.inspector.urlName) return;
    els.inspectorStatsRefreshBtn.disabled = true;

    try {
      let data;
      if (state.staticMode) {
        try {
          const bundle = await loadStaticItemBundle(state.inspector.urlName);
          const win = els.inspectorWindow.value;
          const is48h = win === "48hours";
          const ranks = is48h
            ? Array.isArray(bundle.available_ranks_48h)
              ? bundle.available_ranks_48h
              : []
            : Array.isArray(bundle.available_ranks_90d)
            ? bundle.available_ranks_90d
            : [];
          const statsMap = is48h ? bundle.stats_48hours || {} : bundle.stats_90days || {};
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
          if (err.status === 404) {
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
        data = await apiJson(`./api/stats/${encodeURIComponent(state.inspector.urlName)}?${qs}`);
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
      els.statMedian.textContent = s.latest_median !== null && s.latest_median !== undefined ? `${fmtNum(s.latest_median, 1)}p` : "n/a";
      els.statAvg.textContent = s.latest_avg !== null && s.latest_avg !== undefined ? `${fmtNum(s.latest_avg, 1)}p` : "n/a";
      els.statRange.textContent =
        s.latest_min !== null && s.latest_max !== null && s.latest_min !== undefined
          ? `${fmtNum(s.latest_min)}-${fmtNum(s.latest_max)}p`
          : "n/a";
      els.statVol.textContent = String(s.total_volume ?? 0);
      els.statChange.textContent = fmtPct(s.change_pct, true);
      els.statChange.className = `tabular ${
        s.change_pct > 0 ? "val-profit" : s.change_pct < 0 ? "val-loss" : ""
      }`;

      const pts = Array.isArray(data.points) ? data.points : [];
      renderSvgChart(pts);
      els.inspectorStatsNote.textContent = pts.length
        ? `${pts.length} closed intervals (${(s.start_date || "").slice(0, 10)} to ${(s.end_date || "").slice(0, 10)})`
        : "No closed trade statistics cached yet.";
    } catch (err) {
      renderSvgChart([]);
      els.inspectorStatsNote.textContent = `Stats unavailable: ${err.message}`;
    } finally {
      els.inspectorStatsRefreshBtn.disabled = false;
    }
  }

  function renderSvgChart(points) {
    const svg = els.trendChartSvg;
    const W = 420;
    const H = 200;
    if (!points || points.length === 0) {
      svg.innerHTML = `<text x="20" y="34" fill="#928b80" font-size="13" font-family="sans-serif">No closed price history points available.</text>`;
      return;
    }

    const pad = { top: 16, right: 14, bottom: 28, left: 44 };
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
      parts.push(`<rect x="${x}" y="${y}" width="${barW.toFixed(1)}" height="${h.toFixed(1)}" fill="#3c4351" />`);
    }

    const avgPath = avgs
      .map((v, i) => `${i === 0 ? "M" : "L"}${xAt(i).toFixed(1)} ${yAt(v).toFixed(1)}`)
      .join(" ");
    parts.push(`<path d="${avgPath}" fill="none" stroke="#b6afa4" stroke-width="1.5" stroke-dasharray="4 3" />`);

    const medPath = medians
      .map((v, i) => `${i === 0 ? "M" : "L"}${xAt(i).toFixed(1)} ${yAt(v).toFixed(1)}`)
      .join(" ");
    parts.push(`<path d="${medPath}" fill="none" stroke="#e2a84b" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" />`);

    const firstDate = (points[0].datetime || "").slice(0, 10);
    const lastDate = (points[points.length - 1].datetime || "").slice(0, 10);
    parts.push(`<text x="${pad.left}" y="${H - 6}" fill="#928b80" font-size="12" font-family="sans-serif">${esc(firstDate)}</text>`);
    parts.push(`<text x="${W - pad.right}" y="${H - 6}" text-anchor="end" fill="#928b80" font-size="12" font-family="sans-serif">${esc(lastDate)}</text>`);

    svg.innerHTML = parts.join("");
  }

  // Event Wiring
  els.refreshCatalogBtn.addEventListener("click", refreshCatalog);

  for (const btn of els.tabButtons) {
    btn.addEventListener("click", () => switchTab(btn.dataset.tab));
    btn.addEventListener("keydown", (e) => {
      const idx = els.tabButtons.indexOf(btn);
      if (e.key === "ArrowRight") {
        e.preventDefault();
        const next = els.tabButtons[(idx + 1) % els.tabButtons.length];
        next.focus();
        switchTab(next.dataset.tab);
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        const prev = els.tabButtons[(idx - 1 + els.tabButtons.length) % els.tabButtons.length];
        prev.focus();
        switchTab(prev.dataset.tab);
      }
    });
  }

  let spreadFilterTimer = null;
  for (const el of [
    els.spreadStatus,
    els.spreadMinProfit,
    els.spreadMinRoi,
    els.spreadMinOrders,
    els.spreadTag,
    els.spreadSort,
    els.spreadWatchlistOnly,
  ]) {
    el.addEventListener("change", loadSpreads);
  }
  els.spreadQuery.addEventListener("input", () => {
    clearTimeout(spreadFilterTimer);
    spreadFilterTimer = setTimeout(loadSpreads, 180);
  });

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

  // Table & List Delegated Clicks / Keydowns
  function handleDelegatedActivation(e) {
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

    const toggleSetBtn = e.target.closest("[data-toggle-set]");
    if (toggleSetBtn) {
      e.stopPropagation();
      const slug = toggleSetBtn.dataset.toggleSet;
      if (state.expandedSets.has(slug)) state.expandedSets.delete(slug);
      else state.expandedSets.add(slug);
      renderArbitrage();
      return;
    }

    const inspectBtn = e.target.closest("[data-inspect-url]");
    if (inspectBtn) {
      e.stopPropagation();
      openInspector({
        urlName: inspectBtn.dataset.inspectUrl,
        itemName: inspectBtn.dataset.inspectName || inspectBtn.dataset.inspectUrl,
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
      });
      return;
    }

    const arbRow = e.target.closest("tr[data-arb-inspect]");
    if (arbRow) {
      openInspector({
        urlName: arbRow.dataset.url,
        itemName: arbRow.dataset.name,
      });
      return;
    }

    const watchRow = e.target.closest("#watchlist-tbody tr[data-url]");
    if (watchRow) {
      openInspector({
        urlName: watchRow.dataset.url,
        itemName: watchRow.dataset.name,
      });
    }
  }

  document.addEventListener("click", (e) => {
    const actionBtn = e.target.closest("[data-action]");
    if (actionBtn) {
      const act = actionBtn.dataset.action;
      if (act === "refresh-catalog") refreshCatalog();
      if (act === "goto-scanner") switchTab("scanner");
      if (act === "quick-scan-prime") quickScanPrimeSample();
      if (act === "pin-starter-sets") pinStarterPrimeSets();
      return;
    }
    handleDelegatedActivation(e);
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && state.inspector.open) {
      closeInspector();
      return;
    }
    if ((e.key === "Enter" || e.key === " ") && e.target.matches("tr.trade-row")) {
      e.preventDefault();
      handleDelegatedActivation(e);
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

  els.scanForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    const mode = els.scanMode.value;
    const urlNames = els.scanItemsInput.value
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);

    if (mode === "items" && urlNames.length === 0) {
      setStatus("Enter at least one item slug before scanning Selected Items.", "error");
      els.scanItemsInput.focus();
      return;
    }
    if (mode === "watchlist" && state.watchlist.length === 0) {
      setStatus("Your watchlist is empty. Pin items or switch Scan Source to Category.", "error");
      return;
    }

    await executeScan({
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
    });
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
  els.inspectorRefreshBtn.addEventListener("click", () => loadInspectorOrders(true));
  els.inspectorPinBtn.addEventListener("click", () => {
    if (state.inspector.urlName) {
      toggleWatchlistPin(state.inspector.urlName);
    }
  });
  els.inspectorWindow.addEventListener("change", () => loadInspectorStats(false));
  els.inspectorRank.addEventListener("change", () => {
    state.inspector.rank = Number(els.inspectorRank.value);
    renderOrderBook();
    loadInspectorStats(false);
  });
  els.inspectorStatsRefreshBtn.addEventListener("click", () => loadInspectorStats(true));

  // Initial Load
  async function init() {
    syncScanModeFields();
    renderSvgChart([]);
    await loadHealth();
    await loadWatchlist();
    await Promise.all([loadSpreads(), loadArbitrage()]);
  }

  init();
})();
