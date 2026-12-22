use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Deserialize;

use crate::Result;
use crate::models::{
    CatalystCategory, CatalystOccurrence, CatalystRefreshReport, CyclePhase, RecurrenceHint,
    RecurrenceStatus,
};
use crate::store::{MarketStore, epoch_now};

pub const DEFAULT_CATALYSTS_TOML: &str = include_str!("../../../data/catalysts.toml");
pub const DEFAULT_WORLDSTATE_URL: &str = "https://content.warframe.com/dynamic/worldState.php";
pub const DEFAULT_STEAM_NEWS_URL: &str =
    "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid=230410&count=20&format=json";
pub const CATALYST_FEED_TTL_SECS: u64 = 21_600; // 6 hours

#[derive(Debug, Clone)]
pub struct ExternalFeedUrls {
    pub worldstate_url: String,
    pub steam_news_url: String,
}

impl Default for ExternalFeedUrls {
    fn default() -> Self {
        Self {
            worldstate_url: DEFAULT_WORLDSTATE_URL.to_string(),
            steam_news_url: DEFAULT_STEAM_NEWS_URL.to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalystDefinition {
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    #[serde(default)]
    pub target_slugs: Vec<String>,
    #[serde(default)]
    pub target_tags: Vec<String>,
    #[serde(default)]
    pub fallback_median_days: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SeedOccurrenceToml {
    pub catalyst_key: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub category: Option<CatalystCategory>,
    #[serde(default)]
    pub target_slugs: Option<Vec<String>>,
    #[serde(default)]
    pub target_tags: Option<Vec<String>>,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CatalystsTomlFile {
    #[serde(default)]
    pub catalysts: Vec<CatalystDefinition>,
    #[serde(default)]
    pub occurrences: Vec<SeedOccurrenceToml>,
}

#[derive(Debug, Clone)]
pub struct SeedCatalystRow {
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    pub target_slugs: Vec<String>,
    pub target_tags: Vec<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub source: String,
    pub notes: Option<String>,
}

pub fn load_default_catalysts_toml() -> String {
    let path = std::path::Path::new("data/catalysts.toml");
    if let Ok(contents) = std::fs::read_to_string(path)
        && !contents.trim().is_empty()
    {
        return contents;
    }
    DEFAULT_CATALYSTS_TOML.to_string()
}

pub fn parse_catalysts_toml(
    raw: &str,
) -> Result<(HashMap<String, CatalystDefinition>, Vec<SeedCatalystRow>)> {
    let parsed: CatalystsTomlFile = toml::from_str(raw)?;
    let mut defs = HashMap::new();
    for def in parsed.catalysts {
        defs.insert(def.catalyst_key.clone(), def);
    }

    let mut rows = Vec::with_capacity(parsed.occurrences.len());
    for occ in parsed.occurrences {
        let def = defs.get(&occ.catalyst_key);
        let title = occ
            .title
            .or_else(|| def.map(|d| d.title.clone()))
            .unwrap_or_else(|| occ.catalyst_key.clone());
        let category = occ
            .category
            .or_else(|| def.map(|d| d.category))
            .unwrap_or(CatalystCategory::Operation);
        let target_slugs = occ
            .target_slugs
            .or_else(|| def.map(|d| d.target_slugs.clone()))
            .unwrap_or_default();
        let target_tags = occ
            .target_tags
            .or_else(|| def.map(|d| d.target_tags.clone()))
            .unwrap_or_default();
        rows.push(SeedCatalystRow {
            catalyst_key: occ.catalyst_key,
            title,
            category,
            target_slugs,
            target_tags,
            started_at: occ.started_at,
            ended_at: occ.ended_at,
            source: "seed".to_string(),
            notes: occ.notes,
        });
    }

    Ok((defs, rows))
}

pub fn default_fallback_medians() -> HashMap<String, i64> {
    let raw = load_default_catalysts_toml();
    let Ok((defs, _)) = parse_catalysts_toml(&raw) else {
        return HashMap::new();
    };
    defs.into_iter()
        .filter_map(|(k, d)| d.fallback_median_days.filter(|&m| m > 0).map(|m| (k, m)))
        .collect()
}

pub fn default_catalyst_definitions() -> HashMap<String, CatalystDefinition> {
    let raw = load_default_catalysts_toml();
    parse_catalysts_toml(&raw)
        .map(|(defs, _)| defs)
        .unwrap_or_default()
}

/// Parses an ISO date (`YYYY-MM-DD` or RFC3339 timestamp) into Unix epoch days.
pub fn parse_iso_epoch_days(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp().div_euclid(86_400));
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let dt = date.and_hms_opt(0, 0, 0)?.and_utc();
        return Some(dt.timestamp().div_euclid(86_400));
    }
    if trimmed.len() >= 10
        && let Ok(date) = NaiveDate::parse_from_str(&trimmed[..10], "%Y-%m-%d")
    {
        let dt = date.and_hms_opt(0, 0, 0)?.and_utc();
        return Some(dt.timestamp().div_euclid(86_400));
    }
    None
}

fn classify_phase(maturity: Option<f64>) -> CyclePhase {
    match maturity {
        None => CyclePhase::Unknown,
        Some(m) if !m.is_finite() => CyclePhase::Unknown,
        Some(m) if m < 0.30 => CyclePhase::PostEventTrough,
        Some(m) if m < 0.80 => CyclePhase::MidCycle,
        Some(m) if m < 1.00 => CyclePhase::Approaching,
        Some(_) => CyclePhase::Overdue,
    }
}

pub fn compute_recurrence_status(
    occurrences: &[CatalystOccurrence],
    now_epoch: i64,
    fallback_medians: &HashMap<String, i64>,
) -> Vec<RecurrenceStatus> {
    let now_days = now_epoch.div_euclid(86_400);
    let mut grouped: BTreeMap<String, Vec<&CatalystOccurrence>> = BTreeMap::new();
    for occ in occurrences {
        grouped
            .entry(occ.catalyst_key.clone())
            .or_default()
            .push(occ);
    }

    let mut statuses = Vec::with_capacity(grouped.len());
    for (catalyst_key, mut group) in grouped {
        group.sort_by(|a, b| {
            let da = parse_iso_epoch_days(&a.started_at);
            let db = parse_iso_epoch_days(&b.started_at);
            da.cmp(&db)
                .then_with(|| a.started_at.cmp(&b.started_at))
                .then_with(|| a.id.cmp(&b.id))
        });

        let parsed_starts: Vec<i64> = group
            .iter()
            .filter_map(|o| parse_iso_epoch_days(&o.started_at))
            .collect();

        let mut intervals: Vec<i64> = parsed_starts
            .windows(2)
            .filter_map(|w| {
                let diff = w[1] - w[0];
                if diff > 0 { Some(diff) } else { None }
            })
            .collect();

        let (min_interval_days, median_interval_days, max_interval_days) = if intervals.is_empty() {
            (
                None,
                fallback_medians
                    .get(&catalyst_key)
                    .copied()
                    .filter(|&m| m > 0),
                None,
            )
        } else {
            intervals.sort_unstable();
            let min_v = intervals[0];
            let max_v = intervals[intervals.len() - 1];
            let med_v = if intervals.len() % 2 == 1 {
                intervals[intervals.len() / 2]
            } else {
                let mid = intervals.len() / 2;
                (intervals[mid - 1] + intervals[mid]) / 2
            };
            (Some(min_v), Some(med_v), Some(max_v))
        };

        let latest = group[group.len() - 1];
        let ref_date = latest
            .ended_at
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&latest.started_at);
        let days_since_last = parse_iso_epoch_days(ref_date)
            .map(|ref_days| (now_days - ref_days).max(0))
            .unwrap_or(0);

        let cycle_maturity = median_interval_days
            .filter(|&m| m > 0)
            .map(|m| days_since_last as f64 / m as f64);
        let phase = classify_phase(cycle_maturity);

        let mut slug_seen = HashSet::new();
        let mut target_slugs = Vec::new();
        let mut tag_seen = HashSet::new();
        let mut target_tags = Vec::new();
        for occ in &group {
            for slug in &occ.target_slugs {
                let s = slug.trim();
                if !s.is_empty() && slug_seen.insert(s.to_lowercase()) {
                    target_slugs.push(s.to_string());
                }
            }
            for tag in &occ.target_tags {
                let t = tag.trim();
                if !t.is_empty() && tag_seen.insert(t.to_lowercase()) {
                    target_tags.push(t.to_string());
                }
            }
        }

        statuses.push(RecurrenceStatus {
            catalyst_key,
            title: latest.title.clone(),
            category: latest.category,
            target_slugs,
            target_tags,
            last_started_at: latest.started_at.clone(),
            last_ended_at: latest.ended_at.clone(),
            occurrence_count: group.len(),
            days_since_last,
            min_interval_days,
            median_interval_days,
            max_interval_days,
            cycle_maturity,
            phase,
        });
    }

    statuses.sort_by(|a, b| {
        let ma = a.cycle_maturity.unwrap_or(-1.0);
        let mb = b.cycle_maturity.unwrap_or(-1.0);
        mb.total_cmp(&ma)
            .then_with(|| b.days_since_last.cmp(&a.days_since_last))
            .then_with(|| a.catalyst_key.cmp(&b.catalyst_key))
    });

    statuses
}

pub fn match_recurrence_hints(
    url_name: &str,
    tags: &[String],
    statuses: &[RecurrenceStatus],
) -> Vec<RecurrenceHint> {
    let mut matched: Vec<&RecurrenceStatus> = statuses
        .iter()
        .filter(|s| {
            s.target_slugs
                .iter()
                .any(|slug| slug.eq_ignore_ascii_case(url_name))
                || s.target_tags
                    .iter()
                    .any(|tt| tags.iter().any(|t| t.eq_ignore_ascii_case(tt)))
        })
        .collect();

    matched.sort_by(|a, b| {
        let ma = a.cycle_maturity.unwrap_or(-1.0);
        let mb = b.cycle_maturity.unwrap_or(-1.0);
        mb.total_cmp(&ma)
            .then_with(|| b.days_since_last.cmp(&a.days_since_last))
            .then_with(|| a.catalyst_key.cmp(&b.catalyst_key))
    });

    matched
        .into_iter()
        .take(2)
        .map(|s| RecurrenceHint {
            catalyst_key: s.catalyst_key.clone(),
            title: s.title.clone(),
            category: s.category,
            days_since_last: s.days_since_last,
            cycle_maturity: s.cycle_maturity,
            phase: s.phase,
        })
        .collect()
}

fn format_epoch_date(secs: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(secs, 0).map(|dt| dt.format("%Y-%m-%d").to_string())
}

fn parse_worldstate_date(val: Option<&serde_json::Value>) -> Option<String> {
    let v = val?;
    if let Some(s) = v.as_str() {
        let days = parse_iso_epoch_days(s)?;
        return format_epoch_date(days * 86_400);
    }
    if let Some(n) = v.as_i64() {
        let secs = if n.abs() > 10_000_000_000 {
            n / 1000
        } else {
            n
        };
        return format_epoch_date(secs);
    }
    if let Some(obj) = v.as_object() {
        if let Some(inner) = obj.get("$date") {
            if let Some(num_long) = inner.get("$numberLong") {
                if let Some(s) = num_long.as_str()
                    && let Ok(ms) = s.parse::<i64>()
                {
                    return format_epoch_date(ms.div_euclid(1000));
                }
                if let Some(ms) = num_long.as_i64() {
                    return format_epoch_date(ms.div_euclid(1000));
                }
            }
            return parse_worldstate_date(Some(inner));
        }
        if let Some(num_long) = obj.get("$numberLong") {
            return parse_worldstate_date(Some(num_long));
        }
    }
    None
}

fn classify_text_catalyst(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    if lower.contains("plague star") {
        Some("plague_star")
    } else if lower.contains("belly of the beast") {
        Some("belly_of_the_beast")
    } else if lower.contains("tennocon") {
        Some("tennocon_baro")
    } else if lower.contains("naberus") {
        Some("nights_of_naberus")
    } else if lower.contains("star days") {
        Some("star_days")
    } else if lower.contains("prime resurgence") {
        Some("prime_resurgence")
    } else if lower.contains("prime access") {
        Some("prime_access_cycle")
    } else if lower.contains("baro ki'teer") || lower.contains("baro kiteer") || lower.contains("void trader") {
        Some("baro_kiteer")
    } else if lower.contains("mainline") || lower.contains("riven disposition") {
        Some("mainline_update")
    } else {
        None
    }
}

fn build_synced_row(
    key: &str,
    defs: &HashMap<String, CatalystDefinition>,
    started_at: String,
    ended_at: Option<String>,
    source: &str,
    notes: Option<String>,
) -> SeedCatalystRow {
    let def = defs.get(key);
    SeedCatalystRow {
        catalyst_key: key.to_string(),
        title: def
            .map(|d| d.title.clone())
            .unwrap_or_else(|| key.to_string()),
        category: def
            .map(|d| d.category)
            .unwrap_or(CatalystCategory::Operation),
        target_slugs: def.map(|d| d.target_slugs.clone()).unwrap_or_default(),
        target_tags: def.map(|d| d.target_tags.clone()).unwrap_or_default(),
        started_at,
        ended_at,
        source: source.to_string(),
        notes,
    }
}

pub fn parse_worldstate_json(
    raw: &str,
    defs: &HashMap<String, CatalystDefinition>,
) -> Result<Vec<SeedCatalystRow>> {
    let value: serde_json::Value = serde_json::from_str(raw)?;
    let mut rows = Vec::new();

    if let Some(traders) = value.get("VoidTraders").and_then(|v| v.as_array()) {
        for trader in traders {
            if let Some(started_at) = parse_worldstate_date(trader.get("Activation")) {
                let ended_at = parse_worldstate_date(trader.get("Expiry"));
                let node = trader.get("Node").and_then(|v| v.as_str());
                rows.push(build_synced_row(
                    "baro_kiteer",
                    defs,
                    started_at,
                    ended_at,
                    "worldstate",
                    node.map(|n| format!("Worldstate VoidTrader ({n})")),
                ));
            }
        }
    }

    for field in ["PrimeVaultTraders", "VaultTraders"] {
        if let Some(traders) = value.get(field).and_then(|v| v.as_array()) {
            for trader in traders {
                if let Some(started_at) = parse_worldstate_date(trader.get("Activation")) {
                    let ended_at = parse_worldstate_date(trader.get("Expiry"));
                    rows.push(build_synced_row(
                        "prime_resurgence",
                        defs,
                        started_at,
                        ended_at,
                        "worldstate",
                        Some("Worldstate Prime Resurgence".to_string()),
                    ));
                }
            }
        }
    }

    for field in ["Events", "Goals"] {
        if let Some(events) = value.get(field).and_then(|v| v.as_array()) {
            for ev in events {
                let desc = ev
                    .get("Desc")
                    .or_else(|| ev.get("ToolTip"))
                    .or_else(|| ev.get("Tag"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if let Some(key) = classify_text_catalyst(desc)
                    && let Some(started_at) = parse_worldstate_date(ev.get("Activation"))
                {
                    let ended_at = parse_worldstate_date(ev.get("Expiry"));
                    rows.push(build_synced_row(
                        key,
                        defs,
                        started_at,
                        ended_at,
                        "worldstate",
                        Some(format!("Worldstate: {desc}")),
                    ));
                }
            }
        }
    }

    Ok(rows)
}

pub fn parse_steam_news_json(
    raw: &str,
    defs: &HashMap<String, CatalystDefinition>,
) -> Result<Vec<SeedCatalystRow>> {
    let value: serde_json::Value = serde_json::from_str(raw)?;
    let mut rows = Vec::new();
    let Some(items) = value
        .get("appnews")
        .and_then(|a| a.get("newsitems"))
        .and_then(|n| n.as_array())
    else {
        return Ok(rows);
    };

    for item in items {
        let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let contents = item.get("contents").and_then(|v| v.as_str()).unwrap_or("");
        let combined = format!("{title}\n{contents}");
        let Some(key) = classify_text_catalyst(&combined) else {
            continue;
        };
        let Some(ts) = item.get("date").and_then(|v| v.as_i64()) else {
            continue;
        };
        let Some(started_at) = format_epoch_date(ts) else {
            continue;
        };
        rows.push(build_synced_row(
            key,
            defs,
            started_at,
            None,
            "steam_news",
            if title.is_empty() {
                None
            } else {
                Some(title.to_string())
            },
        ));
    }

    Ok(rows)
}

pub async fn refresh_catalyst_feeds(
    store: &MarketStore,
    urls: &ExternalFeedUrls,
    force: bool,
) -> Result<CatalystRefreshReport> {
    let now = epoch_now();
    let ws_cached = store.get_external_feed_cache("worldstate")?;
    let steam_cached = store.get_external_feed_cache("steam_news")?;

    let ws_fresh = !force
        && ws_cached
            .as_ref()
            .is_some_and(|(ts, _)| now.saturating_sub(*ts) < CATALYST_FEED_TTL_SECS as i64);
    let steam_fresh = !force
        && steam_cached
            .as_ref()
            .is_some_and(|(ts, _)| now.saturating_sub(*ts) < CATALYST_FEED_TTL_SECS as i64);

    if ws_fresh && steam_fresh {
        return Ok(CatalystRefreshReport {
            synced_occurrences: 0,
            used_cache: true,
            warnings: Vec::new(),
            refreshed_at: now,
        });
    }

    let client = reqwest::Client::builder()
        .user_agent(crate::client::DEFAULT_USER_AGENT)
        .timeout(Duration::from_secs(10))
        .build()?;

    let defs = default_catalyst_definitions();
    let mut synced = Vec::new();
    let mut warnings = Vec::new();

    if !ws_fresh {
        match client.get(&urls.worldstate_url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(body) => {
                    store.save_external_feed_cache("worldstate", now, &body)?;
                    match parse_worldstate_json(&body, &defs) {
                        Ok(mut rows) => synced.append(&mut rows),
                        Err(e) => warnings.push(format!("worldstate parse warning: {e}")),
                    }
                }
                Err(e) => warnings.push(format!("worldstate read warning: {e}")),
            },
            Ok(resp) => warnings.push(format!("worldstate HTTP {}", resp.status())),
            Err(e) => warnings.push(format!("worldstate fetch warning: {e}")),
        }
    }

    if !steam_fresh {
        match client.get(&urls.steam_news_url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(body) => {
                    store.save_external_feed_cache("steam_news", now, &body)?;
                    match parse_steam_news_json(&body, &defs) {
                        Ok(mut rows) => synced.append(&mut rows),
                        Err(e) => warnings.push(format!("steam_news parse warning: {e}")),
                    }
                }
                Err(e) => warnings.push(format!("steam_news read warning: {e}")),
            },
            Ok(resp) => warnings.push(format!("steam_news HTTP {}", resp.status())),
            Err(e) => warnings.push(format!("steam_news fetch warning: {e}")),
        }
    }

    let synced_occurrences = store.upsert_synced_catalysts(&synced)?;

    Ok(CatalystRefreshReport {
        synced_occurrences,
        used_cache: false,
        warnings,
        refreshed_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn occ(key: &str, started: &str, ended: Option<&str>, source: &str) -> CatalystOccurrence {
        CatalystOccurrence {
            id: 1,
            catalyst_key: key.to_string(),
            title: key.to_string(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".to_string()],
            target_tags: vec!["arcane_enhancement".to_string()],
            started_at: started.to_string(),
            ended_at: ended.map(str::to_string),
            source: source.to_string(),
            notes: None,
            created_at: 0,
        }
    }

    #[test]
    fn test_recurrence_status_intervals_phases_and_future_clamp() {
        let now_epoch = NaiveDate::from_ymd_opt(2026, 12, 21)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();

        // Variable-interval event (e.g. Plague Star): starts 2020-01-01, 2021-01-01 (366d), 2022-07-01 (546d) -> median 456d
        // Ended 2022-07-15 -> > 1600 days ago => Overdue
        let plague = vec![
            occ("plague_star", "2020-01-01", Some("2020-01-14"), "seed"),
            occ("plague_star", "2021-01-01", Some("2021-01-14"), "seed"),
            occ("plague_star", "2022-07-01", Some("2022-07-15"), "seed"),
        ];
        // Active event ending in the future -> days_since_last clamped to 0 => PostEventTrough
        let active = vec![
            occ("baro_kiteer", "2026-12-06", Some("2026-12-08"), "seed"),
            occ("baro_kiteer", "2026-12-20", Some("2026-12-22"), "worldstate"),
        ];
        let mut all = plague;
        all.extend(active);

        let statuses = compute_recurrence_status(&all, now_epoch, &HashMap::new());
        let ps = statuses
            .iter()
            .find(|s| s.catalyst_key == "plague_star")
            .unwrap();
        assert_eq!(ps.min_interval_days, Some(366));
        assert_eq!(ps.median_interval_days, Some(456));
        assert_eq!(ps.max_interval_days, Some(546));
        assert_eq!(ps.phase, CyclePhase::Overdue);
        assert!(ps.cycle_maturity.unwrap() > 1.0);

        let baro = statuses
            .iter()
            .find(|s| s.catalyst_key == "baro_kiteer")
            .unwrap();
        assert_eq!(baro.days_since_last, 0);
        assert_eq!(baro.phase, CyclePhase::PostEventTrough);
    }

    #[test]
    fn test_default_catalysts_toml_parses_cleanly() {
        let (defs, rows) = parse_catalysts_toml(DEFAULT_CATALYSTS_TOML).unwrap();
        assert!(defs.contains_key("plague_star"));
        assert!(defs.contains_key("prime_resurgence"));
        assert!(defs.contains_key("baro_kiteer"));
        assert!(!rows.is_empty());

        let plague_rows: Vec<&SeedCatalystRow> = rows
            .iter()
            .filter(|r| r.catalyst_key == "plague_star")
            .collect();
        assert_eq!(plague_rows.len(), 7);
        assert!(plague_rows.iter().any(|r| r.started_at == "2025-09-10"));
        assert!(plague_rows.iter().any(|r| r.started_at == "2026-09-09"));

        let occurrences: Vec<CatalystOccurrence> = plague_rows
            .iter()
            .enumerate()
            .map(|(i, r)| CatalystOccurrence {
                id: (i + 1) as i64,
                catalyst_key: r.catalyst_key.clone(),
                title: r.title.clone(),
                category: r.category,
                target_slugs: r.target_slugs.clone(),
                target_tags: r.target_tags.clone(),
                started_at: r.started_at.clone(),
                ended_at: r.ended_at.clone(),
                source: r.source.clone(),
                notes: r.notes.clone(),
                created_at: 0,
            })
            .collect();
        let now_epoch = NaiveDate::from_ymd_opt(2026, 12, 21)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc()
            .timestamp();
        let statuses = compute_recurrence_status(&occurrences, now_epoch, &HashMap::new());
        assert_eq!(statuses.len(), 1);
        let ps = &statuses[0];
        assert_eq!(ps.occurrence_count, 7);
        assert_eq!(ps.min_interval_days, Some(308));
        assert_eq!(ps.median_interval_days, Some(542));
        assert_eq!(ps.max_interval_days, Some(790));
        assert_eq!(ps.days_since_last, 89);
        assert_eq!(ps.phase, CyclePhase::PostEventTrough);
    }
}
