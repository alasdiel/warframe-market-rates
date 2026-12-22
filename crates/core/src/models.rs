use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_true() -> bool {
    true
}

fn default_one_u32() -> u32 {
    1
}

fn default_one_i64() -> i64 {
    1
}

fn default_scan_limit() -> usize {
    15
}

fn default_max_targets() -> usize {
    50
}

fn default_ttl() -> u64 {
    300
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: Option<String>,
    pub url_name: String,
    pub item_name: String,
    pub thumb: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub max_rank: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetPart {
    pub set_url_name: String,
    pub part_url_name: String,
    pub part_name: String,
    pub quantity: u32,
    pub thumb: Option<String>,
    pub ducats: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimeSetRecipe {
    pub set_url_name: String,
    pub set_name: String,
    pub tags: Vec<String>,
    pub ducats: Option<i64>,
    pub trading_tax: Option<i64>,
    pub parts: Vec<SetPart>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OrderSide {
    Buy,
    Sell,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UserStatus {
    InGame,
    Online,
    Offline,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum OnlineScope {
    #[default]
    InGame, // user_status == InGame
    Online, // user_status == InGame | Online
    All,    // includes Offline
}

impl OnlineScope {
    pub fn matches(self, status: UserStatus) -> bool {
        match self {
            OnlineScope::InGame => status == UserStatus::InGame,
            OnlineScope::Online => matches!(status, UserStatus::InGame | UserStatus::Online),
            OnlineScope::All => true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarketOrder {
    pub id: String,
    pub url_name: String,
    pub order_type: OrderSide,
    pub platinum: i64,
    pub quantity: i64,
    pub per_trade: i64,
    pub rank: i64, // -1 when unranked / non-ranked item
    #[serde(default)]
    pub subtype: Option<String>,
    #[serde(default)]
    pub amber_stars: Option<i64>,
    #[serde(default)]
    pub cyan_stars: Option<i64>,
    pub visible: bool,
    pub user_status: UserStatus,
    pub ingame_name: String,
    pub platform: String,
    #[serde(default = "default_true")]
    pub crossplay: bool,
    pub reputation: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiUnitSpreadMetrics {
    pub qty: u32,
    pub available: bool,
    pub bid_revenue_plat: Option<i64>,
    pub ask_cost_plat: Option<i64>,
    pub total_slippage_plat: Option<i64>,
    pub slippage_adjusted_spread_plat: Option<i64>,
    pub executable_spread_plat: Option<i64>,
    pub avg_spread_per_unit: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpreadOpportunity {
    pub url_name: String,
    pub item_name: String,
    pub rank: i64,
    pub subtype: Option<String>,
    pub amber_stars: Option<i64>,
    pub cyan_stars: Option<i64>,
    pub variant_label: Option<String>,
    pub tags: Vec<String>,
    pub best_buy: i64,
    pub best_sell: i64,
    pub second_buy: Option<i64>,
    pub second_sell: Option<i64>,
    pub spread_plat: i64,
    pub executable_spread_plat: i64,
    pub roi_pct: f64,
    pub buy_order_count: usize,
    pub sell_order_count: usize,
    pub buy_quantity: i64,
    pub sell_quantity: i64,
    pub volume_48h: Option<i64>,
    pub avg_price_48h: Option<f64>,
    pub outlier_warning: bool,
    pub liquidity_score: f64,
    pub fetched_at: Option<i64>,
    #[serde(default)]
    pub multi_unit: Vec<MultiUnitSpreadMetrics>,
    #[serde(default)]
    pub avg_price_90d: Option<f64>,
    #[serde(default)]
    pub price_vs_90d_pct: Option<f64>,
    #[serde(default)]
    pub trend_delta_pct: Option<f64>,
    #[serde(default)]
    pub recurrence_hints: Vec<RecurrenceHint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArbitragePartBreakdown {
    pub part_url_name: String,
    pub part_name: String,
    pub quantity: u32,
    pub unit_min_sell_plat: Option<i64>,
    pub total_cost_plat: Option<i64>,
    pub available_sell_qty: i64,
    pub best_buy_plat: Option<i64>,
    pub available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetArbitrageOpportunity {
    pub set_url_name: String,
    pub set_name: String,
    pub complete: bool,
    pub parts_buy_cost_plat: Option<i64>,
    pub parts_bid_cost_plat: Option<i64>,
    pub set_best_sell: Option<i64>,
    pub set_best_buy: Option<i64>,
    pub profit_plat: Option<i64>,
    pub roi_pct: Option<f64>,
    pub instant_profit_plat: Option<i64>,
    pub instant_roi_pct: Option<f64>,
    pub missing_parts: Vec<String>,
    pub parts: Vec<ArbitragePartBreakdown>,
    pub fetched_at: Option<i64>,
    #[serde(default)]
    pub recurrence_hints: Vec<RecurrenceHint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistItemStatus {
    pub url_name: String,
    pub item_name: Option<String>,
    pub category: String,
    pub tags: Vec<String>,
    pub is_set: bool,
    pub added_at: i64,
    pub last_scanned_at: Option<i64>,
    pub order_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanItemError {
    pub url_name: String,
    pub stage: String, // "set_recipe" | "orders" | "stats"
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReport {
    pub requested_items: usize,
    pub expanded_targets: usize,
    pub fetched_from_api: usize,
    pub served_from_cache: usize,
    pub sets_resolved: usize,
    pub target_items: Vec<String>,
    pub truncated_to_max_targets: bool,
    pub aborted_rate_limited: bool,
    pub errors: Vec<ScanItemError>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrdersResponse {
    pub url_name: String,
    pub fetched_at: Option<i64>,
    pub orders: Vec<MarketOrder>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpreadSort {
    #[default]
    Profit,
    Roi,
    Liquidity,
    Volume,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ArbitrageSort {
    #[default]
    Profit,
    Roi,
    InstantProfit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    Watchlist,
    Items,
    Category,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRequest {
    pub mode: ScanMode,
    #[serde(default)]
    pub url_names: Vec<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub sets_only: bool,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default = "default_scan_limit")]
    pub limit: usize, // clamped 1..=50, default 15
    #[serde(default = "default_max_targets")]
    pub max_targets: usize, // clamped 1..=100, default 50
    #[serde(default = "default_true")]
    pub include_set_parts: bool,
    #[serde(default)]
    pub include_stats: bool,
    #[serde(default = "default_ttl")]
    pub ttl_seconds: u64, // default 300
    #[serde(default)]
    pub force_refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpreadQuery {
    #[serde(default)]
    pub status: OnlineScope,
    #[serde(default = "default_min_profit")]
    pub min_profit: i64,
    #[serde(default)]
    pub min_roi: f64,
    #[serde(default = "default_min_orders")]
    pub min_orders: usize,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default, alias = "q")]
    pub query: Option<String>,
    #[serde(default)]
    pub watchlist_only: bool,
    #[serde(default)]
    pub sort: SpreadSort,
    #[serde(default = "default_trade_limit")]
    pub limit: usize,
    #[serde(default = "default_one_u32")]
    pub qty: u32,
}

impl Default for SpreadQuery {
    fn default() -> Self {
        Self {
            status: OnlineScope::InGame,
            min_profit: 1,
            min_roi: 0.0,
            min_orders: 1,
            tag: None,
            query: None,
            watchlist_only: false,
            sort: SpreadSort::Profit,
            limit: 50,
            qty: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArbitrageQuery {
    #[serde(default)]
    pub status: OnlineScope,
    #[serde(default = "default_min_profit")]
    pub min_profit: i64,
    #[serde(default)]
    pub min_roi: f64,
    #[serde(default)]
    pub include_incomplete: bool,
    #[serde(default)]
    pub watchlist_only: bool,
    #[serde(default, alias = "q")]
    pub query: Option<String>,
    #[serde(default)]
    pub sort: ArbitrageSort,
    #[serde(default = "default_trade_limit")]
    pub limit: usize,
}

impl Default for ArbitrageQuery {
    fn default() -> Self {
        Self {
            status: OnlineScope::InGame,
            min_profit: 1,
            min_roi: 0.0,
            include_incomplete: false,
            watchlist_only: false,
            query: None,
            sort: ArbitrageSort::Profit,
            limit: 50,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpreadTradesResponse {
    pub opportunities: Vec<SpreadOpportunity>,
    pub total: usize,
    pub status: OnlineScope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArbitrageTradesResponse {
    pub opportunities: Vec<SetArbitrageOpportunity>,
    pub total: usize,
    pub status: OnlineScope,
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
    pub statistics_closed: BTreeMap<String, Vec<StatPoint>>,
    #[serde(default)]
    pub statistics_live: BTreeMap<String, Vec<StatPoint>>,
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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModRarity {
    Common,
    Uncommon,
    Rare,
    Legendary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankUpgradeQuery {
    #[serde(default)]
    pub status: OnlineScope,
    #[serde(default = "default_min_profit")]
    pub min_profit: i64,
    #[serde(default)]
    pub endo_plat_per_1k: f64,
    #[serde(default)]
    pub rarity: Option<ModRarity>,
    #[serde(default, alias = "q")]
    pub query: Option<String>,
    #[serde(default)]
    pub watchlist_only: bool,
    #[serde(default = "default_trade_limit")]
    pub limit: usize,
}

impl Default for RankUpgradeQuery {
    fn default() -> Self {
        Self {
            status: OnlineScope::InGame,
            min_profit: 1,
            endo_plat_per_1k: 0.0,
            rarity: None,
            query: None,
            watchlist_only: false,
            limit: 50,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankUpgradeOpportunity {
    pub url_name: String,
    pub item_name: String,
    pub rarity: ModRarity,
    pub max_rank: i64,
    pub rank_0_buy: i64,
    pub rank_0_bid: Option<i64>,
    pub rank_max_sell: i64,
    pub rank_max_bid: Option<i64>,
    pub gross_margin_plat: i64,
    pub instant_margin_plat: Option<i64>,
    pub endo_cost: i64,
    pub credit_cost: i64,
    pub net_margin_plat: f64,
    pub plat_per_1k_endo: f64,
    pub instant_plat_per_1k_endo: Option<f64>,
    pub rank_0_sell_count: usize,
    pub rank_max_sell_count: usize,
    pub rank_max_buy_count: usize,
    pub fetched_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankUpgradesResponse {
    pub opportunities: Vec<RankUpgradeOpportunity>,
    pub total: usize,
    pub status: OnlineScope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanPreset {
    pub id: i64,
    pub name: String,
    pub request: ScanRequest,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum TradeStrategy {
    #[default]
    Spread,
    Arbitrage,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeLogEntry {
    pub id: i64,
    pub url_name: String,
    pub item_name: Option<String>,
    pub variant_label: Option<String>,
    pub strategy: TradeStrategy,
    pub buy_plat: i64,
    pub sell_plat: i64,
    pub quantity: i64,
    pub profit_plat: i64,
    pub roi_pct: f64,
    pub notes: Option<String>,
    pub closed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateTradeLogRequest {
    pub url_name: String,
    #[serde(default)]
    pub variant_label: Option<String>,
    #[serde(default)]
    pub strategy: TradeStrategy,
    pub buy_plat: i64,
    pub sell_plat: i64,
    #[serde(default = "default_one_i64")]
    pub quantity: i64,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub closed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PortfolioSummary {
    pub total_trades: usize,
    pub total_units: i64,
    pub total_cost_plat: i64,
    pub total_revenue_plat: i64,
    pub total_profit_plat: i64,
    pub avg_roi_pct: f64,
    pub win_rate_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortfolioTradesResponse {
    pub trades: Vec<TradeLogEntry>,
    pub summary: PortfolioSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistExportItem {
    pub url_name: String,
    pub category: String,
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistExportBundle {
    pub version: u32,
    pub exported_at: i64,
    pub items: Vec<WatchlistExportItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistImportItem {
    pub url_name: String,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WatchlistImportPayload {
    Bundle { items: Vec<WatchlistImportItem> },
    List(Vec<WatchlistImportItem>),
    Slugs(Vec<String>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchlistImportReport {
    pub added: usize,
    pub skipped_duplicates: usize,
    pub unknown_slugs: Vec<String>,
    pub total_watchlist: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticsQuery {
    #[serde(default)]
    pub status: OnlineScope,
    #[serde(default = "default_trade_limit")]
    pub limit: usize,
}

impl Default for AnalyticsQuery {
    fn default() -> Self {
        Self {
            status: OnlineScope::InGame,
            limit: 50,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DucatEfficiencyEntry {
    pub url_name: String,
    pub item_name: String,
    pub ducats: i64,
    pub best_sell_plat: i64,
    pub ducats_per_plat: f64,
    pub plat_per_100_ducats: f64,
    pub sell_order_count: usize,
    pub sell_quantity: i64,
    pub fetched_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DucatAnalyticsResponse {
    pub entries: Vec<DucatEfficiencyEntry>,
    pub total: usize,
    pub status: OnlineScope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AyatanEndoEntry {
    pub url_name: String,
    pub item_name: String,
    pub amber_stars: i64,
    pub cyan_stars: i64,
    pub variant_label: String,
    pub endo_yield: i64,
    pub best_sell_plat: i64,
    pub endo_per_plat: f64,
    pub plat_per_1k_endo: f64,
    pub sell_order_count: usize,
    pub sell_quantity: i64,
    pub fetched_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EndoAnalyticsResponse {
    pub entries: Vec<AyatanEndoEntry>,
    pub total: usize,
    pub status: OnlineScope,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelicRefinementSpread {
    pub url_name: String,
    pub item_name: String,
    pub intact_best_buy: Option<i64>,
    pub intact_best_sell: i64,
    pub radiant_best_buy: Option<i64>,
    pub radiant_best_sell: i64,
    pub refinement_spread_plat: i64,
    pub instant_refinement_spread_plat: Option<i64>,
    pub plat_per_100_traces: f64,
    pub intact_sell_count: usize,
    pub radiant_sell_count: usize,
    pub fetched_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelicAnalyticsResponse {
    pub entries: Vec<RelicRefinementSpread>,
    pub total: usize,
    pub status: OnlineScope,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CatalystCategory {
    Operation,
    Baro,
    Resurgence,
    PatchCycle,
    Seasonal,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CyclePhase {
    PostEventTrough,
    MidCycle,
    Approaching,
    Overdue,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalystOccurrence {
    pub id: i64,
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    #[serde(default)]
    pub target_slugs: Vec<String>,
    #[serde(default)]
    pub target_tags: Vec<String>,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    pub source: String,
    #[serde(default)]
    pub notes: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCatalystRequest {
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    #[serde(default)]
    pub target_slugs: Vec<String>,
    #[serde(default)]
    pub target_tags: Vec<String>,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecurrenceStatus {
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    pub target_slugs: Vec<String>,
    pub target_tags: Vec<String>,
    pub last_started_at: String,
    pub last_ended_at: Option<String>,
    pub occurrence_count: usize,
    pub days_since_last: i64,
    pub min_interval_days: Option<i64>,
    pub median_interval_days: Option<i64>,
    pub max_interval_days: Option<i64>,
    pub cycle_maturity: Option<f64>,
    pub phase: CyclePhase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecurrenceHint {
    pub catalyst_key: String,
    pub title: String,
    pub category: CatalystCategory,
    pub days_since_last: i64,
    pub cycle_maturity: Option<f64>,
    pub phase: CyclePhase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalystsResponse {
    pub occurrences: Vec<CatalystOccurrence>,
    pub statuses: Vec<RecurrenceStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CatalystRefreshReport {
    pub synced_occurrences: usize,
    pub used_cache: bool,
    pub warnings: Vec<String>,
    pub refreshed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HistoricalImportReport {
    pub rows_imported: usize,
    pub url_names: Vec<String>,
}
