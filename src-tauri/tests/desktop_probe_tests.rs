use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener as StdTcpListener, TcpStream as StdTcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use reqwest::StatusCode;
use serde_json::Value;
use tokio::net::TcpListener;
use wfm_core::{CooldownConfig, MarketStore, WfmClient, WsConfig};
use wfm_desktop_lib::{APP_VERSION, CliAction, parse_cli_action, resolve_db_path, version_string};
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

#[test]
fn desktop_version_and_cli_action_parsing() {
    assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
    assert_eq!(version_string(), format!("wfm-desktop {}", APP_VERSION));

    assert_eq!(parse_cli_action([] as [&str; 0]), CliAction::RunApp);
    assert_eq!(parse_cli_action(["wfm-desktop"]), CliAction::RunApp);
    assert_eq!(parse_cli_action(["--version"]), CliAction::RunApp);
    assert_eq!(
        parse_cli_action(["wfm-desktop", "--ozone-platform=wayland", "--enable-features=Wayland"]),
        CliAction::RunApp
    );

    assert_eq!(
        parse_cli_action(["wfm-desktop", "--version"]),
        CliAction::PrintVersion
    );
    assert_eq!(
        parse_cli_action(["wfm-desktop", "-V"]),
        CliAction::PrintVersion
    );
    assert_eq!(
        parse_cli_action(["wfm-desktop", "--foo", "-V"]),
        CliAction::PrintVersion
    );
    assert_eq!(
        parse_cli_action(["wfm-desktop", "--help", "--version"]),
        CliAction::PrintVersion
    );

    assert_eq!(
        parse_cli_action(["wfm-desktop", "--help"]),
        CliAction::PrintHelp
    );
    assert_eq!(
        parse_cli_action(["wfm-desktop", "-h"]),
        CliAction::PrintHelp
    );
    assert_eq!(
        parse_cli_action(["wfm-desktop", "--foo", "-h"]),
        CliAction::PrintHelp
    );
}

#[test]
fn desktop_binary_headless_version_and_help_probes() {
    let bin = env!("CARGO_BIN_EXE_wfm-desktop");
    let expected_version = version_string();

    for flag in ["--version", "-V"] {
        let tmp = TempDirGuard::new("headless_ver");
        let db_path = tmp.dir.join("never_created").join("market.db");

        let output = Command::new(bin)
            .arg(flag)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("WFM_DB_PATH", &db_path)
            .output()
            .expect("failed to execute wfm-desktop binary");

        assert!(
            output.status.success(),
            "expected {flag} to exit 0, got {:?}, stderr={}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(stdout.trim(), expected_version);
        assert!(
            !db_path.exists() && !db_path.parent().unwrap().exists(),
            "{flag} must exit before initializing SQLite"
        );
    }

    for flag in ["--help", "-h"] {
        let tmp = TempDirGuard::new("headless_help");
        let db_path = tmp.dir.join("never_created").join("market.db");

        let output = Command::new(bin)
            .arg(flag)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("WFM_DB_PATH", &db_path)
            .output()
            .expect("failed to execute wfm-desktop binary");

        assert!(
            output.status.success(),
            "expected {flag} to exit 0, got {:?}, stderr={}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("wfm-desktop"));
        assert!(stdout.contains("--version"));
        assert!(stdout.contains("-V"));
        assert!(stdout.contains("--help"));
        assert!(stdout.contains("-h"));
        assert!(stdout.contains("WFM_DB_PATH"));
        assert!(stdout.contains("WFM_RPS"));
        assert!(stdout.contains("WFM_USER_AGENT"));
        assert!(
            !db_path.exists() && !db_path.parent().unwrap().exists(),
            "{flag} must exit before initializing SQLite"
        );
    }
}

fn command_in_path(cmd: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let candidate = dir.join(cmd);
        candidate.is_file()
            && std::fs::metadata(&candidate)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    })
}

#[test]
fn install_sh_desktop_exec_quotes_paths_with_spaces() {
    for required in ["sh", "tar", "curl", "sha256sum"] {
        if !command_in_path(required) {
            eprintln!("skipping test: required tool `{required}` not in PATH");
            return;
        }
    }

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let install_sh = manifest_dir.join("../install.sh");
    let icon_src = manifest_dir.join("icons/128x128.png");
    assert!(install_sh.is_file(), "missing {}", install_sh.display());
    assert!(icon_src.is_file(), "missing {}", icon_src.display());

    let tmp = TempDirGuard::new("install_space_exec");
    let stage_dir = tmp.dir.join("stage");
    let serve_dir = tmp.dir.join("serve");
    let home_dir = tmp.dir.join("home");
    let bin_dir = tmp.dir.join("wfm space bin");
    let data_dir = tmp.dir.join("wfm space data");
    std::fs::create_dir_all(&stage_dir).unwrap();
    std::fs::create_dir_all(&serve_dir).unwrap();
    std::fs::create_dir_all(&home_dir).unwrap();

    // Build minimal release tarball containing stub wfm-desktop + 128x128 icon.
    let stub_bin = stage_dir.join("wfm-desktop");
    std::fs::write(
        &stub_bin,
        "#!/usr/bin/env sh\nif [ \"${1:-}\" = \"--version\" ] || [ \"${1:-}\" = \"-V\" ]; then\n  echo 'wfm-desktop 0.1.0'\n  exit 0\nfi\n",
    )
    .unwrap();
    std::fs::set_permissions(&stub_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::copy(&icon_src, stage_dir.join("warframe-market-trends.png")).unwrap();

    let archive_name = "wfm-desktop-linux-x86_64.tar.gz";
    let sha_name = "wfm-desktop-linux-x86_64.tar.gz.sha256";
    let tar_status = Command::new("tar")
        .arg("-C")
        .arg(&stage_dir)
        .arg("-czf")
        .arg(serve_dir.join(archive_name))
        .arg("wfm-desktop")
        .arg("warframe-market-trends.png")
        .status()
        .expect("failed to run tar");
    assert!(tar_status.success(), "tar packaging failed");

    let sha_out = Command::new("sha256sum")
        .current_dir(&serve_dir)
        .arg(archive_name)
        .output()
        .expect("failed to run sha256sum");
    assert!(sha_out.status.success(), "sha256sum failed");

    let archive_bytes = Arc::new(std::fs::read(serve_dir.join(archive_name)).unwrap());
    let sha_bytes = Arc::new(sha_out.stdout);
    let latest_json = Arc::new(b"{\"tag_name\":\"v0.1.0\"}".to_vec());

    let listener = StdTcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let archive_srv = Arc::clone(&archive_bytes);
    let sha_srv = Arc::clone(&sha_bytes);
    let latest_srv = Arc::clone(&latest_json);

    let server_thread = std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            if stop_srv.load(Ordering::Acquire) {
                break;
            }
            let mut reader = BufReader::new(&mut stream);
            let mut req_line = String::new();
            if reader.read_line(&mut req_line).is_err() {
                continue;
            }
            // Drain remaining headers.
            loop {
                let mut hdr = String::new();
                if reader.read_line(&mut hdr).is_err() || hdr == "\r\n" || hdr.is_empty() {
                    break;
                }
            }
            let path = req_line.split_whitespace().nth(1).unwrap_or("");
            let (status, content_type, body): (&str, &str, &[u8]) = match path {
                "/repos/alasdiel/warframe-market-rates/releases/latest" => (
                    "200 OK",
                    "application/json",
                    latest_srv.as_slice(),
                ),
                "/alasdiel/warframe-market-rates/releases/download/v0.1.0/wfm-desktop-linux-x86_64.tar.gz" => (
                    "200 OK",
                    "application/gzip",
                    archive_srv.as_slice(),
                ),
                "/alasdiel/warframe-market-rates/releases/download/v0.1.0/wfm-desktop-linux-x86_64.tar.gz.sha256" => (
                    "200 OK",
                    "text/plain",
                    sha_srv.as_slice(),
                ),
                _ => ("404 Not Found", "text/plain", b"not found"),
            };
            let header = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });

    let base_url = format!("http://{addr}");
    let out = Command::new("sh")
        .arg(&install_sh)
        .env("HOME", &home_dir)
        .env("XDG_BIN_HOME", &bin_dir)
        .env("XDG_DATA_HOME", &data_dir)
        .env("WFM_GITHUB_API_URL", &base_url)
        .env("WFM_GITHUB_URL", &base_url)
        .output()
        .expect("failed to execute install.sh");

    stop.store(true, Ordering::Release);
    let _ = StdTcpStream::connect(addr);
    let _ = server_thread.join();

    assert!(
        out.status.success(),
        "install.sh failed ({:?}):\nSTDOUT:\n{}\nSTDERR:\n{}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let desktop_path = data_dir.join("applications/warframe-market-trends.desktop");
    assert!(
        desktop_path.is_file(),
        "missing generated desktop file: {}",
        desktop_path.display()
    );
    let desktop_text = std::fs::read_to_string(&desktop_path).unwrap();
    let expected_exec = format!("Exec=\"{}\"", bin_dir.join("wfm-desktop").display());
    assert!(
        desktop_text.lines().any(|line| line == expected_exec),
        "expected desktop entry line `{expected_exec}`, got:\n{desktop_text}"
    );
    assert!(
        desktop_text.contains("wfm space bin/wfm-desktop\""),
        "expected quoted space path in desktop entry, got:\n{desktop_text}"
    );

    if command_in_path("desktop-file-validate") {
        let validate_out = Command::new("desktop-file-validate")
            .arg(&desktop_path)
            .output()
            .expect("failed to run desktop-file-validate");
        assert!(
            validate_out.status.success(),
            "desktop-file-validate failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
            String::from_utf8_lossy(&validate_out.stdout),
            String::from_utf8_lossy(&validate_out.stderr)
        );
    }

    let _ = sha_name;
}
