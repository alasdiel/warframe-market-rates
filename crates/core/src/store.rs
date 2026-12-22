use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::catalysts::{
    SeedCatalystRow, compute_recurrence_status, default_fallback_medians,
    load_default_catalysts_toml, parse_catalysts_toml, parse_iso_epoch_days,
};
use crate::models::{
    ApiStatsPayload, CatalogItem, CatalystCategory, CatalystOccurrence, CreateCatalystRequest,
    CreateTradeLogRequest, HistoricalImportReport, MarketOrder, OrderSide, PortfolioSummary,
    PortfolioTradesResponse, PrimeSetRecipe, RecurrenceStatus, ScanPreset, ScanRequest,
    SeriesQuery, SetPart, StatPoint, TradeLogEntry, TradeStrategy, UserStatus, WatchlistEntry,
    WatchlistExportBundle, WatchlistExportItem, WatchlistImportPayload, WatchlistImportReport,
    WatchlistItemStatus,
};
use crate::trends::summarize;
use crate::{Error, Result};

pub fn epoch_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn order_side_to_str(side: OrderSide) -> &'static str {
    match side {
        OrderSide::Buy => "buy",
        OrderSide::Sell => "sell",
    }
}

fn order_side_from_str(s: &str) -> OrderSide {
    if s.eq_ignore_ascii_case("buy") {
        OrderSide::Buy
    } else {
        OrderSide::Sell
    }
}

fn user_status_to_str(status: UserStatus) -> &'static str {
    match status {
        UserStatus::InGame => "ingame",
        UserStatus::Online => "online",
        UserStatus::Offline => "offline",
    }
}

fn user_status_from_str(s: &str) -> UserStatus {
    if s.eq_ignore_ascii_case("ingame") {
        UserStatus::InGame
    } else if s.eq_ignore_ascii_case("online") {
        UserStatus::Online
    } else {
        UserStatus::Offline
    }
}

fn parse_tags_json(raw: Option<String>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default()
}

fn trade_strategy_to_str(strategy: TradeStrategy) -> &'static str {
    match strategy {
        TradeStrategy::Spread => "spread",
        TradeStrategy::Arbitrage => "arbitrage",
        TradeStrategy::Other => "other",
    }
}

fn trade_strategy_from_str(s: &str) -> TradeStrategy {
    if s.eq_ignore_ascii_case("arbitrage") {
        TradeStrategy::Arbitrage
    } else if s.eq_ignore_ascii_case("other") {
        TradeStrategy::Other
    } else {
        TradeStrategy::Spread
    }
}

fn catalyst_category_to_str(cat: CatalystCategory) -> &'static str {
    match cat {
        CatalystCategory::Operation => "operation",
        CatalystCategory::Baro => "baro",
        CatalystCategory::Resurgence => "resurgence",
        CatalystCategory::PatchCycle => "patch_cycle",
        CatalystCategory::Seasonal => "seasonal",
    }
}

fn catalyst_category_from_str(s: &str) -> CatalystCategory {
    match s.trim().to_ascii_lowercase().as_str() {
        "baro" => CatalystCategory::Baro,
        "resurgence" => CatalystCategory::Resurgence,
        "patch_cycle" => CatalystCategory::PatchCycle,
        "seasonal" => CatalystCategory::Seasonal,
        _ => CatalystCategory::Operation,
    }
}

pub(crate) fn is_set_item(url_name: &str, tags: &[String]) -> bool {
    tags.iter().any(|t| t.eq_ignore_ascii_case("set")) || url_name.ends_with("_set")
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<std::result::Result<HashSet<String>, _>>()?;
    Ok(cols)
}

/// Thread-safe SQLite store compatible with the Python CLI's `data/market.db` schema.
pub struct MarketStore {
    conn: Mutex<Connection>,
}

impl MarketStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS stats (
                url_name     TEXT    NOT NULL,
                source       TEXT    NOT NULL,
                window       TEXT    NOT NULL,
                datetime     TEXT    NOT NULL,
                order_type   TEXT    NOT NULL,
                mod_rank     INTEGER NOT NULL DEFAULT -1,
                volume       INTEGER,
                min_price    REAL,
                max_price    REAL,
                open_price   REAL,
                closed_price REAL,
                avg_price    REAL,
                wa_price     REAL,
                median       REAL,
                moving_avg   REAL,
                PRIMARY KEY (url_name, source, window, datetime, order_type, mod_rank)
            );

            CREATE TABLE IF NOT EXISTS catalog (
                url_name   TEXT PRIMARY KEY,
                id         TEXT,
                item_name  TEXT NOT NULL,
                thumb      TEXT,
                tags_json  TEXT NOT NULL DEFAULT '[]',
                max_rank   INTEGER,
                updated_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_catalog_id ON catalog(id);

            CREATE TABLE IF NOT EXISTS set_parts (
                set_url_name  TEXT NOT NULL,
                part_url_name TEXT NOT NULL,
                part_name     TEXT NOT NULL,
                quantity      INTEGER NOT NULL DEFAULT 1,
                thumb         TEXT,
                ducats        INTEGER,
                updated_at    INTEGER NOT NULL,
                PRIMARY KEY (set_url_name, part_url_name)
            );

            CREATE TABLE IF NOT EXISTS order_fetches (
                url_name    TEXT PRIMARY KEY,
                fetched_at  INTEGER NOT NULL,
                order_count INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS live_orders (
                id          TEXT NOT NULL,
                url_name    TEXT NOT NULL,
                order_type  TEXT NOT NULL,
                platinum    INTEGER NOT NULL,
                quantity    INTEGER NOT NULL,
                per_trade   INTEGER NOT NULL DEFAULT 1,
                rank        INTEGER NOT NULL DEFAULT -1,
                subtype     TEXT,
                amber_stars INTEGER,
                cyan_stars  INTEGER,
                visible     INTEGER NOT NULL DEFAULT 1,
                user_status TEXT NOT NULL,
                ingame_name TEXT NOT NULL,
                platform    TEXT NOT NULL,
                crossplay   INTEGER NOT NULL DEFAULT 1,
                reputation  INTEGER NOT NULL DEFAULT 0,
                updated_at  TEXT NOT NULL,
                PRIMARY KEY (url_name, id)
            );

            CREATE TABLE IF NOT EXISTS watchlist_items (
                url_name  TEXT PRIMARY KEY,
                category  TEXT NOT NULL DEFAULT 'custom',
                added_at  INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS scan_presets (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                name         TEXT NOT NULL UNIQUE,
                request_json TEXT NOT NULL,
                created_at   INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS trade_log (
                id            INTEGER PRIMARY KEY AUTOINCREMENT,
                url_name      TEXT NOT NULL,
                variant_label TEXT,
                strategy      TEXT NOT NULL DEFAULT 'spread',
                buy_plat      INTEGER NOT NULL,
                sell_plat     INTEGER NOT NULL,
                quantity      INTEGER NOT NULL DEFAULT 1,
                notes         TEXT,
                closed_at     INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS catalyst_occurrences (
                id                INTEGER PRIMARY KEY AUTOINCREMENT,
                catalyst_key      TEXT NOT NULL,
                title             TEXT NOT NULL,
                category          TEXT NOT NULL,
                target_slugs_json TEXT NOT NULL DEFAULT '[]',
                target_tags_json  TEXT NOT NULL DEFAULT '[]',
                started_at        TEXT NOT NULL,
                ended_at          TEXT,
                source            TEXT NOT NULL DEFAULT 'seed',
                notes             TEXT,
                created_at        INTEGER NOT NULL,
                UNIQUE(catalyst_key, started_at, source)
            );

            CREATE TABLE IF NOT EXISTS external_feed_cache (
                feed_key     TEXT PRIMARY KEY,
                fetched_at   INTEGER NOT NULL,
                payload_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS owned_items (
                url_name   TEXT PRIMARY KEY,
                quantity   INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );
            ",
        )?;

        // Idempotent column migrations for existing databases.
        let catalog_cols = table_columns(&conn, "catalog")?;
        if !catalog_cols.contains("tags_json") {
            conn.execute(
                "ALTER TABLE catalog ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        if !catalog_cols.contains("max_rank") {
            conn.execute("ALTER TABLE catalog ADD COLUMN max_rank INTEGER", [])?;
        }
        if !catalog_cols.contains("updated_at") {
            conn.execute("ALTER TABLE catalog ADD COLUMN updated_at INTEGER", [])?;
        }

        let order_cols = table_columns(&conn, "live_orders")?;
        if !order_cols.contains("subtype") {
            conn.execute("ALTER TABLE live_orders ADD COLUMN subtype TEXT", [])?;
        }
        if !order_cols.contains("amber_stars") {
            conn.execute(
                "ALTER TABLE live_orders ADD COLUMN amber_stars INTEGER",
                [],
            )?;
        }
        if !order_cols.contains("cyan_stars") {
            conn.execute("ALTER TABLE live_orders ADD COLUMN cyan_stars INTEGER", [])?;
        }
        if !order_cols.contains("crossplay") {
            conn.execute(
                "ALTER TABLE live_orders ADD COLUMN crossplay INTEGER NOT NULL DEFAULT 1",
                [],
            )?;
        }

        let mut conn = conn;
        let toml_raw = load_default_catalysts_toml();
        if let Ok((_, seed_rows)) = parse_catalysts_toml(&toml_raw) {
            seed_catalysts_ignore_conn(&mut conn, &seed_rows)?;
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn save_catalog(&self, items: &[CatalogItem]) -> Result<usize> {
        let now = epoch_now();
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "
                INSERT OR REPLACE INTO catalog
                    (url_name, id, item_name, thumb, tags_json, max_rank, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ",
            )?;
            for item in items {
                let tags_json = serde_json::to_string(&item.tags)?;
                stmt.execute(params![
                    item.url_name,
                    item.id,
                    item.item_name,
                    item.thumb,
                    tags_json,
                    item.max_rank,
                    now
                ])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    pub fn catalog_count(&self) -> Result<usize> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM catalog", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    pub fn get_catalog_item(&self, url_name: &str) -> Result<Option<CatalogItem>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let item = conn
            .query_row(
                "
                SELECT url_name, id, item_name, thumb, tags_json, max_rank
                FROM catalog
                WHERE url_name = ?1
                ",
                params![url_name],
                |row| {
                    let tags_json: Option<String> = row.get(4)?;
                    Ok(CatalogItem {
                        url_name: row.get(0)?,
                        id: row.get(1)?,
                        item_name: row.get(2)?,
                        thumb: row.get(3)?,
                        tags: parse_tags_json(tags_json),
                        max_rank: row.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(item)
    }

    pub fn resolve_url_name_by_id(&self, item_id: &str) -> Result<Option<String>> {
        let trimmed = item_id.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().expect("store mutex poisoned");
        let url_name = conn
            .query_row(
                "SELECT url_name FROM catalog WHERE id = ?1 LIMIT 1",
                params![trimmed],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(url_name)
    }

    pub fn get_catalog_map(&self) -> Result<HashMap<String, CatalogItem>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT url_name, id, item_name, thumb, tags_json, max_rank FROM catalog",
        )?;
        let rows = stmt.query_map([], |row| {
            let tags_json: Option<String> = row.get(4)?;
            Ok(CatalogItem {
                url_name: row.get(0)?,
                id: row.get(1)?,
                item_name: row.get(2)?,
                thumb: row.get(3)?,
                tags: parse_tags_json(tags_json),
                max_rank: row.get(5)?,
            })
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let item = row?;
            map.insert(item.url_name.clone(), item);
        }
        Ok(map)
    }

    pub fn search_catalog(&self, query: &str, limit: usize) -> Result<Vec<CatalogItem>> {
        self.search_catalog_filtered(query, None, false, limit)
    }

    pub fn search_catalog_filtered(
        &self,
        query: &str,
        tag: Option<&str>,
        sets_only: bool,
        limit: usize,
    ) -> Result<Vec<CatalogItem>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let trimmed_q = query.trim().to_lowercase();
        let pattern = format!("%{trimmed_q}%");
        let mut stmt = conn.prepare(
            "
            SELECT url_name, id, item_name, thumb, tags_json, max_rank
            FROM catalog
            WHERE (?1 = '' OR LOWER(item_name) LIKE ?2 OR LOWER(url_name) LIKE ?2)
            ORDER BY item_name ASC
            ",
        )?;

        let tag_filter = tag.map(str::trim).filter(|t| !t.is_empty());
        let rows = stmt.query_map(params![trimmed_q, pattern], |row| {
            let tags_json: Option<String> = row.get(4)?;
            Ok(CatalogItem {
                url_name: row.get(0)?,
                id: row.get(1)?,
                item_name: row.get(2)?,
                thumb: row.get(3)?,
                tags: parse_tags_json(tags_json),
                max_rank: row.get(5)?,
            })
        })?;

        let mut results = Vec::new();
        for row in rows {
            let item = row?;
            if let Some(req_tag) = tag_filter
                && !item.tags.iter().any(|t| t.eq_ignore_ascii_case(req_tag))
            {
                continue;
            }
            if sets_only && !is_set_item(&item.url_name, &item.tags) {
                continue;
            }
            results.push(item);
            if results.len() >= limit {
                break;
            }
        }
        Ok(results)
    }

    pub fn save_set_recipe(&self, recipe: &PrimeSetRecipe) -> Result<usize> {
        let now = epoch_now();
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM set_parts WHERE set_url_name = ?1",
            params![recipe.set_url_name],
        )?;
        {
            let mut stmt = tx.prepare(
                "
                INSERT OR REPLACE INTO set_parts
                    (set_url_name, part_url_name, part_name, quantity, thumb, ducats, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ",
            )?;
            for part in &recipe.parts {
                stmt.execute(params![
                    recipe.set_url_name,
                    part.part_url_name,
                    part.part_name,
                    part.quantity.max(1) as i64,
                    part.thumb,
                    part.ducats,
                    now
                ])?;
            }
        }
        tx.commit()?;
        Ok(recipe.parts.len())
    }

    pub fn get_set_parts(&self, set_url_name: &str) -> Result<Vec<SetPart>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT set_url_name, part_url_name, part_name, quantity, thumb, ducats
            FROM set_parts
            WHERE set_url_name = ?1
            ORDER BY part_url_name ASC
            ",
        )?;
        let rows = stmt
            .query_map(params![set_url_name], |row| {
                let qty: i64 = row.get(3)?;
                Ok(SetPart {
                    set_url_name: row.get(0)?,
                    part_url_name: row.get(1)?,
                    part_name: row.get(2)?,
                    quantity: qty.max(1) as u32,
                    thumb: row.get(4)?,
                    ducats: row.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_all_set_parts(&self) -> Result<BTreeMap<String, Vec<SetPart>>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT set_url_name, part_url_name, part_name, quantity, thumb, ducats
            FROM set_parts
            ORDER BY set_url_name ASC, part_url_name ASC
            ",
        )?;
        let rows = stmt.query_map([], |row| {
            let qty: i64 = row.get(3)?;
            Ok(SetPart {
                set_url_name: row.get(0)?,
                part_url_name: row.get(1)?,
                part_name: row.get(2)?,
                quantity: qty.max(1) as u32,
                thumb: row.get(4)?,
                ducats: row.get(5)?,
            })
        })?;
        let mut grouped: BTreeMap<String, Vec<SetPart>> = BTreeMap::new();
        for row in rows {
            let part = row?;
            grouped
                .entry(part.set_url_name.clone())
                .or_default()
                .push(part);
        }
        Ok(grouped)
    }

    pub fn save_orders(
        &self,
        url_name: &str,
        orders: &[MarketOrder],
        fetched_at: i64,
    ) -> Result<usize> {
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM live_orders WHERE url_name = ?1",
            params![url_name],
        )?;
        {
            let mut stmt = tx.prepare(
                "
                INSERT OR REPLACE INTO live_orders (
                    id, url_name, order_type, platinum, quantity, per_trade,
                    rank, subtype, amber_stars, cyan_stars, visible,
                    user_status, ingame_name, platform, crossplay, reputation, updated_at
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6,
                    ?7, ?8, ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15, ?16, ?17
                )
                ",
            )?;
            for o in orders {
                stmt.execute(params![
                    o.id,
                    url_name,
                    order_side_to_str(o.order_type),
                    o.platinum,
                    o.quantity,
                    o.per_trade.max(1),
                    o.rank,
                    o.subtype,
                    o.amber_stars,
                    o.cyan_stars,
                    if o.visible { 1_i64 } else { 0_i64 },
                    user_status_to_str(o.user_status),
                    o.ingame_name,
                    o.platform,
                    if o.crossplay { 1_i64 } else { 0_i64 },
                    o.reputation,
                    o.updated_at,
                ])?;
            }
        }
        tx.execute(
            "
            INSERT OR REPLACE INTO order_fetches (url_name, fetched_at, order_count)
            VALUES (?1, ?2, ?3)
            ",
            params![url_name, fetched_at, orders.len() as i64],
        )?;
        tx.commit()?;
        Ok(orders.len())
    }

    pub fn is_orders_fresh(
        &self,
        url_name: &str,
        now_epoch: i64,
        ttl_seconds: u64,
    ) -> Result<bool> {
        if ttl_seconds == 0 {
            return Ok(false);
        }
        let conn = self.conn.lock().expect("store mutex poisoned");
        let fetched_at: Option<i64> = conn
            .query_row(
                "SELECT fetched_at FROM order_fetches WHERE url_name = ?1",
                params![url_name],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match fetched_at {
            Some(ts) => now_epoch.saturating_sub(ts) < ttl_seconds as i64,
            None => false,
        })
    }

    pub fn load_orders(&self, url_name: &str) -> Result<(Option<i64>, Vec<MarketOrder>)> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let fetched_at: Option<i64> = conn
            .query_row(
                "SELECT fetched_at FROM order_fetches WHERE url_name = ?1",
                params![url_name],
                |row| row.get(0),
            )
            .optional()?;

        let mut stmt = conn.prepare(
            "
            SELECT id, url_name, order_type, platinum, quantity, per_trade,
                   rank, subtype, amber_stars, cyan_stars, visible,
                   user_status, ingame_name, platform, crossplay, reputation, updated_at
            FROM live_orders
            WHERE url_name = ?1
            ",
        )?;
        let orders = stmt
            .query_map(params![url_name], row_to_market_order)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok((fetched_at, orders))
    }

    pub fn load_all_orders(
        &self,
    ) -> Result<(HashMap<String, i64>, HashMap<String, Vec<MarketOrder>>)> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut fetches = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT url_name, fetched_at FROM order_fetches")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (url_name, fetched_at) = row?;
                fetches.insert(url_name, fetched_at);
            }
        }

        let mut orders_by_item: HashMap<String, Vec<MarketOrder>> = HashMap::new();
        {
            let mut stmt = conn.prepare(
                "
                SELECT id, url_name, order_type, platinum, quantity, per_trade,
                       rank, subtype, amber_stars, cyan_stars, visible,
                       user_status, ingame_name, platform, crossplay, reputation, updated_at
                FROM live_orders
                ",
            )?;
            let rows = stmt.query_map([], row_to_market_order)?;
            for row in rows {
                let order = row?;
                orders_by_item
                    .entry(order.url_name.clone())
                    .or_default()
                    .push(order);
            }
        }
        Ok((fetches, orders_by_item))
    }

    pub fn list_watchlist_items(&self) -> Result<Vec<WatchlistItemStatus>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT w.url_name, c.item_name, w.category, c.tags_json, w.added_at,
                   f.fetched_at, COALESCE(f.order_count, 0)
            FROM watchlist_items w
            LEFT JOIN catalog c ON c.url_name = w.url_name
            LEFT JOIN order_fetches f ON f.url_name = w.url_name
            ORDER BY w.added_at DESC, w.url_name ASC
            ",
        )?;
        let rows = stmt
            .query_map([], row_to_watchlist_status)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn add_watchlist_item(
        &self,
        url_name: &str,
        category: Option<&str>,
    ) -> Result<WatchlistItemStatus> {
        let now = epoch_now();
        let cat = category
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("custom");
        let conn = self.conn.lock().expect("store mutex poisoned");
        if category.is_some_and(|s| !s.trim().is_empty()) {
            conn.execute(
                "
                INSERT INTO watchlist_items (url_name, category, added_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(url_name) DO UPDATE SET category = excluded.category
                ",
                params![url_name, cat, now],
            )?;
        } else {
            conn.execute(
                "
                INSERT INTO watchlist_items (url_name, category, added_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(url_name) DO NOTHING
                ",
                params![url_name, cat, now],
            )?;
        }

        let item = conn.query_row(
            "
            SELECT w.url_name, c.item_name, w.category, c.tags_json, w.added_at,
                   f.fetched_at, COALESCE(f.order_count, 0)
            FROM watchlist_items w
            LEFT JOIN catalog c ON c.url_name = w.url_name
            LEFT JOIN order_fetches f ON f.url_name = w.url_name
            WHERE w.url_name = ?1
            ",
            params![url_name],
            row_to_watchlist_status,
        )?;
        Ok(item)
    }

    pub fn remove_watchlist_item(&self, url_name: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let removed = conn.execute(
            "DELETE FROM watchlist_items WHERE url_name = ?1",
            params![url_name],
        )?;
        Ok(removed > 0)
    }

    pub fn watchlist_url_names(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT url_name FROM watchlist_items ORDER BY added_at DESC, url_name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| row.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    pub fn watchlist_url_set(&self) -> Result<HashSet<String>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare("SELECT url_name FROM watchlist_items")?;
        let rows = stmt
            .query_map([], |row| row.get(0))?
            .collect::<std::result::Result<HashSet<String>, _>>()?;
        Ok(rows)
    }

    pub fn load_latest_48h_stats(&self) -> Result<HashMap<(String, i64), (Option<i64>, Option<f64>)>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT url_name, mod_rank, volume, avg_price
            FROM stats
            WHERE source = 'closed' AND window = '48hours' AND order_type = 'closed'
            ORDER BY datetime DESC
            ",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<f64>>(3)?,
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (url_name, rank, volume, avg_price) = row?;
            map.entry((url_name, rank)).or_insert((volume, avg_price));
        }
        Ok(map)
    }

    pub fn load_latest_90d_stats(&self) -> Result<HashMap<(String, i64), Option<f64>>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT url_name, mod_rank, avg_price, median
            FROM stats
            WHERE source = 'closed' AND window = '90days' AND order_type = 'closed'
            ORDER BY datetime DESC
            ",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<f64>>(2)?,
                row.get::<_, Option<f64>>(3)?,
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (url_name, rank, avg_price, median) = row?;
            map.entry((url_name, rank))
                .or_insert_with(|| avg_price.or(median));
        }
        Ok(map)
    }

    pub fn save_statistics(&self, url_name: &str, payload: &ApiStatsPayload) -> Result<usize> {
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        let mut count = 0usize;
        {
            let mut stmt = tx.prepare(
                "
                INSERT OR REPLACE INTO stats (
                    url_name, source, window, datetime, order_type, mod_rank,
                    volume, min_price, max_price, open_price, closed_price,
                    avg_price, wa_price, median, moving_avg
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ",
            )?;

            for (source_name, windows) in [
                ("closed", &payload.statistics_closed),
                ("live", &payload.statistics_live),
            ] {
                for (window_name, entries) in windows {
                    for entry in entries {
                        let order_type = entry.order_type.as_deref().unwrap_or("closed");
                        let mod_rank = entry.mod_rank.unwrap_or(-1);
                        stmt.execute(params![
                            url_name,
                            source_name,
                            window_name,
                            entry.datetime,
                            order_type,
                            mod_rank,
                            entry.volume,
                            entry.min_price,
                            entry.max_price,
                            entry.open_price,
                            entry.closed_price,
                            entry.avg_price,
                            entry.wa_price,
                            entry.median,
                            entry.moving_avg,
                        ])?;
                        count += 1;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn load_series(&self, url_name: &str, query: &SeriesQuery) -> Result<Vec<StatPoint>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        if query.window == "365days" || query.window == "all" {
            let mut stmt = conn.prepare(
                "
                SELECT datetime, volume, min_price, max_price, open_price, closed_price,
                       avg_price, wa_price, median, moving_avg, order_type, mod_rank, window
                FROM stats
                WHERE url_name = ?1
                  AND source = ?2
                  AND window IN ('90days', '365days', 'all', 'archive')
                  AND order_type = ?3
                  AND mod_rank = ?4
                ORDER BY datetime ASC,
                         CASE window
                             WHEN '90days' THEN 0
                             WHEN '365days' THEN 1
                             WHEN 'all' THEN 2
                             ELSE 3
                         END ASC
                ",
            )?;
            let raw_rows = stmt
                .query_map(
                    params![url_name, query.source, query.order_type, query.mod_rank],
                    |row| {
                        Ok((
                            StatPoint {
                                datetime: row.get(0)?,
                                volume: row.get(1)?,
                                min_price: row.get(2)?,
                                max_price: row.get(3)?,
                                open_price: row.get(4)?,
                                closed_price: row.get(5)?,
                                avg_price: row.get(6)?,
                                wa_price: row.get(7)?,
                                median: row.get(8)?,
                                moving_avg: row.get(9)?,
                                order_type: Some(row.get(10)?),
                                mod_rank: Some(row.get(11)?),
                            },
                            row.get::<_, String>(12)?,
                        ))
                    },
                )?
                .collect::<std::result::Result<Vec<_>, _>>()?;

            fn window_priority(w: &str) -> u8 {
                match w {
                    "90days" => 0,
                    "365days" => 1,
                    "all" => 2,
                    _ => 3,
                }
            }

            let mut by_day: BTreeMap<String, (u8, StatPoint)> = BTreeMap::new();
            for (pt, win) in raw_rows {
                let day_key = if pt.datetime.len() >= 10 {
                    pt.datetime[..10].to_string()
                } else {
                    pt.datetime.clone()
                };
                let prio = window_priority(&win);
                match by_day.get(&day_key) {
                    Some((existing_prio, _)) if *existing_prio <= prio => {}
                    _ => {
                        by_day.insert(day_key, (prio, pt));
                    }
                }
            }

            let mut points: Vec<StatPoint> = by_day.into_values().map(|(_, pt)| pt).collect();
            points.sort_by(|a, b| a.datetime.cmp(&b.datetime));

            if query.window == "365days"
                && let Some(latest_day) = points
                    .last()
                    .and_then(|p| parse_iso_epoch_days(&p.datetime))
            {
                let cutoff = latest_day - 365;
                points.retain(|p| {
                    parse_iso_epoch_days(&p.datetime).is_none_or(|day| day >= cutoff)
                });
            }

            return Ok(points);
        }

        let mut stmt = conn.prepare(
            "
            SELECT datetime, volume, min_price, max_price, open_price, closed_price,
                   avg_price, wa_price, median, moving_avg, order_type, mod_rank
            FROM stats
            WHERE url_name = ?1
              AND source = ?2
              AND window = ?3
              AND order_type = ?4
              AND mod_rank = ?5
            ORDER BY datetime ASC
            ",
        )?;
        let rows = stmt
            .query_map(
                params![
                    url_name,
                    query.source,
                    query.window,
                    query.order_type,
                    query.mod_rank
                ],
                |row| {
                    Ok(StatPoint {
                        datetime: row.get(0)?,
                        volume: row.get(1)?,
                        min_price: row.get(2)?,
                        max_price: row.get(3)?,
                        open_price: row.get(4)?,
                        closed_price: row.get(5)?,
                        avg_price: row.get(6)?,
                        wa_price: row.get(7)?,
                        median: row.get(8)?,
                        moving_avg: row.get(9)?,
                        order_type: Some(row.get(10)?),
                        mod_rank: Some(row.get(11)?),
                    })
                },
            )?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn available_ranks(&self, url_name: &str, source: &str, window: &str) -> Result<Vec<i64>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        if window == "365days" || window == "all" {
            let mut stmt = conn.prepare(
                "
                SELECT DISTINCT mod_rank
                FROM stats
                WHERE url_name = ?1
                  AND source = ?2
                  AND window IN ('90days', '365days', 'all', 'archive')
                ORDER BY mod_rank ASC
                ",
            )?;
            let ranks = stmt
                .query_map(params![url_name, source], |row| row.get(0))?
                .collect::<std::result::Result<Vec<i64>, _>>()?;
            return Ok(ranks);
        }
        let mut stmt = conn.prepare(
            "
            SELECT DISTINCT mod_rank
            FROM stats
            WHERE url_name = ?1 AND source = ?2 AND window = ?3
            ORDER BY mod_rank ASC
            ",
        )?;
        let ranks = stmt
            .query_map(params![url_name, source, window], |row| row.get(0))?
            .collect::<std::result::Result<Vec<i64>, _>>()?;
        Ok(ranks)
    }

    pub fn stats_url_names(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare("SELECT DISTINCT url_name FROM stats ORDER BY url_name ASC")?;
        let rows = stmt
            .query_map([], |row| row.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    pub fn list_watchlist(&self) -> Result<Vec<WatchlistEntry>> {
        let pairs: Vec<(String, Option<String>, i64)> = {
            let conn = self.conn.lock().expect("store mutex poisoned");
            let mut stmt = conn.prepare(
                "
                SELECT DISTINCT s.url_name, c.item_name, s.mod_rank
                FROM stats s
                LEFT JOIN catalog c ON c.url_name = s.url_name
                WHERE s.source = 'closed' AND s.window = '90days' AND s.order_type = 'closed'
                ORDER BY s.url_name ASC, s.mod_rank ASC
                ",
            )?;
            let rows = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            rows
        };

        let mut out = Vec::with_capacity(pairs.len());
        for (url_name, item_name, mod_rank) in pairs {
            let query = SeriesQuery {
                source: "closed".to_string(),
                window: "90days".to_string(),
                order_type: "closed".to_string(),
                mod_rank,
            };
            let points = self.load_series(&url_name, &query)?;
            let summary = summarize(&url_name, &query, &points);
            out.push(WatchlistEntry {
                url_name,
                item_name,
                mod_rank,
                latest_median: summary.latest_median,
                latest_avg: summary.latest_avg,
                change_pct: summary.change_pct,
                total_volume: summary.total_volume,
                last_date: summary.end_date,
            });
        }
        Ok(out)
    }

    // ---- P1.2: Saved Scan Presets & Realized Trade Log ----

    pub fn save_scan_preset(&self, name: &str, request: &ScanRequest) -> Result<ScanPreset> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(Error::InvalidInput("preset name must not be empty".to_string()));
        }
        let mut normalized = request.clone();
        normalized.limit = normalized.limit.clamp(1, 50);
        normalized.max_targets = normalized.max_targets.clamp(1, 100);
        let request_json = serde_json::to_string(&normalized)?;
        let now = epoch_now();

        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            INSERT INTO scan_presets (name, request_json, created_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(name) DO UPDATE SET
                request_json = excluded.request_json,
                created_at = excluded.created_at
            ",
            params![trimmed, request_json, now],
        )?;

        let preset = conn.query_row(
            "SELECT id, name, request_json, created_at FROM scan_presets WHERE name = ?1",
            params![trimmed],
            |row| {
                let raw_json: String = row.get(2)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    raw_json,
                    row.get::<_, i64>(3)?,
                ))
            },
        )?;
        let parsed_req: ScanRequest = serde_json::from_str(&preset.2)?;
        Ok(ScanPreset {
            id: preset.0,
            name: preset.1,
            request: parsed_req,
            created_at: preset.3,
        })
    }

    pub fn list_scan_presets(&self) -> Result<Vec<ScanPreset>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, name, request_json, created_at FROM scan_presets ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut presets = Vec::with_capacity(rows.len());
        for (id, name, raw_json, created_at) in rows {
            let request: ScanRequest = serde_json::from_str(&raw_json)?;
            presets.push(ScanPreset {
                id,
                name,
                request,
                created_at,
            });
        }
        Ok(presets)
    }

    pub fn delete_scan_preset(&self, id: i64) -> Result<bool> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let removed = conn.execute("DELETE FROM scan_presets WHERE id = ?1", params![id])?;
        Ok(removed > 0)
    }

    pub fn add_trade_log(&self, req: &CreateTradeLogRequest) -> Result<TradeLogEntry> {
        let url_name = req.url_name.trim();
        if url_name.is_empty() {
            return Err(Error::InvalidInput("url_name must not be empty".to_string()));
        }
        if req.quantity <= 0 {
            return Err(Error::InvalidInput("quantity must be positive".to_string()));
        }
        if req.buy_plat < 0 || req.sell_plat < 0 {
            return Err(Error::InvalidInput(
                "buy_plat and sell_plat must be non-negative".to_string(),
            ));
        }

        let variant_label = req
            .variant_label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let notes = req
            .notes
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let closed_at = req.closed_at.unwrap_or_else(epoch_now);
        let strategy_str = trade_strategy_to_str(req.strategy);

        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "
            INSERT INTO trade_log
                (url_name, variant_label, strategy, buy_plat, sell_plat, quantity, notes, closed_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ",
            params![
                url_name,
                variant_label,
                strategy_str,
                req.buy_plat,
                req.sell_plat,
                req.quantity,
                notes,
                closed_at
            ],
        )?;
        let id = tx.last_insert_rowid();
        let entry = tx.query_row(
            "
            SELECT t.id, t.url_name, c.item_name, t.variant_label, t.strategy,
                   t.buy_plat, t.sell_plat, t.quantity, t.notes, t.closed_at
            FROM trade_log t
            LEFT JOIN catalog c ON c.url_name = t.url_name
            WHERE t.id = ?1
            ",
            params![id],
            row_to_trade_log_entry,
        )?;
        tx.commit()?;
        Ok(entry)
    }

    pub fn list_trade_log(&self) -> Result<PortfolioTradesResponse> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT t.id, t.url_name, c.item_name, t.variant_label, t.strategy,
                   t.buy_plat, t.sell_plat, t.quantity, t.notes, t.closed_at
            FROM trade_log t
            LEFT JOIN catalog c ON c.url_name = t.url_name
            ORDER BY t.closed_at DESC, t.id DESC
            ",
        )?;
        let trades = stmt
            .query_map([], row_to_trade_log_entry)?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        let mut total_units = 0_i64;
        let mut total_cost_plat = 0_i64;
        let mut total_revenue_plat = 0_i64;
        let mut total_profit_plat = 0_i64;
        let mut wins = 0_usize;

        for t in &trades {
            total_units += t.quantity;
            total_cost_plat += t.buy_plat * t.quantity;
            total_revenue_plat += t.sell_plat * t.quantity;
            total_profit_plat += t.profit_plat;
            if t.profit_plat > 0 {
                wins += 1;
            }
        }

        let total_trades = trades.len();
        let avg_roi_pct = if total_cost_plat > 0 {
            (total_profit_plat as f64 / total_cost_plat as f64) * 100.0
        } else {
            0.0
        };
        let win_rate_pct = if total_trades > 0 {
            (wins as f64 / total_trades as f64) * 100.0
        } else {
            0.0
        };

        Ok(PortfolioTradesResponse {
            trades,
            summary: PortfolioSummary {
                total_trades,
                total_units,
                total_cost_plat,
                total_revenue_plat,
                total_profit_plat,
                avg_roi_pct,
                win_rate_pct,
            },
        })
    }

    pub fn delete_trade_log(&self, id: i64) -> Result<bool> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let removed = conn.execute("DELETE FROM trade_log WHERE id = ?1", params![id])?;
        Ok(removed > 0)
    }

    // ---- P1.3: Watchlist Export / Import ----

    pub fn export_watchlist(&self) -> Result<WatchlistExportBundle> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT url_name, category, added_at FROM watchlist_items ORDER BY added_at DESC, url_name ASC",
        )?;
        let items = stmt
            .query_map([], |row| {
                Ok(WatchlistExportItem {
                    url_name: row.get(0)?,
                    category: row.get(1)?,
                    added_at: row.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;

        Ok(WatchlistExportBundle {
            version: 1,
            exported_at: epoch_now(),
            items,
        })
    }

    pub fn import_watchlist(
        &self,
        payload: &WatchlistImportPayload,
    ) -> Result<WatchlistImportReport> {
        let raw_items: Vec<(String, String)> = match payload {
            WatchlistImportPayload::Bundle { items } => items
                .iter()
                .map(|i| {
                    (
                        i.url_name.trim().to_string(),
                        i.category
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("custom")
                            .to_string(),
                    )
                })
                .collect(),
            WatchlistImportPayload::List(items) => items
                .iter()
                .map(|i| {
                    (
                        i.url_name.trim().to_string(),
                        i.category
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("custom")
                            .to_string(),
                    )
                })
                .collect(),
            WatchlistImportPayload::Slugs(slugs) => slugs
                .iter()
                .map(|s| (s.trim().to_string(), "custom".to_string()))
                .collect(),
        };

        let mut deduped = Vec::new();
        let mut seen = HashSet::new();
        for (slug, cat) in raw_items {
            if slug.is_empty() {
                continue;
            }
            if seen.insert(slug.clone()) {
                deduped.push((slug, cat));
            }
        }

        let now = epoch_now();
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;

        let catalog_count: i64 = tx.query_row("SELECT COUNT(*) FROM catalog", [], |r| r.get(0))?;
        let catalog_slugs: HashSet<String> = if catalog_count > 0 {
            let mut stmt = tx.prepare("SELECT url_name FROM catalog")?;
            stmt.query_map([], |row| row.get::<_, String>(0))?
                .collect::<std::result::Result<HashSet<String>, _>>()?
        } else {
            HashSet::new()
        };

        let existing_watchlist: HashSet<String> = {
            let mut stmt = tx.prepare("SELECT url_name FROM watchlist_items")?;
            stmt.query_map([], |row| row.get::<_, String>(0))?
                .collect::<std::result::Result<HashSet<String>, _>>()?
        };

        let mut added = 0usize;
        let mut skipped_duplicates = 0usize;
        let mut unknown_slugs = Vec::new();

        {
            let mut insert_stmt = tx.prepare(
                "
                INSERT INTO watchlist_items (url_name, category, added_at)
                VALUES (?1, ?2, ?3)
                ON CONFLICT(url_name) DO NOTHING
                ",
            )?;

            for (slug, category) in deduped {
                if existing_watchlist.contains(&slug) {
                    skipped_duplicates += 1;
                    continue;
                }

                if catalog_count > 0 {
                    if !catalog_slugs.contains(&slug) {
                        unknown_slugs.push(slug);
                        continue;
                    }
                } else {
                    unknown_slugs.push(slug.clone());
                }

                let changed = insert_stmt.execute(params![slug, category, now])?;
                if changed > 0 {
                    added += 1;
                } else {
                    skipped_duplicates += 1;
                }
            }
        }

        let total_watchlist: i64 =
            tx.query_row("SELECT COUNT(*) FROM watchlist_items", [], |r| r.get(0))?;
        tx.commit()?;

        Ok(WatchlistImportReport {
            added,
            skipped_duplicates,
            unknown_slugs,
            total_watchlist: total_watchlist.max(0) as usize,
        })
    }

    // ---- P2.3: Passive WebSocket Live-Book Delta Persistence ----

    pub fn upsert_live_order(&self, url_name: &str, order: &MarketOrder) -> Result<()> {
        let slug = url_name.trim();
        if slug.is_empty() || order.id.trim().is_empty() {
            return Err(Error::InvalidInput(
                "url_name and order.id must not be empty".to_string(),
            ));
        }

        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "
            INSERT OR REPLACE INTO live_orders (
                id, url_name, order_type, platinum, quantity, per_trade,
                rank, subtype, amber_stars, cyan_stars, visible,
                user_status, ingame_name, platform, crossplay, reputation, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15, ?16, ?17
            )
            ",
            params![
                order.id,
                slug,
                order_side_to_str(order.order_type),
                order.platinum,
                order.quantity,
                order.per_trade.max(1),
                order.rank,
                order.subtype,
                order.amber_stars,
                order.cyan_stars,
                if order.visible { 1_i64 } else { 0_i64 },
                user_status_to_str(order.user_status),
                order.ingame_name,
                order.platform,
                if order.crossplay { 1_i64 } else { 0_i64 },
                order.reputation,
                order.updated_at,
            ],
        )?;
        // Never insert into order_fetches or advance fetched_at for WS deltas!
        tx.execute(
            "
            UPDATE order_fetches
            SET order_count = (SELECT COUNT(*) FROM live_orders WHERE url_name = ?1)
            WHERE url_name = ?1
            ",
            params![slug],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn live_order_slug(&self, order_id: &str) -> Result<Option<String>> {
        let oid = order_id.trim();
        if oid.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().expect("store mutex poisoned");
        let slug = conn
            .query_row(
                "SELECT url_name FROM live_orders WHERE id = ?1 LIMIT 1",
                params![oid],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(slug)
    }

    pub fn delete_live_order(&self, url_name: &str, order_id: &str) -> Result<bool> {
        let oid = order_id.trim();
        if oid.is_empty() {
            return Ok(false);
        }
        let slug = url_name.trim();

        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;

        let affected_slugs: Vec<String> = if slug.is_empty() {
            let mut stmt = tx.prepare("SELECT DISTINCT url_name FROM live_orders WHERE id = ?1")?;
            stmt.query_map(params![oid], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?
        } else {
            vec![slug.to_string()]
        };

        let deleted = if slug.is_empty() {
            tx.execute("DELETE FROM live_orders WHERE id = ?1", params![oid])?
        } else {
            tx.execute(
                "DELETE FROM live_orders WHERE url_name = ?1 AND id = ?2",
                params![slug, oid],
            )?
        };

        if deleted > 0 {
            for s in affected_slugs {
                tx.execute(
                    "
                    UPDATE order_fetches
                    SET order_count = (SELECT COUNT(*) FROM live_orders WHERE url_name = ?1)
                    WHERE url_name = ?1
                    ",
                    params![s],
                )?;
            }
        }
        tx.commit()?;
        Ok(deleted > 0)
    }

    // ---- P3.1: Catalyst Occurrences & External Feed Cache ----

    pub fn list_catalyst_occurrences(&self) -> Result<Vec<CatalystOccurrence>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "
            SELECT id, catalyst_key, title, category, target_slugs_json,
                   target_tags_json, started_at, ended_at, source, notes, created_at
            FROM catalyst_occurrences
            ORDER BY started_at ASC, id ASC
            ",
        )?;
        let rows = stmt
            .query_map([], row_to_catalyst_occurrence)?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn add_catalyst_occurrence(
        &self,
        req: &CreateCatalystRequest,
    ) -> Result<CatalystOccurrence> {
        let catalyst_key = req.catalyst_key.trim();
        let title = req.title.trim();
        let started_at = req.started_at.trim();
        if catalyst_key.is_empty() || title.is_empty() || started_at.is_empty() {
            return Err(Error::InvalidInput(
                "catalyst_key, title, and started_at are required".to_string(),
            ));
        }
        if parse_iso_epoch_days(started_at).is_none() {
            return Err(Error::InvalidInput(format!(
                "invalid started_at ISO date: {started_at}"
            )));
        }
        let ended_at = req
            .ended_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref e) = ended_at
            && parse_iso_epoch_days(e).is_none()
        {
            return Err(Error::InvalidInput(format!(
                "invalid ended_at ISO date: {e}"
            )));
        }

        let slugs_json = serde_json::to_string(&req.target_slugs)?;
        let tags_json = serde_json::to_string(&req.target_tags)?;
        let cat_str = catalyst_category_to_str(req.category);
        let notes = req
            .notes
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let now = epoch_now();

        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute(
            "
            INSERT INTO catalyst_occurrences (
                catalyst_key, title, category, target_slugs_json, target_tags_json,
                started_at, ended_at, source, notes, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'manual', ?8, ?9)
            ON CONFLICT(catalyst_key, started_at, source) DO UPDATE SET
                title = excluded.title,
                category = excluded.category,
                target_slugs_json = excluded.target_slugs_json,
                target_tags_json = excluded.target_tags_json,
                ended_at = excluded.ended_at,
                notes = excluded.notes
            ",
            params![
                catalyst_key,
                title,
                cat_str,
                slugs_json,
                tags_json,
                started_at,
                ended_at,
                notes,
                now
            ],
        )?;
        let occ = tx.query_row(
            "
            SELECT id, catalyst_key, title, category, target_slugs_json,
                   target_tags_json, started_at, ended_at, source, notes, created_at
            FROM catalyst_occurrences
            WHERE catalyst_key = ?1 AND started_at = ?2 AND source = 'manual'
            ",
            params![catalyst_key, started_at],
            row_to_catalyst_occurrence,
        )?;
        tx.commit()?;
        Ok(occ)
    }

    pub fn delete_catalyst_occurrence(&self, id: i64) -> Result<bool> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let removed = conn.execute("DELETE FROM catalyst_occurrences WHERE id = ?1", params![id])?;
        Ok(removed > 0)
    }

    pub fn list_owned_items(&self) -> Result<Vec<crate::farm::OwnedItemEntry>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT url_name, quantity, updated_at FROM owned_items WHERE quantity > 0 ORDER BY url_name ASC",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(crate::farm::OwnedItemEntry {
                    url_name: row.get(0)?,
                    quantity: row.get(1)?,
                    updated_at: row.get(2)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_owned_quantity(&self, url_name: &str, quantity: i64) -> Result<crate::farm::OwnedItemEntry> {
        let slug = url_name.trim().to_ascii_lowercase();
        if slug.is_empty() {
            return Err(Error::InvalidInput("url_name cannot be empty".to_string()));
        }
        let now = epoch_now();
        let conn = self.conn.lock().expect("store mutex poisoned");
        if quantity <= 0 {
            conn.execute("DELETE FROM owned_items WHERE url_name = ?1", params![slug])?;
            return Ok(crate::farm::OwnedItemEntry {
                url_name: slug,
                quantity: 0,
                updated_at: now,
            });
        }
        conn.execute(
            "
            INSERT INTO owned_items (url_name, quantity, updated_at)
            VALUES (?1, ?2, ?3)
            ON CONFLICT(url_name) DO UPDATE SET
                quantity = excluded.quantity,
                updated_at = excluded.updated_at
            ",
            params![slug, quantity, now],
        )?;
        Ok(crate::farm::OwnedItemEntry {
            url_name: slug,
            quantity,
            updated_at: now,
        })
    }

    pub fn upsert_synced_catalysts(&self, rows: &[SeedCatalystRow]) -> Result<usize> {
        let now = epoch_now();
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        let mut count = 0usize;
        {
            let mut stmt = tx.prepare(
                "
                INSERT INTO catalyst_occurrences (
                    catalyst_key, title, category, target_slugs_json, target_tags_json,
                    started_at, ended_at, source, notes, created_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                ON CONFLICT(catalyst_key, started_at, source) DO UPDATE SET
                    title = excluded.title,
                    category = excluded.category,
                    target_slugs_json = excluded.target_slugs_json,
                    target_tags_json = excluded.target_tags_json,
                    ended_at = COALESCE(excluded.ended_at, catalyst_occurrences.ended_at),
                    notes = COALESCE(excluded.notes, catalyst_occurrences.notes)
                WHERE catalyst_occurrences.source != 'manual'
                ",
            )?;
            for row in rows {
                if row.source == "manual"
                    || !matches!(row.source.as_str(), "seed" | "worldstate" | "steam_news")
                {
                    continue;
                }
                let slugs_json = serde_json::to_string(&row.target_slugs)?;
                let tags_json = serde_json::to_string(&row.target_tags)?;
                let cat_str = catalyst_category_to_str(row.category);
                stmt.execute(params![
                    row.catalyst_key,
                    row.title,
                    cat_str,
                    slugs_json,
                    tags_json,
                    row.started_at,
                    row.ended_at,
                    row.source,
                    row.notes,
                    now
                ])?;
                count += 1;
            }
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn get_external_feed_cache(&self, feed_key: &str) -> Result<Option<(i64, String)>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let row = conn
            .query_row(
                "SELECT fetched_at, payload_json FROM external_feed_cache WHERE feed_key = ?1",
                params![feed_key],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn save_external_feed_cache(
        &self,
        feed_key: &str,
        fetched_at: i64,
        payload_json: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        conn.execute(
            "
            INSERT OR REPLACE INTO external_feed_cache (feed_key, fetched_at, payload_json)
            VALUES (?1, ?2, ?3)
            ",
            params![feed_key, fetched_at, payload_json],
        )?;
        Ok(())
    }

    pub fn load_catalyst_statuses(&self, now_epoch: i64) -> Result<Vec<RecurrenceStatus>> {
        let occurrences = self.list_catalyst_occurrences()?;
        let medians = default_fallback_medians();
        Ok(compute_recurrence_status(&occurrences, now_epoch, &medians))
    }

    // ---- P3.3: Idempotent Historical Stats Archive Importer ----

    pub fn import_historical_stats_csv(
        &self,
        csv_data: &str,
        default_url_name: Option<&str>,
    ) -> Result<HistoricalImportReport> {
        let mut lines = csv_data
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty());
        let Some(header_line) = lines.next() else {
            return Ok(HistoricalImportReport::default());
        };
        let headers: Vec<String> = parse_csv_line(header_line)
            .into_iter()
            .map(|h| h.trim().to_ascii_lowercase())
            .collect();
        let col_idx: HashMap<String, usize> = headers
            .iter()
            .enumerate()
            .map(|(i, h)| (h.clone(), i))
            .collect();

        if !col_idx.contains_key("datetime") {
            return Err(Error::InvalidInput(
                "CSV header must contain 'datetime' column".to_string(),
            ));
        }

        let mut rows = Vec::new();
        for line in lines {
            let fields = parse_csv_line(line);
            let get = |name: &str| -> Option<&str> {
                col_idx
                    .get(name)
                    .and_then(|&idx| fields.get(idx))
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
            };

            let Some(datetime) = get("datetime").map(str::to_string) else {
                continue;
            };
            let url_name = get("url_name")
                .or(default_url_name.map(str::trim).filter(|s| !s.is_empty()))
                .ok_or_else(|| {
                    Error::InvalidInput(
                        "url_name missing from CSV row and no default_url_name provided"
                            .to_string(),
                    )
                })?
                .to_string();

            let source = get("source").unwrap_or("closed").to_string();
            let window = get("window").unwrap_or("90days").to_string();
            let order_type = get("order_type").unwrap_or("closed").to_string();
            let mod_rank = get("mod_rank")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(-1);

            rows.push(HistoricalStatInsertRow {
                url_name,
                source,
                window,
                datetime,
                order_type,
                mod_rank,
                volume: get("volume").and_then(|v| v.parse::<i64>().ok()),
                min_price: get("min_price").and_then(|v| v.parse::<f64>().ok()),
                max_price: get("max_price").and_then(|v| v.parse::<f64>().ok()),
                open_price: get("open_price").and_then(|v| v.parse::<f64>().ok()),
                closed_price: get("closed_price").and_then(|v| v.parse::<f64>().ok()),
                avg_price: get("avg_price").and_then(|v| v.parse::<f64>().ok()),
                wa_price: get("wa_price").and_then(|v| v.parse::<f64>().ok()),
                median: get("median").and_then(|v| v.parse::<f64>().ok()),
                moving_avg: get("moving_avg").and_then(|v| v.parse::<f64>().ok()),
            });
        }

        self.insert_historical_stat_rows(&rows)
    }

    pub fn import_historical_stats_json(
        &self,
        json_data: &str,
        default_url_name: Option<&str>,
    ) -> Result<HistoricalImportReport> {
        let default_slug = default_url_name
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let val: serde_json::Value = serde_json::from_str(json_data)?;

        let mut rows = Vec::new();
        if let Some(arr) = val.as_array() {
            for item in arr {
                let parsed: HistoricalStatJsonRow = serde_json::from_value(item.clone())?;
                rows.push(parsed.into_insert_row(default_slug)?);
            }
        } else if val.get("points").is_some() {
            let bundle: HistoricalStatBundleJson = serde_json::from_value(val)?;
            let bundle_slug = bundle
                .url_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(default_slug);
            for pt in bundle.points {
                rows.push(pt.into_insert_row(bundle_slug)?);
            }
        } else if val.get("statistics_closed").is_some() || val.get("statistics_live").is_some() {
            let url_name = default_slug.ok_or_else(|| {
                Error::InvalidInput(
                    "default_url_name is required when importing WFM statistics payload JSON"
                        .to_string(),
                )
            })?;
            let payload: ApiStatsPayload = serde_json::from_value(val)?;
            let count = self.save_statistics(url_name, &payload)?;
            return Ok(HistoricalImportReport {
                rows_imported: count,
                url_names: if count > 0 {
                    vec![url_name.to_string()]
                } else {
                    Vec::new()
                },
            });
        } else {
            return Err(Error::InvalidInput(
                "unrecognized historical stats JSON format".to_string(),
            ));
        }

        self.insert_historical_stat_rows(&rows)
    }

    fn insert_historical_stat_rows(
        &self,
        rows: &[HistoricalStatInsertRow],
    ) -> Result<HistoricalImportReport> {
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        let mut slugs = BTreeSet::new();
        {
            let mut stmt = tx.prepare(
                "
                INSERT OR REPLACE INTO stats (
                    url_name, source, window, datetime, order_type, mod_rank,
                    volume, min_price, max_price, open_price, closed_price,
                    avg_price, wa_price, median, moving_avg
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ",
            )?;
            for row in rows {
                stmt.execute(params![
                    row.url_name,
                    row.source,
                    row.window,
                    row.datetime,
                    row.order_type,
                    row.mod_rank,
                    row.volume,
                    row.min_price,
                    row.max_price,
                    row.open_price,
                    row.closed_price,
                    row.avg_price,
                    row.wa_price,
                    row.median,
                    row.moving_avg,
                ])?;
                slugs.insert(row.url_name.clone());
            }
        }
        tx.commit()?;
        Ok(HistoricalImportReport {
            rows_imported: rows.len(),
            url_names: slugs.into_iter().collect(),
        })
    }
}

struct HistoricalStatInsertRow {
    url_name: String,
    source: String,
    window: String,
    datetime: String,
    order_type: String,
    mod_rank: i64,
    volume: Option<i64>,
    min_price: Option<f64>,
    max_price: Option<f64>,
    open_price: Option<f64>,
    closed_price: Option<f64>,
    avg_price: Option<f64>,
    wa_price: Option<f64>,
    median: Option<f64>,
    moving_avg: Option<f64>,
}

#[derive(serde::Deserialize)]
struct HistoricalStatJsonRow {
    #[serde(default)]
    url_name: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    window: Option<String>,
    datetime: String,
    #[serde(default)]
    order_type: Option<String>,
    #[serde(default)]
    mod_rank: Option<i64>,
    #[serde(default)]
    volume: Option<i64>,
    #[serde(default)]
    min_price: Option<f64>,
    #[serde(default)]
    max_price: Option<f64>,
    #[serde(default)]
    open_price: Option<f64>,
    #[serde(default)]
    closed_price: Option<f64>,
    #[serde(default)]
    avg_price: Option<f64>,
    #[serde(default)]
    wa_price: Option<f64>,
    #[serde(default)]
    median: Option<f64>,
    #[serde(default)]
    moving_avg: Option<f64>,
}

impl HistoricalStatJsonRow {
    fn into_insert_row(self, default_url_name: Option<&str>) -> Result<HistoricalStatInsertRow> {
        let url_name = self
            .url_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(default_url_name)
            .ok_or_else(|| {
                Error::InvalidInput(
                    "url_name missing from JSON stat row and no default_url_name provided"
                        .to_string(),
                )
            })?
            .to_string();

        Ok(HistoricalStatInsertRow {
            url_name,
            source: self
                .source
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "closed".to_string()),
            window: self
                .window
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "90days".to_string()),
            datetime: self.datetime,
            order_type: self
                .order_type
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "closed".to_string()),
            mod_rank: self.mod_rank.unwrap_or(-1),
            volume: self.volume,
            min_price: self.min_price,
            max_price: self.max_price,
            open_price: self.open_price,
            closed_price: self.closed_price,
            avg_price: self.avg_price,
            wa_price: self.wa_price,
            median: self.median,
            moving_avg: self.moving_avg,
        })
    }
}

#[derive(serde::Deserialize)]
struct HistoricalStatBundleJson {
    #[serde(default)]
    url_name: Option<String>,
    points: Vec<HistoricalStatJsonRow>,
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn seed_catalysts_ignore_conn(conn: &mut Connection, rows: &[SeedCatalystRow]) -> Result<()> {
    let now = epoch_now();
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare(
            "
            INSERT OR IGNORE INTO catalyst_occurrences (
                catalyst_key, title, category, target_slugs_json, target_tags_json,
                started_at, ended_at, source, notes, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'seed', ?8, ?9)
            ",
        )?;
        for row in rows {
            let slugs_json = serde_json::to_string(&row.target_slugs)?;
            let tags_json = serde_json::to_string(&row.target_tags)?;
            let cat_str = catalyst_category_to_str(row.category);
            stmt.execute(params![
                row.catalyst_key,
                row.title,
                cat_str,
                slugs_json,
                tags_json,
                row.started_at,
                row.ended_at,
                row.notes,
                now
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

fn row_to_trade_log_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<TradeLogEntry> {
    let strategy_str: String = row.get(4)?;
    let buy_plat: i64 = row.get(5)?;
    let sell_plat: i64 = row.get(6)?;
    let quantity: i64 = row.get(7)?;
    let profit_plat = (sell_plat - buy_plat) * quantity;
    let roi_pct = if buy_plat > 0 {
        (sell_plat - buy_plat) as f64 / buy_plat as f64 * 100.0
    } else {
        0.0
    };
    Ok(TradeLogEntry {
        id: row.get(0)?,
        url_name: row.get(1)?,
        item_name: row.get(2)?,
        variant_label: row.get(3)?,
        strategy: trade_strategy_from_str(&strategy_str),
        buy_plat,
        sell_plat,
        quantity,
        profit_plat,
        roi_pct,
        notes: row.get(8)?,
        closed_at: row.get(9)?,
    })
}

fn row_to_catalyst_occurrence(row: &rusqlite::Row<'_>) -> rusqlite::Result<CatalystOccurrence> {
    let cat_str: String = row.get(3)?;
    let slugs_json: Option<String> = row.get(4)?;
    let tags_json: Option<String> = row.get(5)?;
    Ok(CatalystOccurrence {
        id: row.get(0)?,
        catalyst_key: row.get(1)?,
        title: row.get(2)?,
        category: catalyst_category_from_str(&cat_str),
        target_slugs: parse_tags_json(slugs_json),
        target_tags: parse_tags_json(tags_json),
        started_at: row.get(6)?,
        ended_at: row.get(7)?,
        source: row.get(8)?,
        notes: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn row_to_market_order(row: &rusqlite::Row<'_>) -> rusqlite::Result<MarketOrder> {
    let order_type_str: String = row.get(2)?;
    let visible_i: i64 = row.get(10)?;
    let user_status_str: String = row.get(11)?;
    let crossplay_i: i64 = row.get(14)?;
    Ok(MarketOrder {
        id: row.get(0)?,
        url_name: row.get(1)?,
        order_type: order_side_from_str(&order_type_str),
        platinum: row.get(3)?,
        quantity: row.get(4)?,
        per_trade: row.get::<_, i64>(5)?.max(1),
        rank: row.get(6)?,
        subtype: row.get(7)?,
        amber_stars: row.get(8)?,
        cyan_stars: row.get(9)?,
        visible: visible_i != 0,
        user_status: user_status_from_str(&user_status_str),
        ingame_name: row.get(12)?,
        platform: row.get(13)?,
        crossplay: crossplay_i != 0,
        reputation: row.get(15)?,
        updated_at: row.get(16)?,
    })
}

fn row_to_watchlist_status(row: &rusqlite::Row<'_>) -> rusqlite::Result<WatchlistItemStatus> {
    let url_name: String = row.get(0)?;
    let item_name: Option<String> = row.get(1)?;
    let category: String = row.get(2)?;
    let tags_json: Option<String> = row.get(3)?;
    let added_at: i64 = row.get(4)?;
    let last_scanned_at: Option<i64> = row.get(5)?;
    let order_count: i64 = row.get(6)?;
    let tags = parse_tags_json(tags_json);
    let is_set = is_set_item(&url_name, &tags);
    Ok(WatchlistItemStatus {
        url_name,
        item_name,
        category,
        tags,
        is_set,
        added_at,
        last_scanned_at,
        order_count: order_count.max(0) as usize,
    })
}
