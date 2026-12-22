use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use rusqlite::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request as WsReq, Response as WsResp};
use wfm_core::{
    AnalyticsQuery, ArbitrageQuery, ArbitrageSort, CatalogItem, CatalystCategory,
    CreateCatalystRequest, CreateTradeLogRequest, ExternalFeedUrls, LiveStreamManager,
    MarketOrder, MarketStore, ModRarity, OnlineScope, OrderSide, PrimeSetRecipe, RankUpgradeQuery,
    ScanMode, ScanRequest, SeriesQuery, SetPart, SpreadQuery, SpreadSort, StreamEvent,
    StreamState, TradeStrategy, UserStatus, WatchlistImportPayload, WfmClient, WsConfig,
    compute_arbitrage_opportunities, compute_ayatan_endo, compute_ducat_efficiency,
    compute_rank_upgrade_opportunities, compute_relic_refinement_spreads,
    compute_spread_opportunities, fill_buy_revenue, fill_sell_cost, refresh_catalyst_feeds,
    run_scan,
};

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("wfm_core_test_{name}_{nanos}.db"))
}

fn cleanup_db(path: &PathBuf) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

fn make_order(
    id: &str,
    url_name: &str,
    order_type: OrderSide,
    platinum: i64,
    quantity: i64,
    user_status: UserStatus,
) -> MarketOrder {
    MarketOrder {
        id: id.to_string(),
        url_name: url_name.to_string(),
        order_type,
        platinum,
        quantity,
        per_trade: 1,
        rank: -1,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        visible: true,
        user_status,
        ingame_name: format!("tenno_{id}"),
        platform: "pc".to_string(),
        crossplay: true,
        reputation: 10,
        updated_at: "2026-12-21T00:00:00Z".to_string(),
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    path: String,
    user_agent: Option<String>,
    at: Instant,
}

type RouteHandler = Arc<dyn Fn(&str) -> (u16, String) + Send + Sync>;

async fn start_mock_server(
    handler: RouteHandler,
) -> (String, Arc<Mutex<Vec<RecordedRequest>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let log = Arc::new(Mutex::new(Vec::<RecordedRequest>::new()));
    let log_clone = Arc::clone(&log);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            let log = Arc::clone(&log_clone);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let mut lines = raw.lines();
                let req_line = lines.next().unwrap_or("");
                let path = req_line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let mut user_agent = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("user-agent")
                    {
                        user_agent = Some(v.trim().to_string());
                    }
                }
                log.lock().unwrap().push(RecordedRequest {
                    path: path.clone(),
                    user_agent,
                    at: Instant::now(),
                });

                let (status, body) = handler(&path);
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (base_url, log, handle)
}

#[test]
fn test_spread_math_outlier_stats_and_sorting() {
    let db_path = temp_db_path("spread_math");
    let store = MarketStore::open(&db_path).unwrap();

    store
        .save_catalog(&[
            CatalogItem {
                id: Some("1".into()),
                url_name: "item_alpha".into(),
                item_name: "Item Alpha".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: None,
            },
            CatalogItem {
                id: Some("2".into()),
                url_name: "item_beta".into(),
                item_name: "Item Beta".into(),
                thumb: None,
                tags: vec!["arcane_enhancement".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    let now = 1_700_000_000;
    // Item Alpha: best_buy=10, second_buy=8, best_sell=20, second_sell=30 -> outlier (>30% jump: 30-20=10 > 6)
    // spread=10, exec=8, roi=100%
    store
        .save_orders(
            "item_alpha",
            &[
                make_order("b1", "item_alpha", OrderSide::Buy, 10, 2, UserStatus::InGame),
                make_order("b2", "item_alpha", OrderSide::Buy, 8, 1, UserStatus::InGame),
                make_order("s1", "item_alpha", OrderSide::Sell, 20, 1, UserStatus::InGame),
                make_order("s2", "item_alpha", OrderSide::Sell, 30, 3, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();

    // Item Beta: best_buy=40, best_sell=55, second_sell=60 -> diff 5 <= 16.5 (no outlier)
    // spread=15, exec=13, roi=37.5%
    store
        .save_orders(
            "item_beta",
            &[
                make_order("b3", "item_beta", OrderSide::Buy, 40, 1, UserStatus::InGame),
                make_order("s3", "item_beta", OrderSide::Sell, 55, 1, UserStatus::InGame),
                make_order("s4", "item_beta", OrderSide::Sell, 60, 1, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();

    // Save 48h stats for item_alpha
    let mut closed = BTreeMap::new();
    closed.insert(
        "48hours".to_string(),
        vec![wfm_core::StatPoint {
            datetime: "2026-12-21T00:00:00Z".into(),
            volume: Some(120),
            min_price: Some(15.0),
            max_price: Some(25.0),
            open_price: Some(18.0),
            closed_price: Some(20.0),
            avg_price: Some(19.5),
            wa_price: Some(19.5),
            median: Some(20.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "item_alpha",
            &wfm_core::models::ApiStatsPayload {
                statistics_closed: closed,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    // Default Profit sort -> Beta (15p) before Alpha (10p)
    let by_profit = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    assert_eq!(by_profit.len(), 2);
    assert_eq!(by_profit[0].url_name, "item_beta");
    assert_eq!(by_profit[0].spread_plat, 15);
    assert_eq!(by_profit[0].executable_spread_plat, 13);
    assert!(!by_profit[0].outlier_warning);

    assert_eq!(by_profit[1].url_name, "item_alpha");
    assert_eq!(by_profit[1].spread_plat, 10);
    assert_eq!(by_profit[1].executable_spread_plat, 8);
    assert!((by_profit[1].roi_pct - 100.0).abs() < 1e-6);
    assert!(by_profit[1].outlier_warning);
    assert_eq!(by_profit[1].volume_48h, Some(120));
    assert_eq!(by_profit[1].avg_price_48h, Some(19.5));
    assert!(by_profit[1].liquidity_score > by_profit[0].liquidity_score);

    // ROI sort -> Alpha (100%) before Beta (37.5%)
    let by_roi = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            sort: SpreadSort::Roi,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(by_roi[0].url_name, "item_alpha");
    assert_eq!(by_roi[1].url_name, "item_beta");

    // Tag filter
    let mod_only = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            tag: Some("mod".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(mod_only.len(), 1);
    assert_eq!(mod_only[0].url_name, "item_alpha");

    cleanup_db(&db_path);
}

#[test]
fn test_variant_isolation_and_order_filters() {
    let db_path = temp_db_path("variant_iso");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    // Blind Rage: rank 0 sellers @ 15p, rank 10 buyers @ 55p.
    // Must NEVER produce a false 40p spread between rank 0 and rank 10!
    let mut r0_buy = make_order("r0b", "blind_rage", OrderSide::Buy, 10, 1, UserStatus::InGame);
    r0_buy.rank = 0;
    let mut r0_sell = make_order("r0s", "blind_rage", OrderSide::Sell, 15, 1, UserStatus::InGame);
    r0_sell.rank = 0;
    let mut r10_buy = make_order("r10b", "blind_rage", OrderSide::Buy, 55, 1, UserStatus::InGame);
    r10_buy.rank = 10;

    // Excluded orders: per_trade > 1, non-PC without crossplay, offline user
    let mut bulk_sell = make_order("bulk", "blind_rage", OrderSide::Sell, 5, 10, UserStatus::InGame);
    bulk_sell.rank = 0;
    bulk_sell.per_trade = 5;

    let mut console_no_xp = make_order("ps4", "blind_rage", OrderSide::Sell, 5, 1, UserStatus::InGame);
    console_no_xp.rank = 0;
    console_no_xp.platform = "ps4".into();
    console_no_xp.crossplay = false;

    let mut xbox_xp = make_order("xb", "blind_rage", OrderSide::Sell, 14, 1, UserStatus::Online);
    xbox_xp.rank = 0;
    xbox_xp.platform = "xbox".into();
    xbox_xp.crossplay = true;

    store
        .save_orders(
            "blind_rage",
            &[r0_buy, r0_sell, r10_buy, bulk_sell, console_no_xp, xbox_xp],
            now,
        )
        .unwrap();

    // Relic subtypes: intact vs radiant isolated
    let mut intact_b = make_order("ib", "axi_l4_relic", OrderSide::Buy, 2, 1, UserStatus::InGame);
    intact_b.subtype = Some("intact".into());
    let mut radiant_s = make_order("rs", "axi_l4_relic", OrderSide::Sell, 25, 1, UserStatus::InGame);
    radiant_s.subtype = Some("radiant".into());
    store
        .save_orders("axi_l4_relic", &[intact_b, radiant_s], now)
        .unwrap();

    // Ayatan stars isolated
    let mut a0_b = make_order("a0b", "ayatan_anasa_sculpture", OrderSide::Buy, 5, 1, UserStatus::InGame);
    a0_b.amber_stars = Some(0);
    a0_b.cyan_stars = Some(0);
    let mut a2_s = make_order("a2s", "ayatan_anasa_sculpture", OrderSide::Sell, 15, 1, UserStatus::InGame);
    a2_s.amber_stars = Some(2);
    a2_s.cyan_stars = Some(2);
    let mut a2_b = make_order("a2b", "ayatan_anasa_sculpture", OrderSide::Buy, 11, 1, UserStatus::InGame);
    a2_b.amber_stars = Some(2);
    a2_b.cyan_stars = Some(2);
    store
        .save_orders("ayatan_anasa_sculpture", &[a0_b, a2_s, a2_b], now)
        .unwrap();

    // InGame scope: blind_rage only has rank 0 (10 -> 15 = 5p), xbox Online order excluded
    // ayatan only has 2A/2C (11 -> 15 = 4p), axi_l4_relic has 0 opportunities (no matching variant pair)
    let ingame = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    assert_eq!(ingame.len(), 2);
    assert_eq!(ingame[0].url_name, "blind_rage");
    assert_eq!(ingame[0].rank, 0);
    assert_eq!(ingame[0].best_buy, 10);
    assert_eq!(ingame[0].best_sell, 15);
    assert_eq!(ingame[0].spread_plat, 5);
    assert_eq!(ingame[0].variant_label.as_deref(), Some("Rank 0"));

    assert_eq!(ingame[1].url_name, "ayatan_anasa_sculpture");
    assert_eq!(ingame[1].amber_stars, Some(2));
    assert_eq!(ingame[1].cyan_stars, Some(2));
    assert_eq!(ingame[1].spread_plat, 4);
    assert_eq!(ingame[1].variant_label.as_deref(), Some("2A / 2C"));

    // Online scope includes crossplay xbox Online order @ 14p -> spread drops from 5 to 4
    let online = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            status: OnlineScope::Online,
            ..Default::default()
        },
    )
    .unwrap();
    let br = online.iter().find(|o| o.url_name == "blind_rage").unwrap();
    assert_eq!(br.best_sell, 14);
    assert_eq!(br.spread_plat, 4);

    cleanup_db(&db_path);
}

#[test]
fn test_arbitrage_multi_qty_per_trade_instant_and_missing() {
    let db_path = temp_db_path("arbitrage");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    // Test fill_sell_cost directly with per_trade > 1
    let mut pt2 = make_order("p1", "part_x", OrderSide::Sell, 8, 4, UserStatus::InGame);
    pt2.per_trade = 2;
    let pt1 = make_order("p2", "part_x", OrderSide::Sell, 12, 2, UserStatus::InGame);
    // Need 3: takes 2 from pt2 (16p) + 1 from pt1 (12p) = 28p
    let fill3 = fill_sell_cost(&[pt2.clone(), pt1.clone()], 3);
    assert!(fill3.available);
    assert_eq!(fill3.total_cost_plat, Some(28));
    // Need 1 when ONLY pt2 (per_trade=2) exists -> unavailable!
    let fill1_unavail = fill_sell_cost(&[pt2], 1);
    assert!(!fill1_unavail.available);
    assert_eq!(fill1_unavail.total_cost_plat, None);

    // Save Fang Prime set recipe (2x blade, 1x handle) and Incomplete Prime set
    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "fang_prime_set".into(),
                item_name: "Fang Prime Set".into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "incomplete_prime_set".into(),
                item_name: "Incomplete Prime Set".into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "fang_prime_set".into(),
            set_name: "Fang Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![
                SetPart {
                    set_url_name: "fang_prime_set".into(),
                    part_url_name: "fang_prime_blade".into(),
                    part_name: "Fang Prime Blade".into(),
                    quantity: 2,
                    thumb: None,
                    ducats: Some(15),
                },
                SetPart {
                    set_url_name: "fang_prime_set".into(),
                    part_url_name: "fang_prime_handle".into(),
                    part_name: "Fang Prime Handle".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(25),
                },
            ],
        })
        .unwrap();

    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "incomplete_prime_set".into(),
            set_name: "Incomplete Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![
                SetPart {
                    set_url_name: "incomplete_prime_set".into(),
                    part_url_name: "inc_part_a".into(),
                    part_name: "Inc Part A".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: None,
                },
                SetPart {
                    set_url_name: "incomplete_prime_set".into(),
                    part_url_name: "inc_part_b".into(),
                    part_name: "Inc Part B".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: None,
                },
            ],
        })
        .unwrap();

    // Fang Prime parts:
    // 2x blade: seller1 has qty 1 @ 10p, seller2 has qty 2 @ 14p => 1*10 + 1*14 = 24p
    // 1x handle: seller3 has qty 1 @ 6p => 6p
    // Total parts cost = 30p.
    // Set has NO sell orders (set_best_sell = None), ONLY a buy order @ 50p => instant_profit_plat = +20p!
    store
        .save_orders(
            "fang_prime_blade",
            &[
                make_order("fb1", "fang_prime_blade", OrderSide::Sell, 10, 1, UserStatus::InGame),
                make_order("fb2", "fang_prime_blade", OrderSide::Sell, 14, 2, UserStatus::InGame),
                make_order("fbb", "fang_prime_blade", OrderSide::Buy, 7, 1, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "fang_prime_handle",
            &[
                make_order("fh1", "fang_prime_handle", OrderSide::Sell, 6, 1, UserStatus::InGame),
                make_order("fhb", "fang_prime_handle", OrderSide::Buy, 3, 1, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "fang_prime_set",
            &[make_order("fsb", "fang_prime_set", OrderSide::Buy, 50, 1, UserStatus::InGame)],
            now,
        )
        .unwrap();

    // Incomplete set: only inc_part_a has a sell order, inc_part_b has none; set sells for 100p
    store
        .save_orders(
            "inc_part_a",
            &[make_order("ia1", "inc_part_a", OrderSide::Sell, 10, 1, UserStatus::InGame)],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "incomplete_prime_set",
            &[make_order("is1", "incomplete_prime_set", OrderSide::Sell, 100, 1, UserStatus::InGame)],
            now,
        )
        .unwrap();

    // Under ArbitrageSort::Profit, fang_prime_set has set_best_sell == None so profit_plat == None -> excluded!
    let by_profit = compute_arbitrage_opportunities(&store, &ArbitrageQuery::default()).unwrap();
    assert!(by_profit.is_empty());

    // Under ArbitrageSort::InstantProfit, fang_prime_set qualifies (+20p) even with set_best_sell == None!
    let by_instant = compute_arbitrage_opportunities(
        &store,
        &ArbitrageQuery {
            sort: ArbitrageSort::InstantProfit,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(by_instant.len(), 1);
    assert_eq!(by_instant[0].set_url_name, "fang_prime_set");
    assert!(by_instant[0].complete);
    assert_eq!(by_instant[0].parts_buy_cost_plat, Some(30));
    assert_eq!(by_instant[0].parts_bid_cost_plat, Some(2 * 7 + 3));
    assert_eq!(by_instant[0].set_best_sell, None);
    assert_eq!(by_instant[0].set_best_buy, Some(50));
    assert_eq!(by_instant[0].instant_profit_plat, Some(20));

    // With include_incomplete=true, incomplete_prime_set appears AFTER complete set, with None cost/profit
    let with_incomplete = compute_arbitrage_opportunities(
        &store,
        &ArbitrageQuery {
            sort: ArbitrageSort::InstantProfit,
            include_incomplete: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(with_incomplete.len(), 2);
    assert_eq!(with_incomplete[0].set_url_name, "fang_prime_set");
    assert_eq!(with_incomplete[1].set_url_name, "incomplete_prime_set");
    assert!(!with_incomplete[1].complete);
    assert_eq!(with_incomplete[1].parts_buy_cost_plat, None);
    assert_eq!(with_incomplete[1].profit_plat, None);
    assert_eq!(with_incomplete[1].missing_parts, vec!["inc_part_b"]);

    // Watchlist-only filtering
    store.add_watchlist_item("fang_prime_set", Some("prime_set")).unwrap();
    let wl_only = compute_arbitrage_opportunities(
        &store,
        &ArbitrageQuery {
            sort: ArbitrageSort::InstantProfit,
            include_incomplete: true,
            watchlist_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(wl_only.len(), 1);
    assert_eq!(wl_only[0].set_url_name, "fang_prime_set");

    cleanup_db(&db_path);
}

#[test]
fn test_store_migrations_atomic_orders_and_ttl() {
    let db_path = temp_db_path("migrations");
    // Simulate a legacy database without new columns
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "
            CREATE TABLE catalog (
                url_name TEXT PRIMARY KEY,
                id TEXT,
                item_name TEXT NOT NULL,
                thumb TEXT
            );
            CREATE TABLE live_orders (
                id TEXT NOT NULL,
                url_name TEXT NOT NULL,
                order_type TEXT NOT NULL,
                platinum INTEGER NOT NULL,
                quantity INTEGER NOT NULL,
                per_trade INTEGER NOT NULL DEFAULT 1,
                rank INTEGER NOT NULL DEFAULT -1,
                visible INTEGER NOT NULL DEFAULT 1,
                user_status TEXT NOT NULL,
                ingame_name TEXT NOT NULL,
                platform TEXT NOT NULL,
                reputation INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (url_name, id)
            );
            ",
        )
        .unwrap();
    }

    let store = MarketStore::open(&db_path).unwrap();
    // Idempotent second open
    drop(store);
    let store = MarketStore::open(&db_path).unwrap();

    // Watchlist CRUD
    let added = store.add_watchlist_item("ash_prime_set", Some("prime")).unwrap();
    assert_eq!(added.url_name, "ash_prime_set");
    assert!(added.is_set);
    assert_eq!(store.list_watchlist_items().unwrap().len(), 1);
    assert!(store.remove_watchlist_item("ash_prime_set").unwrap());
    assert!(!store.remove_watchlist_item("ash_prime_set").unwrap());

    // Atomic save_orders deletes stale orders
    store
        .save_orders(
            "test_item",
            &[
                make_order("old1", "test_item", OrderSide::Sell, 10, 1, UserStatus::InGame),
                make_order("old2", "test_item", OrderSide::Buy, 5, 1, UserStatus::InGame),
            ],
            1000,
        )
        .unwrap();
    assert!(store.is_orders_fresh("test_item", 1299, 300).unwrap());
    assert!(!store.is_orders_fresh("test_item", 1300, 300).unwrap());

    store
        .save_orders(
            "test_item",
            &[make_order("new1", "test_item", OrderSide::Sell, 15, 1, UserStatus::InGame)],
            1300,
        )
        .unwrap();
    let (fetched_at, loaded) = store.load_orders("test_item").unwrap();
    assert_eq!(fetched_at, Some(1300));
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, "new1");

    cleanup_db(&db_path);
}

#[tokio::test]
async fn test_mock_http_scanner_rate_limit_ttl_and_429() {
    let db_path = temp_db_path("mock_scanner");
    let store = MarketStore::open(&db_path).unwrap();
    let fail_429 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_429_flag = Arc::clone(&fail_429);

    let handler: RouteHandler = Arc::new(move |path| {
        if fail_429_flag.load(std::sync::atomic::Ordering::SeqCst) {
            return (429, r#"{"error":"rate limited"}"#.to_string());
        }
        match path {
            "/v2/items" => (
                200,
                r#"{
                    "apiVersion": "0.25.0",
                    "data": [
                        {
                            "id": "set1",
                            "slug": "volt_prime_set",
                            "tags": ["prime", "set", "warframe"],
                            "i18n": { "en": { "name": "Volt Prime Set", "thumb": "v.png" } }
                        },
                        {
                            "id": "mod1",
                            "slug": "blind_rage",
                            "tags": ["mod", "corrupted"],
                            "maxRank": 10,
                            "i18n": { "en": { "name": "Blind Rage", "thumb": "b.png" } }
                        },
                        {
                            "id": "err_set",
                            "slug": "broken_prime_set",
                            "tags": ["prime", "set"],
                            "i18n": { "en": { "name": "Broken Prime Set" } }
                        }
                    ]
                }"#
                .to_string(),
            ),
            "/v2/item/volt_prime_set/set" => (
                200,
                r#"{
                    "apiVersion": "0.25.0",
                    "data": {
                        "id": "set1",
                        "items": [
                            {
                                "id": "set1",
                                "slug": "volt_prime_set",
                                "tags": ["prime", "set"],
                                "setRoot": true,
                                "i18n": { "en": { "name": "Volt Prime Set" } }
                            },
                            {
                                "id": "p1",
                                "slug": "volt_prime_blueprint",
                                "tags": ["prime", "blueprint"],
                                "setRoot": false,
                                "ducats": 100,
                                "i18n": { "en": { "name": "Volt Prime Blueprint" } }
                            },
                            {
                                "id": "p2",
                                "slug": "volt_prime_chassis_blueprint",
                                "tags": ["prime", "component"],
                                "setRoot": false,
                                "quantityInSet": 2,
                                "ducats": 45,
                                "i18n": { "en": { "name": "Volt Prime Chassis Blueprint" } }
                            }
                        ]
                    }
                }"#
                .to_string(),
            ),
            "/v2/item/broken_prime_set/set" => (404, r#"{"error":"not found"}"#.to_string()),
            p if p.starts_with("/v2/orders/item/") => {
                let slug = p.trim_start_matches("/v2/orders/item/");
                let body = format!(
                    r#"{{
                        "data": [
                            {{
                                "id": "o_{slug}_1",
                                "type": "sell",
                                "platinum": 40,
                                "quantity": 2,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": {{
                                    "ingameName": "SellerOne",
                                    "platform": "pc",
                                    "crossplay": true,
                                    "reputation": 5,
                                    "status": "ingame"
                                }}
                            }},
                            {{
                                "id": "o_{slug}_2",
                                "type": "buy",
                                "platinum": 25,
                                "quantity": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": {{
                                    "ingameName": "BuyerOne",
                                    "platform": "xbox",
                                    "reputation": 3,
                                    "status": "ingame"
                                }}
                            }}
                        ]
                    }}"#
                );
                (200, body)
            }
            _ => (404, r#"{"error":"unknown"}"#.to_string()),
        }
    });

    let (base_url, log, server_handle) = start_mock_server(handler).await;
    let ua = "wfm-test-agent/1.0";
    // 5 req/s => >= 200ms between consecutive requests
    let client = WfmClient::with_base_urls(
        5.0,
        ua,
        format!("{base_url}/v1"),
        format!("{base_url}/v2"),
    )
    .unwrap();

    // 1. Fetch v2 catalog
    let catalog = client.fetch_catalog().await.unwrap();
    assert_eq!(catalog.len(), 3);
    store.save_catalog(&catalog).unwrap();
    assert_eq!(
        store
            .search_catalog_filtered("", Some("prime"), true, 20)
            .unwrap()
            .len(),
        2
    );

    // 2. Category scan with sets_only=true, query="volt", max_targets=10
    let report = run_scan(
        &client,
        &store,
        &ScanRequest {
            mode: ScanMode::Category,
            url_names: vec![],
            tag: Some("prime".into()),
            sets_only: true,
            query: Some("volt".into()),
            limit: 15,
            max_targets: 10,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        },
    )
    .await
    .unwrap();

    assert_eq!(report.requested_items, 1);
    assert_eq!(report.sets_resolved, 1);
    assert_eq!(report.expanded_targets, 3); // set + 2 parts
    assert_eq!(report.fetched_from_api, 3);
    assert_eq!(report.served_from_cache, 0);
    assert!(!report.truncated_to_max_targets);
    assert!(!report.aborted_rate_limited);

    // Check omitted quantityInSet defaulted to 1, explicit 2 preserved
    let parts = store.get_set_parts("volt_prime_set").unwrap();
    assert_eq!(parts.len(), 2);
    let bp = parts
        .iter()
        .find(|p| p.part_url_name == "volt_prime_blueprint")
        .unwrap();
    assert_eq!(bp.quantity, 1);
    let ch = parts
        .iter()
        .find(|p| p.part_url_name == "volt_prime_chassis_blueprint")
        .unwrap();
    assert_eq!(ch.quantity, 2);

    // Verify User-Agent header, request paths & rate-limit interval >= 175ms (200ms target minus OS jitter)
    {
        let recorded = log.lock().unwrap();
        assert!(recorded.len() >= 4);
        assert_eq!(recorded[0].path, "/v2/items");
        assert!(recorded.iter().any(|r| r.path == "/v2/item/volt_prime_set/set"));
        for r in recorded.iter() {
            assert_eq!(r.user_agent.as_deref(), Some(ua));
        }
        for pair in recorded.windows(2) {
            let delta = pair[1].at.duration_since(pair[0].at);
            assert!(
                delta >= Duration::from_millis(175),
                "expected >=175ms between requests, got {:?}",
                delta
            );
        }
    }

    // 3. Second scan within TTL skips all API calls (served_from_cache == 3)
    let count_before_cache_scan = log.lock().unwrap().len();
    let cached_report = run_scan(
        &client,
        &store,
        &ScanRequest {
            mode: ScanMode::Category,
            url_names: vec![],
            tag: Some("prime".into()),
            sets_only: true,
            query: Some("volt".into()),
            limit: 15,
            max_targets: 10,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(cached_report.served_from_cache, 3);
    assert_eq!(cached_report.fetched_from_api, 0);
    assert_eq!(log.lock().unwrap().len(), count_before_cache_scan);

    // 4. Non-429 fetch_set error continues cleanly, and max_targets caps expanded targets
    let err_report = run_scan(
        &client,
        &store,
        &ScanRequest {
            mode: ScanMode::Items,
            url_names: vec!["broken_prime_set".into(), "volt_prime_set".into()],
            tag: None,
            sets_only: false,
            query: None,
            limit: 15,
            max_targets: 2,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        },
    )
    .await
    .unwrap();
    assert!(err_report.truncated_to_max_targets);
    assert_eq!(err_report.target_items.len(), 2);
    assert!(!err_report.aborted_rate_limited);
    assert!(
        err_report
            .errors
            .iter()
            .any(|e| e.url_name == "broken_prime_set" && e.stage == "set_recipe")
    );

    // 5. HTTP 429 fast-abort halts remaining network calls
    fail_429.store(true, std::sync::atomic::Ordering::SeqCst);
    let count_before_429 = log.lock().unwrap().len();
    let abort_report = run_scan(
        &client,
        &store,
        &ScanRequest {
            mode: ScanMode::Items,
            url_names: vec!["blind_rage".into(), "volt_prime_set".into()],
            tag: None,
            sets_only: false,
            query: None,
            limit: 15,
            max_targets: 10,
            include_set_parts: false,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: true,
        },
    )
    .await
    .unwrap();
    assert!(abort_report.aborted_rate_limited);
    assert_eq!(abort_report.errors.len(), 1);
    assert_eq!(abort_report.errors[0].stage, "orders");
    // Only 1 network call was attempted before immediate abort!
    assert_eq!(log.lock().unwrap().len(), count_before_429 + 1);

    server_handle.abort();
    cleanup_db(&db_path);
}

#[test]
fn test_p1_multi_unit_slippage_and_rank_upgrades() {
    let db_path = temp_db_path("p1_multi_rank");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "thin_mod".into(),
                item_name: "Thin Mod".into(),
                thumb: None,
                tags: vec!["mod".into(), "rare".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "deep_mod".into(),
                item_name: "Primed Deep".into(),
                thumb: None,
                tags: vec!["mod".into(), "primed".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "arcane_energize".into(),
                item_name: "Arcane Energize".into(),
                thumb: None,
                tags: vec!["arcane_enhancement".into()],
                max_rank: Some(5),
            },
        ])
        .unwrap();

    // thin_mod: rank 0 has best_buy=20 (qty 1) + second_buy=10 (qty 2); best_sell=40 (qty 1) + second_sell=45 (qty 2)
    // qty=1 spread = 20
    // qty=2: bid_rev = 20 + 10 = 30 (bid_slippage = 40 - 30 = 10), ask_cost = 40 + 45 = 85 (ask_slippage = 85 - 80 = 5)
    // total_slippage = 15, slippage_adjusted = 40 - 15 = 25, avg_per_unit = 12.5
    let mut t_b1 = make_order("tb1", "thin_mod", OrderSide::Buy, 20, 1, UserStatus::InGame);
    t_b1.rank = 0;
    let mut t_b2 = make_order("tb2", "thin_mod", OrderSide::Buy, 10, 2, UserStatus::InGame);
    t_b2.rank = 0;
    let mut t_s1 = make_order("ts1", "thin_mod", OrderSide::Sell, 40, 1, UserStatus::InGame);
    t_s1.rank = 0;
    let mut t_s2 = make_order("ts2", "thin_mod", OrderSide::Sell, 45, 2, UserStatus::InGame);
    t_s2.rank = 0;
    let mut t_r10_s = make_order("trs", "thin_mod", OrderSide::Sell, 120, 1, UserStatus::InGame);
    t_r10_s.rank = 10;
    let mut t_r10_b = make_order("trb", "thin_mod", OrderSide::Buy, 95, 1, UserStatus::InGame);
    t_r10_b.rank = 10;
    store
        .save_orders("thin_mod", &[t_b1, t_b2, t_s1, t_s2, t_r10_s, t_r10_b], now)
        .unwrap();

    // deep_mod: rank 0 has depth 3 on both sides @ 15 / 30 (spread=15, slippage=0 for qty=2 -> adjusted=30!)
    // rank 10 sell @ 180 -> gross_margin = 165, endo = 40_920
    let mut d_b1 = make_order("db1", "deep_mod", OrderSide::Buy, 15, 3, UserStatus::InGame);
    d_b1.rank = 0;
    let mut d_s1 = make_order("ds1", "deep_mod", OrderSide::Sell, 30, 3, UserStatus::InGame);
    d_s1.rank = 0;
    let mut d_r10_s = make_order("drs", "deep_mod", OrderSide::Sell, 180, 1, UserStatus::InGame);
    d_r10_s.rank = 10;
    store
        .save_orders("deep_mod", &[d_b1, d_s1, d_r10_s], now)
        .unwrap();

    // Arcane Energize rank 0 & rank 5 MUST be excluded from rank-upgrades!
    let mut a_r0 = make_order("ar0", "arcane_energize", OrderSide::Sell, 50, 1, UserStatus::InGame);
    a_r0.rank = 0;
    let mut a_r5 = make_order("ar5", "arcane_energize", OrderSide::Sell, 800, 1, UserStatus::InGame);
    a_r5.rank = 5;
    store
        .save_orders("arcane_energize", &[a_r0, a_r5], now)
        .unwrap();

    // Uncatalogued rank-5 item MUST also be excluded!
    let mut u_r0 = make_order("ur0", "uncat_arcane", OrderSide::Sell, 10, 1, UserStatus::InGame);
    u_r0.rank = 0;
    let mut u_r5 = make_order("ur5", "uncat_arcane", OrderSide::Sell, 200, 1, UserStatus::InGame);
    u_r5.rank = 5;
    store.save_orders("uncat_arcane", &[u_r0, u_r5], now).unwrap();

    // Qty=1 keeps baseline: thin_mod R10 (25p), thin_mod R0 (20p), deep_mod R0 (15p)
    let q1 = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    assert_eq!(q1.len(), 3);
    assert_eq!(q1[0].url_name, "thin_mod");
    assert_eq!(q1[0].rank, 10);
    assert_eq!(q1[1].url_name, "thin_mod");
    assert_eq!(q1[1].rank, 0);
    assert_eq!(q1[2].url_name, "deep_mod");

    let thin_m2 = q1[1].multi_unit.iter().find(|m| m.qty == 2).unwrap();
    assert!(thin_m2.available);
    assert_eq!(thin_m2.total_slippage_plat, Some(15));
    assert_eq!(thin_m2.slippage_adjusted_spread_plat, Some(25));
    assert_eq!(thin_m2.avg_spread_per_unit, Some(12.5));

    // Qty=2 sorts by slippage_adjusted_spread_plat: deep_mod (30p) beats thin_mod (25p)
    let q2 = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            qty: 2,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(q2.len(), 2);
    assert_eq!(q2[0].url_name, "deep_mod");
    assert_eq!(q2[1].url_name, "thin_mod");

    // Qty=5 excludes both (neither has depth 5)
    let q5 = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            qty: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(q5.is_empty());

    // fill_buy_revenue sanity
    let rev = fill_buy_revenue(
        &[
            make_order("fb1", "x", OrderSide::Buy, 20, 1, UserStatus::InGame),
            make_order("fb2", "x", OrderSide::Buy, 10, 2, UserStatus::InGame),
        ],
        2,
    );
    assert_eq!(rev.total_revenue_plat, Some(30));

    // Rank upgrades: excludes arcane_energize and uncat_arcane
    let upgrades =
        compute_rank_upgrade_opportunities(&store, &RankUpgradeQuery::default()).unwrap();
    assert_eq!(upgrades.len(), 2);
    assert!(upgrades.iter().all(|u| u.url_name != "arcane_energize"));
    assert!(upgrades.iter().all(|u| u.url_name != "uncat_arcane"));

    let deep_up = upgrades.iter().find(|u| u.url_name == "deep_mod").unwrap();
    assert_eq!(deep_up.rarity, ModRarity::Legendary);
    assert_eq!(deep_up.endo_cost, 40_920);
    assert_eq!(deep_up.gross_margin_plat, 150);

    // Filtering by Endo opportunity cost & rarity
    let legendary_filtered = compute_rank_upgrade_opportunities(
        &store,
        &RankUpgradeQuery {
            rarity: Some(ModRarity::Legendary),
            endo_plat_per_1k: 3.0, // 40.92 * 3 = 122.76 => net ~27.24
            min_profit: 25,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(legendary_filtered.len(), 1);
    assert_eq!(legendary_filtered[0].url_name, "deep_mod");

    cleanup_db(&db_path);
}

#[test]
fn test_p1_presets_trade_log_and_watchlist_import_export() {
    let db_path = temp_db_path("p1_presets_log_wl");
    let store = MarketStore::open(&db_path).unwrap();

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "volt_prime_set".into(),
                item_name: "Volt Prime Set".into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "blind_rage".into(),
                item_name: "Blind Rage".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: Some(10),
            },
        ])
        .unwrap();

    // Presets: clamping & upsert by name
    let p1 = store
        .save_scan_preset(
            "Prime Sets",
            &ScanRequest {
                mode: ScanMode::Category,
                url_names: vec![],
                tag: Some("prime".into()),
                sets_only: true,
                query: None,
                limit: 999,
                max_targets: 999,
                include_set_parts: true,
                include_stats: false,
                ttl_seconds: 300,
                force_refresh: false,
            },
        )
        .unwrap();
    assert_eq!(p1.request.limit, 50);
    assert_eq!(p1.request.max_targets, 100);
    assert_eq!(store.list_scan_presets().unwrap().len(), 1);
    assert!(store.delete_scan_preset(p1.id).unwrap());

    // Trade log CRUD & summary math
    let t1 = store
        .add_trade_log(&CreateTradeLogRequest {
            url_name: "volt_prime_set".into(),
            variant_label: None,
            strategy: TradeStrategy::Arbitrage,
            buy_plat: 40,
            sell_plat: 60,
            quantity: 2,
            notes: Some("Clean flip".into()),
            closed_at: Some(1_700_000_010),
        })
        .unwrap();
    assert_eq!(t1.item_name.as_deref(), Some("Volt Prime Set"));
    assert_eq!(t1.profit_plat, 40);

    let t2 = store
        .add_trade_log(&CreateTradeLogRequest {
            url_name: "blind_rage".into(),
            variant_label: Some("Rank 0".into()),
            strategy: TradeStrategy::Spread,
            buy_plat: 20,
            sell_plat: 15,
            quantity: 1,
            notes: None,
            closed_at: Some(1_700_000_020),
        })
        .unwrap();
    assert_eq!(t2.profit_plat, -5);

    let portfolio = store.list_trade_log().unwrap();
    assert_eq!(portfolio.summary.total_trades, 2);
    assert_eq!(portfolio.summary.total_units, 3);
    assert_eq!(portfolio.summary.total_cost_plat, 100);
    assert_eq!(portfolio.summary.total_revenue_plat, 135);
    assert_eq!(portfolio.summary.total_profit_plat, 35);
    assert!((portfolio.summary.avg_roi_pct - 35.0).abs() < 1e-6);
    assert!((portfolio.summary.win_rate_pct - 50.0).abs() < 1e-6);

    assert!(store.delete_trade_log(t2.id).unwrap());
    assert_eq!(store.list_trade_log().unwrap().summary.total_trades, 1);

    // Watchlist import/export with catalog validation & idempotency
    let imp1 = store
        .import_watchlist(&WatchlistImportPayload::Slugs(vec![
            "volt_prime_set".into(),
            "volt_prime_set".into(),
            "nonexistent_typo_slug".into(),
            "".into(),
        ]))
        .unwrap();
    assert_eq!(imp1.added, 1);
    assert_eq!(imp1.skipped_duplicates, 0);
    assert_eq!(imp1.unknown_slugs, vec!["nonexistent_typo_slug"]);
    assert_eq!(imp1.total_watchlist, 1);

    let bundle = store.export_watchlist().unwrap();
    assert_eq!(bundle.version, 1);
    assert_eq!(bundle.items.len(), 1);

    // Second import is idempotent
    let imp2 = store
        .import_watchlist(&WatchlistImportPayload::Slugs(vec![
            "volt_prime_set".into(),
            "blind_rage".into(),
        ]))
        .unwrap();
    assert_eq!(imp2.added, 1);
    assert_eq!(imp2.skipped_duplicates, 1);
    assert_eq!(imp2.total_watchlist, 2);

    cleanup_db(&db_path);
}

#[test]
fn test_p2_ducats_endo_relics_and_90d_divergence() {
    let db_path = temp_db_path("p2_analytics_90d");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "ayatan_anasa_sculpture".into(),
                item_name: "Ayatan Anasa Sculpture".into(),
                thumb: None,
                tags: vec!["ayatan_sculpture".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "axi_a1_relic".into(),
                item_name: "Axi A1 Relic".into(),
                thumb: None,
                tags: vec!["relic".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "test_prime_set".into(),
            set_name: "Test Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![
                SetPart {
                    set_url_name: "test_prime_set".into(),
                    part_url_name: "gold_part".into(),
                    part_name: "Gold Part".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(100),
                },
                SetPart {
                    set_url_name: "test_prime_set".into(),
                    part_url_name: "zero_ducat_part".into(),
                    part_name: "Zero Ducat Part".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(0),
                },
                SetPart {
                    set_url_name: "test_prime_set".into(),
                    part_url_name: "no_orders_part".into(),
                    part_name: "No Orders Part".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(45),
                },
            ],
        })
        .unwrap();

    store
        .save_orders(
            "gold_part",
            &[make_order("gp1", "gold_part", OrderSide::Sell, 10, 2, UserStatus::InGame)],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "zero_ducat_part",
            &[make_order("zd1", "zero_ducat_part", OrderSide::Sell, 5, 1, UserStatus::InGame)],
            now,
        )
        .unwrap();

    let ducats = compute_ducat_efficiency(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(ducats.len(), 1);
    assert_eq!(ducats[0].url_name, "gold_part");
    assert!((ducats[0].ducats_per_plat - 10.0).abs() < 1e-6);

    // Ayatan isolation: 0A/0C (2000 endo @ 5p = 400/p) vs 2A/2C (3450 endo @ 10p = 345/p) vs None/None (excluded)
    let mut a0 = make_order("a0", "ayatan_anasa_sculpture", OrderSide::Sell, 5, 1, UserStatus::InGame);
    a0.amber_stars = Some(0);
    a0.cyan_stars = Some(0);
    let mut a2 = make_order("a2", "ayatan_anasa_sculpture", OrderSide::Sell, 10, 1, UserStatus::InGame);
    a2.amber_stars = Some(2);
    a2.cyan_stars = Some(2);
    let anone = make_order("an", "ayatan_anasa_sculpture", OrderSide::Sell, 1, 1, UserStatus::InGame);
    store
        .save_orders("ayatan_anasa_sculpture", &[a0, a2, anone], now)
        .unwrap();

    let endo = compute_ayatan_endo(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(endo.len(), 2);
    assert_eq!(endo[0].variant_label, "0A / 0C");
    assert_eq!(endo[0].endo_yield, 2000);
    assert_eq!(endo[1].variant_label, "2A / 2C");
    assert_eq!(endo[1].endo_yield, 3450);

    // Relic refinement spread
    let mut ri = make_order("ri", "axi_a1_relic", OrderSide::Sell, 4, 1, UserStatus::InGame);
    ri.subtype = Some("intact".into());
    let mut rr = make_order("rr", "axi_a1_relic", OrderSide::Sell, 22, 1, UserStatus::InGame);
    rr.subtype = Some("radiant".into());
    let mut rrb = make_order("rrb", "axi_a1_relic", OrderSide::Buy, 16, 1, UserStatus::InGame);
    rrb.subtype = Some("radiant".into());
    store
        .save_orders("axi_a1_relic", &[ri, rr, rrb], now)
        .unwrap();

    let relics = compute_relic_refinement_spreads(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(relics.len(), 1);
    assert_eq!(relics[0].refinement_spread_plat, 18);
    assert_eq!(relics[0].instant_refinement_spread_plat, Some(12));

    // 90d vs 48h divergence & zero-denominator guard
    store
        .save_orders(
            "div_item",
            &[
                make_order("db", "div_item", OrderSide::Buy, 20, 1, UserStatus::InGame),
                make_order("ds", "div_item", OrderSide::Sell, 30, 1, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "zero_90d_item",
            &[
                make_order("zb", "zero_90d_item", OrderSide::Buy, 10, 1, UserStatus::InGame),
                make_order("zs", "zero_90d_item", OrderSide::Sell, 15, 1, UserStatus::InGame),
            ],
            now,
        )
        .unwrap();

    let mut closed = BTreeMap::new();
    closed.insert(
        "48hours".to_string(),
        vec![wfm_core::StatPoint {
            datetime: "2026-12-21T00:00:00Z".into(),
            volume: Some(10),
            min_price: None,
            max_price: None,
            open_price: None,
            closed_price: None,
            avg_price: Some(25.0),
            wa_price: None,
            median: Some(25.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    closed.insert(
        "90days".to_string(),
        vec![wfm_core::StatPoint {
            datetime: "2026-12-20T00:00:00Z".into(),
            volume: Some(100),
            min_price: None,
            max_price: None,
            open_price: None,
            closed_price: None,
            avg_price: Some(20.0),
            wa_price: None,
            median: Some(20.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "div_item",
            &wfm_core::models::ApiStatsPayload {
                statistics_closed: closed,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    let mut zero_closed = BTreeMap::new();
    zero_closed.insert(
        "90days".to_string(),
        vec![wfm_core::StatPoint {
            datetime: "2026-12-20T00:00:00Z".into(),
            volume: Some(0),
            min_price: None,
            max_price: None,
            open_price: None,
            closed_price: None,
            avg_price: Some(0.0),
            wa_price: None,
            median: Some(0.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "zero_90d_item",
            &wfm_core::models::ApiStatsPayload {
                statistics_closed: zero_closed,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    let spreads = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    let div = spreads.iter().find(|s| s.url_name == "div_item").unwrap();
    assert_eq!(div.avg_price_90d, Some(20.0));
    assert!((div.price_vs_90d_pct.unwrap() - 50.0).abs() < 1e-6);
    assert!((div.trend_delta_pct.unwrap() - 25.0).abs() < 1e-6);

    let zero_op = spreads
        .iter()
        .find(|s| s.url_name == "zero_90d_item")
        .unwrap();
    assert_eq!(zero_op.avg_price_90d, None);
    assert_eq!(zero_op.price_vs_90d_pct, None);
    assert_eq!(zero_op.trend_delta_pct, None);

    cleanup_db(&db_path);
}

#[tokio::test]
async fn test_p2_mock_websocket_deltas_and_ttl_preservation() {
    let db_path = temp_db_path("p2_ws");
    let store = Arc::new(MarketStore::open(&db_path).unwrap());

    // Seed catalog IDs for v2 itemId -> url_name resolution
    store
        .save_catalog(&[
            CatalogItem {
                id: Some("id_item_cached".into()),
                url_name: "item_cached".into(),
                item_name: "Item Cached".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
            CatalogItem {
                id: Some("id_item_uncached".into()),
                url_name: "item_uncached".into(),
                item_name: "Item Uncached".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
            CatalogItem {
                id: Some("id_untracked_other".into()),
                url_name: "untracked_other".into(),
                item_name: "Untracked Other".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
        ])
        .unwrap();

    // Pre-populate an order_fetches row for item_cached with fetched_at = 1000
    store
        .save_orders(
            "item_cached",
            &[make_order("orig1", "item_cached", OrderSide::Sell, 50, 1, UserStatus::InGame)],
            1000,
        )
        .unwrap();

    let received_subs = Arc::new(Mutex::new(Vec::<String>::new()));
    let received_ua = Arc::new(Mutex::new(None::<String>));
    let received_proto = Arc::new(Mutex::new(None::<String>));
    let subs_clone = Arc::clone(&received_subs);
    let ua_clone = Arc::clone(&received_ua);
    let proto_clone = Arc::clone(&received_proto);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let ws_url = format!("ws://{addr}/socket");

    let server_task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let ws_stream = accept_hdr_async(stream, move |req: &WsReq, mut resp: WsResp| {
            let ua = req
                .headers()
                .get("user-agent")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            *ua_clone.lock().unwrap() = ua;

            let proto = req
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            assert_eq!(proto.as_deref(), Some("wfm"));
            *proto_clone.lock().unwrap() = proto;
            resp.headers_mut()
                .insert("sec-websocket-protocol", "wfm".parse().unwrap());
            Ok(resp)
        })
        .await
        .unwrap();

        let (mut write, mut read) = ws_stream.split();

        // Expect 1 v2 @wfm|cmd/subscribe/newOrders frame
        if let Some(Ok(Message::Text(txt))) = read.next().await {
            let parsed: serde_json::Value = serde_json::from_str(&txt).unwrap();
            assert_eq!(parsed["route"], "@wfm|cmd/subscribe/newOrders");
            assert_eq!(parsed["payload"]["platform"], "pc");
            assert_eq!(parsed["payload"]["crossplay"], true);
            subs_clone.lock().unwrap().push(txt.to_string());
        }

        // Send v2 subscribe ack & online heartbeat (must be ignored cleanly)
        let ack_msg = serde_json::json!({
            "route": "@wfm|cmd/subscribe/newOrders:ok",
            "id": "wfm-1",
            "payload": { "platform": "pc", "crossplay": true }
        })
        .to_string();
        write.send(Message::Text(ack_msg.into())).await.unwrap();

        let heartbeat_msg = serde_json::json!({
            "route": "@wfm|event/reports/online",
            "payload": { "connected": 512 }
        })
        .to_string();
        write.send(Message::Text(heartbeat_msg.into())).await.unwrap();

        // Send non-target global feed order (must be filtered out and NOT persisted!)
        let non_target_msg = serde_json::json!({
            "route": "@wfm|event/subscriptions/newOrder",
            "payload": {
                "id": "ws_non_target",
                "type": "sell",
                "platinum": 999,
                "quantity": 1,
                "visible": true,
                "updatedAt": "2026-12-21T01:00:00Z",
                "itemId": "id_untracked_other",
                "user": { "ingameName": "OtherSeller", "slug": "otherseller", "status": "ingame", "platform": "pc" }
            }
        })
        .to_string();
        write.send(Message::Text(non_target_msg.into())).await.unwrap();

        // Send v2 newOrder for item_cached via itemId (existing order_fetches row)
        let new_msg = serde_json::json!({
            "route": "@wfm|event/subscriptions/newOrder",
            "payload": {
                "id": "ws_new_1",
                "type": "buy",
                "platinum": 42,
                "quantity": 1,
                "perTrade": 1,
                "visible": true,
                "updatedAt": "2026-12-21T01:00:00Z",
                "itemId": "id_item_cached",
                "user": { "ingameName": "WsBuyer", "slug": "wsbuyer", "status": "ingame", "platform": "pc" }
            }
        })
        .to_string();
        write.send(Message::Text(new_msg.into())).await.unwrap();

        // Send v2 orderUpdated for item_uncached via itemId (NO order_fetches row!)
        let upd_msg = serde_json::json!({
            "route": "@wfm|event/subscriptions/orderUpdated",
            "payload": {
                "id": "ws_new_2",
                "type": "sell",
                "platinum": 88,
                "quantity": 2,
                "visible": true,
                "updatedAt": "2026-12-21T01:00:01Z",
                "itemId": "id_item_uncached",
                "user": { "ingameName": "WsSeller", "slug": "wsseller", "status": "ingame", "platform": "pc" }
            }
        })
        .to_string();
        write.send(Message::Text(upd_msg.into())).await.unwrap();

        // Send v2 orderRemoved for orig1 on item_cached
        let rem_msg = serde_json::json!({
            "route": "@wfm|event/subscriptions/orderRemoved",
            "payload": { "id": "orig1", "itemId": "id_item_cached" }
        })
        .to_string();
        write.send(Message::Text(rem_msg.into())).await.unwrap();

        // Keep reading until client closes/unsubscribes
        while let Some(Ok(_)) = read.next().await {}
    });

    let mgr = LiveStreamManager::new(
        Arc::clone(&store),
        WsConfig {
            ws_url,
            user_agent: "wfm-ws-test/1.0".to_string(),
            idle_timeout: Duration::from_secs(30),
            max_subscriptions: 25,
            max_reconnects: 1,
        },
    );

    // Disabled by default
    assert_eq!(mgr.status().state, StreamState::Stopped);

    let mut rx = mgr.subscribe_events();
    let start_status = mgr
        .start(vec!["item_cached".into(), "item_uncached".into()])
        .await
        .unwrap();
    assert_eq!(start_status.subscribed_items.len(), 2);

    // Wait for 3 OrderDelta events (non-target item must be filtered out)
    let mut deltas = Vec::new();
    let deadline = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(deadline);
    while deltas.len() < 3 {
        tokio::select! {
            ev = rx.recv() => {
                if let Ok(StreamEvent::OrderDelta { action, order_id, .. }) = ev {
                    deltas.push((action, order_id));
                }
            }
            _ = &mut deadline => panic!("timed out waiting for WS deltas; got {:?}", deltas),
        }
    }
    assert_eq!(
        deltas,
        vec![
            ("new".into(), "ws_new_1".into()),
            ("update".into(), "ws_new_2".into()),
            ("remove".into(), "orig1".into()),
        ]
    );

    // Verify User-Agent, Sec-WebSocket-Protocol: wfm, and single v2 subscription
    assert_eq!(received_ua.lock().unwrap().as_deref(), Some("wfm-ws-test/1.0"));
    assert_eq!(received_proto.lock().unwrap().as_deref(), Some("wfm"));
    assert_eq!(received_subs.lock().unwrap().len(), 1);

    // Verify non-target item was NOT persisted to live_orders
    let (other_fetched_at, other_orders) = store.load_orders("untracked_other").unwrap();
    assert_eq!(other_fetched_at, None);
    assert!(other_orders.is_empty());

    // Verify SQLite live_orders updated AND order_fetches.fetched_at NOT touched!
    let (cached_fetched_at, cached_orders) = store.load_orders("item_cached").unwrap();
    assert_eq!(cached_fetched_at, Some(1000)); // MUST NOT advance!
    assert_eq!(cached_orders.len(), 1);
    assert_eq!(cached_orders[0].id, "ws_new_1");

    let (uncached_fetched_at, uncached_orders) = store.load_orders("item_uncached").unwrap();
    assert_eq!(uncached_fetched_at, None); // MUST NOT create order_fetches row!
    assert_eq!(uncached_orders.len(), 1);
    assert_eq!(uncached_orders[0].id, "ws_new_2");
    assert!(!store.is_orders_fresh("item_uncached", 1005, 300).unwrap());

    let stopped = mgr.stop().await;
    assert_eq!(stopped.state, StreamState::Stopped);
    server_task.abort();
    cleanup_db(&db_path);
}

#[tokio::test]
async fn test_p3_catalysts_feeds_manual_preserve_hints_and_history_rollup() {
    let db_path = temp_db_path("p3_catalysts_history");
    let store = MarketStore::open(&db_path).unwrap();

    // Seeded catalysts exist right after MarketStore::open
    let seeded = store.list_catalyst_occurrences().unwrap();
    assert!(!seeded.is_empty());

    // Add manual occurrence — must never be overwritten by feed refresh
    let manual = store
        .add_catalyst_occurrence(&CreateCatalystRequest {
            catalyst_key: "plague_star".into(),
            title: "Manual Plague Star Note".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".into()],
            target_tags: vec!["arcane_enhancement".into()],
            started_at: "2024-01-10".into(),
            ended_at: Some("2024-01-24".into()),
            notes: Some("Keep me intact".into()),
        })
        .unwrap();
    assert_eq!(manual.source, "manual");

    let handler: RouteHandler = Arc::new(|path| match path {
        "/worldstate" => (
            200,
            r#"{
                "VoidTraders": [
                    {
                        "Activation": { "$date": { "$numberLong": "1797638400000" } },
                        "Expiry": { "$date": { "$numberLong": "1797811200000" } },
                        "Node": "Kronia Relay"
                    }
                ],
                "Events": [
                    {
                        "Desc": "Operation: Plague Star",
                        "Activation": "2025-11-01T00:00:00Z",
                        "Expiry": "2025-11-15T00:00:00Z"
                    }
                ]
            }"#
            .to_string(),
        ),
        "/steamnews" => (
            200,
            r#"{
                "appnews": {
                    "newsitems": [
                        {
                            "title": "Prime Resurgence Rotation Update",
                            "date": 1796860800,
                            "contents": "Varzia has new relics."
                        }
                    ]
                }
            }"#
            .to_string(),
        ),
        _ => (404, "{}".to_string()),
    });

    let (base_url, log, server_handle) = start_mock_server(handler).await;
    let urls = ExternalFeedUrls {
        worldstate_url: format!("{base_url}/worldstate"),
        steam_news_url: format!("{base_url}/steamnews"),
    };

    let rep1 = refresh_catalyst_feeds(&store, &urls, false).await.unwrap();
    assert!(!rep1.used_cache);
    assert!(rep1.synced_occurrences >= 2);
    assert!(rep1.warnings.is_empty());

    // Second call within 6h TTL must use cache (0 HTTP calls)
    let calls_after_first = log.lock().unwrap().len();
    let rep2 = refresh_catalyst_feeds(&store, &urls, false).await.unwrap();
    assert!(rep2.used_cache);
    assert_eq!(log.lock().unwrap().len(), calls_after_first);

    // Manual entry is still intact
    let all_occ = store.list_catalyst_occurrences().unwrap();
    assert!(
        all_occ
            .iter()
            .any(|o| o.id == manual.id && o.source == "manual" && o.notes.as_deref() == Some("Keep me intact"))
    );

    // Unreachable URL returns warning without erroring
    let bad_urls = ExternalFeedUrls {
        worldstate_url: "http://127.0.0.1:1/bad".into(),
        steam_news_url: "http://127.0.0.1:1/bad".into(),
    };
    let rep_warn = refresh_catalyst_feeds(&store, &bad_urls, true).await.unwrap();
    assert_eq!(rep_warn.warnings.len(), 2);

    // Recurrence hints attach to SpreadOpportunity
    store
        .save_catalog(&[CatalogItem {
            id: None,
            url_name: "exodia_contagion".into(),
            item_name: "Exodia Contagion".into(),
            thumb: None,
            tags: vec!["arcane_enhancement".into()],
            max_rank: Some(3),
        }])
        .unwrap();
    store
        .save_orders(
            "exodia_contagion",
            &[
                make_order("eb", "exodia_contagion", OrderSide::Buy, 30, 1, UserStatus::InGame),
                make_order("es", "exodia_contagion", OrderSide::Sell, 50, 1, UserStatus::InGame),
            ],
            1_700_000_000,
        )
        .unwrap();
    let spreads = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    assert!(!spreads[0].recurrence_hints.is_empty());
    assert!(spreads[0].recurrence_hints.len() <= 2);

    // Multi-year price rollup (365days & all) + idempotent CSV/JSON import
    let csv = "\
url_name,source,window,datetime,order_type,mod_rank,volume,avg_price,median
exodia_contagion,closed,archive,2024-01-01T00:00:00Z,closed,-1,10,40.0,40.0
exodia_contagion,closed,archive,2025-12-01T00:00:00Z,closed,-1,20,55.0,55.0
exodia_contagion,closed,90days,2025-12-01T00:00:00Z,closed,-1,22,58.0,58.0
exodia_contagion,closed,90days,2026-12-20T00:00:00Z,closed,-1,30,65.0,65.0
";
    let imp_csv = store.import_historical_stats_csv(csv, None).unwrap();
    assert_eq!(imp_csv.rows_imported, 4);
    // Re-importing same CSV is idempotent
    let imp_csv_2 = store.import_historical_stats_csv(csv, None).unwrap();
    assert_eq!(imp_csv_2.rows_imported, 4);

    let all_series = store
        .load_series(
            "exodia_contagion",
            &SeriesQuery {
                source: "closed".into(),
                window: "all".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    // 2025-12-01 deduplicated preferring '90days' (58.0 over 55.0) => 3 unique days
    assert_eq!(all_series.len(), 3);
    assert_eq!(all_series[1].avg_price, Some(58.0));

    let y_series = store
        .load_series(
            "exodia_contagion",
            &SeriesQuery {
                source: "closed".into(),
                window: "365days".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    // 2024-01-01 excluded from trailing 365 days relative to 2026-12-20
    assert_eq!(y_series.len(), 1);
    assert_eq!(y_series[0].datetime, "2026-12-20T00:00:00Z");

    let json_import = store
        .import_historical_stats_json(
            r#"[{"datetime":"2023-06-01T00:00:00Z","avg_price":35.0,"median":35.0,"volume":8}]"#,
            Some("exodia_contagion"),
        )
        .unwrap();
    assert_eq!(json_import.rows_imported, 1);
    assert_eq!(
        store
            .available_ranks("exodia_contagion", "closed", "all")
            .unwrap(),
        vec![-1]
    );

    server_handle.abort();
    cleanup_db(&db_path);
}
