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
| **P3** | Annual Macro-Trends & Recurrence Risk *(Low Priority)* | Off-WFM "time-since-last" overdue/return-likelihood clocks (*Plague Star*, Baro visits, *Prime Resurgence*, ~90d patch cycles), hold-risk badges, and >90-day price history |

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

## P3 — Annual Macro-Trends & Recurrence Risk *(Low Priority)*

Warframe's biggest year-long price swings come from recurring **external events, rotations, and patch cycles** that live outside `warframe.market`. The longer it has been since a catalyst last ran (e.g., *Operation: Plague Star*, a *Primed* mod's last Baro visit, or a vaulted Prime set's last *Prime Resurgence* rotation), the higher the odds it returns soon — making long-term holds riskier right before supply floods back in, while items fresh off an event trough carry the lowest near-term return risk. These items remain intentionally low priority relative to **P1** and **P2**, and consume zero `warframe.market` API budget.

### 3.1 Recurring Event & Rotation "Time-Since-Last" Overdue Risk Engine

- **Rationale:**
  - Live `warframe.market` order books show current prices, not how overdue an item is for a re-release or event crash.
  - Tracking historical start/end dates in a local `catalyst_occurrences` table (seeded from a curated baseline `data/catalysts.toml` and optionally synced via off-WFM worldstate/patch feeds) lets the app calculate real return-likelihood clocks for:
    - **Operations & Annual Events:** *Plague Star*, Arcane event shops (e.g., *Belly of the Beast*), *TennoCon* Baro Relay, *Nights of Naberus*, *Star Days*.
    - **Per-Item Rotation Clocks:** days since a *Primed Mod* / *Prisma* item last appeared at Baro Ki'Teer, or days since a vaulted Prime set last rotated into Varzia's *Prime Resurgence*.
    - **~90-Day Cadence:** Prime Access / Vaulting cycles, mainline updates, and Riven disposition shifts.
  - For each catalyst/rotation, compute `days_since_last`, historical `[min_interval, median_interval, max_interval]` in days, and `cycle_maturity = days_since_last / median_interval_days`, classifying affected items into:
    - **Post-Event Trough / Safe Accumulation (`< 0.30x` typical interval):** supply shock just ended; lowest near-term return probability.
    - **Mid-Cycle (`0.30x – 0.80x` typical interval):** normal flip/hold window.
    - **Approaching / Overdue Hazard (`>= 0.80x` to `> 1.0x+` typical interval):** rising probability the event/rotation returns soon — warns against holding large inventory into an announcement.
- **Rough Scope & Affected Crates:**
  - `wfm-core`: add `CatalystOccurrence` and `RecurrenceStatus` models, SQLite `catalyst_occurrences` table (seeded from `data/catalysts.toml` + opt-in multi-hour TTL sync from `content.warframe.com/dynamic/worldState.php` / community worldstate JSON / Steam App `230410` RSS), and pure recurrence-risk math (`compute_recurrence_status`).
  - `wfm-web`: `GET/POST/DELETE /api/catalysts`, `POST /api/catalysts/refresh`, and `GET /api/catalysts/overdue`.
  - `web/`: collapsible **Overdue Catalysts** strip/panel under **Watchlist & Scanner** (no modal clutter).
- **API & Rate-Limit Considerations:**
  - Runs completely offline from seeded `data/catalysts.toml` by default; optional external feed refreshes use multi-hour SQLite TTL caching (`>= 6h`) and consume **zero** `warframe.market` rate-limit budget.
- **Acceptance Criteria:**
  - [ ] Deterministic unit tests verify `days_since_last`, `[min_interval, median_interval, max_interval]`, and `cycle_maturity` across both fixed-calendar annual events (e.g., *TennoCon*) and variable-interval events (e.g., *Plague Star*).
  - [ ] Works offline from `data/catalysts.toml` without blocking trade ranking when external feeds are unreachable.
  - [ ] Manual `catalyst_occurrences` entries persist alongside synced entries without being overwritten.

---

### 3.2 Overdue Supply-Shock Badges & Inspector Recurrence Readout

- **Rationale:**
  - Surfacing "time-since-last" clocks directly on trade rows turns raw historical event dates into instant hold-risk context (e.g., warning before stocking up on Exodia arcanes when *Plague Star* is overdue, or highlighting a safe post-event trough right after a rotation ends).
- **Rough Scope & Affected Crates:**
  - `wfm-core` (`crates/core/src/trades.rs`, `crates/core/src/models.rs`): join matching `RecurrenceStatus` hints onto `SpreadOpportunity` and `SetArbitrageOpportunity` by `tags` / `url_name`.
  - `web/` (`web/app.js`, `web/styles.css`): render compact `DESIGN.md`-compliant badges on affected rows (e.g., `Plague Star · 410d ago (Overdue)` in `warning-amber`, or `Resurgence · 22d ago`), add a recurrence readout to the **Inspector** header, and draw vertical event/patch date markers on the Inspector's SVG price-history chart.
- **API & Rate-Limit Considerations:**
  - **Zero extra API calls** — computed strictly locally by joining cached `catalyst_occurrences` with `catalog.tags` and `url_name`.
- **Acceptance Criteria:**
  - [ ] Recurrence badges remain concise and do not obscure platinum spread or ROI numerals on desktop or mobile viewports.
  - [ ] Inspector SVG chart annotates historical event/patch dates within the active chart window cleanly.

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
