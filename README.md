# warframe-market-trends

A lightweight, zero-dependency Python CLI for collecting and inspecting price trends from the [warframe.market](https://warframe.market/) public API.

## API Notes

- Official docs: [docs.warframe.market](https://docs.warframe.market/)
- Historical statistics (`48hours` / `90days`) are pulled from the legacy v1 endpoint:
  `https://api.warframe.market/v1/items/{url_name}/statistics`
- Polite defaults are built in:
  - Rate limited to `1.5` requests/sec by default (well under the 3 req/s limit)
  - Descriptive `User-Agent` header (override with `--user-agent`)
  - Local item list caching in `data/items.json`
  - Incremental storage in SQLite (`data/market.db`) using `INSERT OR REPLACE`

## Usage

Requires Python 3.9+. No external packages needed.

### 1. Cache the item catalog

```bash
python3 wfm_trends.py items
```

Search the cached catalog:

```bash
python3 wfm_trends.py search "nikana prime"
```

### 2. Fetch statistics for one or more items

```bash
python3 wfm_trends.py fetch nikana_prime_set blind_rage
```

Or fetch a batch from a watchlist file (one `url_name` per line; see `items.example.txt`):

```bash
python3 wfm_trends.py batch items.example.txt
```

### 3. View trend summary

```bash
python3 wfm_trends.py summary nikana_prime_set
python3 wfm_trends.py summary blind_rage --mod-rank 10
python3 wfm_trends.py summary nikana_prime_set --window 48hours
```

### 4. Export to CSV

```bash
python3 wfm_trends.py export nikana_prime_set --output data/nikana_prime_set.csv
```

## Storage Schema

Data is stored locally in `data/market.db`:

- `stats`: `(url_name, source, window, datetime, order_type, mod_rank, volume, min_price, max_price, avg_price, wa_price, median, moving_avg)`
  - `source`: `closed` or `live`
  - `window`: `48hours` or `90days`
  - `mod_rank`: integer rank for mods/arcanes, or `-1` when not applicable
  - `order_type`: `closed`, `buy`, or `sell`

## Tips for Trend Analysis

- Schedule `python3 wfm_trends.py batch my_items.txt` once a day (e.g., via `cron` or a systemd timer) to build history beyond the API's built-in 90-day window.
- Keep mod ranks separated (`--mod-rank`) so rank 0 and max-rank sales don't skew averages.
