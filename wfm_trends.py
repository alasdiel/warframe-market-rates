#!/usr/bin/env python3
"""Collect and inspect market price trends from the warframe.market public API."""

from __future__ import annotations

import argparse
import csv
import json
import sqlite3
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

API_BASE_V1 = "https://api.warframe.market/v1"
DEFAULT_DATA_DIR = Path("data")
DEFAULT_DB_PATH = DEFAULT_DATA_DIR / "market.db"
DEFAULT_ITEMS_CACHE = DEFAULT_DATA_DIR / "items.json"
DEFAULT_USER_AGENT = "warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)"
DEFAULT_RPS = 1.5


class RateLimitedClient:
    """Minimal HTTP client with fixed pacing and polite headers."""

    def __init__(self, rps: float = DEFAULT_RPS, user_agent: str = DEFAULT_USER_AGENT) -> None:
        if rps <= 0:
            raise ValueError("rps must be positive")
        self.min_interval = 1.0 / rps
        self.user_agent = user_agent
        self._last_request_at = 0.0

    def get_json(self, url: str) -> dict[str, Any]:
        elapsed = time.monotonic() - self._last_request_at
        if elapsed < self.min_interval:
            time.sleep(self.min_interval - elapsed)

        req = urllib.request.Request(
            url,
            headers={
                "User-Agent": self.user_agent,
                "Accept": "application/json",
                "Language": "en",
                "Platform": "pc",
            },
        )
        self._last_request_at = time.monotonic()
        try:
            with urllib.request.urlopen(req, timeout=20) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            raise RuntimeError(f"HTTP {exc.code} for {url}: {exc.reason}") from exc
        except urllib.error.URLError as exc:
            raise RuntimeError(f"Network error for {url}: {exc.reason}") from exc


def connect_db(db_path: Path) -> sqlite3.Connection:
    db_path.parent.mkdir(parents=True, exist_ok=True)
    conn = sqlite3.connect(db_path)
    conn.row_factory = sqlite3.Row
    conn.execute(
        """
        CREATE TABLE IF NOT EXISTS stats (
            url_name    TEXT    NOT NULL,
            source      TEXT    NOT NULL,
            window      TEXT    NOT NULL,
            datetime    TEXT    NOT NULL,
            order_type  TEXT    NOT NULL,
            mod_rank    INTEGER NOT NULL DEFAULT -1,
            volume      INTEGER,
            min_price   REAL,
            max_price   REAL,
            open_price  REAL,
            closed_price REAL,
            avg_price   REAL,
            wa_price    REAL,
            median      REAL,
            moving_avg  REAL,
            PRIMARY KEY (url_name, source, window, datetime, order_type, mod_rank)
        )
        """
    )
    conn.commit()
    return conn


def store_statistics(conn: sqlite3.Connection, url_name: str, payload: dict[str, Any]) -> int:
    rows: list[tuple[Any, ...]] = []
    for source_key, source_name in (
        ("statistics_closed", "closed"),
        ("statistics_live", "live"),
    ):
        windows = payload.get(source_key) or {}
        for window_name, entries in windows.items():
            for entry in entries:
                order_type = entry.get("order_type") or "closed"
                mod_rank = entry.get("mod_rank")
                rows.append(
                    (
                        url_name,
                        source_name,
                        window_name,
                        entry.get("datetime", ""),
                        order_type,
                        -1 if mod_rank is None else int(mod_rank),
                        entry.get("volume"),
                        entry.get("min_price"),
                        entry.get("max_price"),
                        entry.get("open_price"),
                        entry.get("closed_price"),
                        entry.get("avg_price"),
                        entry.get("wa_price"),
                        entry.get("median"),
                        entry.get("moving_avg"),
                    )
                )

    conn.executemany(
        """
        INSERT OR REPLACE INTO stats (
            url_name, source, window, datetime, order_type, mod_rank,
            volume, min_price, max_price, open_price, closed_price,
            avg_price, wa_price, median, moving_avg
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        rows,
    )
    conn.commit()
    return len(rows)


def cmd_items(args: argparse.Namespace) -> int:
    client = RateLimitedClient(rps=args.rps, user_agent=args.user_agent)
    data = client.get_json(f"{API_BASE_V1}/items")
    items = (data.get("payload") or {}).get("items") or []
    args.items_cache.parent.mkdir(parents=True, exist_ok=True)
    args.items_cache.write_text(json.dumps(items, indent=2), encoding="utf-8")
    print(f"Cached {len(items)} items to {args.items_cache}")
    return 0


def cmd_search(args: argparse.Namespace) -> int:
    if not args.items_cache.exists():
        print(f"Item cache not found at {args.items_cache}. Run `items` first.", file=sys.stderr)
        return 1
    items = json.loads(args.items_cache.read_text(encoding="utf-8"))
    query = args.query.lower()
    matches = [
        item
        for item in items
        if query in item.get("item_name", "").lower() or query in item.get("url_name", "").lower()
    ]
    for item in matches[: args.limit]:
        print(f"{item['url_name']:<40} {item['item_name']}")
    if len(matches) > args.limit:
        print(f"... ({len(matches) - args.limit} more; use --limit to see more)")
    if not matches:
        print("No matching items found.")
    return 0


def fetch_items(
    url_names: list[str],
    db_path: Path,
    rps: float,
    user_agent: str,
) -> int:
    client = RateLimitedClient(rps=rps, user_agent=user_agent)
    conn = connect_db(db_path)
    failures = 0
    try:
        for url_name in url_names:
            try:
                data = client.get_json(f"{API_BASE_V1}/items/{url_name}/statistics")
                payload = data.get("payload") or {}
                count = store_statistics(conn, url_name, payload)
                print(f"[ok] {url_name}: saved {count} rows")
            except RuntimeError as exc:
                failures += 1
                print(f"[error] {url_name}: {exc}", file=sys.stderr)
    finally:
        conn.close()
    return 1 if failures else 0


def cmd_fetch(args: argparse.Namespace) -> int:
    return fetch_items(args.url_names, args.db, args.rps, args.user_agent)


def cmd_batch(args: argparse.Namespace) -> int:
    if not args.file.exists():
        print(f"Watchlist file not found: {args.file}", file=sys.stderr)
        return 1
    url_names = []
    for raw_line in args.file.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        url_names.append(line)
    if not url_names:
        print(f"No items found in {args.file}", file=sys.stderr)
        return 1
    return fetch_items(url_names, args.db, args.rps, args.user_agent)


def pct_change(old: float | None, new: float | None) -> str:
    if old is None or new is None or old == 0:
        return "n/a"
    diff = ((new - old) / old) * 100.0
    return f"{diff:+.1f}%"


def cmd_summary(args: argparse.Namespace) -> int:
    conn = connect_db(args.db)
    try:
        rows = conn.execute(
            """
            SELECT datetime, volume, min_price, max_price, avg_price, median, moving_avg
            FROM stats
            WHERE url_name = ?
              AND source = ?
              AND window = ?
              AND order_type = ?
              AND mod_rank = ?
            ORDER BY datetime ASC
            """,
            (args.url_name, args.source, args.window, args.order_type, args.mod_rank),
        ).fetchall()
    finally:
        conn.close()

    if not rows:
        print(
            f"No stored rows for {args.url_name} "
            f"(source={args.source}, window={args.window}, "
            f"order_type={args.order_type}, mod_rank={args.mod_rank}).",
            file=sys.stderr,
        )
        return 1

    latest = rows[-1]
    earliest = rows[0]
    total_volume = sum(r["volume"] or 0 for r in rows)
    latest_price = latest["median"] if latest["median"] is not None else latest["avg_price"]
    earliest_price = earliest["median"] if earliest["median"] is not None else earliest["avg_price"]

    print(f"Item:        {args.url_name}")
    print(f"Series:      source={args.source} window={args.window} order_type={args.order_type} mod_rank={args.mod_rank}")
    print(f"Points:      {len(rows)} ({earliest['datetime'][:10]} -> {latest['datetime'][:10]})")
    print(f"Total vol:   {total_volume}")
    print(f"Latest:      median={latest['median']} avg={latest['avg_price']} min={latest['min_price']} max={latest['max_price']} vol={latest['volume']}")
    print(f"Change:      {pct_change(earliest_price, latest_price)} (first -> latest median/avg)")
    if len(rows) >= 7:
        week_ago = rows[-7]
        w_price = week_ago["median"] if week_ago["median"] is not None else week_ago["avg_price"]
        print(f"7-pt change: {pct_change(w_price, latest_price)}")
    if len(rows) >= 30:
        month_ago = rows[-30]
        m_price = month_ago["median"] if month_ago["median"] is not None else month_ago["avg_price"]
        print(f"30-pt chg:   {pct_change(m_price, latest_price)}")
    return 0


def cmd_export(args: argparse.Namespace) -> int:
    conn = connect_db(args.db)
    try:
        cursor = conn.execute(
            """
            SELECT *
            FROM stats
            WHERE url_name = ?
            ORDER BY source, window, mod_rank, order_type, datetime ASC
            """,
            (args.url_name,),
        )
        rows = cursor.fetchall()
        if not rows:
            print(f"No stored rows for {args.url_name}", file=sys.stderr)
            return 1
        args.output.parent.mkdir(parents=True, exist_ok=True)
        with args.output.open("w", newline="", encoding="utf-8") as fh:
            writer = csv.writer(fh)
            writer.writerow(rows[0].keys())
            for row in rows:
                writer.writerow(tuple(row))
    finally:
        conn.close()
    print(f"Exported {len(rows)} rows to {args.output}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Collect and inspect market trends from warframe.market."
    )
    parser.add_argument("--db", type=Path, default=DEFAULT_DB_PATH, help="SQLite database path")
    parser.add_argument(
        "--items-cache", type=Path, default=DEFAULT_ITEMS_CACHE, help="Cached item catalog path"
    )
    parser.add_argument(
        "--rps",
        type=float,
        default=DEFAULT_RPS,
        help="Max requests per second (default: 1.5; API limit is ~3)",
    )
    parser.add_argument(
        "--user-agent",
        default=DEFAULT_USER_AGENT,
        help="Descriptive User-Agent header sent with API requests",
    )

    sub = parser.add_subparsers(dest="command", required=True)

    p_items = sub.add_parser("items", help="Fetch and cache the full item catalog")
    p_items.set_defaults(func=cmd_items)

    p_search = sub.add_parser("search", help="Search the cached item catalog")
    p_search.add_argument("query", help="Substring to match against item_name or url_name")
    p_search.add_argument("--limit", type=int, default=20, help="Maximum matches to display")
    p_search.set_defaults(func=cmd_search)

    p_fetch = sub.add_parser("fetch", help="Fetch 48h/90d statistics for one or more items")
    p_fetch.add_argument("url_names", nargs="+", help="One or more warframe.market url_name values")
    p_fetch.set_defaults(func=cmd_fetch)

    p_batch = sub.add_parser("batch", help="Fetch statistics for items listed in a file")
    p_batch.add_argument("file", type=Path, help="Path to watchlist file (one url_name per line)")
    p_batch.set_defaults(func=cmd_batch)

    p_summary = sub.add_parser("summary", help="Print a trend summary from local SQLite data")
    p_summary.add_argument("url_name", help="Item url_name")
    p_summary.add_argument("--source", choices=("closed", "live"), default="closed")
    p_summary.add_argument("--window", choices=("48hours", "90days"), default="90days")
    p_summary.add_argument("--order-type", choices=("closed", "buy", "sell"), default="closed")
    p_summary.add_argument("--mod-rank", type=int, default=-1, help="-1 when not applicable")
    p_summary.set_defaults(func=cmd_summary)

    p_export = sub.add_parser("export", help="Export stored statistics for an item to CSV")
    p_export.add_argument("url_name", help="Item url_name")
    p_export.add_argument("--output", type=Path, required=True, help="Output CSV path")
    p_export.set_defaults(func=cmd_export)

    return parser


def main() -> int:
    parser = build_parser()
    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main())
