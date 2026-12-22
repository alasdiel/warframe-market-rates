use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wfm_core::{
    AnalyticsQuery, ArbitrageQuery, CatalogItem, CatalystCategory, CatalystOccurrence,
    CreateTradeLogRequest, CyclePhase, MarketOrder, MarketStore, ModRarity, OrderSide,
    PrimeSetRecipe, RankUpgradeQuery, ScanMode, ScanRequest, SeriesQuery, SetPart, SpreadQuery,
    StatPoint, TradeStrategy, UserStatus, WatchlistImportItem, WatchlistImportPayload, WfmClient,
    arbitrage_to_csv, compute_arbitrage_opportunities, compute_ayatan_endo,
    compute_ducat_efficiency, compute_rank_upgrade_opportunities, compute_recurrence_status,
    compute_relic_refinement_spreads, compute_spread_opportunities, fill_buy_revenue, run_scan,
    spreads_to_csv,
};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDb {
    path: PathBuf,
}

impl TempDb {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("wfm_accept_core_{name}_{nanos}_{seq}.db"));
        Self { path }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(format!("{}-wal", self.path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.path.display()));
    }
}

fn mk_order(
    id: &str,
    url_name: &str,
    order_type: OrderSide,
    platinum: i64,
    quantity: i64,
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
        user_status: UserStatus::InGame,
        ingame_name: format!("tenno_{id}"),
        platform: "pc".to_string(),
        crossplay: true,
        reputation: 10,
        updated_at: "2026-12-21T00:00:00Z".to_string(),
    }
}

#[test]
fn acceptance_p1_1_fill_buy_revenue_and_all_mod_rarities() {
    let db = TempDb::new("p1_1_rarities");
    let store = MarketStore::open(&db.path).unwrap();
    let now = 1_700_000_000;

    // 1. fill_buy_revenue edge cases: per_trade > 1, invisible, zero qty, insufficient depth
    let mut invisible_bid = mk_order("inv", "x", OrderSide::Buy, 999, 10);
    invisible_bid.visible = false;
    let mut bulk_bid = mk_order("pt2", "x", OrderSide::Buy, 25, 4);
    bulk_bid.per_trade = 2;
    let single_bid = mk_order("pt1", "x", OrderSide::Buy, 18, 1);

    // Zero required qty
    let zero_fill = fill_buy_revenue(&[bulk_bid.clone()], 0);
    assert!(zero_fill.available);
    assert_eq!(zero_fill.total_revenue_plat, Some(0));

    // Request 1 when best bid requires per_trade=2 -> skips bulk_bid and takes single_bid @ 18p
    let one_fill = fill_buy_revenue(&[invisible_bid.clone(), bulk_bid.clone(), single_bid.clone()], 1);
    assert!(one_fill.available);
    assert_eq!(one_fill.total_revenue_plat, Some(18));

    // Request 3 -> takes 2 from bulk_bid (50p) + 1 from single_bid (18p) = 68p
    let three_fill = fill_buy_revenue(&[invisible_bid, bulk_bid.clone(), single_bid.clone()], 3);
    assert!(three_fill.available);
    assert_eq!(three_fill.total_revenue_plat, Some(68));

    // Insufficient depth -> available=false, total_revenue_plat=None
    let six_fill = fill_buy_revenue(&[bulk_bid, single_bid], 6);
    assert!(!six_fill.available);
    assert_eq!(six_fill.total_revenue_plat, None);

    // 2. All 4 ModRarities Endo & Credit costs at Rank 10 + Arcane exclusion
    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "common_r10".into(),
                item_name: "Common R10".into(),
                thumb: None,
                tags: vec!["mod".into(), "common".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "uncommon_r10".into(),
                item_name: "Uncommon R10".into(),
                thumb: None,
                tags: vec!["mod".into(), "uncommon".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "rare_r10".into(),
                item_name: "Rare R10".into(),
                thumb: None,
                tags: vec!["mod".into(), "rare".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "legendary_r10".into(),
                item_name: "Primed Legendary R10".into(),
                thumb: None,
                tags: vec!["mod".into(), "primed".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: None,
                url_name: "arcane_barrier".into(),
                item_name: "Arcane Barrier".into(),
                thumb: None,
                tags: vec!["arcane_enhancement".into()],
                max_rank: Some(5),
            },
        ])
        .unwrap();

    for (slug, r0_sell, r10_sell, r10_buy) in [
        ("common_r10", 2, 42, 30),
        ("uncommon_r10", 5, 65, 50),
        ("rare_r10", 10, 110, 90),
        ("legendary_r10", 25, 225, 190),
    ] {
        let mut s0 = mk_order(&format!("{slug}_s0"), slug, OrderSide::Sell, r0_sell, 1);
        s0.rank = 0;
        let mut s10 = mk_order(&format!("{slug}_s10"), slug, OrderSide::Sell, r10_sell, 1);
        s10.rank = 10;
        let mut b10 = mk_order(&format!("{slug}_b10"), slug, OrderSide::Buy, r10_buy, 1);
        b10.rank = 10;
        store.save_orders(slug, &[s0, s10, b10], now).unwrap();
    }

    let mut a0 = mk_order("a0", "arcane_barrier", OrderSide::Sell, 10, 1);
    a0.rank = 0;
    let mut a5 = mk_order("a5", "arcane_barrier", OrderSide::Sell, 300, 1);
    a5.rank = 5;
    store.save_orders("arcane_barrier", &[a0, a5], now).unwrap();

    let upgrades =
        compute_rank_upgrade_opportunities(&store, &RankUpgradeQuery::default()).unwrap();
    assert_eq!(upgrades.len(), 4);
    assert!(upgrades.iter().all(|u| u.url_name != "arcane_barrier"));

    let by_slug: HashMap<_, _> = upgrades.into_iter().map(|u| (u.url_name.clone(), u)).collect();
    let c = &by_slug["common_r10"];
    assert_eq!(c.rarity, ModRarity::Common);
    assert_eq!(c.endo_cost, 10_230);
    assert_eq!(c.credit_cost, 494_109);
    assert_eq!(c.gross_margin_plat, 40);
    assert_eq!(c.instant_margin_plat, Some(28));

    let u = &by_slug["uncommon_r10"];
    assert_eq!(u.rarity, ModRarity::Uncommon);
    assert_eq!(u.endo_cost, 20_460);
    assert_eq!(u.credit_cost, 988_218);

    let r = &by_slug["rare_r10"];
    assert_eq!(r.rarity, ModRarity::Rare);
    assert_eq!(r.endo_cost, 30_690);
    assert_eq!(r.credit_cost, 1_482_327);

    let l = &by_slug["legendary_r10"];
    assert_eq!(l.rarity, ModRarity::Legendary);
    assert_eq!(l.endo_cost, 40_920);
    assert_eq!(l.credit_cost, 1_976_436);
    assert!((l.plat_per_1k_endo - (200.0 / 40.92)).abs() < 1e-4);
}

#[test]
fn acceptance_p1_3_csv_escaping_and_offline_watchlist_import() {
    let db = TempDb::new("p1_3_csv_wl");
    let store = MarketStore::open(&db.path).unwrap();
    let now = 1_700_000_000;

    // Empty catalog import still records items offline & flags unknown_slugs
    let pre_cat = store
        .import_watchlist(&WatchlistImportPayload::Bundle {
            items: vec![WatchlistImportItem {
                url_name: "comma_item".into(),
                category: Some("custom".into()),
            }],
        })
        .unwrap();
    assert_eq!(pre_cat.added, 1);
    assert_eq!(pre_cat.unknown_slugs, vec!["comma_item"]);

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "comma_item".into(),
                item_name: r#"Mod, "Special" Edition"#.into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: Some(5),
            },
            CatalogItem {
                id: None,
                url_name: "quoted_set".into(),
                item_name: r#"Prime, "Gold" Set"#.into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    // List payload idempotent with existing comma_item + adding quoted_set
    let list_imp = store
        .import_watchlist(&WatchlistImportPayload::List(vec![
            WatchlistImportItem {
                url_name: "comma_item".into(),
                category: None,
            },
            WatchlistImportItem {
                url_name: "quoted_set".into(),
                category: Some("prime_set".into()),
            },
        ]))
        .unwrap();
    assert_eq!(list_imp.added, 1);
    assert_eq!(list_imp.skipped_duplicates, 1);
    assert!(list_imp.unknown_slugs.is_empty());

    let mut b = mk_order("cb", "comma_item", OrderSide::Buy, 10, 1);
    b.rank = 5;
    let mut s = mk_order("cs", "comma_item", OrderSide::Sell, 25, 1);
    s.rank = 5;
    store.save_orders("comma_item", &[b, s], now).unwrap();

    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "quoted_set".into(),
            set_name: r#"Prime, "Gold" Set"#.into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "quoted_set".into(),
                part_url_name: "quoted_part".into(),
                part_name: "Quoted Part".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(45),
            }],
        })
        .unwrap();
    store
        .save_orders("quoted_part", &[mk_order("qp", "quoted_part", OrderSide::Sell, 12, 1)], now)
        .unwrap();
    store
        .save_orders("quoted_set", &[mk_order("qs", "quoted_set", OrderSide::Sell, 40, 1)], now)
        .unwrap();

    let spreads = compute_spread_opportunities(&store, &SpreadQuery::default()).unwrap();
    let spreads_csv = spreads_to_csv(&spreads);
    assert!(spreads_csv.contains(r#""Mod, ""Special"" Edition""#));
    assert!(spreads_csv.contains("Rank 5"));
    assert!(spreads_csv.contains(&now.to_string()));

    let arbs = compute_arbitrage_opportunities(&store, &ArbitrageQuery::default()).unwrap();
    let arbs_csv = arbitrage_to_csv(&arbs);
    assert!(arbs_csv.contains(r#""Prime, ""Gold"" Set""#));
    assert!(arbs_csv.contains(&now.to_string()));

    // Trade log WAL atomicity check
    let t = store
        .add_trade_log(&CreateTradeLogRequest {
            url_name: "comma_item".into(),
            variant_label: Some("Rank 5".into()),
            strategy: TradeStrategy::Spread,
            buy_plat: 10,
            sell_plat: 25,
            quantity: 2,
            notes: None,
            closed_at: Some(now),
        })
        .unwrap();
    assert_eq!(t.profit_plat, 30);
    assert_eq!(store.list_trade_log().unwrap().summary.total_profit_plat, 30);
    assert!(store.delete_trade_log(t.id).unwrap());
    assert_eq!(store.list_trade_log().unwrap().summary.total_profit_plat, 0);
}

#[tokio::test]
async fn acceptance_p2_1_p2_2_analytics_and_zero_stats_requests_by_default() {
    let db = TempDb::new("p2_1_2");
    let store = MarketStore::open(&db.path).unwrap();
    let now = 1_700_000_000;

    // Ducat deduplication across two sets sharing the same prime part
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "set_one".into(),
            set_name: "Set One".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "set_one".into(),
                part_url_name: "shared_prime_bp".into(),
                part_name: "Shared Prime BP".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(45),
            }],
        })
        .unwrap();
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "set_two".into(),
            set_name: "Set Two".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "set_two".into(),
                part_url_name: "shared_prime_bp".into(),
                part_name: "Shared Prime BP".into(),
                quantity: 2,
                thumb: None,
                ducats: Some(45),
            }],
        })
        .unwrap();
    store
        .save_orders(
            "shared_prime_bp",
            &[mk_order("sp1", "shared_prime_bp", OrderSide::Sell, 5, 2)],
            now,
        )
        .unwrap();

    let ducats = compute_ducat_efficiency(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(ducats.len(), 1);
    assert_eq!(ducats[0].ducats, 45);
    assert!((ducats[0].ducats_per_plat - 9.0).abs() < 1e-6);

    // Ayatan intermediate socket yield (Anasa 1A/1C: 2000 + (1450 * 3) / 6 = 2725)
    let mut anasa_mid = mk_order("am", "ayatan_anasa_sculpture", OrderSide::Sell, 10, 1);
    anasa_mid.amber_stars = Some(1);
    anasa_mid.cyan_stars = Some(1);
    store
        .save_orders("ayatan_anasa_sculpture", &[anasa_mid], now)
        .unwrap();
    let endo = compute_ayatan_endo(&store, &AnalyticsQuery::default()).unwrap();
    assert_eq!(endo.len(), 1);
    assert_eq!(endo[0].variant_label, "1A / 1C");
    assert_eq!(endo[0].endo_yield, 2725);

    // Relic with only intact orders (missing radiant) must be excluded
    let mut intact_only = mk_order("io", "meso_x1_relic", OrderSide::Sell, 3, 1);
    intact_only.subtype = Some("intact".into());
    store.save_orders("meso_x1_relic", &[intact_only], now).unwrap();
    assert!(
        compute_relic_refinement_spreads(&store, &AnalyticsQuery::default())
            .unwrap()
            .is_empty()
    );

    // P2.2: include_stats=false performs ZERO /v1/items/.../statistics requests
    let paths_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let log_clone = Arc::clone(&paths_log);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let log = Arc::clone(&log_clone);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let path = raw
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .to_string();
                log.lock().unwrap().push(path);
                let body = r#"{"data":[]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });
        }
    });

    let client = WfmClient::with_base_urls(
        20.0,
        "wfm-accept/1.0",
        format!("http://{addr}/v1"),
        format!("http://{addr}/v2"),
    )
    .unwrap();
    let req = ScanRequest {
        mode: ScanMode::Items,
        url_names: vec!["shared_prime_bp".into()],
        tag: None,
        sets_only: false,
        query: None,
        limit: 10,
        max_targets: 10,
        include_set_parts: false,
        include_stats: false,
        ttl_seconds: 0,
        force_refresh: true,
    };
    let rep = run_scan(&client, &store, &req).await.unwrap();
    assert_eq!(rep.fetched_from_api, 1);
    let recorded = paths_log.lock().unwrap();
    assert!(recorded.iter().all(|p| !p.contains("/statistics")));
    server.abort();
}

#[test]
fn acceptance_p3_recurrence_fixed_variable_set_hints_and_multiyear_stats() {
    let db = TempDb::new("p3_accept");
    let store = MarketStore::open(&db.path).unwrap();

    // Fixed-calendar annual event (TennoCon): 2024-07-20, 2025-07-19 -> interval 364d
    // Variable-interval event (Plague Star): 2021-09-08, 2023-11-07 (790d), 2025-03-01 (480d) -> min 480, med 635, max 790
    let occs = vec![
        CatalystOccurrence {
            id: 1,
            catalyst_key: "tennocon_baro".into(),
            title: "TennoCon Baro".into(),
            category: CatalystCategory::Baro,
            target_slugs: vec![],
            target_tags: vec!["primed".into()],
            started_at: "2024-07-20".into(),
            ended_at: Some("2024-07-27".into()),
            source: "seed".into(),
            notes: None,
            created_at: 0,
        },
        CatalystOccurrence {
            id: 2,
            catalyst_key: "tennocon_baro".into(),
            title: "TennoCon Baro".into(),
            category: CatalystCategory::Baro,
            target_slugs: vec![],
            target_tags: vec!["primed".into()],
            started_at: "2025-07-19".into(),
            ended_at: Some("2025-07-26".into()),
            source: "seed".into(),
            notes: None,
            created_at: 0,
        },
        CatalystOccurrence {
            id: 3,
            catalyst_key: "plague_star".into(),
            title: "Plague Star".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".into()],
            target_tags: vec!["arcane_enhancement".into()],
            started_at: "2021-09-08".into(),
            ended_at: Some("2021-09-29".into()),
            source: "seed".into(),
            notes: None,
            created_at: 0,
        },
        CatalystOccurrence {
            id: 4,
            catalyst_key: "plague_star".into(),
            title: "Plague Star".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".into()],
            target_tags: vec!["arcane_enhancement".into()],
            started_at: "2023-11-07".into(),
            ended_at: Some("2023-11-21".into()),
            source: "seed".into(),
            notes: None,
            created_at: 0,
        },
        CatalystOccurrence {
            id: 5,
            catalyst_key: "plague_star".into(),
            title: "Plague Star".into(),
            category: CatalystCategory::Operation,
            target_slugs: vec!["exodia_contagion".into()],
            target_tags: vec!["arcane_enhancement".into()],
            started_at: "2025-03-01".into(),
            ended_at: Some("2025-03-15".into()),
            source: "seed".into(),
            notes: None,
            created_at: 0,
        },
    ];

    // Evaluate at 2026-07-26T00:00:00Z (365 days after 2025-07-26) -> TennoCon Overdue (>=1.00)
    // and Plague Star 498 days after 2025-03-15 -> 498/635 = 0.784 -> MidCycle
    let now_epoch = 1_785_024_000; // 2026-07-26T00:00:00Z
    let statuses = compute_recurrence_status(&occs, now_epoch, &HashMap::new());
    let tc = statuses.iter().find(|s| s.catalyst_key == "tennocon_baro").unwrap();
    assert_eq!(tc.min_interval_days, Some(364));
    assert_eq!(tc.median_interval_days, Some(364));
    assert_eq!(tc.max_interval_days, Some(364));
    assert_eq!(tc.days_since_last, 365);
    assert_eq!(tc.phase, CyclePhase::Overdue);

    let ps = statuses.iter().find(|s| s.catalyst_key == "plague_star").unwrap();
    assert_eq!(ps.min_interval_days, Some(480));
    assert_eq!(ps.median_interval_days, Some(635));
    assert_eq!(ps.max_interval_days, Some(790));
    assert_eq!(ps.days_since_last, 498);
    assert_eq!(ps.phase, CyclePhase::MidCycle);

    // P3.2: SetArbitrageOpportunity also receives recurrence_hints
    let now = 1_700_000_000;
    store
        .save_catalog(&[CatalogItem {
            id: None,
            url_name: "ash_prime_set".into(),
            item_name: "Ash Prime Set".into(),
            thumb: None,
            tags: vec!["prime".into(), "set".into()],
            max_rank: None,
        }])
        .unwrap();
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "ash_prime_set".into(),
            set_name: "Ash Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "ash_prime_set".into(),
                part_url_name: "ash_prime_blueprint".into(),
                part_name: "Ash Prime Blueprint".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(45),
            }],
        })
        .unwrap();
    store
        .save_orders(
            "ash_prime_blueprint",
            &[mk_order("ab", "ash_prime_blueprint", OrderSide::Sell, 15, 1)],
            now,
        )
        .unwrap();
    store
        .save_orders(
            "ash_prime_set",
            &[mk_order("as", "ash_prime_set", OrderSide::Sell, 50, 1)],
            now,
        )
        .unwrap();

    let arbs = compute_arbitrage_opportunities(&store, &ArbitrageQuery::default()).unwrap();
    assert_eq!(arbs.len(), 1);
    assert!(!arbs[0].recurrence_hints.is_empty());

    // P3.3: save_statistics preserves rows older than 90 days across subsequent saves
    let mut old_closed = BTreeMap::new();
    old_closed.insert(
        "90days".to_string(),
        vec![StatPoint {
            datetime: "2024-01-15T00:00:00Z".into(),
            volume: Some(15),
            min_price: Some(20.0),
            max_price: Some(30.0),
            open_price: Some(22.0),
            closed_price: Some(25.0),
            avg_price: Some(24.0),
            wa_price: Some(24.0),
            median: Some(25.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "ash_prime_set",
            &wfm_core::models::ApiStatsPayload {
                statistics_closed: old_closed,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    let mut new_closed = BTreeMap::new();
    new_closed.insert(
        "90days".to_string(),
        vec![StatPoint {
            datetime: "2026-12-20T00:00:00Z".into(),
            volume: Some(25),
            min_price: Some(40.0),
            max_price: Some(55.0),
            open_price: Some(45.0),
            closed_price: Some(50.0),
            avg_price: Some(48.0),
            wa_price: Some(48.0),
            median: Some(50.0),
            moving_avg: None,
            order_type: Some("closed".into()),
            mod_rank: Some(-1),
        }],
    );
    store
        .save_statistics(
            "ash_prime_set",
            &wfm_core::models::ApiStatsPayload {
                statistics_closed: new_closed,
                statistics_live: BTreeMap::new(),
            },
        )
        .unwrap();

    let all_pts = store
        .load_series(
            "ash_prime_set",
            &SeriesQuery {
                source: "closed".into(),
                window: "all".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    assert_eq!(all_pts.len(), 2);
    assert_eq!(all_pts[0].datetime, "2024-01-15T00:00:00Z");
    assert_eq!(all_pts[1].datetime, "2026-12-20T00:00:00Z");
}
