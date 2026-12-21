const state = {
  currentItem: null,
  currentRank: -1,
  window: "90days",
};

const els = {
  searchInput: document.getElementById("search-input"),
  searchResults: document.getElementById("search-results"),
  watchlist: document.getElementById("watchlist"),
  refreshCatalogBtn: document.getElementById("refresh-catalog-btn"),
  refreshItemBtn: document.getElementById("refresh-item-btn"),
  windowSelect: document.getElementById("window-select"),
  rankSelect: document.getElementById("rank-select"),
  itemTitle: document.getElementById("item-title"),
  itemSubtitle: document.getElementById("item-subtitle"),
  statMedian: document.getElementById("stat-median"),
  statAvg: document.getElementById("stat-avg"),
  statRange: document.getElementById("stat-range"),
  statVol: document.getElementById("stat-vol"),
  statChange: document.getElementById("stat-change"),
  canvas: document.getElementById("trend-chart"),
  statusLine: document.getElementById("status-line"),
};

function setStatus(msg) {
  els.statusLine.textContent = msg || "";
}

function fmtNum(v, digits = 1) {
  if (v === null || v === undefined || Number.isNaN(v)) return "—";
  return Number(v).toFixed(digits).replace(/\.0$/, "");
}

function fmtPct(v) {
  if (v === null || v === undefined || Number.isNaN(v)) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(1)}%`;
}

async function apiJson(url, opts) {
  const res = await fetch(url, opts);
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(body.error || `HTTP ${res.status}`);
  return body;
}

async function loadWatchlist() {
  try {
    const items = await apiJson("/api/watchlist");
    els.watchlist.innerHTML = "";
    if (!items.length) {
      els.watchlist.innerHTML = '<li class="muted">No items fetched yet.</li>';
      return;
    }
    for (const entry of items) {
      const li = document.createElement("li");
      const label = entry.item_name || entry.url_name;
      const rankTag = entry.mod_rank >= 0 ? ` (R${entry.mod_rank})` : "";
      const pct = entry.change_pct;
      const cls = pct > 0 ? "up" : pct < 0 ? "down" : "";
      li.innerHTML = `<span>${label}${rankTag}</span><span class="${cls}">${fmtNum(entry.latest_median ?? entry.latest_avg)}p</span>`;
      li.addEventListener("click", () => selectItem(entry.url_name, label, entry.mod_rank));
      els.watchlist.appendChild(li);
    }
  } catch (err) {
    setStatus(`Watchlist error: ${err.message}`);
  }
}

async function runSearch(query) {
  els.searchResults.innerHTML = "";
  if (!query.trim()) return;
  try {
    const items = await apiJson(`/api/items?q=${encodeURIComponent(query)}&limit=15`);
    if (!items.length) {
      const li = document.createElement("li");
      li.className = "muted";
      li.textContent = "No matches. Click Refresh Catalog if empty.";
      els.searchResults.appendChild(li);
      return;
    }
    for (const item of items) {
      const li = document.createElement("li");
      li.textContent = item.item_name;
      li.addEventListener("click", () => selectItem(item.url_name, item.item_name, -1));
      els.searchResults.appendChild(li);
    }
  } catch (err) {
    setStatus(`Search error: ${err.message}`);
  }
}

async function selectItem(urlName, displayName, modRank = -1, refresh = false) {
  state.currentItem = urlName;
  state.currentRank = modRank;
  els.itemTitle.textContent = displayName || urlName;
  els.itemSubtitle.textContent = urlName;
  els.refreshItemBtn.disabled = false;
  setStatus(refresh ? `Fetching latest stats for ${urlName}...` : `Loading ${urlName}...`);

  const qs = new URLSearchParams({
    source: "closed",
    window: state.window,
    order_type: "closed",
    mod_rank: String(modRank),
    refresh: refresh ? "true" : "false",
  });

  try {
    const data = await apiJson(`/api/stats/${encodeURIComponent(urlName)}?${qs}`);
    renderRanks(data.available_ranks, data.summary.series.mod_rank);
    renderSummary(data.summary);
    drawChart(data.points);
    setStatus(
      data.points.length
        ? `${data.points.length} data points (${(data.summary.start_date || "").slice(0, 10)} → ${(data.summary.end_date || "").slice(0, 10)})`
        : "No statistics available for this selection."
    );
    loadWatchlist();
  } catch (err) {
    setStatus(`Error loading ${urlName}: ${err.message}`);
  }
}

function renderRanks(ranks, activeRank) {
  state.currentRank = activeRank;
  if (!ranks || ranks.length <= 1) {
    els.rankSelect.hidden = true;
    els.rankSelect.innerHTML = "";
    return;
  }
  els.rankSelect.hidden = false;
  els.rankSelect.innerHTML = "";
  for (const r of ranks) {
    const opt = document.createElement("option");
    opt.value = String(r);
    opt.textContent = r < 0 ? "Default" : `Rank ${r}`;
    if (r === activeRank) opt.selected = true;
    els.rankSelect.appendChild(opt);
  }
}

function renderSummary(s) {
  els.statMedian.textContent = s.latest_median !== null ? `${fmtNum(s.latest_median)}p` : "—";
  els.statAvg.textContent = s.latest_avg !== null ? `${fmtNum(s.latest_avg)}p` : "—";
  els.statRange.textContent =
    s.latest_min !== null && s.latest_max !== null
      ? `${fmtNum(s.latest_min)}–${fmtNum(s.latest_max)}p`
      : "—";
  els.statVol.textContent = String(s.total_volume ?? 0);
  els.statChange.textContent = fmtPct(s.change_pct);
  els.statChange.className = s.change_pct > 0 ? "up" : s.change_pct < 0 ? "down" : "";
}

function drawChart(points) {
  const canvas = els.canvas;
  const ctx = canvas.getContext("2d");
  const W = canvas.width;
  const H = canvas.height;
  ctx.clearRect(0, 0, W, H);

  if (!points || points.length === 0) {
    ctx.fillStyle = "#8b98ae";
    ctx.font = "14px system-ui, sans-serif";
    ctx.fillText("No data points to plot.", 24, 40);
    return;
  }

  const pad = { top: 20, right: 20, bottom: 32, left: 52 };
  const plotW = W - pad.left - pad.right;
  const plotH = H - pad.top - pad.bottom;

  const prices = points.map((p) => p.median ?? p.avg_price ?? 0);
  const avgs = points.map((p) => p.avg_price ?? p.median ?? 0);
  const vols = points.map((p) => p.volume ?? 0);

  let minP = Math.min(...prices, ...avgs);
  let maxP = Math.max(...prices, ...avgs);
  if (minP === maxP) {
    minP = Math.max(0, minP - 1);
    maxP = maxP + 1;
  }
  const pPad = (maxP - minP) * 0.1;
  minP = Math.max(0, minP - pPad);
  maxP += pPad;
  const maxV = Math.max(1, ...vols);

  const xAt = (i) =>
    points.length === 1 ? pad.left + plotW / 2 : pad.left + (i / (points.length - 1)) * plotW;
  const yAt = (v) => pad.top + plotH - ((v - minP) / (maxP - minP)) * plotH;

  // Grid lines & Y-axis labels
  ctx.strokeStyle = "#232c3d";
  ctx.fillStyle = "#8b98ae";
  ctx.font = "11px system-ui, sans-serif";
  ctx.lineWidth = 1;
  for (let i = 0; i <= 4; i++) {
    const val = minP + (i / 4) * (maxP - minP);
    const y = yAt(val);
    ctx.beginPath();
    ctx.moveTo(pad.left, y);
    ctx.lineTo(W - pad.right, y);
    ctx.stroke();
    ctx.fillText(`${fmtNum(val)}p`, 6, y + 4);
  }

  // Volume bars
  const barW = Math.max(2, plotW / Math.max(points.length, 1) - 1);
  ctx.fillStyle = "rgba(56, 189, 248, 0.18)";
  points.forEach((p, i) => {
    const h = ((p.volume ?? 0) / maxV) * (plotH * 0.25);
    ctx.fillRect(xAt(i) - barW / 2, pad.top + plotH - h, barW, h);
  });

  // Average price line
  ctx.beginPath();
  ctx.strokeStyle = "rgba(245, 158, 11, 0.7)";
  ctx.lineWidth = 1.5;
  avgs.forEach((v, i) => {
    if (i === 0) ctx.moveTo(xAt(i), yAt(v));
    else ctx.lineTo(xAt(i), yAt(v));
  });
  ctx.stroke();

  // Median price line
  ctx.beginPath();
  ctx.strokeStyle = "#38bdf8";
  ctx.lineWidth = 2.5;
  prices.forEach((v, i) => {
    if (i === 0) ctx.moveTo(xAt(i), yAt(v));
    else ctx.lineTo(xAt(i), yAt(v));
  });
  ctx.stroke();

  // X-axis first/last date labels
  ctx.fillStyle = "#8b98ae";
  ctx.fillText((points[0].datetime || "").slice(0, 10), pad.left, H - 10);
  const lastLabel = (points[points.length - 1].datetime || "").slice(0, 10);
  ctx.fillText(lastLabel, W - pad.right - ctx.measureText(lastLabel).width, H - 10);
}

let searchTimer = null;
els.searchInput.addEventListener("input", () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => runSearch(els.searchInput.value), 180);
});

els.searchInput.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && els.searchInput.value.trim()) {
    const slug = els.searchInput.value.trim().toLowerCase().replace(/\s+/g, "_");
    selectItem(slug, els.searchInput.value.trim(), -1);
  }
});

els.windowSelect.addEventListener("change", () => {
  state.window = els.windowSelect.value;
  if (state.currentItem) {
    selectItem(state.currentItem, els.itemTitle.textContent, state.currentRank, false);
  }
});

els.rankSelect.addEventListener("change", () => {
  const rank = Number(els.rankSelect.value);
  if (state.currentItem) {
    selectItem(state.currentItem, els.itemTitle.textContent, rank, false);
  }
});

els.refreshItemBtn.addEventListener("click", () => {
  if (state.currentItem) {
    selectItem(state.currentItem, els.itemTitle.textContent, state.currentRank, true);
  }
});

els.refreshCatalogBtn.addEventListener("click", async () => {
  els.refreshCatalogBtn.disabled = true;
  setStatus("Refreshing item catalog from warframe.market...");
  try {
    const res = await apiJson("/api/items/refresh", { method: "POST" });
    setStatus(`Cached ${res.saved} items.`);
  } catch (err) {
    setStatus(`Catalog refresh failed: ${err.message}`);
  } finally {
    els.refreshCatalogBtn.disabled = false;
  }
});

loadWatchlist();
drawChart([]);
