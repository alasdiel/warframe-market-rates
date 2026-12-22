use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wfm_core::{
    CatalogItem, CooldownConfig, MarketOrder, MarketStore, OrderSide, PrimeSetRecipe,
    ScanPreset, ScanReport, SetPart, StreamState, StreamStatus, UserStatus, WfmClient,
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
        let path = std::env::temp_dir().join(format!("wfm_accept_web_{name}_{nanos}_{seq}.db"));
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

fn web_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web")
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type AsyncRouteHandler = Arc<dyn Fn(String) -> BoxFuture<(u16, String)> + Send + Sync>;

async fn start_mock_wfm(
    handler: AsyncRouteHandler,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let paths = Arc::new(Mutex::new(Vec::<String>::new()));
    let paths_clone = Arc::clone(&paths);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            let paths = Arc::clone(&paths_clone);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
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
                paths.lock().unwrap().push(path.clone());
                let (status, body) = handler(path).await;
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    _ => "Error",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });

    (base_url, paths, handle)
}

#[tokio::test]
async fn acceptance_preset_execution_default_no_stats_and_csv_escaping() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            match path.as_str() {
                "/v2/orders/item/item_a" | "/v2/orders/item/item_b" | "/v2/orders/item/item_c" => (
                    200,
                    r#"{
                        "data": [
                            {
                                "id": "s1",
                                "type": "sell",
                                "platinum": 30,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "S1", "platform": "pc", "crossplay": true, "reputation": 5, "status": "ingame" }
                            },
                            {
                                "id": "b1",
                                "type": "buy",
                                "platinum": 15,
                                "quantity": 1,
                                "perTrade": 1,
                                "visible": true,
                                "updatedAt": "2026-12-21T00:00:00Z",
                                "user": { "ingameName": "B1", "platform": "pc", "crossplay": true, "reputation": 5, "status": "ingame" }
                            }
                        ]
                    }"#
                    .to_string(),
                ),
                _ => (404, r#"{"error":"not found"}"#.to_string()),
            }
        })
    });

    let (mock_url, paths_log, mock_handle) = start_mock_wfm(handler).await;
    let db = TempDb::new("preset_csv");
    let store = Arc::new(MarketStore::open(&db.path).unwrap());
    let client = Arc::new(
        WfmClient::with_base_urls(
            25.0,
            "wfm-accept-web/1.0",
            format!("{mock_url}/v1"),
            format!("{mock_url}/v2"),
        )
        .unwrap(),
    );
    let state = AppState::with_cooldown(client, Arc::clone(&store), CooldownConfig::disabled());
    let router = build_router(state, web_dir());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app_url = format!("http://{}", listener.local_addr().unwrap());
    let app_handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    store
        .save_catalog(&[
            CatalogItem {
                id: None,
                url_name: "item_a".into(),
                item_name: r#"Alpha, "Quoted" Prime"#.into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "item_b".into(),
                item_name: "Item Beta".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: None,
            },
            CatalogItem {
                id: None,
                url_name: "item_c".into(),
                item_name: "Item Gamma".into(),
                thumb: None,
                tags: vec!["mod".into()],
                max_rank: None,
            },
        ])
        .unwrap();

    let http = reqwest::Client::new();

    // P2.3: Stream is stopped by default
    let stream_status: StreamStatus = http
        .get(format!("{app_url}/api/stream/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stream_status.state, StreamState::Stopped);
    assert!(stream_status.subscribed_items.is_empty());

    // P1.2: Save preset with max_targets=2 and execute scan from saved preset
    let saved_preset: ScanPreset = http
        .post(format!("{app_url}/api/presets"))
        .json(&json!({
            "name": "Capped Mods",
            "request": {
                "mode": "category",
                "tag": "mod",
                "max_targets": 2,
                "ttl_seconds": 300
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!saved_preset.request.include_stats);
    assert_eq!(saved_preset.request.max_targets, 2);

    let listed: Vec<ScanPreset> = http
        .get(format!("{app_url}/api/presets"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);

    let rep1: ScanReport = http
        .post(format!("{app_url}/api/scan"))
        .json(&listed[0].request)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(rep1.truncated_to_max_targets);
    assert_eq!(rep1.expanded_targets, 3);
    assert_eq!(rep1.fetched_from_api, 2);

    // P2.2: include_stats=false (default) -> zero /statistics calls
    assert!(
        paths_log
            .lock()
            .unwrap()
            .iter()
            .all(|p| !p.contains("/statistics"))
    );

    // Second scan with identical preset respects ttl_seconds (0 API fetches)
    let calls_before = paths_log.lock().unwrap().len();
    let rep2: ScanReport = http
        .post(format!("{app_url}/api/scan"))
        .json(&listed[0].request)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rep2.fetched_from_api, 0);
    assert_eq!(rep2.served_from_cache, 2);
    assert_eq!(paths_log.lock().unwrap().len(), calls_before);

    // P1.3: CSV export escapes commas & quotes cleanly
    let csv_body = http
        .get(format!("{app_url}/api/export/trades?kind=spreads&format=csv"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(csv_body.contains(r#""Alpha, ""Quoted"" Prime""#));

    // Also verify arbitrage CSV export escapes commas/quotes
    store
        .save_catalog(&[CatalogItem {
            id: None,
            url_name: "comma_prime_set".into(),
            item_name: r#"Comma, "Prime" Set"#.into(),
            thumb: None,
            tags: vec!["prime".into(), "set".into()],
            max_rank: None,
        }])
        .unwrap();
    store
        .save_set_recipe(&PrimeSetRecipe {
            set_url_name: "comma_prime_set".into(),
            set_name: r#"Comma, "Prime" Set"#.into(),
            tags: vec!["prime".into(), "set".into()],
            ducats: None,
            trading_tax: None,
            parts: vec![SetPart {
                set_url_name: "comma_prime_set".into(),
                part_url_name: "comma_prime_part".into(),
                part_name: "Part".into(),
                quantity: 1,
                thumb: None,
                ducats: Some(45),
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
        ingame_name: "Tenno".into(),
        platform: "pc".into(),
        crossplay: true,
        reputation: 1,
        updated_at: "2026-12-21T00:00:00Z".into(),
    };
    store
        .save_orders(
            "comma_prime_part",
            &[mk("p1", "comma_prime_part", OrderSide::Sell, 10)],
            1_700_000_000,
        )
        .unwrap();
    store
        .save_orders(
            "comma_prime_set",
            &[mk("s1", "comma_prime_set", OrderSide::Sell, 45)],
            1_700_000_000,
        )
        .unwrap();

    let arb_csv = http
        .get(format!(
            "{app_url}/api/export/trades?kind=arbitrage&format=csv"
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(arb_csv.contains(r#""Comma, ""Prime"" Set""#));

    app_handle.abort();
    mock_handle.abort();
}

#[tokio::test]
async fn acceptance_cooldown_singular_1_second_message_and_headers() {
    let handler: AsyncRouteHandler = Arc::new(|path| {
        Box::pin(async move {
            if path == "/v2/items" {
                (200, r#"{"data":[]}"#.to_string())
            } else {
                (404, r#"{"error":"unused"}"#.to_string())
            }
        })
    });
    let (mock_url, log, mock_handle) = start_mock_wfm(handler).await;
    let db = TempDb::new("cooldown_1s");
    let store = Arc::new(MarketStore::open(&db.path).unwrap());
    let client = Arc::new(
        WfmClient::with_base_urls(
            20.0,
            "wfm-cd-1s/1.0",
            format!("{mock_url}/v1"),
            format!("{mock_url}/v2"),
        )
        .unwrap(),
    );
    let mut cfg = CooldownConfig::disabled();
    cfg.catalog_refresh_secs = 1;
    let state = AppState::with_cooldown(client, store, cfg);
    let router = build_router(state, web_dir());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let app_url = format!("http://{}", listener.local_addr().unwrap());
    let app_handle = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let http = reqwest::Client::new();
    let r1 = http
        .post(format!("{app_url}/api/items/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);
    let calls_after_first = log.lock().unwrap().len();
    assert_eq!(calls_after_first, 1);

    let r2 = http
        .post(format!("{app_url}/api/items/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        r2.headers().get("retry-after").unwrap().to_str().unwrap(),
        "1"
    );
    let body: Value = r2.json().await.unwrap();
    assert_eq!(
        body,
        json!({
            "error": "You're making requests too fast. Please wait 1 second.",
            "code": "local_rate_limited",
            "retry_after_seconds": 1,
            "action": "catalog_refresh"
        })
    );
    // Blocked before reaching upstream WFM server
    assert_eq!(log.lock().unwrap().len(), calls_after_first);

    app_handle.abort();
    mock_handle.abort();
}
