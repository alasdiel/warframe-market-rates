# warframe-market-trends

A personal daily-use Rust workspace for **identifying the most profitable platinum trades** on [warframe.market](https://warframe.market/), built around a shared core engine (`wfm-core`) powering a **Tauri v2** desktop app (`wfm-desktop`), a local web dashboard (`wfm-web`), and a static GitHub Pages snapshot exporter.

## Highlights

- **Buy/Sell Spread Flipping** — Variant-isolated order books `(rank, subtype, amber_stars, cyan_stars)` with executable spread, multi-unit slippage (`?qty=`), liquidity score, and outlier bait warnings.
- **Prime Set vs. Parts Arbitrage** — Recipe-aware (`quantityInSet`) assembly cost vs. set Ask/Bid profit using live order depth.
- **On-Demand Watchlist & Preset Scanning** — Explicit user-triggered scans with SQLite TTL caching and **zero background polling**.
- **Valuations & Rank-Upgrade Simulator** — Mod `R0 → Max` Endo/Credit profitability, Ducat/Plat, Ayatan Endo/Plat, and Void Relic refinement spreads, plus a realized trade log and CSV/JSON exports.
- **Opt-In Live Stream (WS v2)** — Passive `wss://ws.warframe.market/socket` order listener (off by default) bridged to the UI over SSE.
- **Macro-Trend Catalysts & Multi-Year Rollups** — Time-since-last recurrence clocks (Plague Star, Baro, Prime Resurgence, mainline updates) and `365days`/`all` local stats windows.

## Install Desktop App (Linux)

GitHub Releases provides prebuilt, stripped Linux `x86_64` binaries with SHA-256 verification — no `sudo`, local Rust toolchain, or Cargo `target/` build artifacts are needed.

```bash
# Install or update to the latest release (user-space ~/.local/bin + desktop entry)
curl -fsSL https://raw.githubusercontent.com/alasdiel/warframe-market-rates/main/install.sh | sh

# Pin a specific release version
curl -fsSL https://raw.githubusercontent.com/alasdiel/warframe-market-rates/main/install.sh | sh -s -- --version v0.1.0

# Explicit update (skips download if already up to date; preserves market.db)
curl -fsSL https://raw.githubusercontent.com/alasdiel/warframe-market-rates/main/install.sh | sh -s -- --update
```

Uninstall:

```bash
# Remove binary, desktop entry, and icon while preserving market.db
wfm-desktop-uninstall
# Or via installer: install.sh --uninstall

# Remove everything, including ~/.local/share/com.alasdiel.warframe-market-trends/market.db
wfm-desktop-uninstall --purge
# Or via installer: install.sh --uninstall --purge
```

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for XDG install paths and desktop app internals.

## Quick Start

Run `cargo` commands from the repository root (`/home/alasdiel/Workspaces/warframe-market-trends`):

```bash
# Run the Tauri v2 desktop app (requires tauri-cli & Linux WebKitGTK libs)
cargo tauri dev
# Or run/build directly with Cargo
cargo run -p wfm-desktop

# Or start the local web dashboard at http://127.0.0.1:8080
cargo run -p wfm-web

# Run unit & integration tests
cargo test
```

On first launch:

1. Click **Refresh Catalog** once to cache the v2 item catalog in SQLite (`<app_data_dir>/market.db` for `wfm-desktop`, `data/market.db` for `wfm-web`).
2. Pin items/Prime sets to your watchlist or pick a filtered scan (e.g., Prime Sets), then run an on-demand scan.
3. Inspect ranked **Spread Flips**, **Prime Set Arbitrage**, **Valuations**, **Trade Log**, and **Watchlist & Scanner** views.

## API Etiquette

- Polite rate limiting (`WFM_RPS=1.5` default) with descriptive `User-Agent` header.
- Per-action client-side cooldowns (`WFM_COOLDOWN_*`) returning local HTTP `429` + extended backoff (`>= 30s`) on upstream `429`.
- Strictly on-demand REST fetches (zero background polling); WebSocket stream is opt-in and off by default.

See [`docs/API_AND_CONFIG.md`](docs/API_AND_CONFIG.md) for full rate-limit rules, environment variables, and endpoints.

## Documentation

| Document | Contents |
|---|---|
| [`docs/FEATURES.md`](docs/FEATURES.md) | Core trade strategies and implemented P1–P3 features |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Workspace layout, `wfm-desktop` internals, static snapshot export, `impeccable` UI, and Python CLI |
| [`docs/API_AND_CONFIG.md`](docs/API_AND_CONFIG.md) | `warframe.market` API etiquette, `WFM_*` env vars, and REST/SSE endpoint reference |
| [`docs/NICE_TO_HAVES.md`](docs/NICE_TO_HAVES.md) | Prioritized P1 / P2 / P3 roadmap specifications |
| [`PRODUCT.md`](PRODUCT.md) · [`DESIGN.md`](DESIGN.md) | Product brief and `Operate`-mode UI design guidelines |
