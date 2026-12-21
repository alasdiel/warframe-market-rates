use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};

use crate::Result;
use crate::models::{
    ApiStatsPayload, CatalogItem, MarketOrder, OrderSide, PrimeSetRecipe, SeriesQuery, SetPart,
    StatPoint, UserStatus, WatchlistEntry, WatchlistItemStatus,
};
use crate::trends::summarize;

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
