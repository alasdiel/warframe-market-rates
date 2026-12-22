use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::NaiveDate;
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request as WsReq, Response as WsResp};
use wfm_core::catalysts::{
    ExternalFeedUrls, SeedCatalystRow, compute_recurrence_status, refresh_catalyst_feeds,
};
use wfm_core::export_csv::{arbitrage_to_csv, spreads_to_csv};
use wfm_core::models::{
    AnalyticsQuery, ApiStatsPayload, ArbitragePartBreakdown, CatalogItem, CatalystCategory,
    CatalystOccurrence, CreateCatalystRequest, MarketOrder, ModRarity, OrderSide, PrimeSetRecipe,
    RankUpgradeQuery, SeriesQuery, SetArbitrageOpportunity, SetPart, SpreadQuery, SpreadSort,
    StatPoint, UserStatus, WatchlistImportPayload,
};
use wfm_core::trades::{
    ayatan_endo_yield, compute_ayatan_endo, compute_ducat_efficiency,
    compute_rank_upgrade_opportunities, compute_relic_refinement_spreads,
    compute_spread_opportunities, fill_buy_revenue,
};
use wfm_core::ws::{LiveStreamManager, StreamEvent, StreamState, WsConfig, handle_ws_text_frame};
use wfm_core::MarketStore;

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "wfm_challenger_{name}_{}_{nanos}.db",
        std::process::id()
    ))
}

fn cleanup_db(path: &PathBuf) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

fn mk_order(id: &str, slug: &str, side: OrderSide, plat: i64, qty: i64) -> MarketOrder {
    MarketOrder {
        id: id.into(),
        url_name: slug.into(),
        order_type: side,
        platinum: plat,
        quantity: qty,
        per_trade: 1,
        rank: -1,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        visible: true,
        user_status: UserStatus::InGame,
        ingame_name: format!("tenno_{id}"),
        platform: "pc".into(),
        crossplay: true,
        reputation: 5,
        updated_at: "2026-12-21T00:00:00Z".into(),
    }
}

#[test]
fn challenger_p1_fill_buy_revenue_and_slippage_edge_cases() {
    // 1. qty == 0 always succeeds with 0 revenue
    let mut b_pt2 = mk_order("b1", "x", OrderSide::Buy, 30, 3);
    b_pt2.per_trade = 2;
    let b_pt1 = mk_order("b2", "x", OrderSide::Buy, 12, 2);
    let mut b_hidden = mk_order("b3", "x", OrderSide::Buy, 999, 10);
    b_hidden.visible = false;
    let mut b_zero = mk_order("b4", "x", OrderSide::Buy, 0, 10);
    b_zero.platinum = 0;

    let orders = vec![b_pt2.clone(), b_pt1.clone(), b_hidden, b_zero];
    let r0 = fill_buy_revenue(&orders, 0);
    assert!(r0.available);
    assert_eq!(r0.total_revenue_plat, Some(0));
    assert_eq!(r0.unit_max_buy_plat, Some(30));
    assert_eq!(r0.available_buy_qty, 5);

    // 2. Partial remainder with per_trade=2 (qty=3 -> takes 2 from b_pt2 @ 30, 1 from b_pt1 @ 12)
    let r3 = fill_buy_revenue(&orders, 3);
    assert!(r3.available);
    assert_eq!(r3.total_revenue_plat, Some(2 * 30 + 12));

    // 3. Insufficient depth (qty=5: b_pt2 only yields 2 because avail=3 < 4 for step=2; b_pt1 yields 2 -> total 4 < 5)
    let r5 = fill_buy_revenue(&orders, 5);
    assert!(!r5.available);
    assert_eq!(r5.total_revenue_plat, None);
    assert_eq!(r5.unit_max_buy_plat, Some(30));
    assert_eq!(r5.available_buy_qty, 5);

    // 4. MultiUnitSpreadMetrics slippage direction on thin book + bait ask
    let db_path = temp_db_path("slippage_dir");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    // Best buy = 50 (qty 1), second buy = 30 (qty 2)
    // Bait ask = 70 (qty 1), second ask = 100 (qty 2)
    // spread_plat = 20
    // For qty=2: bid_rev = 50 + 30 = 80 (bid_slippage = 100 - 80 = 20)
    //            ask_cost = 70 + 100 = 170 (ask_slippage = 170 - 140 = 30)
    //            total_slippage = 50
    //            slippage_adjusted = 20*2 - 50 = -10 (strictly reduced below 40!)
    //            executable = -10 - 4 = -14, avg_per_unit = -5.0
    store
        .save_orders(
            "bait_item",
            &[
                mk_order("bb1", "bait_item", OrderSide::Buy, 50, 1),
                mk_order("bb2", "bait_item", OrderSide::Buy, 30, 2),
                mk_order("bs1", "bait_item", OrderSide::Sell, 70, 1),
                mk_order("bs2", "bait_item", OrderSide::Sell, 100, 2),
            ],
            now,
        )
        .unwrap();

    let ops = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            min_profit: -100,
            min_roi: -1000.0,
            qty: 3, // non-standard qty beyond [1,2,5]
            sort: SpreadSort::Profit,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(ops.len(), 1);
    let op = &ops[0];
    let m1 = op.multi_unit.iter().find(|m| m.qty == 1).unwrap();
    assert!(m1.available);
    assert_eq!(m1.total_slippage_plat, Some(0));
    assert_eq!(m1.slippage_adjusted_spread_plat, Some(20));

    let m2 = op.multi_unit.iter().find(|m| m.qty == 2).unwrap();
    assert!(m2.available);
    assert_eq!(m2.total_slippage_plat, Some(50));
    assert_eq!(m2.slippage_adjusted_spread_plat, Some(-10));
    assert_eq!(m2.executable_spread_plat, Some(-14));
    assert_eq!(m2.avg_spread_per_unit, Some(-5.0));

    let m3 = op.multi_unit.iter().find(|m| m.qty == 3).unwrap();
    assert!(m3.available);
    // bid_rev = 50 + 30*2 = 110 (slip 40); ask_cost = 70 + 100*2 = 270 (slip 60); total slip 100
    // adjusted = 20*3 - 100 = -40
    assert_eq!(m3.total_slippage_plat, Some(100));
    assert_eq!(m3.slippage_adjusted_spread_plat, Some(-40));

    let m5 = op.multi_unit.iter().find(|m| m.qty == 5).unwrap();
    assert!(!m5.available);
    assert_eq!(m5.slippage_adjusted_spread_plat, None);

    cleanup_db(&db_path);
}

#[test]
fn challenger_p1_rank_upgrades_arcane_and_per_trade_exclusions() {
    let db_path = temp_db_path("rank_up_exclusions");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "arcane_tricky".into(),
                item_name: "Arcane Tricky".into(),
                thumb: None,
                // Even if tagged "mod" alongside "arcane_enhancement", MUST be excluded!
                tags: vec!["mod".into(), "arcane_enhancement".into()],
                max_rank: Some(5),
            },
            CatalogItem {
                id: None,
                url_name: "real_mod".into(),
                item_name: "Real Mod".into(),
                thumb: None,
                tags: vec!["mod".into(), "uncommon".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "real_r5_mod".into(),
                item_name: "Intensify".into(),
                thumb: None,
                tags: vec!["mod".into(), "rare".into()],
                max_rank: Some(5),
            },
        ])
        .unwrap();

    let mut a0 = mk_order("a0", "arcane_tricky", OrderSide::Sell, 10, 1);
    a0.rank = 0;
    let mut a5 = mk_order("a5", "arcane_tricky", OrderSide::Sell, 500, 1);
    a5.rank = 5;
    store.save_orders("arcane_tricky", &[a0, a5], now).unwrap();

    // real_mod: cheap rank 0 has per_trade = 2 (MUST be excluded!), valid per_trade = 1 is 25p
    let mut m0_bulk = mk_order("m0b", "real_mod", OrderSide::Sell, 5, 10);
    m0_bulk.rank = 0;
    m0_bulk.per_trade = 2;
    let mut m0_single = mk_order("m0s", "real_mod", OrderSide::Sell, 25, 1);
    m0_single.rank = 0;
    let mut m10_bulk = mk_order("m10b", "real_mod", OrderSide::Sell, 90, 4);
    m10_bulk.rank = 10;
    m10_bulk.per_trade = 2;
    let mut m10_single = mk_order("m10s", "real_mod", OrderSide::Sell, 125, 1);
    m10_single.rank = 10;
    store
        .save_orders("real_mod", &[m0_bulk, m0_single, m10_bulk, m10_single], now)
        .unwrap();

    // real_r5_mod: legitimate rank-5 mod
    let mut r0 = mk_order("r0", "real_r5_mod", OrderSide::Sell, 5, 1);
    r0.rank = 0;
    let mut r5 = mk_order("r5", "real_r5_mod", OrderSide::Sell, 35, 1);
    r5.rank = 5;
    store.save_orders("real_r5_mod", &[r0, r5], now).unwrap();

    // Verify strict variant isolation in compute_spread_opportunities (no cross-rank spreads)
    let spreads = compute_spread_opportunities(
        &store,
        &SpreadQuery {
            min_profit: -100,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(spreads.is_empty());

    let upgrades = compute_rank_upgrade_opportunities(
        &store,
        &RankUpgradeQuery {
            endo_plat_per_1k: f64::NAN,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(upgrades.len(), 2);
    assert!(upgrades.iter().all(|u| u.url_name != "arcane_tricky"));

    let real_mod = upgrades.iter().find(|u| u.url_name == "real_mod").unwrap();
    assert_eq!(real_mod.rarity, ModRarity::Uncommon);
    assert_eq!(real_mod.rank_0_buy, 25);
    assert_eq!(real_mod.rank_max_sell, 125);
    assert_eq!(real_mod.gross_margin_plat, 100);
    assert_eq!(real_mod.endo_cost, 20_460);

    let r5_mod = upgrades
        .iter()
        .find(|u| u.url_name == "real_r5_mod")
        .unwrap();
    assert_eq!(r5_mod.max_rank, 5);
    assert_eq!(r5_mod.endo_cost, 30 * 31);
    assert_eq!(r5_mod.credit_cost, 1449 * 31);

    cleanup_db(&db_path);
}

#[test]
fn challenger_p1_watchlist_import_empty_vs_populated_and_csv_escaping() {
    // Empty catalog import inserts and flags unknown_slugs, trims/dedups/skips empty strings
    let db_empty = temp_db_path("wl_empty_cat");
    let store_empty = MarketStore::open(&db_empty).unwrap();
    let rep1 = store_empty
        .import_watchlist(&WatchlistImportPayload::Slugs(vec![
            "  wisp_prime_set ".into(),
            "".into(),
            "   ".into(),
            "wisp_prime_set".into(),
            "custom_slug".into(),
        ]))
        .unwrap();
    assert_eq!(rep1.added, 2);
    assert_eq!(rep1.skipped_duplicates, 0);
    assert_eq!(rep1.unknown_slugs, vec!["wisp_prime_set", "custom_slug"]);
    assert_eq!(rep1.total_watchlist, 2);

    // Populated catalog rejects unknown slugs and supports Bundle/List payloads
    store_empty
        .save_catalog(&[CatalogItem {
            id: None,
            url_name: "gauss_prime_set".into(),
            item_name: "Gauss Prime Set".into(),
            thumb: None,
            tags: vec!["prime".into(), "set".into()],
            max_rank: None,
        }])
        .unwrap();

    let bundle_json = serde_json::json!({
        "items": [
            { "url_name": " wisp_prime_set ", "category": "prime_set" },
            { "url_name": "gauss_prime_set", "category": "prime_set" },
            { "url_name": "totally_fake_item" }
        ]
    });
    let payload: WatchlistImportPayload = serde_json::from_value(bundle_json).unwrap();
    let rep2 = store_empty.import_watchlist(&payload).unwrap();
    assert_eq!(rep2.added, 1); // gauss_prime_set added
    assert_eq!(rep2.skipped_duplicates, 1); // wisp_prime_set already present
    assert_eq!(rep2.unknown_slugs, vec!["totally_fake_item"]);
    assert_eq!(rep2.total_watchlist, 3);
    assert!(
        !store_empty
            .watchlist_url_set()
            .unwrap()
            .contains("totally_fake_item")
    );

    // CSV RFC-4180 escaping with commas, quotes, newlines, CR, and non-finite floats
    let csv = spreads_to_csv(&[wfm_core::SpreadOpportunity {
        url_name: "weird_item".into(),
        item_name: "Line1, \"Quoted\"\r\nLine2".into(),
        rank: -1,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        variant_label: None,
        tags: vec![],
        best_buy: 10,
        best_sell: 20,
        second_buy: None,
        second_sell: None,
        spread_plat: 10,
        executable_spread_plat: 8,
        roi_pct: 100.0,
        buy_order_count: 1,
        sell_order_count: 1,
        buy_quantity: 1,
        sell_quantity: 1,
        volume_48h: None,
        avg_price_48h: Some(f64::NAN),
        outlier_warning: false,
        liquidity_score: 1.0,
        fetched_at: None,
        multi_unit: vec![],
        avg_price_90d: Some(f64::INFINITY),
        price_vs_90d_pct: None,
        trend_delta_pct: None,
        recurrence_hints: vec![],
    }]);
    assert!(csv.contains("\"Line1, \"\"Quoted\"\"\r\nLine2\""));
    assert!(!csv.contains("NaN"));
    assert!(!csv.contains("inf"));

    let arb_csv = arbitrage_to_csv(&[SetArbitrageOpportunity {
        set_url_name: "s1".into(),
        set_name: "Set, \"A\"".into(),
        complete: true,
        parts_buy_cost_plat: Some(10),
        parts_bid_cost_plat: Some(8),
        set_best_sell: Some(20),
        set_best_buy: Some(15),
        profit_plat: Some(10),
        roi_pct: Some(100.0),
        instant_profit_plat: Some(5),
        instant_roi_pct: Some(50.0),
        missing_parts: vec![],
        parts: vec![ArbitragePartBreakdown {
            part_url_name: "p1".into(),
            part_name: "Part, \"One\"".into(),
            quantity: 1,
            unit_min_sell_plat: Some(10),
            total_cost_plat: Some(10),
            available_sell_qty: 1,
            best_buy_plat: Some(8),
            available: true,
        }],
        fetched_at: None,
        recurrence_hints: vec![],
    }]);
    assert!(arb_csv.contains("\"Set, \"\"A\"\"\""));
    assert!(arb_csv.contains("\"1x Part, \"\"One\"\" (10p)\""));

    cleanup_db(&db_empty);
}

#[test]
fn challenger_p2_analytics_edge_cases_and_90d_zero_guard() {
    let db_path = temp_db_path("p2_edge_cases");
    let store = MarketStore::open(&db_path).unwrap();
    let now = 1_700_000_000;

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "ayatan_ayr_sculpture".into(),
                item_name: "Ayatan Ayr Sculpture".into(),
                thumb: None,
                tags: vec!["ayatan_sculpture".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "meso_m1_relic".into(),
                item_name: "Meso M1 Relic".into(),
                thumb: None,
                tags: vec!["relic".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "incomplete_relic".into(),
                item_name: "Incomplete Relic".into(),
                thumb: None,
                tags: vec!["relic".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "non_relic_item".into(),
                item_name: "Non Relic Item".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    // Ducats: None, 0, and buy-only / per_trade>1 parts excluded
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "edge_set".into(),
            set_name: "Edge Set".into(),
            tags: vec!["set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![
                SetPart {
                    set_url_name: "edge_set".into(),
                    part_url_name: "none_ducats".into(),
                    part_name: "None Ducats".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: None,
                },
                SetPart {
                    set_url_name: "edge_set".into(),
                    part_url_name: "buy_only_ducats".into(),
                    part_name: "Buy Only Ducats".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(100),
                },
                SetPart {
                    set_url_name: "edge_set".into(),
                    part_url_name: "bulk_only_ducats".into(),
                    part_name: "Bulk Only Ducats".into(),
                    quantity: 1,
                    thumb: None,
                    ducats: Some(45),
                },
            ],
        })
        .unwrap();

    store
        .save_orders(
            "none_ducats",
            &[mk_order("nd1", "none_ducats", OrderSide::Sell, 5, 1)],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "buy_only_ducats",
            &[mk_order("bo1", "buy_only_ducats", OrderSide::Buy, 5, 1)],
            now,
        )
        .unwrap();
    let mut bulk_ducat = mk_order("bd1", "bulk_only_ducats", OrderSide::Sell, 5, 5);
    bulk_ducat.per_trade = 2;
    store
        .save_orders("bulk_only_ducats", &[bulk_ducat], now)
        .unwrap();

    let ducats = compute_ducat_efficiency(&store, &AnalyticsQuery::default()).unwrap();
    assert!(ducats.is_empty());

    // Ayatan Ayr: max_amber=0, max_cyan=3
    assert_eq!(ayatan_endo_yield("ayatan_ayr_sculpture", 0, 3), Some(1425));
    assert_eq!(ayatan_endo_yield("ayatan_ayr_sculpture", 1, 0), None);
    let mut ayr_bad = mk_order("ab", "ayatan_ayr_sculpture", OrderSide::Sell, 2, 1);
    ayr_bad.amber_stars = Some(1); // invalid for Ayr
    ayr_bad.cyan_stars = Some(0);
    let mut ayr_ok = mk_order("ao", "ayatan_ayr_sculpture", OrderSide::Sell, 10, 1);
    ayr_ok.amber_stars = Some(0);
    ayr_ok.cyan_stars = Some(3);
    let ayr_none = mk_order("an", "ayatan_ayr_sculpture", OrderSide::Sell, 1, 1);
    store
        .save_orders("ayatan_ayr_sculpture", &[ayr_bad, ayr_ok, ayr_none], now)
        .unwrap();

    let endo = compute_ayatan_endo(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(endo.len(), 1);
    assert_eq!(endo[0].variant_label, "0A / 3C");
    assert_eq!(endo[0].endo_yield, 1425);

    // Relics: case-insensitive intact/radiant, missing side excluded, non-relic excluded
    let mut ri = mk_order("ri", "meso_m1_relic", OrderSide::Sell, 5, 1);
    ri.subtype = Some("INTACT".into());
    let mut rr = mk_order("rr", "meso_m1_relic", OrderSide::Sell, 20, 1);
    rr.subtype = Some("  RaDiAnT ".into());
    store.save_orders("meso_m1_relic", &[ri, rr], now).unwrap();

    let mut inc_i = mk_order("ii", "incomplete_relic", OrderSide::Sell, 5, 1);
    inc_i.subtype = Some("intact".into());
    store
        .save_orders("incomplete_relic", &[inc_i], now)
        .unwrap();

    let mut nr_i = mk_order("nri", "non_relic_item", OrderSide::Sell, 5, 1);
    nr_i.subtype = Some("intact".into());
    let mut nr_r = mk_order("nrr", "non_relic_item", OrderSide::Sell, 20, 1);
    nr_r.subtype = Some("radiant".into());
    store
        .save_orders("non_relic_item", &[nr_i, nr_r], now)
        .unwrap();

    let relics = compute_relic_refinement_spreads(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(relics.len(), 1);
    assert_eq!(relics[0].url_name, "meso_m1_relic");
    assert_eq!(relics[0].refinement_spread_plat, 15);

    // 90d zero/missing divergence never yields NaN/Inf or drops row
    store
        .save_orders(
            "no_90d_item",
            &[
                mk_order("n9b", "no_90d_item", OrderSide::Buy, 10, 1),
                mk_order("n9s", "no_90d_item", OrderSide::Sell, 20, 1),
            ],
            now,
        )
        .unwrap();
    let mut closed_48 = BTreeMap::new();
    closed_48.insert(
        "48hours".to_string(),
        vec![StatPoint {
            datetime: "2026-12-21T00:00:00Z".into(),
            volume: Some(5),
            min_price: None,
            max_price: None,
            open_price: None,
            closed_price: None,
            avg_price: Some(15.0),
            wa_price: None,
            median: Some(15.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "no_90d_item",
            &ApiStatsPayload {
                statistics_closed: closed_48,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    let spreads = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    let item = spreads
        .iter()
        .find(|s| s.url_name == "no_90d_item")
        .unwrap();
    assert_eq!(item.avg_price_90d, None);
    assert_eq!(item.price_vs_90d_pct, None);
    assert_eq!(item.trend_delta_pct, None);
    let json = serde_json::to_string(item).unwrap();
    assert!(!json.contains("NaN"));
    assert!(!json.contains("Infinity"));

    cleanup_db(&db_path);
}

#[tokio::test]
async fn challenger_p2_ws_rapid_deltas_ttl_and_bounded_reconnects() {
    let db_path = temp_db_path("p2_ws_stress");
    let store = Arc::new(MarketStore::open(&db_path).unwrap());

    // Pre-existing snapshot for cached_slug at fetched_at = 5555
    store
        .save_orders(
            "cached_slug",
            &[mk_order("seed1", "cached_slug", OrderSide::Sell, 50, 1)],
            5555,
        )
        .unwrap();

    // Synchronous handle_ws_text_frame stress: malformed frame + rapid upserts + remove without url_name
    assert!(handle_ws_text_frame(&store, "not valid json").is_none());
    assert!(handle_ws_text_frame(&store, r#"{"type":"@WS/UNKNOWN","payload":{}}"#).is_none());

    for i in 0..40 {
        let frame = serde_json::json!({
            "type": if i % 2 == 0 { "@WS/ORDERS/NEW" } else { "@WS/ORDERS/UPDATE" },
            "payload": {
                "url_name": "cached_slug",
                "order": {
                    "id": format!("ws_{i}"),
                    "type": "sell",
                    "platinum": 100 + i,
                    "quantity": 1,
                    "visible": true,
                    "user": { "ingameName": "RapidTenno", "status": "ingame" }
                }
            }
        })
        .to_string();
        assert!(handle_ws_text_frame(&store, &frame).is_some());
    }

    // Remove by order_id ONLY (no slug in payload)
    let rem_no_slug = serde_json::json!({
        "type": "@WS/ORDERS/REMOVE",
        "payload": { "orderId": "ws_0" }
    })
    .to_string();
    assert!(handle_ws_text_frame(&store, &rem_no_slug).is_some());

    let (fetched_at, orders) = store.load_orders("cached_slug").unwrap();
    assert_eq!(fetched_at, Some(5555)); // NEVER spoofed!
    assert_eq!(orders.len(), 40); // seed1 + ws_1..ws_39

    // Seed catalog IDs for v2 itemId resolution
    store
        .save_catalog(&[
            CatalogItem {
                id: Some("id_stream_uncached".into()),
                url_name: "stream_uncached".into(),
                item_name: "Stream Uncached".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
            CatalogItem {
                id: Some("id_ignored_other".into()),
                url_name: "ignored_other".into(),
                item_name: "Ignored Other".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
        ])
        .unwrap();

    // LiveStreamManager rapid deltas over mock WS server + clean stop()
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_handle = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let ws = accept_hdr_async(stream, |req: &WsReq, mut resp: WsResp| {
            let proto = req
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|v| v.to_str().ok());
            assert_eq!(proto, Some("wfm"));
            resp.headers_mut()
                .insert("sec-websocket-protocol", "wfm".parse().unwrap());
            Ok(resp)
        })
        .await
        .unwrap();
        let (mut write, mut read) = ws.split();
        if let Some(Ok(Message::Text(sub_txt))) = read.next().await {
            let sub_val: serde_json::Value = serde_json::from_str(&sub_txt).unwrap();
            assert_eq!(sub_val["route"], "@wfm|cmd/subscribe/newOrders");
        } else {
            panic!("expected v2 subscribe frame");
        }

        // Send a non-target item event to ensure target filtering drops it
        let non_target = serde_json::json!({
            "route": "@wfm|event/subscriptions/newOrder",
            "payload": {
                "id": "ignored_burst",
                "type": "sell",
                "platinum": 999,
                "quantity": 1,
                "visible": true,
                "itemId": "id_ignored_other",
                "user": { "ingameName": "OtherUser", "status": "ingame" }
            }
        })
        .to_string();
        let _ = write.send(Message::Text(non_target.into())).await;

        for i in 0..25 {
            let msg = serde_json::json!({
                "route": if i % 2 == 0 { "@wfm|event/subscriptions/newOrder" } else { "@wfm|event/subscriptions/orderUpdated" },
                "payload": {
                    "id": format!("burst_{i}"),
                    "type": "buy",
                    "platinum": 20 + i,
                    "quantity": 1,
                    "visible": true,
                    "itemId": "id_stream_uncached",
                    "user": { "ingameName": "BurstUser", "status": "ingame" }
                }
            })
            .to_string();
            let _ = write.send(Message::Text(msg.into())).await;
        }
        while let Some(Ok(_)) = read.next().await {}
    });

    let mgr = LiveStreamManager::new(
        Arc::clone(&store),
        WsConfig {
            ws_url: format!("ws://{addr}/socket"),
            user_agent: "challenger-ws/1.0".into(),
            idle_timeout: Duration::from_secs(30),
            max_subscriptions: 10,
            max_reconnects: 1,
        },
    );
    assert_eq!(mgr.status().state, StreamState::Stopped);

    let mut rx = mgr.subscribe_events();
    mgr.start(vec!["stream_uncached".into()]).await.unwrap();

    let mut count = 0;
    let deadline = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(deadline);
    while count < 25 {
        tokio::select! {
            ev = rx.recv() => {
                if let Ok(StreamEvent::OrderDelta { .. }) = ev {
                    count += 1;
                }
            }
            _ = &mut deadline => panic!("timed out waiting for 25 WS deltas (got {count})"),
        }
    }

    let stopped = mgr.stop().await;
    assert_eq!(stopped.state, StreamState::Stopped);
    let (uncached_fetched_at, uncached_orders) = store.load_orders("stream_uncached").unwrap();
    assert_eq!(uncached_fetched_at, None); // NEVER created by WS deltas!
    assert_eq!(uncached_orders.len(), 25);
    assert!(store.load_orders("ignored_other").unwrap().1.is_empty());

    server_handle.abort();

    // Bounded reconnects on closed port (max_reconnects = 0 stops immediately without sleeping)
    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead_listener.local_addr().unwrap();
    drop(dead_listener);

    let bounded_mgr = LiveStreamManager::new(
        Arc::clone(&store),
        WsConfig {
            ws_url: format!("ws://{dead_addr}/socket"),
            user_agent: "challenger-ws/1.0".into(),
            idle_timeout: Duration::from_secs(10),
            max_subscriptions: 5,
            max_reconnects: 0,
        },
    );
    bounded_mgr.start(vec!["x".into()]).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let st = bounded_mgr.status();
    assert_eq!(st.state, StreamState::Stopped);
    assert_eq!(st.reconnect_attempts, 0);

    cleanup_db(&db_path);
}

#[tokio::test]
async fn challenger_p3_catalysts_edge_cases_and_multiyear_rollup() {
    let db_path = temp_db_path("p3_edge_rollup");
    let store = MarketStore::open(&db_path).unwrap();

    // 1. Recurrence math: < 2 occurrences uses fallback median; future ended_at clamps to 0
    let now_epoch = NaiveDate::from_ymd_opt(2026, 12, 21)
        .unwrap()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .timestamp();
    let mut fallbacks = HashMap::new();
    fallbacks.insert("single_occ".into(), 100);

    let statuses = compute_recurrence_status(
        &[
            CatalystOccurrence {
                id: 1,
                catalyst_key: "single_occ".into(),
                title: "Single".into(),
                category: CatalystCategory::Operation,
                target_slugs: vec![],
                target_tags: vec!["tag1".into()],
                started_at: "2026-09-12".into(),
                ended_at: None,
                source: "seed".into(),
                notes: None,
                created_at: 0,
            },
            CatalystOccurrence {
                id: 2,
                catalyst_key: "future_active".into(),
                title: "Future Active".into(),
                category: CatalystCategory::Baro,
                target_slugs: vec![],
                target_tags: vec![],
                started_at: "2026-12-20".into(),
                ended_at: Some("2026-12-28".into()),
                source: "worldstate".into(),
                notes: None,
                created_at: 0,
            },
        ],
        now_epoch,
        &fallbacks,
    );
    let single = statuses
        .iter()
        .find(|s| s.catalyst_key == "single_occ")
        .unwrap();
    assert_eq!(single.min_interval_days, None);
    assert_eq!(single.median_interval_days, Some(100));
    assert_eq!(single.days_since_last, 100);
    assert!((single.cycle_maturity.unwrap() - 1.0).abs() < 1e-6);

    let future = statuses
        .iter()
        .find(|s| s.catalyst_key == "future_active")
        .unwrap();
    assert_eq!(future.days_since_last, 0);
    assert_eq!(future.cycle_maturity, None);

    // 2. Manual row preserved across upsert_synced_catalysts and unreachable external feeds non-fatal
    let manual = store
        .add_catalyst_occurrence(&CreateCatalystRequest {
            catalyst_key: "plague_star".into(),
            title: "Manual Plague Star Override".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".into()],
            target_tags: vec!["arcane_enhancement".into()],
            started_at: "2026-01-10".into(),
            ended_at: Some("2026-01-20".into()),
            notes: Some("My custom note".into()),
        })
        .unwrap();
    assert_eq!(manual.source, "manual");

    store
        .upsert_synced_catalysts(&[SeedCatalystRow {
            catalyst_key: "plague_star".into(),
            title: "Synced Overwrite Attempt".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec![],
            target_tags: vec![],
            started_at: "2026-01-10".into(),
            ended_at: None,
            source: "worldstate".into(),
            notes: Some("Should not overwrite manual".into()),
        }])
        .unwrap();

    let all_occ = store.list_catalyst_occurrences().unwrap();
    let manual_after = all_occ
        .iter()
        .find(|o| o.id == manual.id && o.source == "manual")
        .unwrap();
    assert_eq!(manual_after.title, "Manual Plague Star Override");
    assert_eq!(manual_after.notes.as_deref(), Some("My custom note"));

    // Unreachable feed port
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_port = dead.local_addr().unwrap().port();
    drop(dead);
    let report = refresh_catalyst_feeds(
        &store,
        &ExternalFeedUrls {
            worldstate_url: format!("http://127.0.0.1:{dead_port}/ws"),
            steam_news_url: format!("http://127.0.0.1:{dead_port}/steam"),
        },
        true,
    )
    .await
    .unwrap();
    assert_eq!(report.warnings.len(), 2);
    assert!(!store.load_catalyst_statuses(now_epoch).unwrap().is_empty());

    // 3. Multi-year rollup: 365days and all deduplicate same calendar day preferring '90days' over 'archive'
    let csv = "\
url_name,source,window,datetime,order_type,mod_rank,volume,min_price,max_price,open_price,closed_price,avg_price,wa_price,median,moving_avg
argon_scope,closed,archive,2025-01-01T00:00:00+00:00,closed,-1,10,20,30,22,25,25.0,25.0,25.0,25.0
argon_scope,closed,archive,2026-10-01T00:00:00+00:00,closed,-1,10,20,30,22,25,11.0,11.0,11.0,11.0
argon_scope,closed,90days,2026-10-01T12:00:00+00:00,closed,-1,20,25,35,28,32,99.0,99.0,99.0,99.0
argon_scope,closed,90days,2026-12-20T00:00:00+00:00,closed,-1,30,40,50,42,48,45.0,45.0,45.0,45.0
";
    let r1 = store.import_historical_stats_csv(csv, None).unwrap();
    assert_eq!(r1.rows_imported, 4);
    // Idempotent second import
    let r2 = store.import_historical_stats_csv(csv, None).unwrap();
    assert_eq!(r2.rows_imported, 4);

    let pts_all = store
        .load_series(
            "argon_scope",
            &SeriesQuery {
                source: "closed".into(),
                window: "all".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    assert_eq!(pts_all.len(), 3); // 2025-01-01, 2026-10-01 (deduped!), 2026-12-20
    let oct1 = pts_all
        .iter()
        .find(|p| p.datetime.starts_with("2026-10-01"))
        .unwrap();
    assert_eq!(oct1.median, Some(99.0)); // preferred '90days' over 'archive'

    let pts_365 = store
        .load_series(
            "argon_scope",
            &SeriesQuery {
                source: "closed".into(),
                window: "365days".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    assert_eq!(pts_365.len(), 2); // 2025-01-01 excluded (>365d before 2026-12-20)

    cleanup_db(&db_path);
}

#[test]
fn challenger_guardrail_wfm_core_has_no_web_deps() {
    let cargo_toml = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
    )
    .unwrap();
    assert!(!cargo_toml.contains("axum"));
    assert!(!cargo_toml.contains("tower-http"));
    assert!(!cargo_toml.contains("tauri"));
}
