pub mod client;
pub mod models;
pub mod scanner;
pub mod store;
pub mod trades;
pub mod trends;

pub use client::{API_BASE_V1, API_BASE_V2, DEFAULT_RPS, DEFAULT_USER_AGENT, WfmClient};
pub use models::{
    ArbitragePartBreakdown, ArbitrageQuery, ArbitrageSort, ArbitrageTradesResponse, CatalogItem,
    MarketOrder, OnlineScope, OrderSide, OrdersResponse, PrimeSetRecipe, ScanItemError, ScanMode,
    ScanReport, ScanRequest, SeriesQuery, SetArbitrageOpportunity, SetPart, SpreadOpportunity,
    SpreadQuery, SpreadSort, SpreadTradesResponse, StatPoint, StatsResponse, TrendSummary,
    UserStatus, WatchlistEntry, WatchlistItemStatus,
};
pub use scanner::run_scan;
pub use store::MarketStore;
pub use trades::{
    SellFillResult, compute_arbitrage_opportunities, compute_spread_opportunities, fill_sell_cost,
    filter_orders,
};
pub use trends::summarize;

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
}

pub type Result<T> = std::result::Result<T, Error>;
