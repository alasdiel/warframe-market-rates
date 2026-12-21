use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tower_http::services::{ServeDir, ServeFile};
use wfm_core::store::epoch_now;
use wfm_core::{
    ArbitrageQuery, ArbitrageTradesResponse, CatalogItem, MarketStore, OnlineScope, OrdersResponse,
    ScanReport, ScanRequest, SeriesQuery, SpreadQuery, SpreadTradesResponse, StatsResponse,
    WatchlistEntry, WatchlistItemStatus, WfmClient, compute_arbitrage_opportunities,
    compute_spread_opportunities, filter_orders, run_scan, summarize,
};

pub mod export;

pub use export::{
    StaticItemBundle, StaticScopeTrades, StaticSeriesEntry, StaticSiteMeta, StaticTradesBundle,
    export_static_site,
};

#[derive(Clone)]
pub struct AppState {
    pub client: Arc<WfmClient>,
    pub store: Arc<MarketStore>,
    scan_in_flight: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(client: Arc<WfmClient>, store: Arc<MarketStore>) -> Self {
        Self {
            client,
            store,
            scan_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct ScanGuard {
    flag: Arc<AtomicBool>,
}

impl ScanGuard {
    fn try_acquire(flag: &Arc<AtomicBool>) -> Option<Self> {
        if flag
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Some(Self {
                flag: Arc::clone(flag),
            })
        } else {
            None
        }
    }
}

impl Drop for ScanGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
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

#[derive(Serialize)]
struct HealthResponse<'a> {
    ok: bool,
    rps: f64,
    user_agent: &'a str,
    catalog_count: usize,
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    #[serde(default = "default_limit")]
    limit: usize,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    sets_only: bool,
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

#[derive(Deserialize)]
struct AddWatchlistItemRequest {
    url_name: String,
    #[serde(default)]
    category: Option<String>,
}

#[derive(Serialize)]
struct RemoveWatchlistItemResponse {
    removed: bool,
}

#[derive(Deserialize)]
struct OrdersParams {
    #[serde(default)]
    status: OnlineScope,
    #[serde(default)]
    refresh: bool,
}

pub fn build_router(state: AppState, web_dir: impl AsRef<Path>) -> Router {
    let web_dir = web_dir.as_ref();
    let static_service =
        ServeDir::new(web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));

    Router::new()
        .route("/api/health", get(health))
        .route("/api/items", get(search_items))
        .route("/api/items/refresh", post(refresh_catalog))
        .route("/api/watchlist", get(get_watchlist))
        .route(
            "/api/watchlist/items",
            get(list_watchlist_items).post(add_watchlist_item),
        )
        .route(
            "/api/watchlist/items/{url_name}",
            delete(remove_watchlist_item),
        )
        .route("/api/fetch/{url_name}", post(fetch_item_stats))
        .route("/api/stats/{url_name}", get(get_stats))
        .route("/api/scan", post(trigger_scan))
        .route("/api/trades/spreads", get(get_spread_trades))
        .route("/api/trades/arbitrage", get(get_arbitrage_trades))
        .route("/api/orders/{url_name}", get(get_orders))
        .with_state(state)
        .fallback_service(static_service)
}

async fn health(State(state): State<AppState>) -> Result<Json<serde_json::Value>, AppError> {
    let catalog_count = state.store.catalog_count()?;
    let payload = HealthResponse {
        ok: true,
        rps: state.client.rps(),
        user_agent: state.client.user_agent(),
        catalog_count,
    };
    Ok(Json(serde_json::to_value(payload).map_err(|e| {
        AppError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    })?))
}

async fn search_items(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<Vec<CatalogItem>>, AppError> {
    let limit = params.limit.clamp(1, 100);
    let items = state.store.search_catalog_filtered(
        &params.q,
        params.tag.as_deref(),
        params.sets_only,
        limit,
    )?;
    Ok(Json(items))
}

async fn refresh_catalog(State(state): State<AppState>) -> Result<Json<RefreshResponse>, AppError> {
    let items = state.client.fetch_catalog().await?;
    let saved = state.store.save_catalog(&items)?;
    Ok(Json(RefreshResponse { saved }))
}

async fn get_watchlist(
    State(state): State<AppState>,
) -> Result<Json<Vec<WatchlistEntry>>, AppError> {
    let list = state.store.list_watchlist()?;
    Ok(Json(list))
}

async fn list_watchlist_items(
    State(state): State<AppState>,
) -> Result<Json<Vec<WatchlistItemStatus>>, AppError> {
    let items = state.store.list_watchlist_items()?;
    Ok(Json(items))
}

async fn add_watchlist_item(
    State(state): State<AppState>,
    Json(body): Json<AddWatchlistItemRequest>,
) -> Result<Json<WatchlistItemStatus>, AppError> {
    let url_name = body.url_name.trim();
    if url_name.is_empty() {
        return Err(AppError(
            StatusCode::BAD_REQUEST,
            "url_name must not be empty".to_string(),
        ));
    }
    let item = state
        .store
        .add_watchlist_item(url_name, body.category.as_deref())?;
    Ok(Json(item))
}

async fn remove_watchlist_item(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
) -> Result<Json<RemoveWatchlistItemResponse>, AppError> {
    let removed = state.store.remove_watchlist_item(&url_name)?;
    Ok(Json(RemoveWatchlistItemResponse { removed }))
}

async fn fetch_item_stats(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
) -> Result<Json<RefreshResponse>, AppError> {
    let payload = state.client.fetch_statistics(&url_name).await?;
    let saved = state.store.save_statistics(&url_name, &payload)?;
    Ok(Json(RefreshResponse { saved }))
}

async fn get_stats(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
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

async fn trigger_scan(
    State(state): State<AppState>,
    Json(req): Json<ScanRequest>,
) -> Result<Json<ScanReport>, AppError> {
    let Some(_guard) = ScanGuard::try_acquire(&state.scan_in_flight) else {
        return Err(AppError(
            StatusCode::CONFLICT,
            "A scan is already in progress".to_string(),
        ));
    };

    let report = run_scan(&state.client, &state.store, &req).await?;
    Ok(Json(report))
}

async fn get_spread_trades(
    State(state): State<AppState>,
    Query(mut query): Query<SpreadQuery>,
) -> Result<Json<SpreadTradesResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    let status = query.status;
    let opportunities = compute_spread_opportunities(&state.store, &query)?;
    let total = opportunities.len();
    Ok(Json(SpreadTradesResponse {
        opportunities,
        total,
        status,
    }))
}

async fn get_arbitrage_trades(
    State(state): State<AppState>,
    Query(mut query): Query<ArbitrageQuery>,
) -> Result<Json<ArbitrageTradesResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    let status = query.status;
    let opportunities = compute_arbitrage_opportunities(&state.store, &query)?;
    let total = opportunities.len();
    Ok(Json(ArbitrageTradesResponse {
        opportunities,
        total,
        status,
    }))
}

async fn get_orders(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
    Query(params): Query<OrdersParams>,
) -> Result<Json<OrdersResponse>, AppError> {
    if params.refresh {
        let fresh = state.client.fetch_orders(&url_name).await?;
        let now = epoch_now();
        state.store.save_orders(&url_name, &fresh, now)?;
    }

    let (fetched_at, raw_orders) = state.store.load_orders(&url_name)?;
    let orders = filter_orders(&raw_orders, params.status);
    Ok(Json(OrdersResponse {
        url_name,
        fetched_at,
        orders,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_guard_enforces_single_flight_and_releases_on_drop() {
        let flag = Arc::new(AtomicBool::new(false));
        let g1 = ScanGuard::try_acquire(&flag);
        assert!(g1.is_some());
        assert!(ScanGuard::try_acquire(&flag).is_none());
        drop(g1);
        let g2 = ScanGuard::try_acquire(&flag);
        assert!(g2.is_some());
    }
}
