use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::handshake::server::{Request as WsReq, Response as WsResp};
use wfm_core::{
    ArbitrageTradesResponse, CatalogItem, CatalystRefreshReport, CatalystsResponse,
    CooldownConfig, DucatAnalyticsResponse, EndoAnalyticsResponse, ExternalFeedUrls,
    HistoricalImportReport, MarketStore, OrdersResponse, PortfolioTradesResponse,
    RankUpgradesResponse, RecurrenceStatus, RelicAnalyticsResponse, ScanMode, ScanPreset,
    ScanReport, ScanRequest, SpreadTradesResponse, StatsResponse, StreamState, StreamStatus,
    TradeLogEntry, WatchlistEntry, WatchlistExportBundle, WatchlistImportReport,
    WatchlistItemStatus, WfmClient, WsConfig,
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
    spawn_web_app_configured(
        rps,
        user_agent,
        v1_base,
        v2_base,
        db_name,
        CooldownConfig::disabled(),
        None,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn spawn_web_app_configured(
    rps: f64,
    user_agent: &str,
    v1_base: &str,
    v2_base: &str,
    db_name: &str,
    cooldown: CooldownConfig,
    ws_config: Option<WsConfig>,
    external_feeds: Option<ExternalFeedUrls>,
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
    let mut state = AppState::with_cooldown(client, Arc::clone(&store), cooldown);
    if let Some(ws) = ws_config {
        state = state.with_ws_config(ws);
    }
    if let Some(feeds) = external_feeds {
        state = state.with_external_feeds(feeds);
    }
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
    assert_eq!(item_bundle.available_ranks_365d, vec![-1]);
    assert_eq!(item_bundle.available_ranks_all, vec![-1]);
    assert!(item_bundle.stats_365days.contains_key(&-1));
    assert!(item_bundle.stats_all.contains_key(&-1));

    assert!(out_dir.join("snapshot/catalysts.json").exists());
    let catalysts_bundle: CatalystsResponse = serde_json::from_slice(
        &std::fs::read(out_dir.join("snapshot/catalysts.json")).unwrap(),
    )
    .unwrap();
    assert!(!catalysts_bundle.occurrences.is_empty());
    assert!(!catalysts_bundle.statuses.is_empty());

    assert_eq!(trades.ingame.ducats.len(), 1);
    assert_eq!(trades.ingame.ducats[0].url_name, "nikana_prime_blade");
    assert_eq!(trades.ingame.ducats[0].ducats, 45);
    assert!(!trades.ingame.spreads[0].multi_unit.is_empty());

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[tokio::test]
async fn test_local_cooldown_enforcement_429_and_cache_bypass() {
    let fail_429 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_429_flag = Arc::clone(&fail_429);

    let handler: AsyncRouteHandler = Arc::new(move |path| {
        let fail = fail_429_flag.load(Ordering::SeqCst);
        Box::pin(async move {
            if fail {
                return (429, r#"{"error":"upstream rate limit"}"#.to_string());
            }
            match path.as_str() {
                "/v2/items" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "i1",
                                "slug": "cool_item",
                                "tags": ["mod"],
                                "i18n": { "en": { "name": "Cool Item" } }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v2/orders/item/cool_item" | "/v2/orders/item/penalty_item" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "o1",
                                "type": "sell",
                                "platinum": 20,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "S1", "platform": "pc", "crossplay": true, "reputation": 1, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                "/v1/items/cool_item/statistics" => (
                    200,
                    r#"{
                        "payload": {
                            "statistics_closed": {
                                "90days": [
                                    {
                                        "datetime": "2026-12-20T00:00:00Z",
                                        "volume": 10,
                                        "avg_price": 25.0,
                                        "median": 25.0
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

    let (mock_url, log, mock_handle) = start_mock_wfm_server(handler).await;
    let db = TempDb::new("cooldown_429");
    let store = Arc::new(MarketStore::open(&db.path).unwrap());
    let client = Arc::new(
        WfmClient::with_base_urls(
            20.0,
            "wfm-cooldown-test/1.0",
            format!("{mock_url}/v1"),
            format!("{mock_url}/v2"),
        )
        .unwrap(),
    );

    // AppState::new uses default enabled CooldownConfig::from_env()
    let state = AppState::new(client, Arc::clone(&store));
    let router = build_router(state, web_dir());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app_url = format!("http://{}", listener.local_addr().unwrap());
    let app_handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let http = reqwest::Client::new();

    // 1. POST /api/items/refresh: first succeeds, second hits local 429 BEFORE calling upstream
    assert_eq!(
        http.post(format!("{app_url}/api/items/refresh"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let calls_before = log.lock().unwrap().len();
    let refresh_429 = http
        .post(format!("{app_url}/api/items/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(refresh_429.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_hdr: u64 = refresh_429
        .headers()
        .get("retry-after")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(retry_hdr >= 1);
    let body: Value = refresh_429.json().await.unwrap();
    assert_eq!(body["code"], json!("local_rate_limited"));
    assert_eq!(body["action"], json!("catalog_refresh"));
    assert_eq!(body["retry_after_seconds"], json!(retry_hdr));
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .starts_with("You're making requests too fast. Please wait ")
    );
    assert_eq!(log.lock().unwrap().len(), calls_before);

    // 2. POST /api/scan: first live scan succeeds & records cooldown; immediate repeat returns 429
    let live_scan_req = ScanRequest {
        mode: ScanMode::Items,
        url_names: vec!["cool_item".into()],
        tag: None,
        sets_only: false,
        query: None,
        limit: 15,
        max_targets: 10,
        include_set_parts: false,
        include_stats: false,
        ttl_seconds: 300,
        force_refresh: false,
    };
    let s1 = http
        .post(format!("{app_url}/api/scan"))
        .json(&live_scan_req)
        .send()
        .await
        .unwrap();
    assert_eq!(s1.status(), StatusCode::OK);
    let s2 = http
        .post(format!("{app_url}/api/scan"))
        .json(&live_scan_req)
        .send()
        .await
        .unwrap();
    assert_eq!(s2.status(), StatusCode::TOO_MANY_REQUESTS);
    let s2_json: Value = s2.json().await.unwrap();
    assert_eq!(s2_json["code"], json!("local_rate_limited"));
    assert_eq!(s2_json["action"], json!("scan"));

    // 3. GET /api/orders/{url_name}: cache read (refresh=false) bypasses cooldown; refresh=true enforces cooldown
    assert_eq!(
        http.get(format!("{app_url}/api/orders/cool_item?refresh=false"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        http.get(format!("{app_url}/api/orders/cool_item?refresh=true"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let ord_429 = http
        .get(format!("{app_url}/api/orders/cool_item?refresh=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(ord_429.status(), StatusCode::TOO_MANY_REQUESTS);
    let ord_429_json: Value = ord_429.json().await.unwrap();
    assert_eq!(ord_429_json["action"], json!("orders:cool_item"));
    // Pure cache read still works while orders cooldown is active!
    assert_eq!(
        http.get(format!("{app_url}/api/orders/cool_item?refresh=false"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 4. GET /api/stats/{url_name} & POST /api/fetch/{url_name}
    assert_eq!(
        http.post(format!("{app_url}/api/fetch/cool_item"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        http.post(format!("{app_url}/api/fetch/cool_item"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    // Pure cache hit on 90days bypasses cooldown
    assert_eq!(
        http.get(format!(
            "{app_url}/api/stats/cool_item?window=90days&refresh=false"
        ))
        .send()
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    // 365days and all NEVER hit WFM even with refresh=true
    let calls_before_rollup = log.lock().unwrap().len();
    assert_eq!(
        http.get(format!(
            "{app_url}/api/stats/cool_item?window=365days&refresh=true"
        ))
        .send()
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    assert_eq!(
        http.get(format!(
            "{app_url}/api/stats/cool_item?window=all&refresh=true"
        ))
        .send()
        .await
        .unwrap()
        .status(),
        StatusCode::OK
    );
    assert_eq!(log.lock().unwrap().len(), calls_before_rollup);

    // 5. Upstream 429 triggers >= 30s local penalty
    fail_429.store(true, Ordering::SeqCst);
    let up_err = http
        .get(format!("{app_url}/api/orders/penalty_item?refresh=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(up_err.status(), StatusCode::TOO_MANY_REQUESTS);
    let local_blocked = http
        .get(format!("{app_url}/api/orders/penalty_item?refresh=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(local_blocked.status(), StatusCode::TOO_MANY_REQUESTS);
    let pen_json: Value = local_blocked.json().await.unwrap();
    assert_eq!(pen_json["code"], json!("local_rate_limited"));
    assert!(pen_json["retry_after_seconds"].as_u64().unwrap() >= 29);

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_cooldown_pure_cached_scan_does_not_trip_cooldown() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, store, _db, app_handle) = spawn_web_app_configured(
        20.0,
        "wfm-cached-scan-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "cached_scan_cd",
        CooldownConfig::default(),
        None,
        None,
    )
    .await;

    // Seed fresh cached orders
    store
        .save_orders("cached_only_item", &[], wfm_core::store::epoch_now())
        .unwrap();

    let http = reqwest::Client::new();
    let req = ScanRequest {
        mode: ScanMode::Items,
        url_names: vec!["cached_only_item".into()],
        tag: None,
        sets_only: false,
        query: None,
        limit: 15,
        max_targets: 10,
        include_set_parts: false,
        include_stats: false,
        ttl_seconds: 300,
        force_refresh: false,
    };

    for _ in 0..3 {
        let resp = http
            .post(format!("{app_url}/api/scan"))
            .json(&req)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let rep: ScanReport = resp.json().await.unwrap();
        assert_eq!(rep.fetched_from_api, 0);
        assert_eq!(rep.served_from_cache, 1);
    }
    assert_eq!(log.lock().unwrap().len(), 0);

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_cooldown_catalysts_refresh_and_stream_start() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            match path.as_str() {
                "/worldstate" => (200, r#"{"VoidTraders":[]}"#.to_string()),
                "/steamnews" => (200, r#"{"appnews":{"newsitems":[]}}"#.to_string()),
                _ => (404, r#"{"error":"unused"}"#.to_string()),
            }
        })
    });
    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;

    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_server = tokio::spawn(async move {
        while let Ok((stream, _)) = ws_listener.accept().await {
            tokio::spawn(async move {
                if let Ok(ws_stream) = accept_hdr_async(stream, |_req: &WsReq, resp: WsResp| Ok(resp)).await {
                    let (_w, mut r) = ws_stream.split();
                    while let Some(Ok(_)) = r.next().await {}
                }
            });
        }
    });

    let feeds = ExternalFeedUrls {
        worldstate_url: format!("{mock_url}/worldstate"),
        steam_news_url: format!("{mock_url}/steamnews"),
    };
    let ws_cfg = WsConfig {
        ws_url: format!("ws://{ws_addr}/socket"),
        user_agent: "wfm-cd-test/1.0".to_string(),
        idle_timeout: Duration::from_secs(30),
        max_subscriptions: 5,
        max_reconnects: 0,
    };

    let (app_url, _store, _db, app_handle) = spawn_web_app_configured(
        10.0,
        "wfm-cd-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "cat_stream_cd",
        CooldownConfig::default(),
        Some(ws_cfg),
        Some(feeds),
    )
    .await;

    let http = reqwest::Client::new();

    // 1. First catalysts refresh populates 6h cache
    let c1 = http
        .post(format!("{app_url}/api/catalysts/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(c1.status(), StatusCode::OK);
    let c1_rep: CatalystRefreshReport = c1.json().await.unwrap();
    assert!(!c1_rep.used_cache);

    // Non-forced repeat hits 6h cache without tripping cooldown
    let c2 = http
        .post(format!("{app_url}/api/catalysts/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(c2.status(), StatusCode::OK);
    let c2_rep: CatalystRefreshReport = c2.json().await.unwrap();
    assert!(c2_rep.used_cache);

    // Forced repeat hits local 429 cooldown
    let c3 = http
        .post(format!("{app_url}/api/catalysts/refresh?force=true"))
        .send()
        .await
        .unwrap();
    assert_eq!(c3.status(), StatusCode::TOO_MANY_REQUESTS);
    let c3_json: Value = c3.json().await.unwrap();
    assert_eq!(c3_json["code"], json!("local_rate_limited"));
    assert_eq!(c3_json["action"], json!("catalysts_refresh"));

    // 2. First stream/start succeeds; rapid repeat hits local 429 cooldown
    let st1 = http
        .post(format!("{app_url}/api/stream/start"))
        .json(&json!({ "url_names": ["volt_prime_set"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(st1.status(), StatusCode::OK);

    let st2 = http
        .post(format!("{app_url}/api/stream/start"))
        .json(&json!({ "url_names": ["volt_prime_set"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(st2.status(), StatusCode::TOO_MANY_REQUESTS);
    let st2_json: Value = st2.json().await.unwrap();
    assert_eq!(st2_json["code"], json!("local_rate_limited"));
    assert_eq!(st2_json["action"], json!("stream_start"));

    let _ = http.post(format!("{app_url}/api/stream/stop")).send().await;

    ws_server.abort();
    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_p1_spreads_qty_rank_upgrades_presets_portfolio_exports_and_watchlist() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, store, _db, app_handle) = spawn_web_app(
        10.0,
        "wfm-p1-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "p1_endpoints",
    )
    .await;

    let now = wfm_core::store::epoch_now();
    store
        .save_catalog(&[
            CatalogItem {
                id: Some("m1".into()),
                url_name: "primed_continuity".into(),
                item_name: "Primed Continuity".into(),
                thumb: None,
                tags: vec!["mod".into(), "primed".into()],
                max_rank: Some(10),
            },
            CatalogItem {
                id: Some("s1".into()),
                url_name: "volt_prime_set".into(),
                item_name: "Volt Prime Set".into(),
                thumb: None,
                tags: vec!["prime".into(), "set".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    use wfm_core::{MarketOrder, OrderSide, UserStatus};
    let mk = |id: &str, slug: &str, side: OrderSide, plat: i64, qty: i64, rank: i64| MarketOrder {
        id: id.into(),
        url_name: slug.into(),
        order_type: side,
        platinum: plat,
        quantity: qty,
        per_trade: 1,
        rank,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        visible: true,
        user_status: UserStatus::InGame,
        ingame_name: format!("User_{id}"),
        platform: "pc".into(),
        crossplay: true,
        reputation: 5,
        updated_at: "2026-12-21T00:00:00Z".into(),
    };

    store
        .save_orders(
            "primed_continuity",
            &[
                mk("pc_b0", "primed_continuity", OrderSide::Buy, 20, 2, 0),
                mk("pc_s0", "primed_continuity", OrderSide::Sell, 35, 2, 0),
                mk("pc_s10", "primed_continuity", OrderSide::Sell, 195, 1, 10),
                mk("pc_b10", "primed_continuity", OrderSide::Buy, 160, 1, 10),
            ],
            now,
        )
        .unwrap();

    let http = reqwest::Client::new();

    // 1. Multi-unit spreads (?qty=2 returns primed_continuity, ?qty=5 returns 0)
    let sp2: SpreadTradesResponse = http
        .get(format!("{app_url}/api/trades/spreads?qty=2"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sp2.total, 1);
    assert_eq!(sp2.opportunities[0].url_name, "primed_continuity");

    let sp5: SpreadTradesResponse = http
        .get(format!("{app_url}/api/trades/spreads?qty=5"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(sp5.total, 0);

    // 2. Rank upgrades (handles empty ?rarity= sent by web/app.js + valid/invalid rarity)
    let ru: RankUpgradesResponse = http
        .get(format!(
            "{app_url}/api/trades/rank-upgrades?status=ingame&rarity=&min_profit=10"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ru.total, 1);
    assert_eq!(ru.opportunities[0].url_name, "primed_continuity");
    assert_eq!(ru.opportunities[0].gross_margin_plat, 160);
    assert_eq!(ru.opportunities[0].endo_cost, 40_920);

    let ru_bad = http
        .get(format!("{app_url}/api/trades/rank-upgrades?rarity=mythic"))
        .send()
        .await
        .unwrap();
    assert_eq!(ru_bad.status(), StatusCode::BAD_REQUEST);

    // 3. Scan presets CRUD + empty name 400
    let bad_preset = http
        .post(format!("{app_url}/api/presets"))
        .json(&json!({
            "name": "   ",
            "request": { "mode": "watchlist" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_preset.status(), StatusCode::BAD_REQUEST);

    let created_preset: ScanPreset = http
        .post(format!("{app_url}/api/presets"))
        .json(&json!({
            "name": "My Prime Preset",
            "request": { "mode": "category", "tag": "prime", "sets_only": true, "limit": 999 }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created_preset.name, "My Prime Preset");
    assert_eq!(created_preset.request.limit, 50);

    let presets: Vec<ScanPreset> = http
        .get(format!("{app_url}/api/presets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(presets.len(), 1);

    let del_preset: Value = http
        .delete(format!("{app_url}/api/presets/{}", created_preset.id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(del_preset, json!({ "deleted": true }));

    // 4. Portfolio trades CRUD + validation
    let bad_trade = http
        .post(format!("{app_url}/api/portfolio/trades"))
        .json(&json!({
            "url_name": "primed_continuity",
            "buy_plat": -5,
            "sell_plat": 100,
            "quantity": 1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_trade.status(), StatusCode::BAD_REQUEST);

    let logged: TradeLogEntry = http
        .post(format!("{app_url}/api/portfolio/trades"))
        .json(&json!({
            "url_name": "primed_continuity",
            "variant_label": "Rank 10",
            "strategy": "spread",
            "buy_plat": 35,
            "sell_plat": 195,
            "quantity": 1
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(logged.profit_plat, 160);

    let portfolio: PortfolioTradesResponse = http
        .get(format!("{app_url}/api/portfolio/trades"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(portfolio.summary.total_trades, 1);
    assert_eq!(portfolio.summary.total_profit_plat, 160);

    assert_eq!(
        http.delete(format!("{app_url}/api/portfolio/trades/{}", logged.id))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!({ "deleted": true })
    );

    // 5. Trade CSV / JSON export + validation
    let csv_resp = http
        .get(format!("{app_url}/api/export/trades?kind=spreads&format=csv"))
        .send()
        .await
        .unwrap();
    assert_eq!(csv_resp.status(), StatusCode::OK);
    assert!(
        csv_resp
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    assert_eq!(
        csv_resp
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap(),
        "attachment; filename=\"wfm-spreads.csv\""
    );
    let csv_text = csv_resp.text().await.unwrap();
    assert!(csv_text.contains("primed_continuity"));

    let json_resp = http
        .get(format!(
            "{app_url}/api/export/trades?kind=spreads&format=json&sort=roi"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(json_resp.status(), StatusCode::OK);
    let exported_arr: Vec<Value> = json_resp.json().await.unwrap();
    assert_eq!(exported_arr.len(), 2);

    let json_qty2_resp = http
        .get(format!(
            "{app_url}/api/export/trades?kind=spreads&format=json&qty=2"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(json_qty2_resp.status(), StatusCode::OK);
    let exported_qty2: Vec<Value> = json_qty2_resp.json().await.unwrap();
    assert_eq!(exported_qty2.len(), 1);

    let arb_csv_resp = http
        .get(format!(
            "{app_url}/api/export/trades?kind=arbitrage&format=csv&sort=instant_profit"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(arb_csv_resp.status(), StatusCode::OK);

    assert_eq!(
        http.get(format!("{app_url}/api/export/trades?kind=invalid"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        http.get(format!("{app_url}/api/export/trades?kind=spreads&sort=instant_profit"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );

    // 6. Watchlist import / export (zero network calls)
    let imp_rep: WatchlistImportReport = http
        .post(format!("{app_url}/api/watchlist/import"))
        .json(&json!(["volt_prime_set", "bad_slug_xyz"]))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imp_rep.added, 1);
    assert_eq!(imp_rep.unknown_slugs, vec!["bad_slug_xyz"]);

    let exp_resp = http
        .get(format!("{app_url}/api/watchlist/export"))
        .send()
        .await
        .unwrap();
    assert_eq!(exp_resp.status(), StatusCode::OK);
    let bundle: WatchlistExportBundle = exp_resp.json().await.unwrap();
    assert_eq!(bundle.items.len(), 1);
    assert_eq!(bundle.items[0].url_name, "volt_prime_set");

    assert_eq!(log.lock().unwrap().len(), 0);

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_p2_analytics_and_mock_websocket_sse_stream() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;

    // Mock WS server
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    let ws_url = format!("ws://{ws_addr}/socket");
    let ws_server = tokio::spawn(async move {
        let (stream, _) = ws_listener.accept().await.unwrap();
        let ws_stream = accept_hdr_async(stream, |req: &WsReq, mut resp: WsResp| {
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
        let (mut write, mut read) = ws_stream.split();
        // Wait for v2 subscribe frame
        let sub_msg = read.next().await.unwrap().unwrap();
        let sub_json: Value = serde_json::from_str(sub_msg.to_text().unwrap()).unwrap();
        assert_eq!(sub_json["route"], json!("@wfm|cmd/subscribe/newOrders"));
        let delta = json!({
            "route": "@wfm|event/subscriptions/newOrder",
            "payload": {
                "id": "ws_ord_99",
                "itemId": "ws_item_id_99",
                "type": "sell",
                "platinum": 44,
                "quantity": 1,
                "perTrade": 1,
                "visible": true,
                "updatedAt": "2026-12-21T02:00:00Z",
                "user": { "ingameName": "WsLiveSeller", "status": "ingame", "platform": "pc" }
            }
        })
        .to_string();
        write.send(WsMessage::Text(delta.into())).await.unwrap();
        while let Some(Ok(_)) = read.next().await {}
    });

    let ws_cfg = WsConfig {
        ws_url,
        user_agent: "wfm-web-ws-test/1.0".to_string(),
        idle_timeout: Duration::from_secs(30),
        max_subscriptions: 10,
        max_reconnects: 1,
    };

    let (app_url, store, _db, app_handle) = spawn_web_app_configured(
        10.0,
        "wfm-p2-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "p2_ws_sse",
        CooldownConfig::disabled(),
        Some(ws_cfg),
        None,
    )
    .await;

    let now = 1_700_000_000;
    use wfm_core::{MarketOrder, OrderSide, PrimeSetRecipe, SetPart, UserStatus};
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
                url_name: "lith_a1_relic".into(),
                item_name: "Lith A1 Relic".into(),
                thumb: None,
                tags: vec!["relic".into()],
                max_rank: None,
            },
            CatalogItem {
                id: Some("ws_item_id_99".into()),
                url_name: "ws_live_item".into(),
                item_name: "WS Live Item".into(),
                thumb: None,
                tags: vec![],
                max_rank: None,
            },
        ])
        .unwrap();
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "soma_prime_set".into(),
            set_name: "Soma Prime Set".into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "soma_prime_set".into(),
                part_url_name: "soma_prime_stock".into(),
                part_name: "Soma Prime Stock".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(100),
            }],
        })
        .unwrap();
    let mk = |id: &str, slug: &str, side: OrderSide, plat: i64| MarketOrder {
        id: id.into(),
        url_name: slug.into(),
        order_type: side,
        platinum: plat,
        quantity: 1,
        per_trade: 1,
        rank: -1,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        visible: true,
        user_status: UserStatus::InGame,
        ingame_name: format!("U_{id}"),
        platform: "pc".into(),
        crossplay: true,
        reputation: 1,
        updated_at: "2026-12-21T00:00:00Z".into(),
    };
    store
        .save_orders("soma_prime_stock", &[mk("sp1", "soma_prime_stock", OrderSide::Sell, 10)], now)
        .unwrap();
    let mut anasa = mk("an1", "ayatan_anasa_sculpture", OrderSide::Sell, 10);
    anasa.amber_stars = Some(2);
    anasa.cyan_stars = Some(2);
    store
        .save_orders("ayatan_anasa_sculpture", &[anasa], now)
        .unwrap();
    let mut r_int = mk("ri", "lith_a1_relic", OrderSide::Sell, 5);
    r_int.subtype = Some("intact".into());
    let mut r_rad = mk("rr", "lith_a1_relic", OrderSide::Sell, 20);
    r_rad.subtype = Some("radiant".into());
    store
        .save_orders("lith_a1_relic", &[r_int, r_rad], now)
        .unwrap();

    // Seed pre-existing order_fetches on ws_live_item with fetched_at = 1000
    store
        .save_orders("ws_live_item", &[mk("orig", "ws_live_item", OrderSide::Sell, 50)], 1000)
        .unwrap();

    let http = reqwest::Client::new();

    // Analytics endpoints
    let ducats: DucatAnalyticsResponse = http
        .get(format!("{app_url}/api/analytics/ducats"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ducats.total, 1);
    assert_eq!(ducats.entries[0].ducats, 100);

    let endo: EndoAnalyticsResponse = http
        .get(format!("{app_url}/api/analytics/endo"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(endo.total, 1);
    assert_eq!(endo.entries[0].endo_yield, 3450);

    let relics: RelicAnalyticsResponse = http
        .get(format!("{app_url}/api/analytics/relics"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(relics.total, 1);
    assert_eq!(relics.entries[0].refinement_spread_plat, 15);

    // Stream disabled by default
    let init_st: StreamStatus = http
        .get(format!("{app_url}/api/stream/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(init_st.state, StreamState::Stopped);

    // Open SSE stream BEFORE starting WS
    let mut sse_resp = http
        .get(format!("{app_url}/api/stream/events"))
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), StatusCode::OK);

    // Start WS stream
    let start_resp = http
        .post(format!("{app_url}/api/stream/start"))
        .json(&json!({ "url_names": ["ws_live_item"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::OK);
    let start_json: Value = start_resp.json().await.unwrap();
    assert_eq!(start_json["active_subscriptions"], json!(1));

    // Read SSE chunks until we see order_delta for ws_ord_99
    let mut buf = String::new();
    let deadline = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(deadline);
    loop {
        if buf.contains("event: order_delta") && buf.contains("ws_ord_99") {
            break;
        }
        tokio::select! {
            chunk = sse_resp.chunk() => {
                let bytes = chunk.unwrap().expect("SSE stream ended");
                buf.push_str(&String::from_utf8_lossy(&bytes));
            }
            _ = &mut deadline => panic!("timed out waiting for SSE order_delta; buffer={buf}"),
        }
    }
    assert!(buf.contains("event: status"));

    // Verify SQLite updated without advancing order_fetches.fetched_at!
    let (fetched_at, orders) = store.load_orders("ws_live_item").unwrap();
    assert_eq!(fetched_at, Some(1000));
    assert!(orders.iter().any(|o| o.id == "ws_ord_99"));

    let stop_st: StreamStatus = http
        .post(format!("{app_url}/api/stream/stop"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stop_st.state, StreamState::Stopped);

    ws_server.abort();
    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn test_p3_catalysts_feeds_overdue_recurrence_and_history_import() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            match path.as_str() {
                "/worldstate" => (
                    200,
                    r#"{
                        "VoidTraders": [
                            {
                                "Activation": { "$date": { "$numberLong": "1797638400000" } },
                                "Expiry": { "$date": { "$numberLong": "1797811200000" } },
                                "Node": "Larunda Relay"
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
                                    "title": "Prime Resurgence Rotation",
                                    "date": 1796860800,
                                    "contents": "Varzia rotation live."
                                }
                            ]
                        }
                    }"#
                    .to_string(),
                ),
                _ => (404, r#"{"error":"unused"}"#.to_string()),
            }
        })
    });

    let (mock_url, log, mock_handle) = start_mock_wfm_server(handler).await;
    let feeds = ExternalFeedUrls {
        worldstate_url: format!("{mock_url}/worldstate"),
        steam_news_url: format!("{mock_url}/steamnews"),
    };

    let (app_url, store, _db, app_handle) = spawn_web_app_configured(
        10.0,
        "wfm-p3-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "p3_endpoints",
        CooldownConfig::disabled(),
        None,
        Some(feeds),
    )
    .await;

    let http = reqwest::Client::new();

    // 1. GET /api/catalysts returns seeded data
    let cat_resp: CatalystsResponse = http
        .get(format!("{app_url}/api/catalysts"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!cat_resp.occurrences.is_empty());
    assert!(!cat_resp.statuses.is_empty());

    // 2. POST /api/catalysts creates manual entry, DELETE /api/catalysts/{id} removes it
    let created: wfm_core::CatalystOccurrence = http
        .post(format!("{app_url}/api/catalysts"))
        .json(&json!({
            "catalyst_key": "plague_star",
            "title": "Custom Plague Star",
            "category": "operation",
            "target_slugs": ["exodia_contagion"],
            "target_tags": ["arcane_enhancement"],
            "started_at": "2023-05-01"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created.source, "manual");

    assert_eq!(
        http.delete(format!("{app_url}/api/catalysts/{}", created.id))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap(),
        json!({ "deleted": true })
    );

    // 3. POST /api/catalysts/refresh syncs off-WFM feeds (empty POST just like web/app.js)
    let rep1: CatalystRefreshReport = http
        .post(format!("{app_url}/api/catalysts/refresh"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!rep1.used_cache);
    assert!(rep1.synced_occurrences >= 2);

    // Repeat within 6h TTL returns used_cache = true without hitting feeds
    let calls_before_cache = log.lock().unwrap().len();
    let rep2: CatalystRefreshReport = http
        .post(format!("{app_url}/api/catalysts/refresh"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(rep2.used_cache);
    assert_eq!(log.lock().unwrap().len(), calls_before_cache);

    // 4. GET /api/catalysts/overdue
    let overdue: Vec<RecurrenceStatus> = http
        .get(format!("{app_url}/api/catalysts/overdue?min_maturity=0.8"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(overdue.iter().all(|s| s.cycle_maturity.unwrap_or(0.0) >= 0.8));

    // 5. Recurrence hints on spreads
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
    use wfm_core::{MarketOrder, OrderSide, UserStatus};
    let mk = |id: &str, side: OrderSide, plat: i64| MarketOrder {
        id: id.into(),
        url_name: "exodia_contagion".into(),
        order_type: side,
        platinum: plat,
        quantity: 1,
        per_trade: 1,
        rank: 3,
        subtype: None,
        amber_stars: None,
        cyan_stars: None,
        visible: true,
        user_status: UserStatus::InGame,
        ingame_name: format!("U_{id}"),
        platform: "pc".into(),
        crossplay: true,
        reputation: 1,
        updated_at: "2026-12-21T00:00:00Z".into(),
    };
    store
        .save_orders(
            "exodia_contagion",
            &[mk("eb", OrderSide::Buy, 30), mk("es", OrderSide::Sell, 55)],
            1_700_000_000,
        )
        .unwrap();
    let spreads: SpreadTradesResponse = http
        .get(format!("{app_url}/api/trades/spreads"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!spreads.opportunities[0].recurrence_hints.is_empty());

    // 6. POST /api/stats/{url_name}/import (CSV & JSON) + GET /api/stats/{url_name}?window=365days|all
    let csv_body = "\
datetime,window,volume,avg_price,median
2024-02-01T00:00:00Z,archive,10,42.0,42.0
2026-12-15T00:00:00Z,90days,20,60.0,60.0
";
    let imp_csv: HistoricalImportReport = http
        .post(format!("{app_url}/api/stats/exodia_contagion/import"))
        .header("content-type", "text/csv")
        .body(csv_body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imp_csv.rows_imported, 2);

    let imp_json: HistoricalImportReport = http
        .post(format!("{app_url}/api/stats/exodia_contagion/import"))
        .json(&json!([{ "datetime": "2025-11-01T00:00:00Z", "avg_price": 50.0, "median": 50.0, "volume": 15 }]))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(imp_json.rows_imported, 1);

    let calls_before_rollup = log.lock().unwrap().len();
    let stats_all: StatsResponse = http
        .get(format!(
            "{app_url}/api/stats/exodia_contagion?window=all&refresh=true"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats_all.points.len(), 3);
    assert_eq!(log.lock().unwrap().len(), calls_before_rollup);

    let stats_365: StatsResponse = http
        .get(format!(
            "{app_url}/api/stats/exodia_contagion?window=365days"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats_365.points.len(), 1);
    assert_eq!(log.lock().unwrap().len(), calls_before_rollup);

    app_handle.abort();
    mock_handle.abort();
}

#[test]
fn test_cli_import_history_flag() {
    let db = TempDb::new("cli_import_hist");
    let csv_path = std::env::temp_dir().join(format!(
        "wfm_cli_hist_{}.csv",
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(
        &csv_path,
        "datetime,volume,avg_price,median\n2025-01-01T00:00:00Z,12,33.0,33.0\n",
    )
    .unwrap();

    let status = Command::new(env!("CARGO_BIN_EXE_wfm-web"))
        .env("WFM_DB_PATH", &db.path)
        .arg("--import-history")
        .arg(&csv_path)
        .arg("--url-name")
        .arg("cli_test_item")
        .stdout(Stdio::null())
        .status()
        .expect("wfm-web --import-history should run");
    assert!(status.success());

    let store = MarketStore::open(&db.path).unwrap();
    let pts = store
        .load_series(
            "cli_test_item",
            &wfm_core::SeriesQuery {
                source: "closed".into(),
                window: "all".into(),
                order_type: "closed".into(),
                mod_rank: -1,
            },
        )
        .unwrap();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].avg_price, Some(33.0));

    let _ = std::fs::remove_file(&csv_path);
}

#[tokio::test]
async fn test_cors_origin_allowlist_and_rejection() {
    let handler: AsyncRouteHandler =
        Arc::new(|_path| Box::pin(async { (404, r#"{"error":"unused"}"#.to_string()) }));
    let (mock_url, _log, mock_handle) = start_mock_wfm_server(handler).await;
    let (app_url, _store, _db, app_handle) = spawn_web_app(
        10.0,
        "wfm-cors-test/1.0",
        &format!("{mock_url}/v1"),
        &format!("{mock_url}/v2"),
        "cors_allowlist",
    )
    .await;

    let http = reqwest::Client::new();

    let allowed_origins = [
        "tauri://localhost",
        "http://tauri.localhost",
        "https://tauri.localhost",
        "http://127.0.0.1",
        "http://127.0.0.1:5173",
        "http://localhost",
        "http://localhost:1420",
    ];

    for origin in allowed_origins {
        let get_resp = http
            .get(format!("{app_url}/api/health"))
            .header("Origin", origin)
            .send()
            .await
            .unwrap();
        assert_eq!(get_resp.status(), StatusCode::OK);
        assert_eq!(
            get_resp
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some(origin),
            "GET should echo allowed origin {origin}"
        );

        let preflight = http
            .request(reqwest::Method::OPTIONS, format!("{app_url}/api/scan"))
            .header("Origin", origin)
            .header("Access-Control-Request-Method", "POST")
            .header("Access-Control-Request-Headers", "content-type")
            .send()
            .await
            .unwrap();
        assert!(
            preflight.status().is_success(),
            "OPTIONS preflight should succeed for {origin}"
        );
        assert_eq!(
            preflight
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some(origin),
            "OPTIONS preflight should echo allowed origin {origin}"
        );
    }

    let rejected_origins = [
        "https://evil.example",
        "http://example.com",
        "http://127.0.0.1.evil.com",
        "http://localhost.evil.com",
        "https://127.0.0.1:8080",
        "http://127.0.0.1:",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:8080/",
        "null",
        "",
    ];

    for origin in rejected_origins {
        let get_resp = http
            .get(format!("{app_url}/api/health"))
            .header("Origin", origin)
            .send()
            .await
            .unwrap();
        assert_eq!(get_resp.status(), StatusCode::OK);
        assert_eq!(
            get_resp.headers().get("access-control-allow-origin"),
            None,
            "GET must NOT set Access-Control-Allow-Origin for rejected origin {origin:?}"
        );

        let preflight = http
            .request(reqwest::Method::OPTIONS, format!("{app_url}/api/scan"))
            .header("Origin", origin)
            .header("Access-Control-Request-Method", "POST")
            .header("Access-Control-Request-Headers", "content-type")
            .send()
            .await
            .unwrap();
        assert_eq!(
            preflight.headers().get("access-control-allow-origin"),
            None,
            "OPTIONS preflight must NOT set Access-Control-Allow-Origin for rejected origin {origin:?}"
        );
    }

    app_handle.abort();
    mock_handle.abort();
}
