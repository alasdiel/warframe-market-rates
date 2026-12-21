use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tower_http::services::{ServeDir, ServeFile};
use wfm_core::{
    DEFAULT_RPS, DEFAULT_USER_AGENT, MarketStore, SeriesQuery, StatsResponse, WfmClient, summarize,
};

#[derive(Clone)]
struct AppState {
    client: Arc<WfmClient>,
    store: Arc<MarketStore>,
}

struct AppError(StatusCode, String);

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<wfm_core::Error> for AppError {
    fn from(err: wfm_core::Error) -> Self {
        match &err {
            wfm_core::Error::Api { status, .. } => {
                let code = StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_GATEWAY);
                Self(code, err.to_string())
            }
            _ => Self(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        }
    }
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    #[serde(default = "default_limit")]
    limit: usize,
}

fn default_limit() -> usize {
    25
}

#[derive(Deserialize)]
struct StatsParams {
    #[serde(default = "default_source")]
    source: String,
    #[serde(default = "default_window")]
    window: String,
    #[serde(default = "default_order_type")]
    order_type: String,
    #[serde(default = "default_mod_rank")]
    mod_rank: i64,
    #[serde(default)]
    refresh: bool,
}

fn default_source() -> String {
    "closed".to_string()
}
fn default_window() -> String {
    "90days".to_string()
}
fn default_order_type() -> String {
    "closed".to_string()
}
fn default_mod_rank() -> i64 {
    -1
}

#[derive(Serialize)]
struct RefreshResponse {
    saved: usize,
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true }))
}

async fn search_items(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<Vec<wfm_core::CatalogItem>>, AppError> {
    let limit = params.limit.clamp(1, 100);
    let items = state.store.search_catalog(&params.q, limit)?;
    Ok(Json(items))
}

async fn refresh_catalog(State(state): State<AppState>) -> Result<Json<RefreshResponse>, AppError> {
    let items = state.client.fetch_catalog().await?;
    let saved = state.store.save_catalog(&items)?;
    Ok(Json(RefreshResponse { saved }))
}

async fn get_watchlist(
    State(state): State<AppState>,
) -> Result<Json<Vec<wfm_core::WatchlistEntry>>, AppError> {
    let list = state.store.list_watchlist()?;
    Ok(Json(list))
}

async fn fetch_item_stats(
    State(state): State<AppState>,
    Path(url_name): Path<String>,
) -> Result<Json<RefreshResponse>, AppError> {
    let payload = state.client.fetch_statistics(&url_name).await?;
    let saved = state.store.save_statistics(&url_name, &payload)?;
    Ok(Json(RefreshResponse { saved }))
}

async fn get_stats(
    State(state): State<AppState>,
    Path(url_name): Path<String>,
    Query(params): Query<StatsParams>,
) -> Result<Json<StatsResponse>, AppError> {
    let mut query = SeriesQuery {
        source: params.source,
        window: params.window,
        order_type: params.order_type,
        mod_rank: params.mod_rank,
    };

    if params.refresh {
        let payload = state.client.fetch_statistics(&url_name).await?;
        state.store.save_statistics(&url_name, &payload)?;
    }

    let mut available_ranks = state
        .store
        .available_ranks(&url_name, &query.source, &query.window)?;
    let mut points = state.store.load_series(&url_name, &query)?;

    // If nothing is cached locally yet, fetch once from warframe.market.
    if points.is_empty() && available_ranks.is_empty() && !params.refresh {
        let payload = state.client.fetch_statistics(&url_name).await?;
        state.store.save_statistics(&url_name, &payload)?;
        available_ranks = state
            .store
            .available_ranks(&url_name, &query.source, &query.window)?;
        points = state.store.load_series(&url_name, &query)?;
    }

    // If requested rank has no data (e.g. a mod defaulting to -1), snap to the highest available rank.
    if points.is_empty()
        && let Some(&rank) = available_ranks.last()
    {
        query.mod_rank = rank;
        points = state.store.load_series(&url_name, &query)?;
    }

    let summary = summarize(&url_name, &query, &points);
    Ok(Json(StatsResponse {
        url_name,
        summary,
        points,
        available_ranks,
    }))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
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
    let addr: SocketAddr = std::env::var("WFM_BIND")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_string())
        .parse()?;

    let state = AppState {
        client: Arc::new(WfmClient::new(rps, &user_agent)?),
        store: Arc::new(MarketStore::open(&db_path)?),
    };

    let static_service =
        ServeDir::new(&web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));

    let app = Router::new()
        .route("/api/health", get(health))
        .route("/api/items", get(search_items))
        .route("/api/items/refresh", post(refresh_catalog))
        .route("/api/watchlist", get(get_watchlist))
        .route("/api/fetch/{url_name}", post(fetch_item_stats))
        .route("/api/stats/{url_name}", get(get_stats))
        .with_state(state)
        .fallback_service(static_service);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("wfm-web listening on http://{addr}");
    println!("Database: {}", db_path.display());
    println!("Rate limit: {rps} req/s");
    axum::serve(listener, app).await?;
    Ok(())
}
