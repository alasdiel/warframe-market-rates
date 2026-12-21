# Nice-to-Haves & Follow-Up Roadmap

This document captures prioritized post-v1 enhancements for `warframe-market-trends`, grounded directly in the current workspace architecture (`wfm-core`, `wfm-web`, static `web/`, and SQLite `data/market.db`) and [warframe.market API guidelines](https://docs.warframe.market/).

All items preserve the project's core invariants:
- **Analytical value only** — no site cloning, no automated trading, and no trade-bot behavior.
- **Polite API usage** — honor `WFM_RPS` (default `1.5` req/s, max `3.0` req/s), send a descriptive `WFM_USER_AGENT`, leverage local SQLite TTL caching, fast-abort on HTTP `429`, and run **zero background polling loops**.
- **Tauri-ready separation** — keep `wfm-core` free of web-framework (`axum`/`tower-http`) dependencies, keep `web/` as pure static assets (`frontendDist`), and never hold `std::sync::MutexGuard<Connection>` across `.await` points.

---

## Priority Overview

| Priority | Theme | Focus |
|---|---|---|
| **P1** | High-Value Near-Term | Deeper execution math, saved scan workflows, realized trade logging, exportable snapshots, and copy-ready whisper formatting |
| **P2** | Workflow & Analytics Enhancements | Relic/Ducat/Endo valuation math, Vault/Baro divergence signals, and opt-in passive WebSocket order updates |
| **P3** | Annual Macro-Trends & External Catalysts *(Low Priority)* | Off-WFM worldstate/event/patch ingestion (e.g., *Plague Star*, *TennoCon*, *Prime Resurgence*, mainline patches), supply-shock badges, and >90-day year-over-year price history |

---

## P1 — High-Value Near-Term

### 1.1 Liquidity-Adjusted Fill Depth & Multi-Unit / Mod-Rank Upgrade Simulator

- **Rationale:**
  - `wfm-core::trades::fill_sell_cost` already walks multi-seller `Sell` order depth for multi-quantity Prime set parts, and `SpreadOpportunity` tracks top-of-book `best_buy` / `best_sell` plus `executable_spread_plat` (`(best_sell - 1) - (best_buy + 1)`).
  - However, `SpreadOpportunity` currently evaluates 1-unit top-of-book spreads, and ranked mods (e.g., `blind_rage`, `CatalogItem.max_rank = Some(10)`) are strictly isolated into separate variant groups (`rank = 0` vs. `rank = 10`).
  - A **Bid-Side Fill & Rank-Upgrade Simulator** extends `fill_sell_cost` to bid-side liquidation (`fill_buy_revenue(orders, qty)`) and computes the net platinum margin of buying a `rank = 0` mod, spending Endo + Credits to level it to `max_rank`, and selling at the `rank = max_rank` book (reporting platinum profit per 1,000 Endo).
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/trades.rs`, `crates/core/src/models.rs`): add `fill_buy_revenue`, `MultiUnitSpreadMetrics` (slippage-adjusted profit for `qty = 1, 2, 5`), and `RankUpgradeOpportunity` (joining `rank = 0` and `rank = max_rank` variant groups with configurable Endo valuation).
  - `wfm-web` (`crates/web/src/main.rs`): add `GET /api/trades/rank-upgrades` and optional `?qty=` parameter on `GET /api/trades/spreads`.
  - `web/` (`index.html`, `app.js`, `styles.css`): add depth-adjusted profit toggle and an Endo/Credit upgrade calculator inside the existing Inspector drawer (no nested cards or modal dialogs).
- **API & Rate-Limit Considerations:**
  - **Zero extra API calls.** `GET /v2/orders/item/{slug}` already returns all ranks in one payload and persists them in `live_orders`. All calculations run purely locally against SQLite.
- **Acceptance Criteria:**
  - [ ] `fill_buy_revenue` mirrors `fill_sell_cost` semantics including `per_trade` step validation and returns `None` when bid depth is insufficient.
  - [ ] Rank-upgrade opportunities accurately compute `rank_max_sell - rank_0_buy`, total Endo required by mod rarity (`Common`/`Uncommon`/`Rare`/`Legendary`), and `plat_per_1k_endo`.
  - [ ] Deterministic unit tests verify multi-unit `per_trade` fills and rank-0 vs. rank-10 pairing without breaking strict variant isolation in `compute_spread_opportunities`.

---

### 1.2 Saved Custom Scan Presets & Realized Trade Log (Portfolio Ledger)

- **Rationale:**
  - Daily traders repeatedly run the same filtered scans (e.g., `"Prime Sets Only, limit=25, ttl=300"`, `"Arcanes"` tag, or `"High-volume Galvanized Mods"`) and want to verify whether theoretical spreads and set-arbitrage flips translated into actual realized platinum profit.
  - Storing named `ScanRequest` presets and a lightweight buy-in / sell-out trade ledger in SQLite (`data/market.db`) keeps daily workflow inside one local database without external spreadsheets.
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/store.rs`, `crates/core/src/models.rs`): idempotent SQLite migrations for `scan_presets` (`id`, `name`, `request_json`, `created_at`) and `trade_log` (`id`, `url_name`, `variant_label`, `strategy` [`spread` | `arbitrage` | `other`], `buy_plat`, `sell_plat`, `quantity`, `notes`, `closed_at`).
  - `wfm-web` (`crates/web/src/main.rs`): CRUD endpoints `GET/POST/DELETE /api/presets` and `GET/POST/DELETE /api/portfolio/trades` plus summary stats (total realized profit, average ROI, win rate).
  - `web/`: preset quick-launch pills in the Scanner controls and a clean "Trade Log" view matching `DESIGN.md` (`Operate` tabular precision).
- **API & Rate-Limit Considerations:**
  - Presets reuse the exact `POST /api/scan` execution path (`ScanRequest` caps `limit <= 50`, `max_targets <= 100`, single-flight lock, `WFM_RPS` pacing, `ttl_seconds` cache).
  - Trade log CRUD is 100% local SQLite with zero external network traffic.
- **Acceptance Criteria:**
  - [ ] Saving and executing a preset produces the identical `ScanReport` behavior and respects `ttl_seconds` and `max_targets` caps.
  - [ ] Adding or deleting a realized trade updates net platinum profit and ROI totals atomically in SQLite using WAL mode.
  - [ ] Database migrations preserve compatibility with existing `stats` (`wfm_trends.py`), `catalog`, `set_parts`, `live_orders`, and `watchlist_items` tables.

---

### 1.3 Export / Import Watchlist & CSV / JSON Trade Opportunity Snapshots

- **Rationale:**
  - Traders sharing curated Prime-set watchlists across machines or archiving daily spread/arbitrage snapshots for offline review need portable, human-inspectable exports.
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/store.rs`, `crates/core/src/models.rs`): bulk `import_watchlist` / `export_watchlist` helpers validating slugs against `catalog` (or flagging unknown slugs cleanly).
  - `wfm-web` (`crates/web/src/main.rs`): `GET /api/export/trades?kind=spreads|arbitrage&format=csv|json` and `GET/POST /api/watchlist/export` & `/api/watchlist/import`.
  - `web/`: "Export CSV" / "Export JSON" action buttons on Spread Flips and Prime Set Arbitrage toolbars, plus Import/Export controls in Watchlist management.
- **API & Rate-Limit Considerations:**
  - Importing a watchlist only inserts into `watchlist_items` locally; it **must not** automatically trigger an API scan (explicit user scan trigger required).
- **Acceptance Criteria:**
  - [ ] Exported CSV escapes item names/commas properly and includes variant labels, profit, ROI, depth, and `fetched_at` timestamps.
  - [ ] Importing a JSON watchlist handles duplicates idempotently and never initiates background network fetches.

---

### 1.4 Whisper Message Formatter (Read-Only Clipboard Helper)

- **Rationale:**
  - When a trader identifies a profitable spread flip or needs to buy 4 parts for a Prime set arbitrage opportunity, manually typing `/w <ingameName> Hi! I want to buy: <item> for <plat> platinum. (warframe.market)` for each seller is error-prone.
  - A one-click read-only clipboard copy button inside the Inspector order book and Arbitrage part breakdown speeds up legitimate manual trading while remaining strictly compliant with warframe.market's anti-automation rules.
- **Rough Scope & Affected Crates:**
  - `web/` (`web/app.js`, `web/styles.css`): format buy/sell whisper strings from `MarketOrder` (`ingame_name`, `url_name` / `item_name`, `variant_label`, `platinum`) and `ArbitragePartBreakdown` using `navigator.clipboard.writeText(...)` with accessible feedback state.
  - `wfm-core` / `wfm-web`: no changes required (`OrdersResponse` already includes `ingame_name`, `platinum`, `rank`, `subtype`, `amber_stars`, `cyan_stars`).
- **API & Rate-Limit Considerations:**
  - **Zero API calls** and **zero automated game/chat injection** — pure client-side clipboard formatting for human-initiated in-game whispers.
- **Acceptance Criteria:**
  - [ ] Formatted whisper clearly includes variant metadata when present (e.g., `(rank 10)`, `(Radiant)`).
  - [ ] Works seamlessly on both HTTP (`wfm-web`) and future Tauri `frontendDist` (with clipboard fallback if permissions vary).

---

## P2 — Workflow & Analytics Enhancements

### 2.1 Void Relic Refinement & Ducat-per-Platinum / Endo-per-Platinum Calculators

- **Rationale:**
  - `wfm-core` already stores `ducats: Option<i64>` in `set_parts` (populated from `/v2/item/{slug}/set`) and already parses `subtype` (e.g., `"intact"`, `"radiant"`) and `amber_stars` / `cyan_stars` (e.g., Ayatan Anasa `2A / 2C`) on `MarketOrder`.
  - Traders frequently optimize Baro Ki'Teer ducat farming (cheapest platinum per ducat across Prime parts), Void Trace ROI (Intact vs. Radiant relic market spread), and Endo conversion (platinum per 1,000 Endo across socketed Ayatan sculptures).
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/trades.rs`, `crates/core/src/models.rs`):
    - `DucatEfficiencyEntry`: ranks cached Prime parts by `ducats / best_sell_plat` (`ducats_per_plat`).
    - `AyatanEndoEntry`: pairs Ayatan sculpture `live_orders` variants (`amber_stars`, `cyan_stars`) with static sculpture Endo yields (`endo_per_plat`).
    - `RelicRefinementSpread`: compares `intact` vs. `radiant` order-book spreads for the same relic slug.
  - `wfm-web` (`crates/web/src/main.rs`): `GET /api/analytics/ducats` and `GET /api/analytics/endo`.
  - `web/`: optional "Valuations" sub-view or Inspector summary badges using existing `DESIGN.md` tabular numeric tokens.
- **API & Rate-Limit Considerations:**
  - Operates solely on cached `set_parts` and `live_orders` populated during normal on-demand scans; zero additional network requests needed.
- **Acceptance Criteria:**
  - [ ] Parts with `ducats == None` or `0` are excluded from `ducats_per_plat` rankings; insufficient sell depth is never priced at `0p`.
  - [ ] Ayatan variants (`0A/0C` vs. `2A/2C`) remain strictly isolated and match exact star counts to Endo tables.

---

### 2.2 Prime Vaulting & Baro Ki'Teer Trend Divergence Signals

- **Rationale:**
  - Combining live order-book spreads (`live_orders`) with historical 90-day vs. 48-hour averages (`stats` table from `GET /v1/items/{url_name}/statistics`) reveals whether a high current spread is a genuine breakout, a temporary dip below 90-day median (buy signal), or a short-lived spike above 90-day median (sell signal).
  - `SpreadOpportunity` already joins `volume_48h` and `avg_price_48h`; adding 90-day baseline metrics (`avg_price_90d`, `price_vs_90d_pct`) sharpens entry/exit timing.
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/store.rs`, `crates/core/src/trades.rs`): query latest `90days` row alongside `48hours` in `compute_spread_opportunities` when stats exist; optionally surface `catalog.tags` hints (e.g., `"prime"`, `"arcane_enhancement"`).
  - `wfm-web` & `web/`: expose `avg_price_90d` and `trend_delta_pct` columns in `SpreadOpportunity` and Inspector header.
- **API & Rate-Limit Considerations:**
  - Fetching statistics (`include_stats = true` in `ScanRequest`) adds 1 rate-limited request per item; keep `include_stats` opt-in (`false` by default) and respect `WFM_RPS` + `429` fast-abort.
- **Acceptance Criteria:**
  - [ ] Items without cached `90days` stats gracefully return `None` without hiding the spread opportunity.
  - [ ] `include_stats = false` continues to perform zero `/v1/items/.../statistics` calls during normal scans.

---

### 2.3 Opt-In Passive WebSocket Live-Book Listener (`wss://ws.warframe.market/socket`)

- **Rationale:**
  - Warframe.market developer guidelines explicitly recommend WebSockets (`wss://ws.warframe.market/socket`) over repeated REST polling for real-time updates.
  - While the app strictly forbids background REST polling loops, an explicit user-toggled **"Live Session Stream"** (active only while the user keeps the session open, scoped to currently inspected or watchlisted items) can update cached order deltas passively without consuming REST rate-limit budget.
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/ws.rs` behind an optional Cargo feature `ws` or lightweight `tokio-tungstenite` dep): connect/subscribe only on explicit user toggle, apply order insert/remove/update events to `live_orders` in SQLite, and auto-disconnect on idle timeout or close.
  - `wfm-web` (`crates/web/src/main.rs`): explicit `POST /api/stream/start` & `POST /api/stream/stop` + SSE/WebSocket push to `web/`.
  - `web/`: manual toggle with clear status indicator (no pulsing dots — static geometric SVG indicator per `DESIGN.md`).
- **API & Rate-Limit Considerations:**
  - Must send descriptive `User-Agent`, adhere to warframe.market's WebSocket subscription limits, never auto-reconnect aggressively on disconnect (exponential backoff with max retry cap), and remain **off by default**.
- **Acceptance Criteria:**
  - [ ] Disabled by default at startup; zero WebSocket connections are opened unless explicitly requested by the user.
  - [ ] Never holds `std::sync::MutexGuard<Connection>` across `.await` when persisting incoming order deltas to SQLite.

---

## P3 — Annual Macro-Trends, Recurring Events & Major-Patch Catalysts *(Low Priority)*

Warframe's biggest year-long price swings are driven by **external game events and patches** that live outside `warframe.market` itself (e.g., *Plague Star* tanking Exodia arcane prices during the event and rebounding afterward, *Prime Resurgence* unvaulting specific Prime sets, *TennoCon* Baro relay spikes, and mainline balance patches shifting meta demand). These items are intentionally low priority relative to **P1** and **P2**, and consume zero `warframe.market` API budget.

### 3.1 Off-WFM Event, Worldstate & Major-Patch Feed Ingestion

- **Rationale:**
  - Relying solely on `warframe.market` order books cannot warn a trader *why* a price is suddenly falling or whether a dip is a recurring annual event trough vs. a permanent nerf.
  - Lightweight ingestion of public, non-WFM sources builds a local catalyst calendar in SQLite alongside `data/market.db`:
    - **Worldstate & Operations:** `content.warframe.com/dynamic/worldState.php` (or community worldstate JSON feeds) for active Operations (*Plague Star*, *Belly of the Beast*), Varzia's *Prime Resurgence* rotations, and *Baro Ki'Teer* / *TennoCon* relay schedules.
    - **Major Patches & Announcements:** official Warframe Forums / Steam App `230410` RSS feeds for mainline updates, balance reworks, Incarnon rotations, and Riven disposition shifts.
    - **Manual Catalyst Entries:** a simple local `data/catalysts.toml` (or SQLite `market_catalysts` table) for Devstream announcements and dates not yet in live feeds.
- **Rough Scope & Affected Crates:**
  - `wfm-core`: add `MarketCatalyst` model (`id`, `title`, `kind` [`operation` | `resurgence` | `baro` | `patch` | `devstream`], `start_at`, `end_at`, `source_url`, `affected_tags`, `affected_slugs`, `notes`), SQLite `market_catalysts` table, and an opt-in multi-hour TTL feed fetcher.
  - `wfm-web`: `GET/POST/DELETE /api/catalysts` and `POST /api/catalysts/refresh`.
  - `web/`: collapsible catalyst calendar strip or panel under **Watchlist & Scanner** (no modal clutter).
- **API & Rate-Limit Considerations:**
  - Uses external public feeds with multi-hour SQLite TTL caching (`>= 6h` default); consumes **zero** `warframe.market` rate-limit budget.
- **Acceptance Criteria:**
  - [ ] External feed refresh is opt-in / cached and never blocks trade ranking when offline.
  - [ ] Manual `market_catalysts` entries persist cleanly alongside fetched entries without being overwritten.

---

### 3.2 Catalyst Supply-Shock Badges & Inspector Timeline Annotations

- **Rationale:**
  - Connecting active or upcoming catalysts directly to affected items turns raw news into immediate trade context (e.g., *Plague Star* → Exodia arcanes & Plague Zaw parts; *Prime Resurgence* → unvaulted Prime sets/parts; *TennoCon Baro* → Primed mods & ducat fodder).
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/trades.rs`, `crates/core/src/models.rs`): tag each `SpreadOpportunity` and `SetArbitrageOpportunity` with matching active/upcoming catalyst hints (e.g., `supply_shock`, `accumulation_window`).
  - `web/` (`web/app.js`, `web/styles.css`): render subtle `DESIGN.md`-compliant semantic badges on affected rows and draw labeled vertical event/patch markers on the Inspector's SVG price-history chart.
- **API & Rate-Limit Considerations:**
  - **Zero extra API calls** — computed strictly locally by joining cached `market_catalysts` with `catalog.tags` and `url_name`.
- **Acceptance Criteria:**
  - [ ] Active/upcoming events display cleanly on matching items without obscuring platinum spread or ROI numerals.
  - [ ] Inspector SVG chart annotates historical event/patch dates within the active chart window cleanly on both desktop and mobile viewports.

---

### 3.3 Multi-Year Local Price Rollup (Beyond WFM's 90-Day Ceiling)

- **Rationale:**
  - `GET /v1/items/{url_name}/statistics` caps out at 90 days of history, which is too short to compare annual events like *Plague Star* or *TennoCon* year-over-year.
  - Because `stats` in `data/market.db` already upserts daily buckets by `(url_name, source, window, datetime, order_type, mod_rank)`, retaining accumulated snapshots across the year (plus an optional one-time import from community historical archives) unlocks true seasonal comparison.
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/store.rs`, `crates/core/src/trends.rs`): preserve older `stats` rows without pruning, add `365days` and `all` query window options (merging retained `90days` daily rows into a continuous time series), and add a CLI/library importer for CSV/JSON historical backfills.
  - `wfm-web` & `web/`: expose `365 Days` and `All Time` options in the Inspector window selector alongside `48 Hours` and `90 Days`.
- **API & Rate-Limit Considerations:**
  - **Zero extra API calls** — operates entirely on locally accumulated SQLite history and optional offline archive imports.
- **Acceptance Criteria:**
  - [ ] Daily snapshots older than 90 days remain queryable via `365days` / `all` windows without duplicating rows.
  - [ ] Offline historical import handles duplicate timestamps idempotently and retains compatibility with `wfm_trends.py`.
