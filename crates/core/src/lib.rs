pub mod catalysts;
pub mod client;
pub mod cooldown;
pub mod export_csv;
pub mod farm;
pub mod models;
pub mod scanner;
pub mod store;
pub mod trades;
pub mod trends;
pub mod ws;

pub use catalysts::{
    CATALYST_FEED_TTL_SECS, ExternalFeedUrls, compute_recurrence_status, match_recurrence_hints,
    refresh_catalyst_feeds,
};
pub use client::{API_BASE_V1, API_BASE_V2, DEFAULT_RPS, DEFAULT_USER_AGENT, WfmClient};
pub use cooldown::{CooldownConfig, CooldownError, RequestCooldown, cooldown_message};
pub use export_csv::{arbitrage_to_csv, spreads_to_csv};
pub use farm::{
    DROPS_CACHE_TTL_SECS, DROPS_MISSION_URL, DROPS_RELICS_URL, DropRefreshReport, FarmDropItem,
    FarmOpportunity, FarmResponse, OwnedItemEntry, RelicDropValue, RelicEvEntry, RelicEvResponse,
    compute_farm_opportunities, compute_relic_ev, refresh_drop_tables, slugify_item_name,
};
pub use models::{
    AnalyticsQuery, ArbitragePartBreakdown, ArbitrageQuery, ArbitrageSort, ArbitrageTradesResponse,
    AyatanEndoEntry, CatalogItem, CatalystCategory, CatalystOccurrence, CatalystRefreshReport,
    CatalystsResponse, CreateCatalystRequest, CreateTradeLogRequest, CyclePhase,
    DucatAnalyticsResponse, DucatEfficiencyEntry, EndoAnalyticsResponse, HistoricalImportReport,
    MarketOrder, ModRarity, MultiUnitSpreadMetrics, OnlineScope, OrderSide, OrdersResponse,
    PortfolioSummary, PortfolioTradesResponse, PrimeSetRecipe, RankUpgradeOpportunity,
    RankUpgradeQuery, RankUpgradesResponse, RecurrenceHint, RecurrenceStatus,
    RelicAnalyticsResponse, RelicRefinementSpread, ScanItemError, ScanMode, ScanPreset,
    ScanReport, ScanRequest, SeriesQuery, SetArbitrageOpportunity, SetPart, SpreadOpportunity,
    SpreadQuery, SpreadSort, SpreadTradesResponse, StatPoint, StatsResponse, TradeLogEntry,
    TradeStrategy, TrendSummary, UserStatus, WatchlistEntry, WatchlistExportBundle,
    WatchlistExportItem, WatchlistImportItem, WatchlistImportPayload, WatchlistImportReport,
    WatchlistItemStatus,
};
pub use scanner::run_scan;
pub use store::MarketStore;
pub use trades::{
    BuyFillResult, SellFillResult, ayatan_endo_yield, compute_arbitrage_opportunities,
    compute_ayatan_endo, compute_ducat_efficiency, compute_rank_upgrade_opportunities,
    compute_relic_refinement_spreads, compute_spread_opportunities, fill_buy_revenue,
    fill_sell_cost, filter_orders, infer_mod_rarity, mod_upgrade_cost,
};
pub use trends::summarize;
pub use ws::{DEFAULT_WS_URL, LiveStreamManager, StreamEvent, StreamState, StreamStatus, WsConfig};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("api error ({status}): {message}")]
    Api { status: u16, message: String },

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("toml error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("websocket error: {0}")]
    Ws(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),
}

pub type Result<T> = std::result::Result<T, Error>;
