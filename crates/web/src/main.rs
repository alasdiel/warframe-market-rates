use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::bail;
use wfm_core::{
    DEFAULT_RPS, DEFAULT_USER_AGENT, Error as CoreError, MarketStore, ScanMode, ScanRequest,
    WfmClient, run_scan,
};
use wfm_web::{AppState, build_router, export_static_site};

const STARTER_PRIME_SETS: [&str; 5] = [
    "wisp_prime_set",
    "gauss_prime_set",
    "glaive_prime_set",
    "nikana_prime_set",
    "mesa_prime_set",
];

struct CliArgs {
    export_static: Option<PathBuf>,
    skip_fetch: bool,
    import_history: Option<PathBuf>,
    url_name: Option<String>,
}

fn parse_cli_args() -> anyhow::Result<CliArgs> {
    let mut export_static = None;
    let mut skip_fetch = std::env::var("WFM_SKIP_FETCH")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let mut import_history = None;
    let mut url_name = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--export-static" => {
                let Some(dir) = args.next() else {
                    bail!("--export-static requires an output directory argument");
                };
                export_static = Some(PathBuf::from(dir));
            }
            "--skip-fetch" => {
                skip_fetch = true;
            }
            "--import-history" => {
                let Some(path) = args.next() else {
                    bail!("--import-history requires a file path argument");
                };
                import_history = Some(PathBuf::from(path));
            }
            "--url-name" => {
                let Some(slug) = args.next() else {
                    bail!("--url-name requires an item slug argument");
                };
                url_name = Some(slug);
            }
            other => {
                bail!("unknown argument: {other}");
            }
        }
    }

    Ok(CliArgs {
        export_static,
        skip_fetch,
        import_history,
        url_name,
    })
}

fn load_example_watchlist(path: &Path) -> Vec<String> {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    contents
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = parse_cli_args()?;

    let db_path = std::env::var("WFM_DB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/market.db"));
    let web_dir = std::env::var("WFM_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("web"));
    let rps = std::env::var("WFM_RPS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(DEFAULT_RPS);
    let user_agent =
        std::env::var("WFM_USER_AGENT").unwrap_or_else(|_| DEFAULT_USER_AGENT.to_string());

    let client = Arc::new(WfmClient::new(rps, &user_agent)?);
    let store = Arc::new(MarketStore::open(&db_path)?);

    if let Some(history_path) = cli.import_history {
        let raw = std::fs::read_to_string(&history_path)?;
        let is_json = history_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            || raw.trim_start().starts_with('{')
            || raw.trim_start().starts_with('[');
        let report = if is_json {
            store.import_historical_stats_json(&raw, cli.url_name.as_deref())?
        } else {
            store.import_historical_stats_csv(&raw, cli.url_name.as_deref())?
        };
        println!(
            "Imported {} historical stats rows across {} item(s): {}",
            report.rows_imported,
            report.url_names.len(),
            report.url_names.join(", ")
        );
        if cli.export_static.is_none() {
            return Ok(());
        }
    }

    if let Some(out_dir) = cli.export_static {
        let mut last_report = None;
        if !cli.skip_fetch {
            match client.fetch_catalog().await {
                Ok(items) => {
                    let saved = store.save_catalog(&items)?;
                    println!("Catalog updated: {saved} items");
                }
                Err(err) => {
                    eprintln!("warning: catalog refresh failed: {err}");
                }
            }

            for slug in STARTER_PRIME_SETS {
                let _ = store.add_watchlist_item(slug, Some("prime_set"));
            }
            for slug in load_example_watchlist(Path::new("items.example.txt")) {
                let _ = store.add_watchlist_item(&slug, None);
            }
            if let Ok(prime_sets) = store.search_catalog_filtered("", Some("prime"), true, 10) {
                for item in prime_sets.into_iter().take(5) {
                    let _ = store.add_watchlist_item(&item.url_name, Some("prime_set"));
                }
            }

            let max_targets = std::env::var("WFM_EXPORT_MAX_TARGETS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 100);

            let scan_req = ScanRequest {
                mode: ScanMode::Watchlist,
                url_names: Vec::new(),
                tag: None,
                sets_only: false,
                query: None,
                limit: 20,
                max_targets,
                include_set_parts: true,
                include_stats: false,
                ttl_seconds: 300,
                force_refresh: false,
            };

            match run_scan(&client, &store, &scan_req).await {
                Ok(report) => {
                    println!(
                        "Scan done: {} fetched, {} cached, {} errors ({:.1}s)",
                        report.fetched_from_api,
                        report.served_from_cache,
                        report.errors.len(),
                        report.duration_ms as f64 / 1000.0
                    );
                    let aborted = report.aborted_rate_limited;
                    last_report = Some(report);

                    if !aborted {
                        let seed_slugs = store.watchlist_url_names().unwrap_or_default();
                        for slug in seed_slugs.into_iter().take(12) {
                            let has_90d = store
                                .available_ranks(&slug, "closed", "90days")
                                .map(|r| !r.is_empty())
                                .unwrap_or(false);
                            if has_90d {
                                continue;
                            }
                            match client.fetch_statistics(&slug).await {
                                Ok(payload) => {
                                    let _ = store.save_statistics(&slug, &payload);
                                }
                                Err(CoreError::Api {
                                    status: 429,
                                    message,
                                }) => {
                                    eprintln!(
                                        "warning: stats fetch halted on HTTP 429 for {slug}: {message}"
                                    );
                                    break;
                                }
                                Err(err) => {
                                    eprintln!("warning: stats fetch failed for {slug}: {err}");
                                }
                            }
                        }
                    }
                }
                Err(err) => {
                    eprintln!("warning: scan failed: {err}");
                }
            }
        }

        let meta = export_static_site(
            &store,
            rps,
            &user_agent,
            last_report,
            &web_dir,
            &out_dir,
        )?;
        println!(
            "Exported static site to {} ({} items, {} catalog items)",
            out_dir.display(),
            meta.scanned_items_count,
            meta.catalog_count
        );
        return Ok(());
    }

    let addr: SocketAddr = std::env::var("WFM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_string())
        .parse()?;

    let state = AppState::new(client, store);
    let app = build_router(state, &web_dir);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("wfm-web listening on http://{addr}");
    println!("Database: {}", db_path.display());
    println!("Rate limit: {rps} req/s");
    axum::serve(listener, app).await?;
    Ok(())
}
