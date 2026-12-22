use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use wfm_core::store::epoch_now;
use wfm_core::{
    AnalyticsQuery, ArbitrageQuery, ArbitrageSort, AyatanEndoEntry, CatalystsResponse,
    DucatEfficiencyEntry, MarketOrder, MarketStore, OnlineScope, OrderSide, RankUpgradeOpportunity,
    RankUpgradeQuery, RelicRefinementSpread, ScanReport, SeriesQuery, SetArbitrageOpportunity,
    SpreadOpportunity, SpreadQuery, SpreadSort, StatPoint, TrendSummary, UserStatus,
    compute_arbitrage_opportunities, compute_ayatan_endo, compute_ducat_efficiency,
    compute_rank_upgrade_opportunities, compute_relic_refinement_spreads,
    compute_spread_opportunities, filter_orders, summarize,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticSiteMeta {
    pub ok: bool,
    pub static_mode: bool,
    pub generated_at: i64,
    pub rps: f64,
    pub user_agent: String,
    pub catalog_count: usize,
    pub scanned_items_count: usize,
    pub last_scan_report: Option<ScanReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticScopeTrades {
    pub spreads: Vec<SpreadOpportunity>,
    pub arbitrage: Vec<SetArbitrageOpportunity>,
    #[serde(default)]
    pub rank_upgrades: Vec<RankUpgradeOpportunity>,
    #[serde(default)]
    pub ducats: Vec<DucatEfficiencyEntry>,
    #[serde(default)]
    pub endo: Vec<AyatanEndoEntry>,
    #[serde(default)]
    pub relics: Vec<RelicRefinementSpread>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticTradesBundle {
    pub generated_at: i64,
    pub ingame: StaticScopeTrades,
    pub online: StaticScopeTrades,
    pub all: StaticScopeTrades,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticSeriesEntry {
    pub summary: TrendSummary,
    pub points: Vec<StatPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StaticItemBundle {
    pub url_name: String,
    pub fetched_at: Option<i64>,
    pub orders: Vec<MarketOrder>,
    pub available_ranks_90d: Vec<i64>,
    pub available_ranks_48h: Vec<i64>,
    #[serde(default)]
    pub available_ranks_365d: Vec<i64>,
    #[serde(default)]
    pub available_ranks_all: Vec<i64>,
    pub stats_90days: BTreeMap<i64, StaticSeriesEntry>,
    pub stats_48hours: BTreeMap<i64, StaticSeriesEntry>,
    #[serde(default)]
    pub stats_365days: BTreeMap<i64, StaticSeriesEntry>,
    #[serde(default)]
    pub stats_all: BTreeMap<i64, StaticSeriesEntry>,
}

fn is_safe_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn user_status_bucket(status: UserStatus) -> u8 {
    match status {
        UserStatus::InGame => 0,
        UserStatus::Online => 1,
        UserStatus::Offline => 2,
    }
}

fn cmp_buy_desc(a: &MarketOrder, b: &MarketOrder) -> Ordering {
    b.platinum
        .cmp(&a.platinum)
        .then_with(|| b.updated_at.cmp(&a.updated_at))
        .then_with(|| a.id.cmp(&b.id))
}

fn cmp_sell_asc(a: &MarketOrder, b: &MarketOrder) -> Ordering {
    a.platinum
        .cmp(&b.platinum)
        .then_with(|| b.updated_at.cmp(&a.updated_at))
        .then_with(|| a.id.cmp(&b.id))
}

#[derive(Eq, PartialEq, Hash)]
struct OrderBucketKey {
    status: u8,
    rank: i64,
    subtype: Option<String>,
    amber_stars: Option<i64>,
    cyan_stars: Option<i64>,
}

fn cap_orders_per_bucket(raw_orders: &[MarketOrder], cap: usize) -> Vec<MarketOrder> {
    let filtered = filter_orders(raw_orders, OnlineScope::All);
    let mut buys_by_bucket: HashMap<OrderBucketKey, Vec<MarketOrder>> = HashMap::new();
    let mut sells_by_bucket: HashMap<OrderBucketKey, Vec<MarketOrder>> = HashMap::new();

    for order in filtered {
        let key = OrderBucketKey {
            status: user_status_bucket(order.user_status),
            rank: order.rank,
            subtype: order
                .subtype
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            amber_stars: order.amber_stars,
            cyan_stars: order.cyan_stars,
        };
        match order.order_type {
            OrderSide::Buy => buys_by_bucket.entry(key).or_default().push(order),
            OrderSide::Sell => sells_by_bucket.entry(key).or_default().push(order),
        }
    }

    let mut out = Vec::new();
    for (_, mut list) in buys_by_bucket {
        list.sort_by(cmp_buy_desc);
        list.truncate(cap);
        out.extend(list);
    }
    for (_, mut list) in sells_by_bucket {
        list.sort_by(cmp_sell_asc);
        list.truncate(cap);
        out.extend(list);
    }
    out
}

fn compute_scope_trades(store: &MarketStore, scope: OnlineScope) -> wfm_core::Result<StaticScopeTrades> {
    let spread_query = SpreadQuery {
        status: scope,
        min_profit: i64::MIN / 2,
        min_roi: f64::NEG_INFINITY,
        min_orders: 1,
        tag: None,
        query: None,
        watchlist_only: false,
        sort: SpreadSort::Profit,
        limit: 500,
        qty: 1,
    };
    let spreads = compute_spread_opportunities(store, &spread_query)?;

    let arb_profit_query = ArbitrageQuery {
        status: scope,
        min_profit: i64::MIN / 2,
        min_roi: f64::NEG_INFINITY,
        include_incomplete: true,
        query: None,
        watchlist_only: false,
        sort: ArbitrageSort::Profit,
        limit: 500,
    };
    let mut arb_profit = compute_arbitrage_opportunities(store, &arb_profit_query)?;

    let arb_instant_query = ArbitrageQuery {
        sort: ArbitrageSort::InstantProfit,
        ..arb_profit_query
    };
    let arb_instant = compute_arbitrage_opportunities(store, &arb_instant_query)?;

    let mut seen = HashSet::new();
    let mut arbitrage = Vec::with_capacity(arb_profit.len().max(arb_instant.len()));
    for op in arb_profit.drain(..) {
        if seen.insert(op.set_url_name.clone()) {
            arbitrage.push(op);
        }
    }
    for op in arb_instant {
        if seen.insert(op.set_url_name.clone()) {
            arbitrage.push(op);
        }
    }

    let rank_upgrades = compute_rank_upgrade_opportunities(
        store,
        &RankUpgradeQuery {
            status: scope,
            min_profit: i64::MIN / 2,
            endo_plat_per_1k: 0.0,
            rarity: None,
            query: None,
            watchlist_only: false,
            limit: 500,
        },
    )?;

    let analytics_query = AnalyticsQuery {
        status: scope,
        limit: 500,
    };
    let ducats = compute_ducat_efficiency(store, &analytics_query)?;
    let endo = compute_ayatan_endo(store, &analytics_query)?;
    let relics = compute_relic_refinement_spreads(store, &analytics_query)?;

    Ok(StaticScopeTrades {
        spreads,
        arbitrage,
        rank_upgrades,
        ducats,
        endo,
        relics,
    })
}

fn load_window_stats(
    store: &MarketStore,
    slug: &str,
    window: &str,
) -> wfm_core::Result<(Vec<i64>, BTreeMap<i64, StaticSeriesEntry>)> {
    let ranks = store.available_ranks(slug, "closed", window)?;
    let mut map = BTreeMap::new();
    for &rank in &ranks {
        let query = SeriesQuery {
            source: "closed".to_string(),
            window: window.to_string(),
            order_type: "closed".to_string(),
            mod_rank: rank,
        };
        let points = store.load_series(slug, &query)?;
        let summary = summarize(slug, &query, &points);
        map.insert(rank, StaticSeriesEntry { summary, points });
    }
    Ok((ranks, map))
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> wfm_core::Result<()> {
    let json = serde_json::to_vec(value)?;
    fs::write(path, json)?;
    Ok(())
}

pub fn export_static_site(
    store: &MarketStore,
    rps: f64,
    user_agent: &str,
    last_scan_report: Option<ScanReport>,
    web_dir: &Path,
    out_dir: &Path,
) -> wfm_core::Result<StaticSiteMeta> {
    let snapshot_dir = out_dir.join("snapshot");
    let items_dir = snapshot_dir.join("items");
    fs::create_dir_all(&items_dir)?;

    for asset in ["index.html", "styles.css", "app.js"] {
        fs::copy(web_dir.join(asset), out_dir.join(asset))?;
    }
    fs::write(out_dir.join(".nojekyll"), "")?;

    let generated_at = epoch_now();

    let watchlist = store.list_watchlist_items()?;
    write_json(&snapshot_dir.join("watchlist.json"), &watchlist)?;

    let catalog = store.search_catalog_filtered("", None, false, 100_000)?;
    let catalog_count = catalog.len();
    write_json(&snapshot_dir.join("catalog.json"), &catalog)?;

    let catalysts = CatalystsResponse {
        occurrences: store.list_catalyst_occurrences()?,
        statuses: store.load_catalyst_statuses(generated_at)?,
    };
    write_json(&snapshot_dir.join("catalysts.json"), &catalysts)?;

    let trades = StaticTradesBundle {
        generated_at,
        ingame: compute_scope_trades(store, OnlineScope::InGame)?,
        online: compute_scope_trades(store, OnlineScope::Online)?,
        all: compute_scope_trades(store, OnlineScope::All)?,
    };
    write_json(&snapshot_dir.join("trades.json"), &trades)?;

    let (fetches, orders_by_item) = store.load_all_orders()?;
    let mut all_slugs = BTreeSet::new();
    for slug in orders_by_item.keys() {
        all_slugs.insert(slug.clone());
    }
    for slug in fetches.keys() {
        all_slugs.insert(slug.clone());
    }
    for slug in store.stats_url_names()? {
        all_slugs.insert(slug);
    }
    for slug in store.watchlist_url_names()? {
        all_slugs.insert(slug);
    }

    let mut exported_items = 0usize;
    for slug in all_slugs {
        if !is_safe_slug(&slug) {
            continue;
        }
        let orders = orders_by_item
            .get(&slug)
            .map(|raw| cap_orders_per_bucket(raw, 15))
            .unwrap_or_default();
        let fetched_at = fetches.get(&slug).copied();
        let (available_ranks_90d, stats_90days) = load_window_stats(store, &slug, "90days")?;
        let (available_ranks_48h, stats_48hours) = load_window_stats(store, &slug, "48hours")?;
        let (available_ranks_365d, stats_365days) = load_window_stats(store, &slug, "365days")?;
        let (available_ranks_all, stats_all) = load_window_stats(store, &slug, "all")?;

        let bundle = StaticItemBundle {
            url_name: slug.clone(),
            fetched_at,
            orders,
            available_ranks_90d,
            available_ranks_48h,
            available_ranks_365d,
            available_ranks_all,
            stats_90days,
            stats_48hours,
            stats_365days,
            stats_all,
        };
        write_json(&items_dir.join(format!("{slug}.json")), &bundle)?;
        exported_items += 1;
    }

    let meta = StaticSiteMeta {
        ok: true,
        static_mode: true,
        generated_at,
        rps,
        user_agent: user_agent.to_string(),
        catalog_count,
        scanned_items_count: exported_items,
        last_scan_report,
    };
    write_json(&snapshot_dir.join("meta.json"), &meta)?;
    Ok(meta)
}
