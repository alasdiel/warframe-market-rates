use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wfm_core::{
    ArbitrageQuery, ArbitrageSort, CatalogItem, MarketOrder, MarketStore, OnlineScope, OrderSide,
    PrimeSetRecipe, ScanMode, ScanRequest, SetPart, SpreadQuery, SpreadSort, UserStatus, WfmClient,
    compute_arbitrage_opportunities, compute_spread_opportunities, fill_sell_cost, run_scan,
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
