# Architecture & Internals

`warframe-market-trends` is structured around a shared framework-agnostic Rust core (`wfm-core`) powering the local HTTP server (`wfm-web`), the Tauri v2 desktop wrapper (`wfm-desktop`), and the static GitHub Pages snapshot exporter.

## Workspace Layout

```text
Cargo.toml                     # Workspace (crates/core, crates/web, src-tauri)
PRODUCT.md                     # Product brief & trader audience definition
DESIGN.md                      # Impeccable Operate-mode design tokens & UI guidelines
install.sh                     # POSIX sh XDG user-space Linux installer, updater & uninstaller
.github/
  workflows/
    pages.yml                  # Static snapshot build & GitHub Pages deployment
    release.yml                # Linux x86_64 release build, strip, archive & GitHub Release publish
data/
  catalysts.toml               # Seeded recurring event & rotation history (Plague Star, Baro, etc.)
docs/
  FEATURES.md                  # Trade strategies & implemented P1–P3 capabilities
  ARCHITECTURE.md              # Workspace layout, desktop internals, static export & UI design
  API_AND_CONFIG.md            # API etiquette, env vars & REST/SSE endpoint reference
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

## Desktop App (`wfm-desktop` / `src-tauri`)

`src-tauri/` packages the exact same static `web/` frontend and an embedded loopback `wfm-web` API server into a standalone Tauri v2 desktop application:

- **Embedded Loopback Server & CORS:** Starts `wfm-web` on `127.0.0.1:<ephemeral-port>` before opening the webview and injects `window.__WFM_API_BASE__`. CORS is restricted to `tauri://localhost`, `http(s)://tauri.localhost`, and loopback `127.0.0.1` / `localhost` origins.
- **Linux System Dependencies:** Building or running `wfm-desktop` on Linux requires the Tauri WebKitGTK native libraries (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, etc.).
- **SQLite Storage Path:** `wfm-desktop` stores its SQLite database at `<os_app_data_dir>/market.db` (e.g., `~/.local/share/com.alasdiel.warframe-market-trends/market.db` on Linux). Set `WFM_DB_PATH=/path/to/market.db` to override this location (for example, to share an existing `data/market.db`).
- **Native Downloads Export:** Because Linux WebKitGTK blocks programmatic `blob:` `<a download>` clicks, `tauri.conf.json` enables `withGlobalTauri: true` and `web/app.js` invokes the `save_export_file` Tauri IPC command to save CSV/JSON exports directly into your OS Downloads directory (falling back to Documents or App Data) with path-traversal sanitization.

### Linux Packaged Release & XDG Install Paths

[`../.github/workflows/release.yml`](../.github/workflows/release.yml) builds and strips `wfm-desktop` on `ubuntu-latest` with Tauri's `custom-protocol` feature enabled (embedding `web/` into the standalone binary) and publishes `wfm-desktop-linux-x86_64.tar.gz` + `.sha256` to GitHub Releases on `v*` tags (using the same SHA-256 `git init --object-format=sha256` checkout pattern as `pages.yml`). `wfm-desktop --version` / `-V` and `--help` / `-h` exit before initializing GTK/Tauri/SQLite so headless checks and updates work without a display server.

[`../install.sh`](../install.sh) verifies the `.sha256` checksum and installs in XDG user-space (respecting `XDG_BIN_HOME` and `XDG_DATA_HOME`, no `sudo` required):

| Path | Purpose |
|---|---|
| `~/.local/bin/wfm-desktop` | Stripped `wfm-desktop` release binary |
| `~/.local/bin/wfm-desktop-uninstall` | Offline POSIX `sh` uninstaller (`--purge` supported) |
| `~/.local/share/applications/warframe-market-trends.desktop` | Desktop launcher (`Exec=<BIN_DIR>/wfm-desktop`) |
| `~/.local/share/icons/hicolor/128x128/apps/warframe-market-trends.png` | 128×128 application icon |
| `~/.local/share/com.alasdiel.warframe-market-trends/market.db` | User SQLite database (preserved on `--update` and plain `--uninstall`; removed only by `--uninstall --purge` or `wfm-desktop-uninstall --purge`) |

---

## UI Design (`impeccable` Integration)

The `web/` dashboard incorporates [**`impeccable`**](https://github.com/pbakaus/impeccable) by Paul Bakaus (`.agents/skills/impeccable/`), documented in [`../PRODUCT.md`](../PRODUCT.md) and [`../DESIGN.md`](../DESIGN.md) under its **`Operate`** precision-tool design criteria:

- Tabular numeric alignment (`tabular-nums`) for platinum spreads, ROI %, and order depth.
- Inline Inspector drawer for order-book & price-history inspection without modal dialogs, nested cards, or decorative clutter.
- Responsive desktop (`1280x800`) and mobile (`390x844`) layouts.

To run the static UI pattern check against `web/`:

```bash
npx --yes impeccable@4.13.16 detect web/
```

---

## Static Snapshot Exporter & GitHub Pages

A static snapshot build is deployed automatically to **[https://alasdiel.github.io/warframe-market-rates/](https://alasdiel.github.io/warframe-market-rates/)** via [`../.github/workflows/pages.yml`](../.github/workflows/pages.yml) (on pushes to `main`, every 6 hours, or via manual `workflow_dispatch`).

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

---

## Legacy Python CLI

`wfm_trends.py` remains compatible with the `stats` table in `data/market.db` for quick scripted batch fetching:

```bash
python3 wfm_trends.py batch items.example.txt
```
