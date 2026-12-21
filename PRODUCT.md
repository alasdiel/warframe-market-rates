# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Personal daily Warframe trader operating alongside the game client (borderless desktop monitor or secondary mobile browser) who wants to identify high-profit platinum trades and manage a focused item watchlist without scraping aggressively or manually checking dozens of market tabs.

## Product Purpose

Surface the most profitable platinum trading opportunities on warframe.market from locally cached market data—both **Buy/Sell Spread Flips** and **Prime Set vs. Parts Arbitrage**—paired with polite, on-demand watchlist and category scanning plus an inline order-book and price-history inspector.

Success means a trader can open the dashboard, refresh or scan a targeted watchlist or Prime set batch within warframe.market's polite rate limit, immediately see ranked platinum and ROI opportunities with exact variant matching and liquidity context, and verify live bids/asks before whispering in-game.

## Positioning

Unlike public market aggregators that mix mismatched mod ranks, treat unpriced missing set parts as zero cost, or poll continuously in the background, this workspace enforces strict variant isolation (mod rank, relic subtype, Ayatan stars), walks real multi-quantity sell depth for set parts, persists everything locally in SQLite (`data/market.db`), and fetches from warframe.market only on explicit user action.

## Operating Context

- **Session cadence:** Daily 5–20 minute trading check-ins while playing Warframe (`In-Game` status scope by default, with optional `Online + In-Game` and `All` views).
- **Host architecture:** Pure static HTML/CSS/JS frontend (`web/`) served by the local Rust Axum server (`wfm-web`) on `127.0.0.1:8080`, designed for zero-build-step reuse as a future Tauri desktop frontend (`frontendDist`).
- **API etiquette:** Polite client-side pacing via `WFM_RPS` (default `1.5 req/s`) and descriptive `User-Agent`, TTL-cached order snapshots, single-flight scan locking (`409 Conflict` when busy), and immediate halt on HTTP `429` rate limits.

## Capabilities and Constraints

- **Spread Flips:** Computes top-of-book spread, executable spread (stepping 1p ahead on both sides), ROI %, order depth, 48h volume/average price join, and single-seller outlier warnings (`>30%` gap to second ask), strictly grouped by `(url_name, rank, subtype, amber_stars, cyan_stars)` and filtered to PC/crossplay `per_trade <= 1` orders.
- **Prime Set Arbitrage:** Walks live sell order depth across every required part quantity (respecting `per_trade` multiples), excludes incomplete sets by default (never pricing missing parts at `0p`), and surfaces both list-ask profit and instant-dump-to-bid profit alongside an expandable per-part cost breakdown.
- **Watchlist & On-Demand Scanner:** Catalog search (`GET /api/items`), persistent curated watchlist (`watchlist_items`), pre-scan ETA calculation at `WFM_RPS`, configurable `Watchlist` / `Category` / `Selected Items` scans with `sets_only`, `include_set_parts`, `ttl_seconds`, and `force_refresh`, plus full `ScanReport` error and rate-limit reporting.
- **Inspector:** Non-blocking inline/side detail view showing live order book (`/api/orders/{url_name}`) and 90-day / 48-hour closed price & volume history (`/api/stats/{url_name}`).
- **Constraints:** No background polling loops, no automated trading/whispering, no Node/bundler build step in `web/`, and zero reliance on external CDN fonts or scripts so the app works reliably offline against cached SQLite data.

## Product Principles

1. **Precision over noise:** Never conflate mod ranks, relic refinements, or missing set parts into false-positive profits.
2. **Respect the API:** Every network batch is user-initiated, rate-limited, TTL-aware, and visibly bounded before execution.
3. **Co-located verification:** Keep ranking, per-part breakdown, live order book, and historical context one click apart without modal interruptions.
4. **Honest states:** Empty caches, partial recipe failures, and rate-limit halts explain clearly what happened and offer the exact recovery action.

## Accessibility & Inclusion

Full keyboard navigation across tabs, filters, table rows, expandable arbitrage breakdowns, and inspector controls with visible focus rings, `tabular-nums` alignment on all numeric columns, `>= 4.5:1` contrast on text/controls, and responsive usability on both desktop (`1280x800`) and mobile (`390x844`) viewports.
