# warframe-market-trends

A Rust workspace for collecting and visualizing price trends from the [warframe.market](https://warframe.market/) public API, structured so the core logic can power both a web dashboard today and a **Tauri** desktop app later.

## Workspace Layout

```text
Cargo.toml
crates/
  core/          # Shared library (wfm-core): API client, rate limiter, SQLite store, trend math
  web/           # Axum HTTP server (wfm-web) serving /api/* and the static dashboard
web/             # Plain HTML/CSS/JS dashboard (reusable directly as Tauri's frontendDist)
wfm_trends.py    # Optional zero-dependency Python CLI sharing the same data/market.db schema
```

## API Rules & Terms of Use

Per [warframe.market's developer docs](https://docs.warframe.market/), third-party read-only/analytics tools are allowed as long as they follow these guidelines:

- **Identify your client:** Always send a descriptive `User-Agent` (app name, version, and contact/repo URL). Do not spoof a web browser. Set `WFM_USER_AGENT` with your real contact or GitHub URL before running regularly or sharing.
- **Do not clone the site:** Tools should add value (analytics, trend tracking, alerts, overlays) rather than acting as a drop-in mirror of warframe.market.
- **Respect rate limits & cache:** Stay under **~3 req/s** globally (stricter, ~10–20 req/min, on heavier search endpoints). Cache static lists like items locally, avoid tight polling loops, and prefer WebSockets (`wss://ws.warframe.market/socket`) over polling for real-time updates.
- **No trade-bot abuse / account sharing:** Automated trading is closely monitored; any authenticated actions must match the real owner's in-game Warframe account.
- **Discretionary access control:** Warframe.market may throttle or block any client, token, or IP that causes excessive load or looks abusive. Third-party tools are not officially supported by site staff.

## Running the Web Dashboard

```bash
cargo run -p wfm-web
```

Then open [http://127.0.0.1:8080](http://127.0.0.1:8080).

1. Click **Refresh Catalog** once to cache the warframe.market item list in SQLite.
2. Search for an item (e.g., `nikana prime`, `blind rage`) and click it — stats are fetched once (at a polite `1.5` req/s default) and saved to `data/market.db`.
3. Switch between `90 Days` and `48 Hours`, or pick a mod rank when multiple ranks exist.

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `WFM_BIND` | `127.0.0.1:8080` | Bind address for the web server |
| `WFM_DB_PATH` | `data/market.db` | SQLite database path |
| `WFM_WEB_DIR` | `web` | Static frontend directory |
| `WFM_RPS` | `1.5` | Max API requests per second |
| `WFM_USER_AGENT` | `warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)` | Descriptive `User-Agent` header |

### REST Endpoints

- `GET /api/health`
- `GET /api/items?q=<query>&limit=25`
- `POST /api/items/refresh`
- `GET /api/watchlist`
- `POST /api/fetch/{url_name}`
- `GET /api/stats/{url_name}?source=closed&window=90days&order_type=closed&mod_rank=-1&refresh=false`

## Expanding to Tauri Later

Because `wfm-core` has no web framework dependency and `web/` is pure static assets:

1. Add a `src-tauri/` crate to `Cargo.toml`'s `[workspace.members]` depending on `wfm-core`.
2. Point `tauri.conf.json`'s `frontendDist` to `../web`.
3. Wrap `WfmClient`, `MarketStore`, and `summarize` as `#[tauri::command]` handlers instead of Axum routes.

## Legacy Python CLI

`wfm_trends.py` remains available for quick scripted batch fetching against the exact same `data/market.db` file:

```bash
python3 wfm_trends.py batch items.example.txt
```
