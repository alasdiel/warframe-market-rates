use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, params};

use crate::Result;
use crate::models::{ApiStatsPayload, CatalogItem, SeriesQuery, StatPoint, WatchlistEntry};
use crate::trends::summarize;

/// Thread-safe SQLite store compatible with the Python CLI's `data/market.db` schema.
pub struct MarketStore {
    conn: Mutex<Connection>,
}

impl MarketStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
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
                url_name  TEXT PRIMARY KEY,
                id        TEXT,
                item_name TEXT NOT NULL,
                thumb     TEXT
            );
            ",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn save_catalog(&self, items: &[CatalogItem]) -> Result<usize> {
        let mut conn = self.conn.lock().expect("store mutex poisoned");
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO catalog (url_name, id, item_name, thumb) VALUES (?1, ?2, ?3, ?4)",
            )?;
            for item in items {
                stmt.execute(params![item.url_name, item.id, item.item_name, item.thumb])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    pub fn search_catalog(&self, query: &str, limit: usize) -> Result<Vec<CatalogItem>> {
        let conn = self.conn.lock().expect("store mutex poisoned");
        let pattern = format!("%{}%", query.to_lowercase());
        let mut stmt = conn.prepare(
            "
            SELECT url_name, id, item_name, thumb
            FROM catalog
            WHERE LOWER(item_name) LIKE ?1 OR LOWER(url_name) LIKE ?1
            ORDER BY item_name ASC
            LIMIT ?2
            ",
        )?;
        let rows = stmt
            .query_map(params![pattern, limit as i64], |row| {
                Ok(CatalogItem {
                    url_name: row.get(0)?,
                    id: row.get(1)?,
                    item_name: row.get(2)?,
                    thumb: row.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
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
