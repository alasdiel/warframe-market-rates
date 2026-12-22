use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::Value;
use tokio::net::TcpListener;
use wfm_core::{CooldownConfig, MarketStore, WfmClient, WsConfig};
use wfm_desktop_lib::resolve_db_path;
use wfm_web::{AppState, start_embedded_server};

static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("wfm_desktop_probe_{name}_{nanos}_{seq}"));
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn desktop_resolve_db_path_empty_string_and_trimmed_override() {
    let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
    let prev = std::env::var_os("WFM_DB_PATH");
    let app_dir = PathBuf::from("/tmp/wfm-desktop-app-data");

    // Empty string falls back to app_data_dir/market.db.
    unsafe { std::env::set_var("WFM_DB_PATH", "") };
    assert_eq!(resolve_db_path(&app_dir), app_dir.join("market.db"));

    // Surrounded whitespace is trimmed cleanly.
    unsafe { std::env::set_var("WFM_DB_PATH", "  /tmp/nested/custom.db  ") };
    assert_eq!(
        resolve_db_path(&app_dir),
        PathBuf::from("/tmp/nested/custom.db")
    );

    match prev {
        Some(v) => unsafe { std::env::set_var("WFM_DB_PATH", v) },
        None => unsafe { std::env::remove_var("WFM_DB_PATH") },
    }
}

#[tokio::test]
async fn desktop_embedded_server_cors_preflight_no_static_and_stream_cooldown() {
    let tmp = TempDirGuard::new("embedded_probe");
    let db_path = tmp.dir.join("nested").join("app").join("market.db");
    let store = Arc::new(MarketStore::open(&db_path).unwrap());
    assert!(db_path.exists());

    let client = Arc::new(
        WfmClient::with_base_urls(
            5.0,
            "wfm-desktop-probe/1.0",
            "http://127.0.0.1:9/v1",
            "http://127.0.0.1:9/v2",
        )
        .unwrap(),
    );
    let ws_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let ws_addr = ws_listener.local_addr().unwrap();
    // Drop listener immediately so ws_addr is a closed loopback port with zero live network calls.
    drop(ws_listener);

    let cooldown = CooldownConfig {
        stream_control_secs: 60,
        ..CooldownConfig::from_env()
    };
    let state = AppState::with_cooldown(client, store, cooldown).with_ws_config(WsConfig {
        ws_url: format!("ws://{ws_addr}/socket"),
        max_reconnects: 0,
        ..WsConfig::default()
    });

    let (addr, server_handle) = start_embedded_server(state).await.unwrap();
    let base_url = format!("http://{addr}");
    let http = reqwest::Client::new();

    // Embedded server serves API routes only (no static fallback on '/').
    let root_resp = http.get(format!("{base_url}/")).send().await.unwrap();
    assert_eq!(root_resp.status(), StatusCode::NOT_FOUND);

    // CORS preflight succeeds for tauri://localhost with Content-Type header.
    let preflight = http
        .request(reqwest::Method::OPTIONS, format!("{base_url}/api/scan"))
        .header("Origin", "tauri://localhost")
        .header("Access-Control-Request-Method", "POST")
        .header("Access-Control-Request-Headers", "content-type")
        .send()
        .await
        .unwrap();
    assert!(preflight.status().is_success());
    assert_eq!(
        preflight
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("tauri://localhost")
    );

    for allowed_origin in [
        "http://tauri.localhost",
        "https://tauri.localhost",
        "http://127.0.0.1:5173",
        "http://localhost:1420",
    ] {
        let resp = http
            .get(format!("{base_url}/api/health"))
            .header("Origin", allowed_origin)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some(allowed_origin),
            "expected allowed origin {allowed_origin} to be echoed"
        );
    }

    for rejected_origin in ["https://evil.example", "http://127.0.0.1.evil.com"] {
        let resp = http
            .get(format!("{base_url}/api/health"))
            .header("Origin", rejected_origin)
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.headers().get("access-control-allow-origin"),
            None,
            "expected rejected origin {rejected_origin} to receive no CORS header"
        );
    }

    // Stream start/stop cooldown check.
    let start1 = http
        .post(format!("{base_url}/api/stream/start"))
        .json(&serde_json::json!({ "url_names": ["wisp_prime_set"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(start1.status(), StatusCode::OK);

    let start2 = http
        .post(format!("{base_url}/api/stream/start"))
        .json(&serde_json::json!({ "url_names": ["wisp_prime_set"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(start2.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(start2.headers().get("retry-after").is_some());
    let err_json: Value = start2.json().await.unwrap();
    assert_eq!(err_json["code"], "local_rate_limited");
    assert_eq!(err_json["action"], "stream_start");

    let stop = http
        .post(format!("{base_url}/api/stream/stop"))
        .send()
        .await
        .unwrap();
    assert_eq!(stop.status(), StatusCode::OK);
    let stop_json: Value = stop.json().await.unwrap();
    assert_eq!(stop_json["state"], "stopped");

    server_handle.abort();
}
