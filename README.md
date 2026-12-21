# warframe-market-trends

A personal daily-use Rust workspace for **identifying the most profitable platinum trades** on [warframe.market](https://warframe.market/), built so the core engine can power both a local web dashboard today and a **Tauri** desktop app later.

## Primary Purpose & Trade Strategies

1. **Buy/Sell Spread Flipping**
   - Compares top-of-book Buy bids against Sell asks across cached live order books, reporting raw spread, executable spread (`(best_sell - 1) - (best_buy + 1)`), ROI %, order-book depth, 48h volume, liquidity score, and single-seller bait (`outlier_warning`).
   - Strictly partitions orders by full variant key `(rank, subtype, amber_stars, cyan_stars)` so mismatched mod ranks (e.g., Rank 0 vs. Rank 10), Void Relic refinements, or Ayatan star counts never create false-positive spreads.
2. **Prime Set vs. Parts Arbitrage**
   - Resolves Prime set recipes (`quantityInSet` aware, e.g., 2x Blades) and walks live Sell order depth (`fill_sell_cost`, respecting `per_trade` minimums) to compute the exact platinum cost of assembling a set from parts vs. selling the complete set on Ask (`profit_plat`, `roi_pct`) or dumping immediately into the highest Buy bid (`instant_profit_plat`, `instant_roi_pct`).
3. **On-Demand Watchlist & Filtered Scanning**
   - Explicit user-triggered scans for your curated watchlist, specific item slugs, or filtered catalog subsets (e.g., `tag=prime` with `sets_only=true`), automatically expanding set recipes and honoring SQLite TTL caching (`ttl_seconds=300` by default) with **zero background polling**.

> **Roadmap:** Looking for planned enhancements? See the prioritized follow-up plan in [**`docs/NICE_TO_HAVES.md`**](docs/NICE_TO_HAVES.md).

---

## Workspace Layout

```text
Cargo.toml                     # Workspace (crates/core, crates/web; src-tauri reserved)
.cargo/config.toml             # Directs build artifacts to /games/@games/dev-cache/.../target
PRODUCT.md                     # Product brief & trader audience definition
DESIGN.md                      # Impeccable Operate-mode design tokens & UI guidelines
docs/
  NICE_TO_HAVES.md             # Prioritized P1 / P2 / P3 nice-to-haves roadmap
crates/
  core/                        # Shared library (wfm-core):
    src/client.rs              #   v2/v1 API client + strict WFM_RPS rate limiter
    src/models.rs              #   Catalog, orders, trade, watchlist & scan DTOs
    src/store.rs               #   SQLite persistence & idempotent migrations (WAL mode)
    src/trades.rs              #   Spread flipping & Prime set arbitrage engines
    src/scanner.rs             #   On-demand set expansion & TTL-cached scan runner
  web/                         # Axum HTTP server (wfm-web) serving /api/* & static web/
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
- **Polite Rate Limit (`WFM_RPS=1.5`):** Every outgoing request passes through a paced turnstile enforcing `>= 1.0 / rps` seconds between calls (default `1.5` req/s, well under warframe.market's ~3 req/s ceiling).
- **Descriptive `User-Agent`:** Always identify your client via `WFM_USER_AGENT` (do not spoof a browser).
- **On-Demand Only & Fast-Abort:** No background polling loops exist. Scans run strictly on explicit user request, use SQLite TTL caching (`data/market.db`), reject overlapping scans with `409 Conflict`, and immediately halt remaining fetches if warframe.market returns `HTTP 429`.

---

## Building & Running

Always run `cargo` commands from the repository root (`/home/alasdiel/Workspaces/warframe-market-trends`) so `.cargo/config.toml` routes build artifacts to `/games/@games/dev-cache/warframe-market-trends/target` without creating a local `target/` folder:

```bash
# Run unit & integration tests
cargo test

# Build workspace binaries (verify no local target/ is created)
cargo build

# Start the web dashboard server
cargo run -p wfm-web
```

Then open [http://127.0.0.1:8080](http://127.0.0.1:8080):

1. Click **Refresh Catalog** once to cache the v2 item catalog in `data/market.db`.
2. Pin items/Prime sets to your watchlist or choose a filtered scan (e.g., Prime Sets), then run an on-demand scan (with live ETA calculated at `WFM_RPS`).
3. Inspect ranked **Spread Flips** and **Prime Set Arbitrage** opportunities, click any row to inspect the live variant-isolated order book and 90d/48h trend chart, and review per-part arbitrage breakdowns.

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `WFM_BIND` | `127.0.0.1:8080` | Bind address for `wfm-web` |
| `WFM_DB_PATH` | `data/market.db` | SQLite database path (WAL mode) |
| `WFM_WEB_DIR` | `web` | Static frontend directory |
| `WFM_RPS` | `1.5` | Max API requests per second |
| `WFM_USER_AGENT` | `warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)` | Descriptive `User-Agent` header |

### REST Endpoints

**Trade Finder, Watchlist & Scanner:**
- `GET /api/trades/spreads?status=ingame&min_profit=1&min_roi=0&min_orders=1&tag=&q=&watchlist_only=false&sort=profit&limit=50`
- `GET /api/trades/arbitrage?status=ingame&min_profit=1&min_roi=0&include_incomplete=false&q=&watchlist_only=false&sort=profit&limit=50`
- `GET /api/orders/{url_name}?status=ingame&refresh=false`
- `GET /api/watchlist/items`
- `POST /api/watchlist/items` (`{ "url_name": "...", "category"?: "..." }`)
- `DELETE /api/watchlist/items/{url_name}`
- `POST /api/scan` (`ScanRequest` JSON -> `ScanReport`; returns `409 Conflict` if a scan is already running)

**Catalog, Health & Historical Stats:**
- `GET /api/health`
- `GET /api/items?q=<query>&limit=25&tag=<tag>&sets_only=<bool>`
- `POST /api/items/refresh`
- `GET /api/watchlist`
- `POST /api/fetch/{url_name}`
- `GET /api/stats/{url_name}?source=closed&window=90days&order_type=closed&mod_rank=-1&refresh=false`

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
```

When opened without a live `/api/health` endpoint, `web/app.js` automatically falls back to **Static Snapshot Mode** using `./snapshot/*.json` (with browser `localStorage` pinning). Running `cargo run -p wfm-web` locally keeps full live scanning enabled.

## Expanding to Tauri Later

Because `wfm-core` has zero web-framework (`axum`/`tower-http`) dependencies and `web/` consists purely of static HTML/CSS/JS assets:

1. Add a `src-tauri/` crate to `Cargo.toml`'s `[workspace.members]` depending on `wfm-core`.
2. Point `tauri.conf.json`'s `frontendDist` to `../web`.
3. Expose `WfmClient`, `MarketStore`, `scanner`, and `trades` functions as `#[tauri::command]` handlers (ensuring `std::sync::MutexGuard<Connection>` is never held across `.await`).

See [`docs/NICE_TO_HAVES.md`](docs/NICE_TO_HAVES.md) for the prioritized `P1`–`P3` roadmap covering trading analytics, workflow helpers, and low-priority annual event/patch seasonality tracking.

## Legacy Python CLI

`wfm_trends.py` remains compatible with the `stats` table in `data/market.db` for quick scripted batch fetching:

```bash
python3 wfm_trends.py batch items.example.txt
```
