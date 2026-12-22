# Features & Trade Strategies

This document covers the core platinum-trading workflows and implemented **P1–P3** capabilities in `warframe-market-trends`. For the original design specs and acceptance criteria, see [`NICE_TO_HAVES.md`](./NICE_TO_HAVES.md). For endpoints and configuration, see [`API_AND_CONFIG.md`](./API_AND_CONFIG.md).

## Primary Trade Strategies

1. **Buy/Sell Spread Flipping**
   - Compares top-of-book Buy bids against Sell asks across cached live order books, reporting raw spread, executable spread (`(best_sell - 1) - (best_buy + 1)`), multi-unit slippage-adjusted depth (`?qty=`), ROI %, order-book depth, 48h volume, 90-day trend divergence, liquidity score, and single-seller bait (`outlier_warning`).
   - Strictly partitions orders by full variant key `(rank, subtype, amber_stars, cyan_stars)` so mismatched mod ranks (e.g., Rank 0 vs. Rank 10), Void Relic refinements, or Ayatan star counts never create false-positive spreads.
2. **Prime Set vs. Parts Arbitrage**
   - Resolves Prime set recipes (`quantityInSet` aware, e.g., 2x Blades) and walks live Sell order depth (`fill_sell_cost`, respecting `per_trade` minimums) to compute the exact platinum cost of assembling a set from parts vs. selling the complete set on Ask (`profit_plat`, `roi_pct`) or dumping immediately into the highest Buy bid (`instant_profit_plat`, `instant_roi_pct`).
3. **On-Demand Watchlist & Filtered Scanning**
   - Explicit user-triggered scans for your curated watchlist, saved scan presets, specific item slugs, or filtered catalog subsets (e.g., `tag=prime` with `sets_only=true`), automatically expanding set recipes and honoring SQLite TTL caching (`ttl_seconds=300` by default) with **zero background polling**.

---

## Implemented P1–P3 Features

### P1 — Execution Math, Workflow & Exports

- **Multi-Unit Depth & Mod-Rank Upgrade Simulator:** Bid-side liquidation (`fill_buy_revenue`), multi-quantity spread depth (`?qty=1..50`), and `rank = 0` → `max_rank` mod upgrade profitability (`plat_per_1k_endo`, Endo + Credit cost by rarity) via `GET /api/trades/rank-upgrades`.
- **Saved Scan Presets & Realized Trade Log:** Named `ScanRequest` presets (`/api/presets`) and a local buy-in/sell-out portfolio ledger (`/api/portfolio/trades`) tracking realized platinum profit, average ROI, and win rate in SQLite.
- **Portable Exports & Read-Only Whisper Formatter:** CSV/JSON trade opportunity exports (`/api/export/trades`), JSON watchlist export/import (`/api/watchlist/export`, `/api/watchlist/import`), and one-click `/w <ingameName> ...` clipboard formatting in the Inspector and Arbitrage views (native OS Downloads save in `wfm-desktop`).

### P2 — Valuations, Trend Divergence & Opt-In Live Stream

- **Ducat, Endo & Relic Valuations:** `GET /api/analytics/ducats` (ducats per platinum across Prime parts), `GET /api/analytics/endo` (Ayatan sculpture Endo yield per platinum by star socket variant), and `GET /api/analytics/relics` (Intact vs. Radiant refinement spreads).
- **90-Day Trend Divergence:** Joins cached `90days` and `48hours` averages (`avg_price_90d`, `price_vs_90d_pct`) onto spread opportunities and the Inspector header.
- **Opt-In Passive WebSocket Live-Book Listener:** Off by default (`StreamState::Stopped`). When explicitly toggled on via `POST /api/stream/start`, connects to `wss://ws.warframe.market/socket` (`Sec-WebSocket-Protocol: wfm`, v2 `@wfm|cmd/subscribe/newOrders` / `@wfm|event/subscriptions/*`), filters incoming deltas to subscribed slugs, persists updates to `live_orders` without disturbing REST TTLs, and pushes live updates over SSE (`GET /api/stream/events`).

### P3 — Macro-Trend Catalysts & Multi-Year Local Rollups

- **Recurring Event & Rotation Overdue Risk Engine:** Tracks historical occurrences in [`../data/catalysts.toml`](../data/catalysts.toml) and SQLite (`catalyst_occurrences`) to compute `days_since_last`, `[min, median, max]` intervals, and `cycle_maturity` (`PostEventTrough` / `MidCycle` / `Approaching` / `Overdue`) with inline hold-risk badges and Inspector chart event markers. Optional `POST /api/catalysts/refresh` syncs off-WFM worldstate and Steam news feeds under a 6-hour TTL cache (zero `warframe.market` API budget).
- **Multi-Year Local Price Rollup:** Preserves historical `stats` rows beyond WFM's 90-day ceiling, supports `365days` and `all` query windows in `/api/stats/{url_name}`, and accepts offline CSV/JSON backfills via `POST /api/stats/{url_name}/import` or `wfm-web --import-history`.
