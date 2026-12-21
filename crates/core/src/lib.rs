pub mod client;
pub mod models;
pub mod store;
pub mod trends;

pub use client::{DEFAULT_RPS, DEFAULT_USER_AGENT, WfmClient};
pub use models::{
    CatalogItem, SeriesQuery, StatPoint, StatsResponse, TrendSummary, WatchlistEntry,
};
pub use store::MarketStore;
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
