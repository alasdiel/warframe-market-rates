use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::Manager;
use wfm_core::{DEFAULT_RPS, DEFAULT_USER_AGENT, MarketStore, WfmClient};
use wfm_web::{AppState, start_embedded_server};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn version_string() -> String {
    format!("wfm-desktop {}", env!("CARGO_PKG_VERSION"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliAction {
    RunApp,
    PrintVersion,
    PrintHelp,
}

pub fn parse_cli_action<I, S>(args: I) -> CliAction
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut saw_help = false;
    for arg in args.into_iter().skip(1) {
        match arg.as_ref() {
            "--version" | "-V" => return CliAction::PrintVersion,
            "--help" | "-h" => saw_help = true,
            _ => {}
        }
    }
    if saw_help {
        CliAction::PrintHelp
    } else {
        CliAction::RunApp
    }
}

fn help_string() -> String {
    format!(
        "{}\n\n\
Usage: wfm-desktop [OPTIONS]\n\n\
Options:\n\
  -V, --version    Print version information and exit\n\
  -h, --help       Print this help message and exit\n\n\
Environment variables:\n\
  WFM_DB_PATH      Override SQLite database path (default: <app_data_dir>/market.db)\n\
  WFM_RPS          Override API rate limit in requests per second (default: {DEFAULT_RPS})\n\
  WFM_USER_AGENT   Override HTTP User-Agent header (default: {DEFAULT_USER_AGENT})",
        version_string()
    )
}

struct EmbeddedServerGuard(Option<tokio::task::JoinHandle<()>>);

impl Drop for EmbeddedServerGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

pub fn resolve_db_path(app_data_dir: &Path) -> PathBuf {
    let env_override = std::env::var("WFM_DB_PATH").ok();
    resolve_db_path_with_override(app_data_dir, env_override.as_deref())
}

fn resolve_db_path_with_override(app_data_dir: &Path, env_override: Option<&str>) -> PathBuf {
    if let Some(raw) = env_override {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    app_data_dir.join("market.db")
}

pub fn sanitize_export_filename(raw: &str) -> std::result::Result<String, String> {
    if raw.trim().is_empty() {
        return Err("export filename must not be empty".to_string());
    }
    if raw == "." || raw == ".." || raw.starts_with('.') {
        return Err(format!("invalid export filename '{raw}'"));
    }
    if raw.contains('/') || raw.contains('\\') || raw.contains('\0') || raw.contains("..") {
        return Err(format!("invalid export filename '{raw}'"));
    }
    if !raw
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "export filename '{raw}' contains unsupported characters"
        ));
    }
    Ok(raw.to_string())
}

pub fn write_export_to_dir(
    dir: &Path,
    filename: &str,
    content: &str,
) -> std::result::Result<PathBuf, String> {
    let clean_name = sanitize_export_filename(filename)?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create export directory '{}': {e}", dir.display()))?;
    let dest = dir.join(clean_name);
    std::fs::write(&dest, content.as_bytes())
        .map_err(|e| format!("failed to write export file '{}': {e}", dest.display()))?;
    Ok(dest)
}

#[tauri::command]
fn save_export_file(
    app: tauri::AppHandle,
    filename: String,
    content: String,
) -> std::result::Result<String, String> {
    let dir = app
        .path()
        .download_dir()
        .or_else(|_| app.path().document_dir())
        .or_else(|_| app.path().app_data_dir())
        .map_err(|e| format!("failed to resolve export directory: {e}"))?;
    let path = write_export_to_dir(&dir, &filename, &content)?;
    Ok(path.to_string_lossy().into_owned())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    match parse_cli_action(std::env::args()) {
        CliAction::PrintVersion => {
            println!("{}", version_string());
            return;
        }
        CliAction::PrintHelp => {
            println!("{}", help_string());
            return;
        }
        CliAction::RunApp => {}
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![save_export_file])
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            let db_path = resolve_db_path(&app_data_dir);
            if let Some(parent) = db_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }

            let store = Arc::new(MarketStore::open(&db_path)?);
            let rps = std::env::var("WFM_RPS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(DEFAULT_RPS);
            let user_agent = std::env::var("WFM_USER_AGENT")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());

            let client = Arc::new(WfmClient::new(rps, &user_agent)?);
            let state = AppState::new(client, store);

            let (addr, server_handle) = tauri::async_runtime::block_on(start_embedded_server(state))?;
            app.manage(EmbeddedServerGuard(Some(server_handle)));

            let init_script = format!("window.__WFM_API_BASE__ = 'http://{addr}';");
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("Warframe Market Trends")
            .inner_size(1280.0, 800.0)
            .min_inner_size(390.0, 640.0)
            .initialization_script(&init_script)
            .build()?;

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Warframe Market Trends desktop application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};

    use reqwest::StatusCode;
    use serde_json::Value;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use wfm_core::CooldownConfig;

    static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static NEXT_DB_ID: AtomicU64 = AtomicU64::new(1);

    struct TempDb {
        path: PathBuf,
    }

    impl TempDb {
        fn new(name: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let seq = NEXT_DB_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("wfm_desktop_test_{name}_{nanos}_{seq}.db"));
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

    #[test]
    fn resolve_db_path_defaults_to_app_data_dir_market_db() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let prev = std::env::var_os("WFM_DB_PATH");
        // Safety: serialized by ENV_LOCK across tests in this crate.
        unsafe { std::env::remove_var("WFM_DB_PATH") };

        let app_dir = PathBuf::from("/tmp/wfm-app-data");
        assert_eq!(resolve_db_path(&app_dir), app_dir.join("market.db"));

        // Empty/whitespace override also falls back to app_data_dir/market.db.
        unsafe { std::env::set_var("WFM_DB_PATH", "   ") };
        assert_eq!(resolve_db_path(&app_dir), app_dir.join("market.db"));

        match prev {
            Some(v) => unsafe { std::env::set_var("WFM_DB_PATH", v) },
            None => unsafe { std::env::remove_var("WFM_DB_PATH") },
        }
    }

    #[test]
    fn resolve_db_path_honors_wfm_db_path_override() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let prev = std::env::var_os("WFM_DB_PATH");
        unsafe { std::env::set_var("WFM_DB_PATH", "/custom/dir/custom.db") };

        let app_dir = PathBuf::from("/tmp/wfm-app-data");
        assert_eq!(
            resolve_db_path(&app_dir),
            PathBuf::from("/custom/dir/custom.db")
        );

        match prev {
            Some(v) => unsafe { std::env::set_var("WFM_DB_PATH", v) },
            None => unsafe { std::env::remove_var("WFM_DB_PATH") },
        }
    }

    #[tokio::test]
    async fn embedded_server_serves_health_cors_stopped_stream_and_enforces_cooldown() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock_addr = listener.local_addr().unwrap();
        let mock_hits = Arc::new(AtomicUsize::new(0));
        let mock_hits_clone = Arc::clone(&mock_hits);

        let mock_handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let hits = Arc::clone(&mock_hits_clone);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = socket.read(&mut buf).await;
                    hits.fetch_add(1, Ordering::SeqCst);
                    let body = r#"{"apiVersion":"0.25.0","data":[]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });

        let db = TempDb::new("embedded");
        let store = Arc::new(MarketStore::open(&db.path).unwrap());
        let client = Arc::new(
            WfmClient::with_base_urls(
                5.0,
                "wfm-desktop-test/1.0",
                &format!("http://{mock_addr}/v1"),
                &format!("http://{mock_addr}/v2"),
            )
            .unwrap(),
        );
        let cooldown = CooldownConfig {
            catalog_refresh_secs: 60,
            ..CooldownConfig::from_env()
        };
        let state = AppState::with_cooldown(client, store, cooldown);

        let (addr, server_handle) = start_embedded_server(state).await.unwrap();
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
        assert_ne!(addr.port(), 0);

        let base_url = format!("http://{addr}");
        let http = reqwest::Client::new();

        // 1. /api/health returns 200 OK + CORS header for tauri://localhost
        let health_resp = http
            .get(format!("{base_url}/api/health"))
            .header("Origin", "tauri://localhost")
            .send()
            .await
            .unwrap();
        assert_eq!(health_resp.status(), StatusCode::OK);
        let cors_header = health_resp
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        assert_eq!(cors_header.as_deref(), Some("tauri://localhost"));
        let health_json: Value = health_resp.json().await.unwrap();
        assert_eq!(health_json["ok"], Value::Bool(true));

        // 2. /api/stream/status starts stopped
        let stream_resp = http
            .get(format!("{base_url}/api/stream/status"))
            .send()
            .await
            .unwrap();
        assert_eq!(stream_resp.status(), StatusCode::OK);
        let stream_json: Value = stream_resp.json().await.unwrap();
        assert_eq!(
            stream_json["state"],
            Value::String("stopped".to_string())
        );

        // 3. Rapid repeat POST /api/items/refresh triggers local 429 cooldown without hitting mock server twice
        let first_refresh = http
            .post(format!("{base_url}/api/items/refresh"))
            .send()
            .await
            .unwrap();
        assert_eq!(first_refresh.status(), StatusCode::OK);
        assert_eq!(mock_hits.load(Ordering::SeqCst), 1);

        let second_refresh = http
            .post(format!("{base_url}/api/items/refresh"))
            .send()
            .await
            .unwrap();
        assert_eq!(second_refresh.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(second_refresh.headers().get("retry-after").is_some());
        let err_json: Value = second_refresh.json().await.unwrap();
        assert_eq!(
            err_json["code"],
            Value::String("local_rate_limited".to_string())
        );
        assert_eq!(mock_hits.load(Ordering::SeqCst), 1);

        server_handle.abort();
        mock_handle.abort();
    }

    #[test]
    fn sanitize_export_filename_rejects_traversal_and_invalid_names() {
        for bad in [
            "",
            "   ",
            ".",
            "..",
            ".hidden",
            ".env",
            "../evil.csv",
            "a/b.json",
            "a\\b.csv",
            "a\0b.csv",
            "foo..bar.csv",
            "bad name.csv",
            "bad:name.json",
        ] {
            assert!(
                sanitize_export_filename(bad).is_err(),
                "expected filename {bad:?} to be rejected"
            );
        }

        assert_eq!(
            sanitize_export_filename("wfm-spreads.csv").unwrap(),
            "wfm-spreads.csv"
        );
        assert_eq!(
            sanitize_export_filename("wfm-watchlist.json").unwrap(),
            "wfm-watchlist.json"
        );
        assert_eq!(
            sanitize_export_filename("wfm_arbitrage_2026.json").unwrap(),
            "wfm_arbitrage_2026.json"
        );
    }

    #[test]
    fn write_export_to_dir_writes_valid_files_and_rejects_bad_filenames() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = NEXT_DB_ID.fetch_add(1, Ordering::Relaxed);
        let base_dir = std::env::temp_dir().join(format!("wfm_export_test_{nanos}_{seq}"));
        let nested_dir = base_dir.join("downloads");

        let csv_path =
            write_export_to_dir(&nested_dir, "wfm-spreads.csv", "url_name,spread\na,10\n")
                .expect("valid CSV export should succeed");
        assert_eq!(csv_path, nested_dir.join("wfm-spreads.csv"));
        assert_eq!(
            std::fs::read_to_string(&csv_path).unwrap(),
            "url_name,spread\na,10\n"
        );

        let json_path =
            write_export_to_dir(&nested_dir, "wfm-watchlist.json", "{\"items\":[]}")
                .expect("valid JSON export should succeed");
        assert_eq!(json_path, nested_dir.join("wfm-watchlist.json"));
        assert_eq!(
            std::fs::read_to_string(&json_path).unwrap(),
            "{\"items\":[]}"
        );

        assert!(write_export_to_dir(&nested_dir, "../escape.csv", "bad").is_err());
        assert!(!base_dir.join("escape.csv").exists());

        let _ = std::fs::remove_dir_all(&base_dir);
    }
}
