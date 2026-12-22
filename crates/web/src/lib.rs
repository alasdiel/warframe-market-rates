use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use wfm_core::store::epoch_now;
use wfm_core::{
    AnalyticsQuery, ArbitrageQuery, ArbitrageSort, ArbitrageTradesResponse, CATALYST_FEED_TTL_SECS,
    CatalogItem, CatalystOccurrence, CatalystRefreshReport, CatalystsResponse, CooldownConfig,
    CooldownError, CreateCatalystRequest, CreateTradeLogRequest, DEFAULT_WS_URL,
    DucatAnalyticsResponse, DropRefreshReport, EndoAnalyticsResponse, ExternalFeedUrls, FarmResponse,
    HistoricalImportReport, LiveStreamManager, MarketStore, ModRarity, OnlineScope, OrdersResponse,
    OwnedItemEntry, PortfolioTradesResponse, RankUpgradeQuery, RankUpgradesResponse,
    RecurrenceStatus, RelicAnalyticsResponse, RelicEvResponse, RequestCooldown, ScanPreset,
    ScanReport, ScanRequest, SeriesQuery, SpreadQuery, SpreadSort, SpreadTradesResponse,
    StatsResponse, StreamEvent, StreamStatus, TradeLogEntry, WatchlistEntry,
    WatchlistImportPayload, WatchlistImportReport, WatchlistItemStatus, WfmClient, WsConfig,
    arbitrage_to_csv, compute_arbitrage_opportunities, compute_ayatan_endo,
    compute_ducat_efficiency, compute_farm_opportunities, compute_rank_upgrade_opportunities,
    compute_relic_ev, compute_relic_refinement_spreads, compute_spread_opportunities,
    filter_orders, refresh_catalyst_feeds, refresh_drop_tables, run_scan, spreads_to_csv, summarize,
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
    pub cooldown: Arc<RequestCooldown>,
    pub cooldown_config: CooldownConfig,
    pub stream_manager: Arc<LiveStreamManager>,
    pub external_feeds: ExternalFeedUrls,
}

fn default_ws_config(user_agent: &str) -> WsConfig {
    let ws_url = std::env::var("WFM_WS_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_WS_URL.to_string());
    WsConfig {
        ws_url,
        user_agent: user_agent.to_string(),
        ..WsConfig::default()
    }
}

impl AppState {
    pub fn new(client: Arc<WfmClient>, store: Arc<MarketStore>) -> Self {
        Self::with_cooldown(client, store, CooldownConfig::from_env())
    }

    pub fn with_cooldown(
        client: Arc<WfmClient>,
        store: Arc<MarketStore>,
        cooldown_config: CooldownConfig,
    ) -> Self {
        let ws_config = default_ws_config(client.user_agent());
        let stream_manager = Arc::new(LiveStreamManager::new(Arc::clone(&store), ws_config));
        Self {
            client,
            store,
            scan_in_flight: Arc::new(AtomicBool::new(false)),
            cooldown: Arc::new(RequestCooldown::new()),
            cooldown_config,
            stream_manager,
            external_feeds: ExternalFeedUrls::default(),
        }
    }

    pub fn with_ws_config(mut self, ws_config: WsConfig) -> Self {
        self.stream_manager = Arc::new(LiveStreamManager::new(Arc::clone(&self.store), ws_config));
        self
    }

    pub fn with_external_feeds(mut self, external_feeds: ExternalFeedUrls) -> Self {
        self.external_feeds = external_feeds;
        self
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

enum AppError {
    Status(StatusCode, String),
    Cooldown(CooldownError),
}

impl AppError {
    fn bad_request(msg: impl Into<String>) -> Self {
        Self::Status(StatusCode::BAD_REQUEST, msg.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Status(status, msg) => {
                (status, Json(serde_json::json!({ "error": msg }))).into_response()
            }
            AppError::Cooldown(err) => {
                let mut resp = (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(serde_json::json!({
                        "error": err.message,
                        "code": "local_rate_limited",
                        "retry_after_seconds": err.retry_after_seconds,
                        "action": err.action,
                    })),
                )
                    .into_response();
                if let Ok(val) = HeaderValue::from_str(&err.retry_after_seconds.to_string()) {
                    resp.headers_mut().insert(header::RETRY_AFTER, val);
                }
                resp
            }
        }
    }
}

impl From<wfm_core::Error> for AppError {
    fn from(err: wfm_core::Error) -> Self {
        match &err {
            wfm_core::Error::Api { status, .. } => {
                let code = StatusCode::from_u16(*status).unwrap_or(StatusCode::BAD_GATEWAY);
                Self::Status(code, err.to_string())
            }
            wfm_core::Error::InvalidInput(_) => Self::Status(StatusCode::BAD_REQUEST, err.to_string()),
            _ => Self::Status(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        }
    }
}

fn acquire_cooldown(
    state: &AppState,
    key: &str,
    action: &str,
    secs: u64,
) -> std::result::Result<(), AppError> {
    state
        .cooldown
        .try_acquire(key, Duration::from_secs(secs))
        .map_err(|rem| AppError::Cooldown(CooldownError::new(action, rem)))
}

fn penalize_if_upstream_429<T>(
    state: &AppState,
    key: &str,
    bucket_secs: u64,
    res: wfm_core::Result<T>,
) -> std::result::Result<T, AppError> {
    match res {
        Ok(val) => Ok(val),
        Err(err) => {
            if matches!(err, wfm_core::Error::Api { status: 429, .. }) {
                state
                    .cooldown
                    .penalize(key, Duration::from_secs(bucket_secs.max(30)));
            }
            Err(AppError::from(err))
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

fn default_min_profit() -> i64 {
    1
}

fn default_min_orders() -> usize {
    1
}

fn default_trade_limit() -> usize {
    50
}

fn default_one_u32() -> u32 {
    1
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

#[derive(Serialize)]
struct DeletedResponse {
    deleted: bool,
}

#[derive(Deserialize)]
struct OrdersParams {
    #[serde(default)]
    status: OnlineScope,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
struct RankUpgradeParams {
    #[serde(default)]
    status: OnlineScope,
    #[serde(default = "default_min_profit")]
    min_profit: i64,
    #[serde(default)]
    endo_plat_per_1k: f64,
    #[serde(default)]
    rarity: Option<String>,
    #[serde(default, alias = "q")]
    query: Option<String>,
    #[serde(default)]
    watchlist_only: bool,
    #[serde(default = "default_trade_limit")]
    limit: usize,
}

#[derive(Deserialize)]
struct CreatePresetRequest {
    name: String,
    request: ScanRequest,
}

#[derive(Deserialize)]
struct ExportTradesQuery {
    #[serde(default = "default_export_kind")]
    kind: String,
    #[serde(default = "default_export_format")]
    format: String,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    status: OnlineScope,
    #[serde(default = "default_min_profit")]
    min_profit: i64,
    #[serde(default)]
    min_roi: f64,
    #[serde(default = "default_min_orders")]
    min_orders: usize,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default, alias = "q")]
    query: Option<String>,
    #[serde(default)]
    watchlist_only: bool,
    #[serde(default = "default_trade_limit")]
    limit: usize,
    #[serde(default)]
    include_incomplete: bool,
    #[serde(default = "default_one_u32")]
    qty: u32,
}

fn default_export_kind() -> String {
    "spreads".to_string()
}

fn default_export_format() -> String {
    "csv".to_string()
}

#[derive(Deserialize, Default)]
struct StreamStartRequest {
    #[serde(default)]
    url_names: Vec<String>,
}

#[derive(Clone, Serialize)]
struct StreamStatusResponse {
    #[serde(flatten)]
    status: StreamStatus,
    active_subscriptions: usize,
}

impl From<StreamStatus> for StreamStatusResponse {
    fn from(status: StreamStatus) -> Self {
        let active_subscriptions = status.subscribed_items.len();
        Self {
            status,
            active_subscriptions,
        }
    }
}

#[derive(Deserialize, Default)]
struct CatalystRefreshParams {
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct CatalystRefreshBody {
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct OverdueParams {
    #[serde(default = "default_min_maturity")]
    min_maturity: f64,
}

fn default_min_maturity() -> f64 {
    0.8
}

#[derive(Deserialize, Default)]
struct ImportHistoryParams {
    #[serde(default)]
    format: Option<String>,
}

fn is_valid_cors_port(port_str: &str) -> bool {
    !port_str.is_empty()
        && port_str.bytes().all(|b| b.is_ascii_digit())
        && port_str.parse::<u16>().is_ok_and(|p| p > 0)
}

pub fn is_allowed_cors_origin(origin: &HeaderValue) -> bool {
    let Ok(raw) = origin.to_str() else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
    ) {
        return true;
    }

    if let Some(rest) = lower.strip_prefix("http://") {
        for host in ["127.0.0.1", "localhost"] {
            if rest == host {
                return true;
            }
            if let Some(port_part) = rest
                .strip_prefix(host)
                .and_then(|after_host| after_host.strip_prefix(':'))
            {
                return is_valid_cors_port(port_part);
            }
        }
    }

    false
}

pub fn build_api_router(state: AppState) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin, _req| {
            is_allowed_cors_origin(origin)
        }))
        .allow_methods(Any)
        .allow_headers(Any);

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
        .route("/api/watchlist/export", get(export_watchlist))
        .route("/api/watchlist/import", post(import_watchlist))
        .route("/api/fetch/{url_name}", post(fetch_item_stats))
        .route("/api/stats/{url_name}", get(get_stats))
        .route("/api/stats/{url_name}/import", post(import_item_stats))
        .route("/api/scan", post(trigger_scan))
        .route("/api/trades/spreads", get(get_spread_trades))
        .route("/api/trades/arbitrage", get(get_arbitrage_trades))
        .route("/api/trades/rank-upgrades", get(get_rank_upgrade_trades))
        .route("/api/export/trades", get(export_trades))
        .route("/api/presets", get(list_presets).post(create_preset))
        .route("/api/presets/{id}", delete(delete_preset))
        .route(
            "/api/portfolio/trades",
            get(list_portfolio_trades).post(create_portfolio_trade),
        )
        .route("/api/portfolio/trades/{id}", delete(delete_portfolio_trade))
        .route("/api/analytics/ducats", get(get_ducat_analytics))
        .route("/api/analytics/endo", get(get_endo_analytics))
        .route("/api/analytics/relics", get(get_relic_analytics))
        .route("/api/stream/status", get(get_stream_status))
        .route("/api/stream/start", post(start_stream))
        .route("/api/stream/stop", post(stop_stream))
        .route("/api/stream/events", get(stream_events))
        .route("/api/catalysts", get(list_catalysts).post(create_catalyst))
        .route("/api/catalysts/refresh", post(refresh_catalysts))
        .route("/api/catalysts/overdue", get(list_overdue_catalysts))
        .route("/api/catalysts/{id}", delete(delete_catalyst))
        .route("/api/orders/{url_name}", get(get_orders))
        .route("/api/farm", get(get_farm))
        .route("/api/farm/relics", get(get_farm_relics))
        .route("/api/farm/refresh-drops", post(post_refresh_drops))
        .route("/api/owned", get(list_owned))
        .route("/api/owned/{url_name}", put(set_owned))
        .with_state(state)
        .layer(cors)
}

pub fn build_router(state: AppState, web_dir: impl AsRef<Path>) -> Router {
    let web_dir = web_dir.as_ref();
    let static_service =
        ServeDir::new(web_dir).not_found_service(ServeFile::new(web_dir.join("index.html")));

    Router::new()
        .merge(build_api_router(state))
        .fallback_service(static_service)
}

pub async fn start_embedded_server(
    state: AppState,
) -> anyhow::Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let local_addr = listener.local_addr()?;
    let router = build_api_router(state);
    let handle = tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, router).await {
            eprintln!("embedded wfm-web server error: {err}");
        }
    });
    Ok((local_addr, handle))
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
        AppError::Status(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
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
    acquire_cooldown(
        &state,
        "catalog_refresh",
        "catalog_refresh",
        state.cooldown_config.catalog_refresh_secs,
    )?;
    let items = penalize_if_upstream_429(
        &state,
        "catalog_refresh",
        state.cooldown_config.catalog_refresh_secs,
        state.client.fetch_catalog().await,
    )?;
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
        return Err(AppError::bad_request("url_name must not be empty"));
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

async fn export_watchlist(State(state): State<AppState>) -> Result<Response, AppError> {
    let bundle = state.store.export_watchlist()?;
    let json = serde_json::to_vec_pretty(&bundle)
        .map_err(|e| AppError::Status(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut resp = (StatusCode::OK, json).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"wfm-watchlist.json\""),
    );
    Ok(resp)
}

async fn import_watchlist(
    State(state): State<AppState>,
    Json(payload): Json<WatchlistImportPayload>,
) -> Result<Json<WatchlistImportReport>, AppError> {
    let report = state.store.import_watchlist(&payload)?;
    Ok(Json(report))
}

async fn fetch_item_stats(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
) -> Result<Json<RefreshResponse>, AppError> {
    let key = format!("stats:{url_name}");
    acquire_cooldown(&state, &key, &key, state.cooldown_config.item_stats_secs)?;
    let payload = penalize_if_upstream_429(
        &state,
        &key,
        state.cooldown_config.item_stats_secs,
        state.client.fetch_statistics(&url_name).await,
    )?;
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

    // WFM v1 statistics only provides 48hours & 90days; 365days & all are strictly local rollups.
    let is_rollup_window = query.window == "365days" || query.window == "all";
    let key = format!("stats:{url_name}");

    if !is_rollup_window && params.refresh {
        acquire_cooldown(&state, &key, &key, state.cooldown_config.item_stats_secs)?;
        let payload = penalize_if_upstream_429(
            &state,
            &key,
            state.cooldown_config.item_stats_secs,
            state.client.fetch_statistics(&url_name).await,
        )?;
        state.store.save_statistics(&url_name, &payload)?;
    }

    let mut available_ranks = state
        .store
        .available_ranks(&url_name, &query.source, &query.window)?;
    let mut points = state.store.load_series(&url_name, &query)?;

    // If nothing is cached locally yet for a live WFM window, fetch once from warframe.market.
    if !is_rollup_window && points.is_empty() && available_ranks.is_empty() && !params.refresh {
        acquire_cooldown(&state, &key, &key, state.cooldown_config.item_stats_secs)?;
        let payload = penalize_if_upstream_429(
            &state,
            &key,
            state.cooldown_config.item_stats_secs,
            state.client.fetch_statistics(&url_name).await,
        )?;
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

async fn import_item_stats(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
    headers: HeaderMap,
    Query(params): Query<ImportHistoryParams>,
    body: Bytes,
) -> Result<Json<HistoricalImportReport>, AppError> {
    let slug = url_name.trim().to_string();
    if slug.is_empty() {
        return Err(AppError::bad_request("url_name must not be empty"));
    }
    let text = std::str::from_utf8(&body)
        .map_err(|_| AppError::bad_request("request body must be valid UTF-8"))?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(AppError::bad_request("import payload must not be empty"));
    }

    let explicit_format = params
        .format
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let report = match explicit_format.as_deref() {
        Some("csv") => state
            .store
            .import_historical_stats_csv(trimmed, Some(&slug))
            .map_err(map_import_err)?,
        Some("json") => import_json_or_wrapped_csv(&state.store, trimmed, &slug)?,
        Some(other) => {
            return Err(AppError::bad_request(format!(
                "unsupported import format '{other}', expected 'csv' or 'json'"
            )));
        }
        None => {
            if content_type.contains("text/csv") {
                state
                    .store
                    .import_historical_stats_csv(trimmed, Some(&slug))
                    .map_err(map_import_err)?
            } else if content_type.contains("application/json")
                || trimmed.starts_with('{')
                || trimmed.starts_with('[')
            {
                import_json_or_wrapped_csv(&state.store, trimmed, &slug)?
            } else {
                state
                    .store
                    .import_historical_stats_csv(trimmed, Some(&slug))
                    .map_err(map_import_err)?
            }
        }
    };

    Ok(Json(report))
}

fn map_import_err(err: wfm_core::Error) -> AppError {
    match err {
        wfm_core::Error::Json(_) | wfm_core::Error::InvalidInput(_) => {
            AppError::bad_request(err.to_string())
        }
        other => AppError::from(other),
    }
}

fn import_json_or_wrapped_csv(
    store: &MarketStore,
    raw: &str,
    slug: &str,
) -> Result<HistoricalImportReport, AppError> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| AppError::bad_request(format!("invalid JSON: {e}")))?;

    if let Some(obj) = val.as_object() {
        if let Some(csv_text) = obj.get("csv").and_then(|v| v.as_str()) {
            return store
                .import_historical_stats_csv(csv_text, Some(slug))
                .map_err(map_import_err);
        }
        if let Some(fmt) = obj.get("format").and_then(|v| v.as_str()) {
            let fmt_lower = fmt.trim().to_ascii_lowercase();
            if fmt_lower == "csv" {
                let data_str = obj
                    .get("data")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| AppError::bad_request("missing string 'data' for csv format"))?;
                return store
                    .import_historical_stats_csv(data_str, Some(slug))
                    .map_err(map_import_err);
            } else if fmt_lower == "json" {
                if let Some(data_val) = obj.get("data") {
                    let inner = if let Some(s) = data_val.as_str() {
                        s.to_string()
                    } else {
                        serde_json::to_string(data_val)
                            .map_err(|e| AppError::bad_request(e.to_string()))?
                    };
                    return store
                        .import_historical_stats_json(&inner, Some(slug))
                        .map_err(map_import_err);
                }
            } else {
                return Err(AppError::bad_request(format!(
                    "unsupported format '{fmt}', expected 'csv' or 'json'"
                )));
            }
        }
    }

    store
        .import_historical_stats_json(raw, Some(slug))
        .map_err(map_import_err)
}

async fn trigger_scan(
    State(state): State<AppState>,
    Json(req): Json<ScanRequest>,
) -> Result<Json<ScanReport>, AppError> {
    let Some(_guard) = ScanGuard::try_acquire(&state.scan_in_flight) else {
        return Err(AppError::Status(
            StatusCode::CONFLICT,
            "A scan is already in progress".to_string(),
        ));
    };

    state
        .cooldown
        .check_remaining("scan", Duration::from_secs(state.cooldown_config.scan_secs))
        .map_err(|rem| AppError::Cooldown(CooldownError::new("scan", rem)))?;

    let report = run_scan(&state.client, &state.store, &req).await?;

    if report.fetched_from_api > 0
        || report.sets_resolved > 0
        || report.aborted_rate_limited
        || !report.errors.is_empty()
        || req.force_refresh
    {
        state.cooldown.record("scan");
    }
    if report.aborted_rate_limited {
        state.cooldown.penalize(
            "scan",
            Duration::from_secs(state.cooldown_config.scan_secs.max(30)),
        );
    }

    Ok(Json(report))
}

async fn get_spread_trades(
    State(state): State<AppState>,
    Query(mut query): Query<SpreadQuery>,
) -> Result<Json<SpreadTradesResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    query.qty = query.qty.clamp(1, 50);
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

fn parse_mod_rarity(raw: &str) -> std::result::Result<ModRarity, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "common" => Ok(ModRarity::Common),
        "uncommon" => Ok(ModRarity::Uncommon),
        "rare" => Ok(ModRarity::Rare),
        "legendary" => Ok(ModRarity::Legendary),
        other => Err(AppError::bad_request(format!(
            "invalid rarity '{other}', expected one of: common, uncommon, rare, legendary"
        ))),
    }
}

async fn get_rank_upgrade_trades(
    State(state): State<AppState>,
    Query(params): Query<RankUpgradeParams>,
) -> Result<Json<RankUpgradesResponse>, AppError> {
    let rarity = match params
        .rarity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(parse_mod_rarity(raw)?),
        None => None,
    };

    let query = RankUpgradeQuery {
        status: params.status,
        min_profit: params.min_profit,
        endo_plat_per_1k: params.endo_plat_per_1k,
        rarity,
        query: params.query,
        watchlist_only: params.watchlist_only,
        limit: params.limit.clamp(1, 500),
    };
    let status = query.status;
    let opportunities = compute_rank_upgrade_opportunities(&state.store, &query)?;
    let total = opportunities.len();
    Ok(Json(RankUpgradesResponse {
        opportunities,
        total,
        status,
    }))
}

async fn export_trades(
    State(state): State<AppState>,
    Query(params): Query<ExportTradesQuery>,
) -> Result<Response, AppError> {
    let kind = params.kind.trim().to_ascii_lowercase();
    if kind != "spreads" && kind != "arbitrage" {
        return Err(AppError::bad_request(format!(
            "invalid export kind '{}', expected 'spreads' or 'arbitrage'",
            params.kind
        )));
    }

    let format = params.format.trim().to_ascii_lowercase();
    if format != "csv" && format != "json" {
        return Err(AppError::bad_request(format!(
            "invalid export format '{}', expected 'csv' or 'json'",
            params.format
        )));
    }

    let sort_raw = params
        .sort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);

    let limit = params.limit.clamp(1, 500);

    let (body, content_type) = if kind == "spreads" {
        let sort = match sort_raw.as_deref() {
            None | Some("profit") => SpreadSort::Profit,
            Some("roi") => SpreadSort::Roi,
            Some("liquidity") => SpreadSort::Liquidity,
            Some("volume") => SpreadSort::Volume,
            Some(other) => {
                return Err(AppError::bad_request(format!(
                    "invalid spreads sort '{other}', expected profit, roi, liquidity, or volume"
                )));
            }
        };
        let query = SpreadQuery {
            status: params.status,
            min_profit: params.min_profit,
            min_roi: params.min_roi,
            min_orders: params.min_orders,
            tag: params.tag,
            query: params.query,
            watchlist_only: params.watchlist_only,
            sort,
            limit,
            qty: params.qty.clamp(1, 50),
        };
        let opportunities = compute_spread_opportunities(&state.store, &query)?;
        if format == "csv" {
            (
                spreads_to_csv(&opportunities).into_bytes(),
                "text/csv; charset=utf-8",
            )
        } else {
            let bytes = serde_json::to_vec_pretty(&opportunities)
                .map_err(|e| AppError::Status(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (bytes, "application/json")
        }
    } else {
        let sort = match sort_raw.as_deref() {
            None | Some("profit") => ArbitrageSort::Profit,
            Some("roi") => ArbitrageSort::Roi,
            Some("instant_profit") => ArbitrageSort::InstantProfit,
            Some(other) => {
                return Err(AppError::bad_request(format!(
                    "invalid arbitrage sort '{other}', expected profit, roi, or instant_profit"
                )));
            }
        };
        let query = ArbitrageQuery {
            status: params.status,
            min_profit: params.min_profit,
            min_roi: params.min_roi,
            include_incomplete: params.include_incomplete,
            watchlist_only: params.watchlist_only,
            query: params.query,
            sort,
            limit,
        };
        let opportunities = compute_arbitrage_opportunities(&state.store, &query)?;
        if format == "csv" {
            (
                arbitrage_to_csv(&opportunities).into_bytes(),
                "text/csv; charset=utf-8",
            )
        } else {
            let bytes = serde_json::to_vec_pretty(&opportunities)
                .map_err(|e| AppError::Status(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            (bytes, "application/json")
        }
    };

    let filename = format!("attachment; filename=\"wfm-{kind}.{format}\"");
    let mut resp = (StatusCode::OK, body).into_response();
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&filename) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    Ok(resp)
}

async fn list_presets(State(state): State<AppState>) -> Result<Json<Vec<ScanPreset>>, AppError> {
    let presets = state.store.list_scan_presets()?;
    Ok(Json(presets))
}

async fn create_preset(
    State(state): State<AppState>,
    Json(body): Json<CreatePresetRequest>,
) -> Result<Json<ScanPreset>, AppError> {
    let preset = state.store.save_scan_preset(&body.name, &body.request)?;
    Ok(Json(preset))
}

async fn delete_preset(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<DeletedResponse>, AppError> {
    let deleted = state.store.delete_scan_preset(id)?;
    Ok(Json(DeletedResponse { deleted }))
}

async fn list_portfolio_trades(
    State(state): State<AppState>,
) -> Result<Json<PortfolioTradesResponse>, AppError> {
    let resp = state.store.list_trade_log()?;
    Ok(Json(resp))
}

async fn create_portfolio_trade(
    State(state): State<AppState>,
    Json(body): Json<CreateTradeLogRequest>,
) -> Result<Json<TradeLogEntry>, AppError> {
    let entry = state.store.add_trade_log(&body)?;
    Ok(Json(entry))
}

async fn delete_portfolio_trade(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<DeletedResponse>, AppError> {
    let deleted = state.store.delete_trade_log(id)?;
    Ok(Json(DeletedResponse { deleted }))
}

async fn get_ducat_analytics(
    State(state): State<AppState>,
    Query(mut query): Query<AnalyticsQuery>,
) -> Result<Json<DucatAnalyticsResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    let status = query.status;
    let entries = compute_ducat_efficiency(&state.store, &query)?;
    let total = entries.len();
    Ok(Json(DucatAnalyticsResponse {
        entries,
        total,
        status,
    }))
}

async fn get_endo_analytics(
    State(state): State<AppState>,
    Query(mut query): Query<AnalyticsQuery>,
) -> Result<Json<EndoAnalyticsResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    let status = query.status;
    let entries = compute_ayatan_endo(&state.store, &query)?;
    let total = entries.len();
    Ok(Json(EndoAnalyticsResponse {
        entries,
        total,
        status,
    }))
}

async fn get_relic_analytics(
    State(state): State<AppState>,
    Query(mut query): Query<AnalyticsQuery>,
) -> Result<Json<RelicAnalyticsResponse>, AppError> {
    query.limit = query.limit.clamp(1, 500);
    let status = query.status;
    let entries = compute_relic_refinement_spreads(&state.store, &query)?;
    let total = entries.len();
    Ok(Json(RelicAnalyticsResponse {
        entries,
        total,
        status,
    }))
}

async fn get_stream_status(
    State(state): State<AppState>,
) -> Result<Json<StreamStatusResponse>, AppError> {
    let status = state.stream_manager.status();
    Ok(Json(StreamStatusResponse::from(status)))
}

async fn start_stream(
    State(state): State<AppState>,
    body: Bytes,
) -> Result<Json<StreamStatusResponse>, AppError> {
    let parsed: StreamStartRequest = if body.iter().all(|b| b.is_ascii_whitespace()) {
        StreamStartRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| AppError::bad_request(format!("invalid JSON body: {e}")))?
    };

    let targets = if parsed.url_names.is_empty() {
        state.store.watchlist_url_names()?
    } else {
        parsed.url_names
    };

    acquire_cooldown(
        &state,
        "stream_start",
        "stream_start",
        state.cooldown_config.stream_control_secs,
    )?;

    let status = state
        .stream_manager
        .start(targets)
        .await
        .map_err(AppError::from)?;
    Ok(Json(StreamStatusResponse::from(status)))
}

async fn stop_stream(
    State(state): State<AppState>,
) -> Result<Json<StreamStatusResponse>, AppError> {
    let status = state.stream_manager.stop().await;
    Ok(Json(StreamStatusResponse::from(status)))
}

fn format_sse_event(ev: StreamEvent) -> Event {
    match ev {
        StreamEvent::Status { status } => {
            let payload = serde_json::json!({
                "kind": "status",
                "status": StreamStatusResponse::from(status),
            });
            Event::default().event("status").data(payload.to_string())
        }
        delta @ StreamEvent::OrderDelta { .. } => {
            let data = serde_json::to_string(&delta).unwrap_or_else(|_| "{}".to_string());
            Event::default().event("order_delta").data(data)
        }
    }
}

async fn stream_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = std::result::Result<Event, Infallible>>> {
    let initial = state.stream_manager.status();
    let rx = state.stream_manager.subscribe_events();

    let s = stream::unfold(
        (Some(initial), rx),
        |(mut pending_initial, mut rx)| async move {
            if let Some(st) = pending_initial.take() {
                let ev = format_sse_event(StreamEvent::Status { status: st });
                return Some((Ok(ev), (None, rx)));
            }
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        return Some((Ok(format_sse_event(ev)), (None, rx)));
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );

    Sse::new(s).keep_alive(KeepAlive::default())
}

async fn list_catalysts(
    State(state): State<AppState>,
) -> Result<Json<CatalystsResponse>, AppError> {
    let occurrences = state.store.list_catalyst_occurrences()?;
    let statuses = state.store.load_catalyst_statuses(epoch_now())?;
    Ok(Json(CatalystsResponse {
        occurrences,
        statuses,
    }))
}

async fn create_catalyst(
    State(state): State<AppState>,
    Json(body): Json<CreateCatalystRequest>,
) -> Result<Json<CatalystOccurrence>, AppError> {
    let occ = state.store.add_catalyst_occurrence(&body)?;
    Ok(Json(occ))
}

async fn delete_catalyst(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<DeletedResponse>, AppError> {
    let deleted = state.store.delete_catalyst_occurrence(id)?;
    Ok(Json(DeletedResponse { deleted }))
}

async fn refresh_catalysts(
    State(state): State<AppState>,
    Query(params): Query<CatalystRefreshParams>,
    body: Bytes,
) -> Result<Json<CatalystRefreshReport>, AppError> {
    let body_force = if body.iter().all(|b| b.is_ascii_whitespace()) {
        false
    } else {
        let parsed: CatalystRefreshBody = serde_json::from_slice(&body)
            .map_err(|e| AppError::bad_request(format!("invalid JSON body: {e}")))?;
        parsed.force
    };
    let force = params.force || body_force;

    let now = epoch_now();
    let ws_fresh = !force
        && state
            .store
            .get_external_feed_cache("worldstate")?
            .is_some_and(|(ts, _)| now.saturating_sub(ts) < CATALYST_FEED_TTL_SECS as i64);
    let steam_fresh = !force
        && state
            .store
            .get_external_feed_cache("steam_news")?
            .is_some_and(|(ts, _)| now.saturating_sub(ts) < CATALYST_FEED_TTL_SECS as i64);

    if force || !ws_fresh || !steam_fresh {
        acquire_cooldown(
            &state,
            "catalysts_refresh",
            "catalysts_refresh",
            state.cooldown_config.catalysts_refresh_secs,
        )?;
    }

    let report = refresh_catalyst_feeds(&state.store, &state.external_feeds, force).await?;
    Ok(Json(report))
}

async fn list_overdue_catalysts(
    State(state): State<AppState>,
    Query(params): Query<OverdueParams>,
) -> Result<Json<Vec<RecurrenceStatus>>, AppError> {
    let threshold = if params.min_maturity.is_finite() {
        params.min_maturity
    } else {
        0.8
    };
    let statuses = state.store.load_catalyst_statuses(epoch_now())?;
    let filtered = statuses
        .into_iter()
        .filter(|s| s.cycle_maturity.is_some_and(|m| m >= threshold))
        .collect();
    Ok(Json(filtered))
}

async fn get_orders(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
    Query(params): Query<OrdersParams>,
) -> Result<Json<OrdersResponse>, AppError> {
    if params.refresh {
        let key = format!("orders:{url_name}");
        acquire_cooldown(&state, &key, &key, state.cooldown_config.item_orders_secs)?;
        let fresh = penalize_if_upstream_429(
            &state,
            &key,
            state.cooldown_config.item_orders_secs,
            state.client.fetch_orders(&url_name).await,
        )?;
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

#[derive(Debug, Deserialize)]
struct SetOwnedBody {
    quantity: i64,
}

async fn get_farm(
    State(state): State<AppState>,
    Query(params): Query<OrdersParams>,
) -> Result<Json<FarmResponse>, AppError> {
    let resp = compute_farm_opportunities(&state.store, params.status)?;
    Ok(Json(resp))
}

async fn get_farm_relics(
    State(state): State<AppState>,
    Query(params): Query<OrdersParams>,
) -> Result<Json<RelicEvResponse>, AppError> {
    let resp = compute_relic_ev(&state.store, params.status)?;
    Ok(Json(resp))
}

async fn post_refresh_drops(
    State(state): State<AppState>,
) -> Result<Json<DropRefreshReport>, AppError> {
    acquire_cooldown(&state, "drops_refresh", "drops_refresh", 60)?;
    let report = refresh_drop_tables(&state.store).await?;
    Ok(Json(report))
}

async fn list_owned(State(state): State<AppState>) -> Result<Json<Vec<OwnedItemEntry>>, AppError> {
    Ok(Json(state.store.list_owned_items()?))
}

async fn set_owned(
    State(state): State<AppState>,
    AxumPath(url_name): AxumPath<String>,
    Json(body): Json<SetOwnedBody>,
) -> Result<Json<OwnedItemEntry>, AppError> {
    let qty = body.quantity.max(0);
    Ok(Json(state.store.set_owned_quantity(&url_name, qty)?))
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

    #[test]
    fn cors_origin_predicate_enforces_strict_allowlist() {
        for allowed in [
            "tauri://localhost",
            "TAURI://LOCALHOST",
            "http://tauri.localhost",
            "https://tauri.localhost",
            "http://127.0.0.1",
            "http://127.0.0.1:5173",
            "http://127.0.0.1:65535",
            "http://localhost",
            "http://localhost:1420",
            "HTTP://LOCALHOST:8080",
        ] {
            let hdr = HeaderValue::from_str(allowed).unwrap();
            assert!(
                is_allowed_cors_origin(&hdr),
                "expected origin {allowed} to be allowed"
            );
        }

        for rejected in [
            "https://evil.example",
            "http://example.com",
            "http://127.0.0.1.evil.com",
            "http://localhost.evil.com",
            "https://127.0.0.1:8080",
            "https://localhost:1420",
            "http://127.0.0.1:",
            "http://127.0.0.1:0",
            "http://127.0.0.1:65536",
            "http://127.0.0.1:8080/",
            "http://localhost:",
            "http://localhost:0",
            "http://localhost:65536",
            "http://localhost:1420/",
            "http://tauri.localhost:8080",
            "http://user@127.0.0.1:8080",
            "null",
            "",
        ] {
            let hdr = HeaderValue::from_str(rejected).unwrap();
            assert!(
                !is_allowed_cors_origin(&hdr),
                "expected origin {rejected} to be rejected"
            );
        }
    }
}
