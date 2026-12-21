use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: Option<String>,
    pub url_name: String,
    pub item_name: String,
    pub thumb: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatPoint {
    pub datetime: String,
    pub volume: Option<i64>,
    pub min_price: Option<f64>,
    pub max_price: Option<f64>,
    pub open_price: Option<f64>,
    pub closed_price: Option<f64>,
    pub avg_price: Option<f64>,
    pub wa_price: Option<f64>,
    pub median: Option<f64>,
    pub moving_avg: Option<f64>,
    #[serde(default)]
    pub order_type: Option<String>,
    #[serde(default)]
    pub mod_rank: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiItemsResponse {
    pub payload: ApiItemsPayload,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiItemsPayload {
    pub items: Vec<CatalogItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiStatsResponse {
    pub payload: ApiStatsPayload,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ApiStatsPayload {
    #[serde(default)]
    pub statistics_closed: std::collections::BTreeMap<String, Vec<StatPoint>>,
    #[serde(default)]
    pub statistics_live: std::collections::BTreeMap<String, Vec<StatPoint>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesQuery {
    pub source: String,
    pub window: String,
    pub order_type: String,
    pub mod_rank: i64,
}

impl Default for SeriesQuery {
    fn default() -> Self {
        Self {
            source: "closed".to_string(),
            window: "90days".to_string(),
            order_type: "closed".to_string(),
            mod_rank: -1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrendSummary {
    pub url_name: String,
    pub series: SeriesQuery,
    pub points: usize,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub total_volume: i64,
    pub latest_median: Option<f64>,
    pub latest_avg: Option<f64>,
    pub latest_min: Option<f64>,
    pub latest_max: Option<f64>,
    pub latest_volume: Option<i64>,
    pub change_pct: Option<f64>,
    pub change_7_pct: Option<f64>,
    pub change_30_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsResponse {
    pub url_name: String,
    pub summary: TrendSummary,
    pub points: Vec<StatPoint>,
    pub available_ranks: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistEntry {
    pub url_name: String,
    pub item_name: Option<String>,
    pub mod_rank: i64,
    pub latest_median: Option<f64>,
    pub latest_avg: Option<f64>,
    pub change_pct: Option<f64>,
    pub total_volume: i64,
    pub last_date: Option<String>,
}
