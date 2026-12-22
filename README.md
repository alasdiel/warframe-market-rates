# warframe-market-trends

A personal daily-use Rust workspace for **identifying the most profitable platinum trades** on [warframe.market](https://warframe.market/), built around a shared core engine (`wfm-core`) powering a local web dashboard (`wfm-web`), a **Tauri v2** desktop app (`wfm-desktop`), and a static GitHub Pages snapshot exporter.

## Primary Purpose & Trade Strategies

1. **Buy/Sell Spread Flipping**
   - Compares top-of-book Buy bids against Sell asks across cached live order books, reporting raw spread, executable spread (`(best_sell - 1) - (best_buy + 1)`), multi-unit slippage-adjusted depth (`?qty=`), ROI %, order-book depth, 48h volume, 90-day trend divergence, liquidity score, and single-seller bait (`outlier_warning`).
   - Strictly partitions orders by full variant key `(rank, subtype, amber_stars, cyan_stars)` so mismatched mod ranks (e.g., Rank 0 vs. Rank 10), Void Relic refinements, or Ayatan star counts never create false-positive spreads.
2. **Prime Set vs. Parts Arbitrage**
   - Resolves Prime set recipes (`quantityInSet` aware, e.g., 2x Blades) and walks live Sell order depth (`fill_sell_cost`, respecting `per_trade` minimums) to compute the exact platinum cost of assembling a set from parts vs. selling the complete set on Ask (`profit_plat`, `roi_pct`) or dumping immediately into the highest Buy bid (`instant_profit_plat`, `instant_roi_pct`).
3. **On-Demand Watchlist & Filtered Scanning**
   - Explicit user-triggered scans for your curated watchlist, saved scan presets, specific item slugs, or filtered catalog subsets (e.g., `tag=prime` with `sets_only=true`), automatically expanding set recipes and honoring SQLite TTL caching (`ttl_seconds=300` by default) with **zero background polling**.

> **Roadmap:** See [**`docs/NICE_TO_HAVES.md`**](docs/NICE_TO_HAVES.md) for the full design and acceptance criteria of the implemented **P1–P3** feature tiers.

---

## Implemented P1–P3 Features

- **P1 — Execution Math, Workflow & Exports:**
  - **Multi-Unit Depth & Mod-Rank Upgrade Simulator:** Bid-side liquidation (`fill_buy_revenue`), multi-quantity spread depth (`?qty=1..50`), and `rank = 0` → `max_rank` mod upgrade profitability (`plat_per_1k_endo`, Endo + Credit cost by rarity) via `GET /api/trades/rank-upgrades`.
  - **Saved Scan Presets & Realized Trade Log:** Named `ScanRequest` presets (`/api/presets`) and a local buy-in/sell-out portfolio ledger (`/api/portfolio/trades`) tracking realized platinum profit, average ROI, and win rate in SQLite.
  - **Portable Exports & Read-Only Whisper Formatter:** CSV/JSON trade opportunity exports (`/api/export/trades`), JSON watchlist export/import (`/api/watchlist/export`, `/api/watchlist/import`), and one-click `/w <ingameName> ...` clipboard formatting in the Inspector and Arbitrage views (native OS Downloads save in `wfm-desktop`).
- **P2 — Valuations, Trend Divergence & Opt-In Live Stream:**
  - **Ducat, Endo & Relic Valuations:** `GET /api/analytics/ducats` (ducats per platinum across Prime parts), `GET /api/analytics/endo` (Ayatan sculpture Endo yield per platinum by star socket variant), and `GET /api/analytics/relics` (Intact vs. Radiant refinement spreads).
  - **90-Day Trend Divergence:** Joins cached `90days` and `48hours` averages (`avg_price_90d`, `price_vs_90d_pct`) onto spread opportunities and the Inspector header.
  - **Opt-In Passive WebSocket Live-Book Listener:** Off by default (`StreamState::Stopped`). When explicitly toggled on via `POST /api/stream/start`, connects to `wss://ws.warframe.market/socket` (`Sec-WebSocket-Protocol: wfm`, v2 `@wfm|cmd/subscribe/newOrders` / `@wfm|event/subscriptions/*`), filters incoming deltas to subscribed slugs, persists updates to `live_orders` without disturbing REST TTLs, and pushes live updates over SSE (`GET /api/stream/events`).
- **P3 — Macro-Trend Catalysts & Multi-Year Local Rollups:**
  - **Recurring Event & Rotation Overdue Risk Engine:** Tracks historical occurrences in `data/catalysts.toml` and SQLite (`catalyst_occurrences`) to compute `days_since_last`, `[min, median, max]` intervals, and `cycle_maturity` (`PostEventTrough` / `MidCycle` / `Approaching` / `Overdue`) with inline hold-risk badges and Inspector chart event markers. Optional `POST /api/catalysts/refresh` syncs off-WFM worldstate and Steam news feeds under a 6-hour TTL cache (zero `warframe.market` API budget).
  - **Multi-Year Local Price Rollup:** Preserves historical `stats` rows beyond WFM's 90-day ceiling, supports `365days` and `all` query windows in `/api/stats/{url_name}`, and accepts offline CSV/JSON backfills via `POST /api/stats/{url_name}/import` or `wfm-web --import-history`.

---

## Workspace Layout

```text
Cargo.toml                     # Workspace (crates/core, crates/web, src-tauri)
PRODUCT.md                     # Product brief & trader audience definition
DESIGN.md                      # Impeccable Operate-mode design tokens & UI guidelines
data/
  catalysts.toml               # Seeded recurring event & rotation history (Plague Star, Baro, etc.)
docs/
  NICE_TO_HAVES.md             # Prioritized P1 / P2 / P3 feature specifications
crates/
  core/                        # Shared library (wfm-core; zero axum/tower-http/tauri deps):
    src/catalysts.rs           #   Recurring event clocks, worldstate/Steam sync & risk hints
    src/client.rs              #   v2/v1 API client + strict WFM_RPS rate limiter
    src/cooldown.rs            #   Per-action request cooldowns & HTTP 429 penalty tracking
    src/export_csv.rs          #   RFC-4180 CSV exporters for spread & arbitrage opportunities
    src/models.rs              #   Catalog, orders, trade, portfolio, analytics & catalyst DTOs
    src/scanner.rs             #   On-demand set expansion & TTL-cached scan runner
    src/store.rs               #   SQLite persistence & idempotent migrations (WAL mode)
    src/trades.rs              #   Spread, arbitrage, rank-upgrade & Ducat/Endo/Relic engines
    src/trends.rs              #   Historical price/volume window summaries
    src/ws.rs                  #   Opt-in WebSocket v2 live order stream manager
  web/                         # Axum HTTP server (wfm-web) serving /api/* & static web/:
    src/export.rs              #   Static snapshot bundle generator for GitHub Pages
    src/lib.rs                 #   CORS-restricted API router, cooldown guards & SSE stream
    src/main.rs                #   CLI entrypoint (--export-static, --import-history, server)
src-tauri/                     # Tauri v2 desktop wrapper (wfm-desktop):
  tauri.conf.json              #   Points frontendDist to ../web with withGlobalTauri enabled
  src/lib.rs                   #   Embedded loopback wfm-web server & save_export_file IPC command
web/                           # Pure static HTML/CSS/JS dashboard (Tauri frontendDist ready)
.agents/skills/impeccable/     # Vendored pbakaus/impeccable UI design skill & detector
wfm_trends.py                  # Optional zero-dependency Python CLI sharing data/market.db
```

---

## API Usage, Rate Limits & Terms of Use

Per [warframe.market's developer docs](https://docs.warframe.market/), third-party read-only analytics tools must be polite and add analytical value rather than cloning the site or automating trades:

- **v2 + v1 Endpoint Usage:**
  - **Catalog:** `GET https://api.warframe.market/v2/items` (`/v1/items` is deprecated and returns `HTTP 403`).
  - **Set Recipes:** `GET https://api.warframe.market/v2/item/{slug}/set`
  - **Live Orders:** `GET https://api.warframe.market/v2/orders/item/{slug}` (full book so variants are never mixed).
  - **Historical Statistics:** `GET https://api.warframe.market/v1/items/{url_name}/statistics` (48-hour & 90-day closed/live series).
  - **Live WebSocket Stream (Opt-In):** `wss://ws.warframe.market/socket` with `Sec-WebSocket-Protocol: wfm` and v2 `@wfm|cmd/subscribe/newOrders` / `@wfm|event/subscriptions/*` routes.
- **Polite Rate Limit (`WFM_RPS=1.5`):** Every outgoing request passes through a paced turnstile enforcing `>= 1.0 / rps` seconds between calls (default `1.5` req/s, well under warframe.market's ~3 req/s ceiling).
- **Per-Action Cooldowns (`WFM_COOLDOWN_*`):** Interactive refresh/scan endpoints enforce short client-side cooldowns (returning `429 Too Many Requests` with `Retry-After` locally) and apply an extended penalty (`>= 30s`) if upstream returns `HTTP 429`.
- **Descriptive `User-Agent`:** Always identify your client via `WFM_USER_AGENT` (do not spoof a browser).
- **On-Demand Only & Fast-Abort:** No background polling loops exist. Scans run strictly on explicit user request, use SQLite TTL caching (`data/market.db`), reject overlapping scans with `409 Conflict`, and immediately halt remaining fetches if warframe.market returns `HTTP 429`.

---

## Building & Running (Web Server)

Run `cargo` commands from the repository root (`/home/alasdiel/Workspaces/warframe-market-trends`), which builds into the standard local `./target/` directory (ignored in `.gitignore`):

```bash
# Run unit & integration tests
cargo test

# Build workspace binaries
cargo build

# Start the web dashboard server
cargo run -p wfm-web
```

Then open [http://127.0.0.1:8080](http://127.0.0.1:8080):

1. Click **Refresh Catalog** once to cache the v2 item catalog in `data/market.db`.
2. Pin items/Prime sets to your watchlist or choose a filtered scan (e.g., Prime Sets), then run an on-demand scan (with live ETA calculated at `WFM_RPS`).
3. Inspect ranked **Spread Flips**, **Prime Set Arbitrage**, **Valuations**, **Trade Log**, and **Watchlist & Scanner** views; click any row to inspect the live variant-isolated order book, 90d/48h/365d/all-time trend chart, copyable whisper template, and catalyst recurrence status.

---

## Desktop App (`wfm-desktop`)

`src-tauri/` packages the exact same static `web/` frontend and an embedded loopback `wfm-web` API server (`127.0.0.1:<ephemeral-port>`, CORS restricted to `tauri://localhost`, `http(s)://tauri.localhost`, and loopback `127.0.0.1` / `localhost` origins) into a standalone Tauri v2 desktop application:

```bash
# Run in Tauri development mode (requires tauri-cli)
cargo tauri dev

# Or run/build directly with Cargo
cargo run -p wfm-desktop
cargo build -p wfm-desktop
```

- **Linux System Dependencies:** Building or running `wfm-desktop` on Linux requires the Tauri WebKitGTK native libraries (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, etc.).
- **SQLite Storage Path:** `wfm-desktop` stores its SQLite database at `<os_app_data_dir>/market.db` (e.g., `~/.local/share/com.alasdiel.warframe-market-trends/market.db` on Linux). Set `WFM_DB_PATH=/path/to/market.db` to override this location (for example, to share an existing `data/market.db`).
- **Native Downloads Export:** Because Linux WebKitGTK blocks programmatic `blob:` `<a download>` clicks, `tauri.conf.json` enables `withGlobalTauri: true` and `web/app.js` invokes the `save_export_file` Tauri IPC command to save CSV/JSON exports directly into your OS Downloads directory (falling back to Documents or App Data) with path-traversal sanitization.

---

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `WFM_BIND` | `127.0.0.1:8080` | Bind address for `wfm-web` |
| `WFM_DB_PATH` | `data/market.db` (`wfm-web`) / `<app_data_dir>/market.db` (`wfm-desktop`) | SQLite database path (WAL mode) |
| `WFM_WEB_DIR` | `web` | Static frontend directory for `wfm-web` |
| `WFM_RPS` | `1.5` | Max API requests per second |
| `WFM_USER_AGENT` | `warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)` | Descriptive `User-Agent` header |
| `WFM_WS_URL` | `wss://ws.warframe.market/socket` | WebSocket v2 endpoint for opt-in live stream |
| `WFM_COOLDOWN_SCAN_SECS` | `5` | Minimum cooldown between `POST /api/scan` API runs |
| `WFM_COOLDOWN_CATALOG_SECS` | `30` | Minimum cooldown between `POST /api/items/refresh` calls |
| `WFM_COOLDOWN_ORDERS_SECS` | `10` | Per-item cooldown for `GET /api/orders/{url_name}?refresh=true` |
| `WFM_COOLDOWN_STATS_SECS` | `10` | Per-item cooldown for `POST /api/fetch/{url_name}` / `?refresh=true` |
| `WFM_COOLDOWN_CATALYSTS_SECS` | `60` | Cooldown for `POST /api/catalysts/refresh` external feed sync |
| `WFM_COOLDOWN_STREAM_SECS` | `3` | Cooldown between `POST /api/stream/start` toggles |
| `WFM_SKIP_FETCH` | `false` | When `1`/`true`, `--export-static` skips live API fetches |
| `WFM_EXPORT_MAX_TARGETS` | `50` | Max watchlist targets scanned during `--export-static` (`1..=100`) |

### REST Endpoints

**Trade Finder, Rank Upgrades & Exports:**
- `GET /api/trades/spreads?status=ingame&min_profit=1&min_roi=0&min_orders=1&tag=&q=&watchlist_only=false&sort=profit&limit=50&qty=1`
- `GET /api/trades/arbitrage?status=ingame&min_profit=1&min_roi=0&include_incomplete=false&q=&watchlist_only=false&sort=profit&limit=50`
- `GET /api/trades/rank-upgrades?status=ingame&min_profit=1&endo_plat_per_1k=0&rarity=&q=&watchlist_only=false&limit=50`
- `GET /api/export/trades?kind=spreads&format=csv&status=ingame&min_profit=1&min_roi=0&min_orders=1&limit=50&qty=1` (`kind`: `spreads` | `arbitrage`; `format`: `csv` | `json`)
- `GET /api/orders/{url_name}?status=ingame&refresh=false`

**Watchlist, Scan Presets & Scanner:**
- `GET /api/watchlist`
- `GET /api/watchlist/items`
- `POST /api/watchlist/items` (`{ "url_name": "...", "category"?: "..." }`)
- `DELETE /api/watchlist/items/{url_name}`
- `GET /api/watchlist/export`
- `POST /api/watchlist/import`
- `GET /api/presets`
- `POST /api/presets` (`{ "name": "...", "request": ScanRequest }`)
- `DELETE /api/presets/{id}`
- `POST /api/scan` (`ScanRequest` JSON → `ScanReport`; returns `409 Conflict` if a scan is already running)

**Portfolio Trade Log & P2 Valuations:**
- `GET /api/portfolio/trades`
- `POST /api/portfolio/trades`
- `DELETE /api/portfolio/trades/{id}`
- `GET /api/analytics/ducats?status=ingame&min_profit=0&q=&limit=50`
- `GET /api/analytics/endo?status=ingame&min_profit=0&q=&limit=50`
- `GET /api/analytics/relics?status=ingame&min_profit=0&q=&limit=50`

**Opt-In Live WebSocket Stream & SSE:**
- `GET /api/stream/status`
- `POST /api/stream/start` (optional `{ "url_names": [...] }`; defaults to watchlist slugs)
- `POST /api/stream/stop`
- `GET /api/stream/events` (Server-Sent Events emitting `status` and `order_delta` events)

**Catalysts, Catalog, Health & Historical Stats:**
- `GET /api/catalysts`
- `POST /api/catalysts`
- `DELETE /api/catalysts/{id}`
- `POST /api/catalysts/refresh` (optional `?force=true` or `{ "force": true }`)
- `GET /api/catalysts/overdue?min_maturity=0.8`
- `GET /api/health`
- `GET /api/items?q=<query>&limit=25&tag=<tag>&sets_only=<bool>`
- `POST /api/items/refresh`
- `POST /api/fetch/{url_name}`
- `GET /api/stats/{url_name}?source=closed&window=90days&order_type=closed&mod_rank=-1&refresh=false` (`window`: `48hours`, `90days`, `365days`, `all`)
- `POST /api/stats/{url_name}/import` (CSV or JSON historical price/volume backfill; optional `?format=csv|json`)

---

## UI Design (`impeccable` Integration)

The `web/` dashboard incorporates [**`impeccable`**](https://github.com/pbakaus/impeccable) by Paul Bakaus (`.agents/skills/impeccable/`), documented in `PRODUCT.md` and `DESIGN.md` under its **`Operate`** precision-tool design criteria:

- Tabular numeric alignment (`tabular-nums`) for platinum spreads, ROI %, and order depth.
- Inline Inspector drawer for order-book & price-history inspection without modal dialogs, nested cards, or decorative clutter.
- Responsive desktop (`1280x800`) and mobile (`390x844`) layouts.

To run the static UI pattern check against `web/`:

```bash
npx --yes impeccable@4.13.16 detect web/
```

---

## GitHub Pages Deployment

A static snapshot build is deployed automatically to **[https://alasdiel.github.io/warframe-market-rates/](https://alasdiel.github.io/warframe-market-rates/)** via [`.github/workflows/pages.yml`](.github/workflows/pages.yml) (on pushes to `main`, every 6 hours, or via manual `workflow_dispatch`).

Because GitHub Pages serves static files only and `api.warframe.market` restricts browser CORS / custom `User-Agent` headers, the workflow runs `wfm-web` in static exporter mode to politely fetch a snapshot at `1.5` req/s and emit precomputed JSON bundles alongside `web/`:

```bash
# Export a static bundle locally from your existing data/market.db (no API calls)
cargo run -p wfm-web -- --export-static dist --skip-fetch

# Export with a fresh polite scan (1.5 req/s)
cargo run -p wfm-web -- --export-static dist

# Import offline CSV/JSON historical stats into data/market.db
cargo run -p wfm-web -- --import-history path/to/history.csv --url-name blind_rage
```

When opened without a live `/api/health` endpoint, `web/app.js` automatically falls back to **Static Snapshot Mode** using `./snapshot/*.json` (with browser `localStorage` pinning). Running `cargo run -p wfm-web` locally or `wfm-desktop` keeps full live scanning enabled.

## Legacy Python CLI

`wfm_trends.py` remains compatible with the `stats` table in `data/market.db` for quick scripted batch fetching:

```bash
python3 wfm_trends.py batch items.example.txt
```
