# API Etiquette, Configuration & REST Reference

## `warframe.market` API Usage, Rate Limits & Terms of Use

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

## Environment Variables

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

---

## REST & SSE Endpoints

### Trade Finder, Rank Upgrades & Exports
- `GET /api/trades/spreads?status=ingame&min_profit=1&min_roi=0&min_orders=1&tag=&q=&watchlist_only=false&sort=profit&limit=50&qty=1`
- `GET /api/trades/arbitrage?status=ingame&min_profit=1&min_roi=0&include_incomplete=false&q=&watchlist_only=false&sort=profit&limit=50`
- `GET /api/trades/rank-upgrades?status=ingame&min_profit=1&endo_plat_per_1k=0&rarity=&q=&watchlist_only=false&limit=50`
- `GET /api/export/trades?kind=spreads&format=csv&status=ingame&min_profit=1&min_roi=0&min_orders=1&limit=50&qty=1` (`kind`: `spreads` | `arbitrage`; `format`: `csv` | `json`)
- `GET /api/orders/{url_name}?status=ingame&refresh=false`

### Watchlist, Scan Presets & Scanner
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

### Portfolio Trade Log & P2 Valuations
- `GET /api/portfolio/trades`
- `POST /api/portfolio/trades`
- `DELETE /api/portfolio/trades/{id}`
- `GET /api/analytics/ducats?status=ingame&min_profit=0&q=&limit=50`
- `GET /api/analytics/endo?status=ingame&min_profit=0&q=&limit=50`
- `GET /api/analytics/relics?status=ingame&min_profit=0&q=&limit=50`

### Opt-In Live WebSocket Stream & SSE
- `GET /api/stream/status`
- `POST /api/stream/start` (optional `{ "url_names": [...] }`; defaults to watchlist slugs)
- `POST /api/stream/stop`
- `GET /api/stream/events` (Server-Sent Events emitting `status` and `order_delta` events)

### Catalysts, Catalog, Health & Historical Stats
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
