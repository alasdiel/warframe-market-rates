use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::models::{ApiItemsResponse, ApiStatsPayload, ApiStatsResponse, CatalogItem};
use crate::{Error, Result};

pub const API_BASE_V1: &str = "https://api.warframe.market/v1";
pub const DEFAULT_RPS: f64 = 1.5;
pub const DEFAULT_USER_AGENT: &str =
    "warframe-market-rates/0.1 (+https://github.com/alasdiel/warframe-market-rates)";

/// Polite, rate-limited HTTP client for warframe.market's public API.
///
/// Shared by both the web server (`wfm-web`) and future Tauri desktop commands.
pub struct WfmClient {
    http: reqwest::Client,
    min_interval: Duration,
    last_request: Mutex<Option<Instant>>,
}

impl WfmClient {
    pub fn new(rps: f64, user_agent: &str) -> Result<Self> {
        let rps = if rps > 0.0 { rps } else { DEFAULT_RPS };
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self {
            http,
            min_interval: Duration::from_secs_f64(1.0 / rps),
            last_request: Mutex::new(None),
        })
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
        let url = format!("{API_BASE_V1}/items");
        let parsed: ApiItemsResponse = self.get_json(&url).await?;
        Ok(parsed.payload.items)
    }

    pub async fn fetch_statistics(&self, url_name: &str) -> Result<ApiStatsPayload> {
        let url = format!("{API_BASE_V1}/items/{url_name}/statistics");
        let parsed: ApiStatsResponse = self.get_json(&url).await?;
        Ok(parsed.payload)
    }
}
