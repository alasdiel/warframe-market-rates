use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use wfm_core::{
    ArbitrageTradesResponse, CatalogItem, MarketStore, OrdersResponse, ScanMode, ScanReport,
    ScanRequest, SpreadTradesResponse, StatsResponse, WatchlistEntry, WatchlistItemStatus,
    WfmClient,
};
use wfm_web::{AppState, build_router};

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
        let path = std::env::temp_dir().join(format!("wfm_web_test_{name}_{nanos}_{seq}.db"));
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

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn web_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web")
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    path: String,
    user_agent: Option<String>,
    at: Instant,
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type AsyncRouteHandler = Arc<dyn Fn(String) -> BoxFuture<(u16, String)> + Send + Sync>;

async fn start_mock_wfm_server(
    handler: AsyncRouteHandler,
) -> (
    String,
    Arc<Mutex<Vec<RecordedRequest>>>,
    tokio::task::JoinHandle<()>,
) {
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

                let (status, body) = handler(path).await;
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

async fn spawn_web_app(
    rps: f64,
    user_agent: &str,
    v1_base: &str,
    v2_base: &str,
    db_name: &str,
) -> (
    String,
    Arc<MarketStore>,
    TempDb,
    tokio::task::JoinHandle<()>,
) {
    let db = TempDb::new(db_name);
    let store = Arc::new(MarketStore::open(&db.path).unwrap());
    let client = Arc::new(
        WfmClient::with_base_urls(rps, user_agent, v1_base, v2_base).unwrap(),
    );
    let state = AppState::new(client, Arc::clone(&store));
    let router = build_router(state, web_dir());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app_url = format!("http://{addr}");
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    (app_url, store, db, handle)
}

#[tokio::test]
async fn test_health_and_static_assets() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;

    let ua = "wfm-web-test-agent/1.0";
    let (app_url, _store, _db, app_handle) = spawn_web_app(
        5.0,
        ua,
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "health_static",
    )
    .await;

    let http = reqwest::Client::new();

    let health_resp = http
        .get(format!("{app_url}/api/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
    let health_json: Value = health_resp.json().await.unwrap();
    assert_eq!(health_json["ok"], json!(true));
    assert_eq!(health_json["rps"], json!(5.0));
    assert_eq!(health_json["user_agent"], json!(ua));
    assert_eq!(health_json["catalog_count"], json!(0));

    let index_resp = http.get(format!("{app_url}/")).send().await.unwrap();
    assert_eq!(index_resp.status(), StatusCode::OK);
    let index_html = index_resp.text().await.unwrap();
    assert!(index_html.contains("Warframe Market Trends"));
    assert!(index_html.contains("Spread Flips"));
    assert!(index_html.contains("Prime Set Arbitrage"));

    let css_resp = http
        .get(format!("{app_url}/styles.css"))
        .send()
        .await
        .unwrap();
    assert_eq!(css_resp.status(), StatusCode::OK);
    assert!(!css_resp.text().await.unwrap().is_empty());

    let js_resp = http.get(format!("{app_url}/app.js")).send().await.unwrap();
    assert_eq!(js_resp.status(), StatusCode::OK);
    assert!(!js_resp.text().await.unwrap().is_empty());

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_legacy_endpoints_catalog_watchlist_and_v1_stats() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            match path.as_str() {
                "/v2/items" => (
                    200,
                    r#"{
                        "apiVersion": "0.25.0",
                        "data": [
                            {
                                "id": "s1",
                                "slug": "volt_prime_set",
                                "tags": ["prime", "set", "warframe"],
                                "i18n": { "en": { "name": "Volt Prime Set", "thumb": "v.png" } }
                            },
                            {
                                "id": "p1",
                                "slug": "volt_prime_blueprint",
                                "tags": ["prime", "blueprint"],
                                "i18n": { "en": { "name": "Volt Prime Blueprint" } }
                            },
                            {
                                "id": "m1",
                                "slug": "blind_rage",
                                "tags": ["mod", "corrupted"],
                                "maxRank": 10,
                                "i18n": { "en": { "name": "Blind Rage", "thumb": "b.png" } }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v1/items/blind_rage/statistics" => (
                    200,
                    r#"{
                        "payload": {
                            "statistics_closed": {
                                "90days": [
                                    {
                                        "datetime": "2026-12-19T00:00:00Z",
                                        "volume": 80,
                                        "min_price": 45.0,
                                        "max_price": 60.0,
                                        "open_price": 50.0,
                                        "closed_price": 52.0,
                                        "avg_price": 51.0,
                                        "wa_price": 51.5,
                                        "median": 52.0,
                                        "mod_rank": 10
                                    },
                                    {
                                        "datetime": "2026-12-20T00:00:00Z",
                                        "volume": 100,
                                        "min_price": 50.0,
                                        "max_price": 65.0,
                                        "open_price": 52.0,
                                        "closed_price": 58.0,
                                        "avg_price": 56.0,
                                        "wa_price": 57.0,
                                        "median": 58.0,
                                        "mod_rank": 10
                                    }
                                ],
                                "48hours": []
                            },
                            "statistics_live": {}
                        }
                    }"#
                    .to_string(),
                ),
                _ => (404, r#"{"error":"not found"}"#.to_string()),
            }
        })
    });

    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, _store, _db, app_handle) = spawn_web_app(
        10.0,
        "wfm-web-test-agent/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "legacy",
    )
    .await;

    let http = reqwest::Client::new();

    let refresh_resp = http
        .post(format!("{app_url}/api/items/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(refresh_resp.status(), StatusCode::OK);
    let refresh_json: Value = refresh_resp.json().await.unwrap();
    assert_eq!(refresh_json["saved"], json!(3));

    let health: Value = http
        .get(format!("{app_url}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["catalog_count"], json!(3));

    let items: Vec<CatalogItem> = http
        .get(format!(
            "{app_url}/api/items?q=prime&sets_only=true&tag=prime"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].url_name, "volt_prime_set");

    let fetch_resp = http
        .post(format!("{app_url}/api/fetch/blind_rage"))
        .send()
        .await
        .unwrap();
    assert_eq!(fetch_resp.status(), StatusCode::OK);
    let fetch_json: Value = fetch_resp.json().await.unwrap();
    assert!(fetch_json["saved"].as_u64().unwrap() >= 2);

    let watchlist: Vec<WatchlistEntry> = http
        .get(format!("{app_url}/api/watchlist"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(watchlist.len(), 1);
    assert_eq!(watchlist[0].url_name, "blind_rage");
    assert_eq!(watchlist[0].item_name.as_deref(), Some("Blind Rage"));
    assert_eq!(watchlist[0].mod_rank, 10);

    // Default mod_rank=-1 should snap to rank 10 since only rank 10 exists for blind_rage
    let stats: StatsResponse = http
        .get(format!(
            "{app_url}/api/stats/blind_rage?source=closed&window=90days&order_type=closed&mod_rank=-1"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats.url_name, "blind_rage");
    assert_eq!(stats.points.len(), 2);
    assert_eq!(stats.available_ranks, vec![10]);
    assert_eq!(stats.summary.total_volume, 180);
    assert_eq!(stats.summary.latest_median, Some(58.0));

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_watchlist_items_crud() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, store, _db, app_handle) = spawn_web_app(
        10.0,
        "wfm-web-test-agent/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "watchlist_crud",
    )
    .await;

    store
        .save_catalog(&[CatalogItem {
            id: Some("set1".into()),
            url_name: "ash_prime_set".into(),
            item_name: "Ash Prime Set".into(),
            thumb: None,
            tags: vec!["prime".into(), "set".into()],
            max_rank: None,
        }])
        .unwrap();

    let http = reqwest::Client::new();

    let bad_resp = http
        .post(format!("{app_url}/api/watchlist/items"))
        .json(&json!({ "url_name": "   " }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_resp.status(), StatusCode::BAD_REQUEST);
    let bad_json: Value = bad_resp.json().await.unwrap();
    assert!(bad_json["error"].as_str().unwrap().contains("empty"));

    let add_resp = http
        .post(format!("{app_url}/api/watchlist/items"))
        .json(&json!({ "url_name": "ash_prime_set", "category": "prime_set" }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_resp.status(), StatusCode::OK);
    let added: WatchlistItemStatus = add_resp.json().await.unwrap();
    assert_eq!(added.url_name, "ash_prime_set");
    assert_eq!(added.item_name.as_deref(), Some("Ash Prime Set"));
    assert_eq!(added.category, "prime_set");
    assert!(added.is_set);
    assert_eq!(added.order_count, 0);
    assert_eq!(added.last_scanned_at, None);

    let list: Vec<WatchlistItemStatus> = http
        .get(format!("{app_url}/api/watchlist/items"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].url_name, "ash_prime_set");

    let del_resp = http
        .delete(format!("{app_url}/api/watchlist/items/ash_prime_set"))
        .send()
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
    assert_eq!(
        del_resp.json::<Value>().await.unwrap(),
        json!({ "removed": true })
    );

    let del_again: Value = http
        .delete(format!("{app_url}/api/watchlist/items/ash_prime_set"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_again, json!({ "removed": false }));

    let list_after: Vec<WatchlistItemStatus> = http
        .get(format!("{app_url}/api/watchlist/items"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(list_after.is_empty());

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_scan_trades_spreads_arbitrage_and_orders() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            match path.as_str() {
                "/v2/items" => (
                    200,
                    r#"{
                        "apiVersion": "0.25.0",
                        "data": [
                            {
                                "id": "fs",
                                "slug": "fang_prime_set",
                                "tags": ["prime", "set", "melee"],
                                "i18n": { "en": { "name": "Fang Prime Set" } }
                            },
                            {
                                "id": "fb",
                                "slug": "fang_prime_blade",
                                "tags": ["prime", "component"],
                                "i18n": { "en": { "name": "Fang Prime Blade" } }
                            },
                            {
                                "id": "fh",
                                "slug": "fang_prime_handle",
                                "tags": ["prime", "component"],
                                "i18n": { "en": { "name": "Fang Prime Handle" } }
                            },
                            {
                                "id": "br",
                                "slug": "blind_rage",
                                "tags": ["mod", "corrupted"],
                                "maxRank": 10,
                                "i18n": { "en": { "name": "Blind Rage" } }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v2/item/fang_prime_set/set" => (
                    200,
                    r#"{
                        "apiVersion": "0.25.0",
                        "data": {
                            "id": "fs",
                            "items": [
                                {
                                    "id": "fs",
                                    "slug": "fang_prime_set",
                                    "tags": ["prime", "set"],
                                    "setRoot": true,
                                    "i18n": { "en": { "name": "Fang Prime Set" } }
                                },
                                {
                                    "id": "fb",
                                    "slug": "fang_prime_blade",
                                    "tags": ["prime"],
                                    "setRoot": false,
                                    "quantityInSet": 2,
                                    "ducats": 15,
                                    "i18n": { "en": { "name": "Fang Prime Blade" } }
                                },
                                {
                                    "id": "fh",
                                    "slug": "fang_prime_handle",
                                    "tags": ["prime"],
                                    "setRoot": false,
                                    "ducats": 25,
                                    "i18n": { "en": { "name": "Fang Prime Handle" } }
                                }
                            ]
                        }
                    }"#
                    .to_string(),
                ),
                "/v2/orders/item/fang_prime_set" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "fs_s1",
                                "type": "sell",
                                "platinum": 60,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "SetSeller", "platform": "pc", "crossplay": true, "reputation": 10, "status": "ingame" }
                            },
                            {
                                "id": "fs_b1",
                                "type": "buy",
                                "platinum": 52,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "SetBuyer", "platform": "pc", "crossplay": true, "reputation": 5, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v2/orders/item/fang_prime_blade" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "fb_s1",
                                "type": "sell",
                                "platinum": 12,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "BladeOne", "platform": "pc", "crossplay": true, "reputation": 4, "status": "ingame" }
                            },
                            {
                                "id": "fb_s2",
                                "type": "sell",
                                "platinum": 15,
                                "quantity": 2,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "BladeTwo", "platform": "pc", "crossplay": true, "reputation": 7, "status": "ingame" }
                            },
                            {
                                "id": "fb_b1",
                                "type": "buy",
                                "platinum": 8,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "BladeBuyer", "platform": "pc", "crossplay": true, "reputation": 2, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v2/orders/item/fang_prime_handle" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "fh_s1",
                                "type": "sell",
                                "platinum": 8,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "HandleSeller", "platform": "pc", "crossplay": true, "reputation": 3, "status": "ingame" }
                            },
                            {
                                "id": "fh_b1",
                                "type": "buy",
                                "platinum": 5,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "HandleBuyer", "platform": "pc", "crossplay": true, "reputation": 1, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v2/orders/item/blind_rage" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "br_r0_b",
                                "type": "buy",
                                "platinum": 10,
                                "quantity": 1,
                                "perTrade": 1,
                                "rank": 0,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "ModBuyer", "platform": "pc", "crossplay": true, "reputation": 2, "status": "ingame" }
                            },
                            {
                                "id": "br_r0_s",
                                "type": "sell",
                                "platinum": 22,
                                "quantity": 1,
                                "perTrade": 1,
                                "rank": 0,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "ModSellerInGame", "platform": "pc", "crossplay": true, "reputation": 6, "status": "ingame" }
                            },
                            {
                                "id": "br_r0_s_online",
                                "type": "sell",
                                "platinum": 18,
                                "quantity": 1,
                                "perTrade": 1,
                                "rank": 0,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "ModSellerOnline", "platform": "xbox", "crossplay": true, "reputation": 9, "status": "online" }
                            },
                            {
                                "id": "br_r10_b",
                                "type": "buy",
                                "platinum": 55,
                                "quantity": 1,
                                "perTrade": 1,
                                "rank": 10,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "MaxRankBuyer", "platform": "pc", "crossplay": true, "reputation": 12, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                _ => (404, r#"{"error":"not found"}"#.to_string()),
            }
        })
    });

    let (mock_url, log, mock_handle) = start_mock_wfm_server(handler).await;
    let ua = "wfm-web-test-agent/1.0";
    // 5 req/s => >= 200ms between requests
    let (app_url, _store, _db, app_handle) = spawn_web_app(
        5.0,
        ua,
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "scan_trades",
    )
    .await;

    let http = reqwest::Client::new();

    // Refresh catalog and add fang_prime_set to watchlist
    assert_eq!(
        http.post(format!("{app_url}/api/items/refresh"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        http.post(format!("{app_url}/api/watchlist/items"))
            .json(&json!({ "url_name": "fang_prime_set", "category": "prime_set" }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 1. Watchlist scan resolves Fang Prime Set + 2 parts (3 targets)
    let scan1: ScanReport = http
        .post(format!("{app_url}/api/scan"))
        .json(&ScanRequest {
            mode: ScanMode::Watchlist,
            url_names: vec![],
            tag: None,
            sets_only: false,
            query: None,
            limit: 15,
            max_targets: 50,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan1.requested_items, 1);
    assert_eq!(scan1.sets_resolved, 1);
    assert_eq!(scan1.expanded_targets, 3);
    assert_eq!(scan1.fetched_from_api, 3);
    assert_eq!(scan1.served_from_cache, 0);
    assert!(!scan1.aborted_rate_limited);

    // 2. Repeat scan within TTL uses SQLite cache (0 API calls)
    let calls_before_cached = log.lock().unwrap().len();
    let scan_cached: ScanReport = http
        .post(format!("{app_url}/api/scan"))
        .json(&ScanRequest {
            mode: ScanMode::Watchlist,
            url_names: vec![],
            tag: None,
            sets_only: false,
            query: None,
            limit: 15,
            max_targets: 50,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan_cached.fetched_from_api, 0);
    assert_eq!(scan_cached.served_from_cache, 3);
    assert_eq!(log.lock().unwrap().len(), calls_before_cached);

    // 3. Category scan for corrupted mod blind_rage
    let scan_cat: ScanReport = http
        .post(format!("{app_url}/api/scan"))
        .json(&ScanRequest {
            mode: ScanMode::Category,
            url_names: vec![],
            tag: Some("mod".into()),
            sets_only: false,
            query: Some("blind".into()),
            limit: 15,
            max_targets: 10,
            include_set_parts: true,
            include_stats: false,
            ttl_seconds: 300,
            force_refresh: false,
        })
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(scan_cat.fetched_from_api, 1);

    // Verify rate limit pacing, expected paths & User-Agent header on all upstream requests
    {
        let recorded = log.lock().unwrap();
        assert!(recorded.len() >= 5);
        assert!(recorded.iter().any(|r| r.path == "/v2/items"));
        assert!(recorded.iter().any(|r| r.path == "/v2/item/fang_prime_set/set"));
        assert!(recorded.iter().any(|r| r.path == "/v2/orders/item/blind_rage"));
        for req in recorded.iter() {
            assert_eq!(req.user_agent.as_deref(), Some(ua));
        }
        for pair in recorded.windows(2) {
            let delta = pair[1].at.duration_since(pair[0].at);
            assert!(
                delta >= Duration::from_millis(175),
                "expected >= 175ms spacing, got {delta:?}"
            );
        }
    }

    // 4. Arbitrage endpoint: Fang Prime 2x blade (12+15=27) + 1x handle (8) = 35p vs 60p sell (25p) / 52p buy (17p)
    let arb: ArbitrageTradesResponse = http
        .get(format!("{app_url}/api/trades/arbitrage?status=ingame&sort=profit"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(arb.total, 1);
    assert_eq!(arb.opportunities[0].set_url_name, "fang_prime_set");
    assert!(arb.opportunities[0].complete);
    assert_eq!(arb.opportunities[0].parts_buy_cost_plat, Some(35));
    assert_eq!(arb.opportunities[0].set_best_sell, Some(60));
    assert_eq!(arb.opportunities[0].profit_plat, Some(25));
    assert_eq!(arb.opportunities[0].instant_profit_plat, Some(17));

    // 5. Spreads endpoint: blind_rage (10 -> 22 = 12p, variant-isolated) ranked ahead of fang_prime_set (52 -> 60 = 8p)
    let spreads_ingame: SpreadTradesResponse = http
        .get(format!("{app_url}/api/trades/spreads?status=ingame&sort=profit"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(spreads_ingame.opportunities[0].url_name, "blind_rage");
    assert_eq!(spreads_ingame.opportunities[0].rank, 0);
    assert_eq!(spreads_ingame.opportunities[0].best_buy, 10);
    assert_eq!(spreads_ingame.opportunities[0].best_sell, 22);
    assert_eq!(spreads_ingame.opportunities[0].spread_plat, 12);
    assert_eq!(spreads_ingame.opportunities[1].url_name, "fang_prime_set");
    assert_eq!(spreads_ingame.opportunities[1].spread_plat, 8);

    // Online scope includes the 18p online seller for blind_rage
    let spreads_online: SpreadTradesResponse = http
        .get(format!("{app_url}/api/trades/spreads?status=online&q=blind"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(spreads_online.total, 1);
    assert_eq!(spreads_online.opportunities[0].best_sell, 18);
    assert_eq!(spreads_online.opportunities[0].spread_plat, 8);

    // 6. Orders endpoint filters by OnlineScope
    let orders_ingame: OrdersResponse = http
        .get(format!("{app_url}/api/orders/blind_rage?status=ingame"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(orders_ingame.url_name, "blind_rage");
    assert!(orders_ingame.fetched_at.is_some());
    assert_eq!(orders_ingame.orders.len(), 3);

    let orders_online: OrdersResponse = http
        .get(format!("{app_url}/api/orders/blind_rage?status=online"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(orders_online.orders.len(), 4);

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_single_flight_scan_lock_returns_409() {
    let scan_entered = Arc::new(Notify::new());
    let scan_release = Arc::new(Notify::new());
    let block_first = Arc::new(std::sync::atomic::AtomicBool::new(true));

    let entered_clone = Arc::clone(&scan_entered);
    let release_clone = Arc::clone(&scan_release);
    let block_clone = Arc::clone(&block_first);

    let handler: AsyncRouteHandler = Arc::new(move |path| {
        let entered = Arc::clone(&entered_clone);
        let release = Arc::clone(&release_clone);
        let block = Arc::clone(&block_clone);
        Box::pin(async move {
            if path == "/v2/orders/item/slow_item" {
                if block.swap(false, Ordering::SeqCst) {
                    entered.notify_one();
                    release.notified().await;
                }
                (200, r#"{"data": []}"#.to_string())
            } else {
                (404, r#"{"error":"not found"}"#.to_string())
            }
        })
    });

    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, _store, _db, app_handle) = spawn_web_app(
        10.0,
        "wfm-web-test-agent/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "single_flight",
    )
    .await;

    let http = reqwest::Client::new();
    let scan_body = ScanRequest {
        mode: ScanMode::Items,
        url_names: vec!["slow_item".into()],
        tag: None,
        sets_only: false,
        query: None,
        limit: 15,
        max_targets: 10,
        include_set_parts: false,
        include_stats: false,
        ttl_seconds: 300,
        force_refresh: true,
    };

    let http_first = http.clone();
    let url_first = format!("{app_url}/api/scan");
    let body_first = scan_body.clone();
    let first_task = tokio::spawn(async move {
        http_first
            .post(url_first)
            .json(&body_first)
            .send()
            .await
            .unwrap()
    });

    // Deterministically wait until the first scan has acquired ScanGuard and is waiting on upstream
    scan_entered.notified().await;

    // Overlapping scan must immediately reject with 409 Conflict
    let conflict_resp = http
        .post(format!("{app_url}/api/scan"))
        .json(&scan_body)
        .send()
        .await
        .unwrap();
    assert_eq!(conflict_resp.status(), StatusCode::CONFLICT);
    let conflict_json: Value = conflict_resp.json().await.unwrap();
    assert_eq!(
        conflict_json,
        json!({ "error": "A scan is already in progress" })
    );

    // Let first scan finish
    scan_release.notify_one();
    let first_resp = first_task.await.unwrap();
    assert_eq!(first_resp.status(), StatusCode::OK);
    let first_report: ScanReport = first_resp.json().await.unwrap();
    assert_eq!(first_report.fetched_from_api, 1);

    // Subsequent scan succeeds once the single-flight lock is released
    let next_resp = http
        .post(format!("{app_url}/api/scan"))
        .json(&scan_body)
        .send()
        .await
        .unwrap();
    assert_eq!(next_resp.status(), StatusCode::OK);

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_wfm_web_binary_smoke() {
    let db = TempDb::new("bin_smoke");
    let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);

    let ua = "wfm-binary-smoke/1.0";
    let child = Command::new(env!("CARGO_BIN_EXE_wfm-web"))
        .env("WFM_BIND", addr.to_string())
        .env("WFM_DB_PATH", &db.path)
        .env("WFM_WEB_DIR", web_dir())
        .env("WFM_RPS", "1.5")
        .env("WFM_USER_AGENT", ua)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("wfm-web binary should spawn cleanly");
    let _guard = ChildGuard(child);

    let http = reqwest::Client::new();
    let base_url = format!("http://{addr}");

    let mut health_json: Option<Value> = None;
    for _ in 0..50 {
        if let Ok(resp) = http.get(format!("{base_url}/api/health")).send().await
            && resp.status() == StatusCode::OK
        {
            health_json = Some(resp.json().await.unwrap());
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let health = health_json.expect("wfm-web binary failed to become healthy within 5s");
    assert_eq!(health["ok"], json!(true));
    assert_eq!(health["rps"], json!(1.5));
    assert_eq!(health["user_agent"], json!(ua));

    let index_resp = http.get(format!("{base_url}/")).send().await.unwrap();
    assert_eq!(index_resp.status(), StatusCode::OK);
    assert!(index_resp.text().await.unwrap().contains("Warframe Market Trends"));
}

#[test]
fn test_export_static_site_bundle() {
    use wfm_core::models::ApiStatsPayload;
    use wfm_core::{
        MarketOrder, OrderSide, PrimeSetRecipe, SetPart, StatPoint, UserStatus,
    };
    use wfm_web::{StaticItemBundle, StaticSiteMeta, StaticTradesBundle, export_static_site};

    let db = TempDb::new("export_static");
    let store = MarketStore::open(&db.path).unwrap();

    store
        .save_catalog(&[
            CatalogItem {
                id: Some("set-1".into()),
                url_name: "nikana_prime_set".into(),
                item_name: "Nikana Prime Set".into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
            CatalogItem {
                id: Some("part-1".into()),
                url_name: "nikana_prime_blade".into(),
                item_name: "Nikana Prime Blade".into(),
                thumb: None,
                tags: vec!["prime".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "nikana_prime_set".into(),
            set_name: "Nikana Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: Some(2000),
            parts: vec![SetPart {
                set_url_name: "nikana_prime_set".into(),
                part_url_name: "nikana_prime_blade".into(),
                part_name: "Nikana Prime Blade".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(45),
            }],
        })
        .unwrap();

    store
        .save_orders(
            "nikana_prime_set",
            &[
                MarketOrder {
                    id: "b1".into(),
                    url_name: "nikana_prime_set".into(),
                    order_type: OrderSide::Buy,
                    platinum: 80,
                    quantity: 1,
                    per_trade: 1,
                    rank: -1,
                    subtype: None,
                    amber_stars: None,
                    cyan_stars: None,
                    visible: true,
                    user_status: UserStatus::InGame,
                    ingame_name: "BuyerOne".into(),
                    platform: "pc".into(),
                    crossplay: true,
                    reputation: 10,
                    updated_at: "2026-12-21T10:00:00Z".into(),
                },
                MarketOrder {
                    id: "s1".into(),
                    url_name: "nikana_prime_set".into(),
                    order_type: OrderSide::Sell,
                    platinum: 100,
                    quantity: 1,
                    per_trade: 1,
                    rank: -1,
                    subtype: None,
                    amber_stars: None,
                    cyan_stars: None,
                    visible: true,
                    user_status: UserStatus::InGame,
                    ingame_name: "SellerOne".into(),
                    platform: "pc".into(),
                    crossplay: true,
                    reputation: 5,
                    updated_at: "2026-12-21T10:00:00Z".into(),
                },
            ],
            1_700_000_000,
        )
        .unwrap();

    store
        .save_orders(
            "nikana_prime_blade",
            &[MarketOrder {
                id: "ps1".into(),
                url_name: "nikana_prime_blade".into(),
                order_type: OrderSide::Sell,
                platinum: 60,
                quantity: 2,
                per_trade: 1,
                rank: -1,
                subtype: None,
                amber_stars: None,
                cyan_stars: None,
                visible: true,
                user_status: UserStatus::InGame,
                ingame_name: "PartSeller".into(),
                platform: "pc".into(),
                crossplay: true,
                reputation: 3,
                updated_at: "2026-12-21T10:00:00Z".into(),
            }],
            1_700_000_000,
        )
        .unwrap();

    let mut stats_closed = std::collections::BTreeMap::new();
    stats_closed.insert(
        "90days".to_string(),
        vec![StatPoint {
            datetime: "2026-12-20T00:00:00+00:00".into(),
            volume: Some(12),
            min_price: Some(80.0),
            max_price: Some(105.0),
            open_price: Some(90.0),
            closed_price: Some(95.0),
            avg_price: Some(92.5),
            wa_price: Some(93.0),
            median: Some(94.0),
            moving_avg: Some(91.0),
            order_type: None,
            mod_rank: None,
        }],
    );
    store
        .save_statistics(
            "nikana_prime_set",
            &ApiStatsPayload {
                statistics_closed: stats_closed,
                statistics_live: std::collections::BTreeMap::new(),
            },
        )
        .unwrap();

    store
        .add_watchlist_item("nikana_prime_set", Some("prime_set"))
        .unwrap();

    let out_dir = std::env::temp_dir().join(format!(
        "wfm_export_static_test_{}",
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&out_dir);

    let meta = export_static_site(
        &store,
        1.5,
        "wfm-export-test/1.0",
        None,
        &web_dir(),
        &out_dir,
    )
    .expect("export_static_site should succeed");

    assert!(meta.ok);
    assert!(meta.static_mode);
    assert_eq!(meta.catalog_count, 2);
    assert_eq!(meta.scanned_items_count, 2);

    let index_html = std::fs::read_to_string(out_dir.join("index.html")).unwrap();
    assert!(index_html.contains("./styles.css"));
    assert!(index_html.contains("./app.js"));
    assert!(out_dir.join(".nojekyll").exists());
    assert!(out_dir.join("styles.css").exists());
    assert!(out_dir.join("app.js").exists());
    assert!(out_dir.join("snapshot/watchlist.json").exists());
    assert!(out_dir.join("snapshot/catalog.json").exists());

    let parsed_meta: StaticSiteMeta =
        serde_json::from_slice(&std::fs::read(out_dir.join("snapshot/meta.json")).unwrap())
            .unwrap();
    assert_eq!(parsed_meta.scanned_items_count, 2);

    let trades: StaticTradesBundle =
        serde_json::from_slice(&std::fs::read(out_dir.join("snapshot/trades.json")).unwrap())
            .unwrap();
    assert_eq!(trades.ingame.spreads.len(), 1);
    assert_eq!(trades.ingame.spreads[0].spread_plat, 20);
    assert_eq!(trades.ingame.arbitrage.len(), 1);
    assert_eq!(trades.ingame.arbitrage[0].profit_plat, Some(40));

    let item_bundle: StaticItemBundle = serde_json::from_slice(
        &std::fs::read(out_dir.join("snapshot/items/nikana_prime_set.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(item_bundle.orders.len(), 2);
    assert_eq!(item_bundle.available_ranks_90d, vec![-1]);
    assert!(item_bundle.stats_90days.contains_key(&-1));

    let _ = std::fs::remove_dir_all(&out_dir);
}
