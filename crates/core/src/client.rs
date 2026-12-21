use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

use crate::models::{
    ApiStatsPayload, ApiStatsResponse, CatalogItem, MarketOrder, OrderSide, PrimeSetRecipe,
    SetPart, UserStatus,
};
use crate::{Error, Result};

pub const API_BASE_V1: &str = "https://api.warframe.market/v1";
pub const API_BASE_V2: &str = "https://api.warframe.market/v2";
pub const DEFAULT_RPS: f64 = 1.5;
pub const DEFAULT_USER_AGENT: &str =
    "warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)";

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Default)]
struct V2I18nEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    thumb: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct V2ItemsResponse {
    data: Vec<V2CatalogItem>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct V2CatalogItem {
    #[serde(default)]
    id: Option<String>,
    slug: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    max_rank: Option<i64>,
    #[serde(default)]
    i18n: HashMap<String, V2I18nEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct V2SetResponse {
    data: V2SetData,
}

#[derive(Debug, Clone, Deserialize)]
struct V2SetData {
    #[serde(default)]
    items: Vec<V2SetItem>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct V2SetItem {
    slug: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    set_root: bool,
    #[serde(default)]
    quantity_in_set: Option<u32>,
    #[serde(default)]
    ducats: Option<i64>,
    #[serde(default)]
    trading_tax: Option<i64>,
    #[serde(default)]
    i18n: HashMap<String, V2I18nEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct V2OrdersResponse {
    data: Vec<V2Order>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct V2Order {
    id: String,
    #[serde(rename = "type")]
    order_type: OrderSide,
    platinum: i64,
    quantity: i64,
    #[serde(default)]
    per_trade: Option<i64>,
    #[serde(default)]
    rank: Option<i64>,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    amber_stars: Option<i64>,
    #[serde(default)]
    cyan_stars: Option<i64>,
    #[serde(default = "default_true")]
    visible: bool,
    #[serde(default)]
    updated_at: String,
    user: V2OrderUser,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct V2OrderUser {
    ingame_name: String,
    #[serde(default = "default_pc")]
    platform: String,
    #[serde(default)]
    crossplay: Option<bool>,
    #[serde(default)]
    reputation: i64,
    status: UserStatus,
}

fn default_pc() -> String {
    "pc".to_string()
}

/// Polite, rate-limited HTTP client for warframe.market's public API.
///
/// Shared by both the web server (`wfm-web`) and future Tauri desktop commands.
pub struct WfmClient {
    http: reqwest::Client,
    rps: f64,
    user_agent: String,
    v1_base: String,
    v2_base: String,
    min_interval: Duration,
    last_request: Mutex<Option<Instant>>,
}

impl WfmClient {
    pub fn new(rps: f64, user_agent: &str) -> Result<Self> {
        Self::with_base_urls(rps, user_agent, API_BASE_V1, API_BASE_V2)
    }

    pub fn with_base_urls(
        rps: f64,
        user_agent: &str,
        v1_base: impl Into<String>,
        v2_base: impl Into<String>,
    ) -> Result<Self> {
        let rps = if rps.is_finite() && rps > 0.0 {
            rps
        } else {
            DEFAULT_RPS
        };
        let ua = if user_agent.trim().is_empty() {
            DEFAULT_USER_AGENT
        } else {
            user_agent.trim()
        };
        let http = reqwest::Client::builder()
            .user_agent(ua)
            .timeout(Duration::from_secs(20))
            .build()?;

        Ok(Self {
            http,
            rps,
            user_agent: ua.to_string(),
            v1_base: v1_base.into().trim_end_matches('/').to_string(),
            v2_base: v2_base.into().trim_end_matches('/').to_string(),
            min_interval: Duration::from_secs_f64(1.0 / rps),
            last_request: Mutex::new(None),
        })
    }

    pub fn rps(&self) -> f64 {
        self.rps
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    async fn wait_turn(&self) {
        let mut last = self.last_request.lock().await;
        if let Some(prev) = *last {
            let elapsed = prev.elapsed();
            if elapsed < self.min_interval {
                tokio::time::sleep(self.min_interval - elapsed).await;
            }
        }
        *last = Some(Instant::now());
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T> {
        self.wait_turn().await;
        let resp = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .header("Language", "en")
            .header("Platform", "pc")
            .send()
            .await?;

        let status = resp.status();
        if !status.is_success() {
            let message = resp.text().await.unwrap_or_default();
            return Err(Error::Api {
                status: status.as_u16(),
                message,
            });
        }
        Ok(resp.json::<T>().await?)
    }

    pub async fn fetch_catalog(&self) -> Result<Vec<CatalogItem>> {
        let url = format!("{}/items", self.v2_base);
        let parsed: V2ItemsResponse = self.get_json(&url).await?;
        let items = parsed
            .data
            .into_iter()
            .map(|item| {
                let en = item.i18n.get("en");
                let item_name = en
                    .and_then(|e| e.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| item.slug.clone());
                let thumb = en.and_then(|e| e.thumb.clone());
                CatalogItem {
                    id: item.id,
                    url_name: item.slug,
                    item_name,
                    thumb,
                    tags: item.tags,
                    max_rank: item.max_rank,
                }
            })
            .collect();
        Ok(items)
    }

    pub async fn fetch_set(&self, set_slug: &str) -> Result<PrimeSetRecipe> {
        let url = format!("{}/item/{}/set", self.v2_base, set_slug);
        let parsed: V2SetResponse = self.get_json(&url).await?;

        let root = parsed
            .data
            .items
            .iter()
            .find(|item| item.set_root)
            .or_else(|| parsed.data.items.iter().find(|item| item.slug == set_slug));

        let set_name = root
            .and_then(|r| r.i18n.get("en"))
            .and_then(|e| e.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| set_slug.to_string());
        let tags = root.map(|r| r.tags.clone()).unwrap_or_default();
        let ducats = root.and_then(|r| r.ducats);
        let trading_tax = root.and_then(|r| r.trading_tax);

        let parts = parsed
            .data
            .items
            .into_iter()
            .filter(|item| !item.set_root)
            .map(|item| {
                let en = item.i18n.get("en");
                let part_name = en
                    .and_then(|e| e.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| item.slug.clone());
                let thumb = en.and_then(|e| e.thumb.clone());
                let quantity = item.quantity_in_set.unwrap_or(1).max(1);
                SetPart {
                    set_url_name: set_slug.to_string(),
                    part_url_name: item.slug,
                    part_name,
                    quantity,
                    thumb,
                    ducats: item.ducats,
                }
            })
            .collect();

        Ok(PrimeSetRecipe {
            set_url_name: set_slug.to_string(),
            set_name,
            tags,
            ducats,
            trading_tax,
            parts,
        })
    }

    pub async fn fetch_orders(&self, url_name: &str) -> Result<Vec<MarketOrder>> {
        let url = format!("{}/orders/item/{}", self.v2_base, url_name);
        let parsed: V2OrdersResponse = self.get_json(&url).await?;
        let orders = parsed
            .data
            .into_iter()
            .map(|o| MarketOrder {
                id: o.id,
                url_name: url_name.to_string(),
                order_type: o.order_type,
                platinum: o.platinum,
                quantity: o.quantity,
                per_trade: o.per_trade.unwrap_or(1).max(1),
                rank: o.rank.unwrap_or(-1),
                subtype: o.subtype,
                amber_stars: o.amber_stars,
                cyan_stars: o.cyan_stars,
                visible: o.visible,
                user_status: o.user.status,
                ingame_name: o.user.ingame_name,
                platform: o.user.platform,
                crossplay: o.user.crossplay.unwrap_or(true),
                reputation: o.user.reputation,
                updated_at: o.updated_at,
            })
            .collect();
        Ok(orders)
    }

    pub async fn fetch_statistics(&self, url_name: &str) -> Result<ApiStatsPayload> {
        let url = format!("{}/items/{}/statistics", self.v1_base, url_name);
        let parsed: ApiStatsResponse = self.get_json(&url).await?;
        Ok(parsed.payload)
    }
}
