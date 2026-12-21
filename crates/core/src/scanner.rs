use std::collections::HashSet;
use std::time::Instant;

use crate::client::WfmClient;
use crate::models::{ScanItemError, ScanMode, ScanReport, ScanRequest};
use crate::store::{MarketStore, epoch_now, is_set_item};
use crate::{Error, Result};

fn push_unique(list: &mut Vec<String>, seen: &mut HashSet<String>, slug: &str) {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return;
    }
    if seen.insert(trimmed.to_string()) {
        list.push(trimmed.to_string());
    }
}

pub async fn run_scan(
    client: &WfmClient,
    store: &MarketStore,
    req: &ScanRequest,
) -> Result<ScanReport> {
    let started = Instant::now();
    let limit = req.limit.clamp(1, 50);
    let max_targets = req.max_targets.clamp(1, 100);

    let mut seeds = Vec::new();
    let mut seed_seen = HashSet::new();

    match req.mode {
        ScanMode::Watchlist => {
            let watchlist = store.watchlist_url_names()?;
            let catalog_map = store.get_catalog_map()?;
            let tag_filter = req.tag.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let query_filter = req
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);

            for slug in watchlist {
                let cat = catalog_map.get(&slug);
                let tags = cat.map(|c| c.tags.as_slice()).unwrap_or(&[]);
                let item_name = cat.map(|c| c.item_name.as_str()).unwrap_or("");

                if let Some(req_tag) = tag_filter
                    && !tags.iter().any(|t| t.eq_ignore_ascii_case(req_tag))
                {
                    continue;
                }
                if req.sets_only && !is_set_item(&slug, tags) {
                    continue;
                }
                if let Some(ref q) = query_filter
                    && !slug.to_lowercase().contains(q)
                    && !item_name.to_lowercase().contains(q)
                {
                    continue;
                }
                push_unique(&mut seeds, &mut seed_seen, &slug);
                if seeds.len() >= limit {
                    break;
                }
            }
        }
        ScanMode::Items => {
            for slug in &req.url_names {
                push_unique(&mut seeds, &mut seed_seen, slug);
                if seeds.len() >= limit {
                    break;
                }
            }
        }
        ScanMode::Category => {
            let matches = store.search_catalog_filtered(
                req.query.as_deref().unwrap_or(""),
                req.tag.as_deref(),
                req.sets_only,
                limit,
            )?;
            for item in matches {
                push_unique(&mut seeds, &mut seed_seen, &item.url_name);
                if seeds.len() >= limit {
                    break;
                }
            }
        }
    }

    let requested_items = seeds.len();
    let mut targets = Vec::new();
    let mut target_seen = HashSet::new();
    let mut sets_resolved = 0usize;
    let mut aborted_rate_limited = false;
    let mut errors = Vec::new();

    for slug in &seeds {
        push_unique(&mut targets, &mut target_seen, slug);

        if !req.include_set_parts {
            continue;
        }

        let cat = store.get_catalog_item(slug)?;
        let looks_like_set = cat
            .as_ref()
            .is_some_and(|c| is_set_item(&c.url_name, &c.tags))
            || slug.ends_with("_set");

        if !looks_like_set {
            continue;
        }

        let cached_parts = store.get_set_parts(slug)?;
        if !cached_parts.is_empty() {
            for part in cached_parts {
                push_unique(&mut targets, &mut target_seen, &part.part_url_name);
            }
        } else if !aborted_rate_limited {
            match client.fetch_set(slug).await {
                Ok(recipe) => {
                    store.save_set_recipe(&recipe)?;
                    sets_resolved += 1;
                    for part in &recipe.parts {
                        push_unique(&mut targets, &mut target_seen, &part.part_url_name);
                    }
                }
                Err(Error::Api { status: 429, message }) => {
                    errors.push(ScanItemError {
                        url_name: slug.clone(),
                        stage: "set_recipe".to_string(),
                        error: format!("api error (429): {message}"),
                    });
                    aborted_rate_limited = true;
                    break;
                }
                Err(e) => {
                    errors.push(ScanItemError {
                        url_name: slug.clone(),
                        stage: "set_recipe".to_string(),
                        error: e.to_string(),
                    });
                }
            }
        }
    }

    let expanded_targets = targets.len();
    let truncated_to_max_targets = targets.len() > max_targets;
    if truncated_to_max_targets {
        targets.truncate(max_targets);
    }

    let mut fetched_from_api = 0usize;
    let mut served_from_cache = 0usize;

    for url_name in &targets {
        if aborted_rate_limited {
            break;
        }

        let now = epoch_now();
        if !req.force_refresh && store.is_orders_fresh(url_name, now, req.ttl_seconds)? {
            served_from_cache += 1;
        } else {
            match client.fetch_orders(url_name).await {
                Ok(orders) => {
                    store.save_orders(url_name, &orders, now)?;
                    fetched_from_api += 1;
                }
                Err(Error::Api { status: 429, message }) => {
                    errors.push(ScanItemError {
                        url_name: url_name.clone(),
                        stage: "orders".to_string(),
                        error: format!("api error (429): {message}"),
                    });
                    aborted_rate_limited = true;
                    break;
                }
                Err(e) => {
                    errors.push(ScanItemError {
                        url_name: url_name.clone(),
                        stage: "orders".to_string(),
                        error: e.to_string(),
                    });
                }
            }
        }

        if req.include_stats && !aborted_rate_limited {
            let needs_stats = req.force_refresh
                || store
                    .available_ranks(url_name, "closed", "90days")?
                    .is_empty();
            if needs_stats {
                match client.fetch_statistics(url_name).await {
                    Ok(payload) => {
                        store.save_statistics(url_name, &payload)?;
                    }
                    Err(Error::Api { status: 429, message }) => {
                        errors.push(ScanItemError {
                            url_name: url_name.clone(),
                            stage: "stats".to_string(),
                            error: format!("api error (429): {message}"),
                        });
                        aborted_rate_limited = true;
                        break;
                    }
                    Err(e) => {
                        errors.push(ScanItemError {
                            url_name: url_name.clone(),
                            stage: "stats".to_string(),
                            error: e.to_string(),
                        });
                    }
                }
            }
        }
    }

    Ok(ScanReport {
        requested_items,
        expanded_targets,
        fetched_from_api,
        served_from_cache,
        sets_resolved,
        target_items: targets,
        truncated_to_max_targets,
        aborted_rate_limited,
        errors,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}
