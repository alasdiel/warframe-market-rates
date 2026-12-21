use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::Result;
use crate::models::{
    ArbitragePartBreakdown, ArbitrageQuery, ArbitrageSort, CatalogItem, MarketOrder, OnlineScope,
    OrderSide, SetArbitrageOpportunity, SetPart, SpreadOpportunity, SpreadQuery, SpreadSort,
};
use crate::store::MarketStore;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct VariantKey {
    url_name: String,
    rank: i64,
    subtype: Option<String>,
    amber_stars: Option<i64>,
    cyan_stars: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SellFillResult {
    pub available: bool,
    pub unit_min_sell_plat: Option<i64>,
    pub total_cost_plat: Option<i64>,
    pub available_sell_qty: i64,
}

pub fn filter_orders(orders: &[MarketOrder], status: OnlineScope) -> Vec<MarketOrder> {
    orders
        .iter()
        .filter(|o| {
            o.visible
                && o.platinum > 0
                && o.quantity > 0
                && (o.platform.eq_ignore_ascii_case("pc") || o.crossplay)
                && status.matches(o.user_status)
        })
        .cloned()
        .collect()
}

pub fn variant_label(
    rank: i64,
    subtype: Option<&str>,
    amber_stars: Option<i64>,
    cyan_stars: Option<i64>,
) -> Option<String> {
    let mut parts = Vec::new();
    if rank >= 0 {
        parts.push(format!("Rank {rank}"));
    }
    if let Some(st) = subtype.map(str::trim).filter(|s| !s.is_empty()) {
        let mut chars = st.chars();
        let formatted = match chars.next() {
            Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
            None => String::new(),
        };
        if !formatted.is_empty() {
            parts.push(formatted);
        }
    }
    if amber_stars.is_some() || cyan_stars.is_some() {
        parts.push(format!(
            "{}A / {}C",
            amber_stars.unwrap_or(0),
            cyan_stars.unwrap_or(0)
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" / "))
    }
}

fn cmp_buy_desc(a: &MarketOrder, b: &MarketOrder) -> Ordering {
    b.platinum
        .cmp(&a.platinum)
        .then_with(|| b.updated_at.cmp(&a.updated_at))
        .then_with(|| a.id.cmp(&b.id))
}

fn cmp_sell_asc(a: &MarketOrder, b: &MarketOrder) -> Ordering {
    a.platinum
        .cmp(&b.platinum)
        .then_with(|| b.updated_at.cmp(&a.updated_at))
        .then_with(|| a.id.cmp(&b.id))
}

fn is_unranked_order(o: &MarketOrder) -> bool {
    o.rank < 0 && o.subtype.is_none() && o.amber_stars.is_none() && o.cyan_stars.is_none()
}

/// Exact multi-quantity order-book fill cost across filtered unranked sell orders.
///
/// Missing or insufficient parts never default to 0p (`available = false`, `total_cost_plat = None`).
pub fn fill_sell_cost(part_orders: &[MarketOrder], required_qty: u32) -> SellFillResult {
    let mut sells: Vec<&MarketOrder> = part_orders
        .iter()
        .filter(|o| o.order_type == OrderSide::Sell && o.visible && o.platinum > 0 && o.quantity > 0)
        .collect();
    sells.sort_by(|a, b| cmp_sell_asc(a, b));

    let available_sell_qty: i64 = sells.iter().map(|o| o.quantity).sum();
    let unit_min_sell_plat = sells.first().map(|o| o.platinum);

    if required_qty == 0 {
        return SellFillResult {
            available: true,
            unit_min_sell_plat,
            total_cost_plat: Some(0),
            available_sell_qty,
        };
    }

    let mut remaining = required_qty as i64;
    let mut total_cost = 0_i64;

    for order in sells {
        if remaining == 0 {
            break;
        }
        let pt = order.per_trade.max(1);
        let avail = order.quantity;
        let take = if pt > 1 {
            if remaining >= pt && avail >= pt {
                (remaining.min(avail) / pt) * pt
            } else {
                0
            }
        } else {
            remaining.min(avail)
        };
        if take > 0 {
            total_cost += take * order.platinum;
            remaining -= take;
        }
    }

    if remaining == 0 {
        SellFillResult {
            available: true,
            unit_min_sell_plat,
            total_cost_plat: Some(total_cost),
            available_sell_qty,
        }
    } else {
        SellFillResult {
            available: false,
            unit_min_sell_plat,
            total_cost_plat: None,
            available_sell_qty,
        }
    }
}

pub fn compute_spread_opportunities(
    store: &MarketStore,
    query: &SpreadQuery,
) -> Result<Vec<SpreadOpportunity>> {
    let catalog_map = store.get_catalog_map()?;
    let watchlist_set = if query.watchlist_only {
        Some(store.watchlist_url_set()?)
    } else {
        None
    };
    let (fetches, orders_by_item) = store.load_all_orders()?;
    let stats_48h = store.load_latest_48h_stats()?;

    Ok(compute_spread_opportunities_from_data(
        &orders_by_item,
        &fetches,
        &catalog_map,
        watchlist_set.as_ref(),
        &stats_48h,
        query,
    ))
}

pub fn compute_spread_opportunities_from_data(
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    watchlist_set: Option<&HashSet<String>>,
    stats_48h: &HashMap<(String, i64), (Option<i64>, Option<f64>)>,
    query: &SpreadQuery,
) -> Vec<SpreadOpportunity> {
    let tag_filter = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let text_filter = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let min_orders = query.min_orders.max(1);

    let mut groups: BTreeMap<VariantKey, Vec<MarketOrder>> = BTreeMap::new();

    for (url_name, orders) in orders_by_item {
        if let Some(wl) = watchlist_set
            && !wl.contains(url_name)
        {
            continue;
        }
        let cat = catalog_map.get(url_name);
        let item_name = cat
            .map(|c| c.item_name.as_str())
            .unwrap_or(url_name.as_str());
        let tags = cat.map(|c| c.tags.as_slice()).unwrap_or(&[]);

        if let Some(req_tag) = tag_filter
            && !tags.iter().any(|t| t.eq_ignore_ascii_case(req_tag))
        {
            continue;
        }
        if let Some(ref q) = text_filter
            && !item_name.to_lowercase().contains(q)
            && !url_name.to_lowercase().contains(q)
        {
            continue;
        }

        let filtered = filter_orders(orders, query.status);
        for order in filtered {
            if order.per_trade > 1 {
                continue;
            }
            let key = VariantKey {
                url_name: url_name.clone(),
                rank: order.rank,
                subtype: order
                    .subtype
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                amber_stars: order.amber_stars,
                cyan_stars: order.cyan_stars,
            };
            groups.entry(key).or_default().push(order);
        }
    }

    let mut opportunities = Vec::new();

    for (key, group_orders) in groups {
        let mut buys: Vec<MarketOrder> = group_orders
            .iter()
            .filter(|o| o.order_type == OrderSide::Buy)
            .cloned()
            .collect();
        let mut sells: Vec<MarketOrder> = group_orders
            .iter()
            .filter(|o| o.order_type == OrderSide::Sell)
            .cloned()
            .collect();

        if buys.len() < min_orders || sells.len() < min_orders {
            continue;
        }

        buys.sort_by(cmp_buy_desc);
        sells.sort_by(cmp_sell_asc);

        let best_buy = buys[0].platinum;
        let best_sell = sells[0].platinum;
        let second_buy = buys.get(1).map(|o| o.platinum);
        let second_sell = sells.get(1).map(|o| o.platinum);

        let spread_plat = best_sell - best_buy;
        let executable_spread_plat = (best_sell - 1) - (best_buy + 1);
        let roi_pct = ((spread_plat as f64) / (best_buy as f64)) * 100.0;

        if spread_plat < query.min_profit || roi_pct < query.min_roi {
            continue;
        }

        let buy_order_count = buys.len();
        let sell_order_count = sells.len();
        let buy_quantity: i64 = buys.iter().map(|o| o.quantity).sum();
        let sell_quantity: i64 = sells.iter().map(|o| o.quantity).sum();

        let (volume_48h, avg_price_48h) = stats_48h
            .get(&(key.url_name.clone(), key.rank))
            .copied()
            .unwrap_or((None, None));

        let outlier_warning =
            second_sell.is_some_and(|s2| (s2 - best_sell) as f64 > (best_sell as f64) * 0.30);
        let liquidity_score = (buy_order_count.min(sell_order_count) as f64)
            * (1.0 + (volume_48h.unwrap_or(0).max(0) as f64).ln_1p());

        let cat = catalog_map.get(&key.url_name);
        let item_name = cat
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| key.url_name.clone());
        let tags = cat.map(|c| c.tags.clone()).unwrap_or_default();
        let v_label = variant_label(
            key.rank,
            key.subtype.as_deref(),
            key.amber_stars,
            key.cyan_stars,
        );

        opportunities.push(SpreadOpportunity {
            url_name: key.url_name.clone(),
            item_name,
            rank: key.rank,
            subtype: key.subtype,
            amber_stars: key.amber_stars,
            cyan_stars: key.cyan_stars,
            variant_label: v_label,
            tags,
            best_buy,
            best_sell,
            second_buy,
            second_sell,
            spread_plat,
            executable_spread_plat,
            roi_pct,
            buy_order_count,
            sell_order_count,
            buy_quantity,
            sell_quantity,
            volume_48h,
            avg_price_48h,
            outlier_warning,
            liquidity_score,
            fetched_at: fetches.get(&key.url_name).copied(),
        });
    }

    opportunities.sort_by(|a, b| {
        let primary = match query.sort {
            SpreadSort::Profit => b.spread_plat.cmp(&a.spread_plat),
            SpreadSort::Roi => b.roi_pct.total_cmp(&a.roi_pct),
            SpreadSort::Liquidity => b.liquidity_score.total_cmp(&a.liquidity_score),
            SpreadSort::Volume => b.volume_48h.unwrap_or(0).cmp(&a.volume_48h.unwrap_or(0)),
        };
        primary
            .then_with(|| b.roi_pct.total_cmp(&a.roi_pct))
            .then_with(|| b.sell_order_count.cmp(&a.sell_order_count))
            .then_with(|| a.url_name.cmp(&b.url_name))
            .then_with(|| a.rank.cmp(&b.rank))
            .then_with(|| a.subtype.cmp(&b.subtype))
            .then_with(|| a.amber_stars.cmp(&b.amber_stars))
            .then_with(|| a.cyan_stars.cmp(&b.cyan_stars))
    });

    if query.limit > 0 && opportunities.len() > query.limit {
        opportunities.truncate(query.limit);
    }

    opportunities
}

pub fn compute_arbitrage_opportunities(
    store: &MarketStore,
    query: &ArbitrageQuery,
) -> Result<Vec<SetArbitrageOpportunity>> {
    let set_parts = store.list_all_set_parts()?;
    let catalog_map = store.get_catalog_map()?;
    let watchlist_set = if query.watchlist_only {
        Some(store.watchlist_url_set()?)
    } else {
        None
    };
    let (fetches, orders_by_item) = store.load_all_orders()?;

    Ok(compute_arbitrage_opportunities_from_data(
        &set_parts,
        &orders_by_item,
        &fetches,
        &catalog_map,
        watchlist_set.as_ref(),
        query,
    ))
}

pub fn compute_arbitrage_opportunities_from_data(
    set_parts: &BTreeMap<String, Vec<SetPart>>,
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    watchlist_set: Option<&HashSet<String>>,
    query: &ArbitrageQuery,
) -> Vec<SetArbitrageOpportunity> {
    let text_filter = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    let mut opportunities = Vec::new();

    for (set_url_name, parts) in set_parts {
        if parts.is_empty() {
            continue;
        }
        if let Some(wl) = watchlist_set
            && !wl.contains(set_url_name)
        {
            continue;
        }

        let set_name = catalog_map
            .get(set_url_name)
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| set_url_name.clone());

        if let Some(ref q) = text_filter
            && !set_name.to_lowercase().contains(q)
            && !set_url_name.to_lowercase().contains(q)
        {
            continue;
        }

        let set_orders: Vec<MarketOrder> = orders_by_item
            .get(set_url_name)
            .map(|raw| {
                filter_orders(raw, query.status)
                    .into_iter()
                    .filter(is_unranked_order)
                    .collect()
            })
            .unwrap_or_default();

        let mut set_sells: Vec<&MarketOrder> = set_orders
            .iter()
            .filter(|o| o.order_type == OrderSide::Sell)
            .collect();
        set_sells.sort_by(|a, b| cmp_sell_asc(a, b));

        let mut set_buys: Vec<&MarketOrder> = set_orders
            .iter()
            .filter(|o| o.order_type == OrderSide::Buy)
            .collect();
        set_buys.sort_by(|a, b| cmp_buy_desc(a, b));

        let set_best_sell = set_sells.first().map(|o| o.platinum);
        let set_best_buy = set_buys.first().map(|o| o.platinum);

        let mut missing_parts = Vec::new();
        let mut breakdowns = Vec::with_capacity(parts.len());
        let mut total_fill_cost = 0_i64;
        let mut bid_cost_sum = 0_i64;
        let mut all_parts_have_bid = true;
        let mut max_part_fetch: Option<i64> = None;

        for part in parts {
            if let Some(ts) = fetches.get(&part.part_url_name).copied() {
                max_part_fetch = Some(max_part_fetch.map_or(ts, |m| m.max(ts)));
            }
            let part_orders: Vec<MarketOrder> = orders_by_item
                .get(&part.part_url_name)
                .map(|raw| {
                    filter_orders(raw, query.status)
                        .into_iter()
                        .filter(is_unranked_order)
                        .collect()
                })
                .unwrap_or_default();

            let fill = fill_sell_cost(&part_orders, part.quantity);
            let mut part_buys: Vec<&MarketOrder> = part_orders
                .iter()
                .filter(|o| o.order_type == OrderSide::Buy)
                .collect();
            part_buys.sort_by(|a, b| cmp_buy_desc(a, b));
            let best_buy_plat = part_buys.first().map(|o| o.platinum);

            if let Some(b) = best_buy_plat {
                bid_cost_sum += (part.quantity as i64) * b;
            } else {
                all_parts_have_bid = false;
            }

            if fill.available {
                if let Some(c) = fill.total_cost_plat {
                    total_fill_cost += c;
                }
            } else {
                missing_parts.push(part.part_url_name.clone());
            }

            breakdowns.push(ArbitragePartBreakdown {
                part_url_name: part.part_url_name.clone(),
                part_name: part.part_name.clone(),
                quantity: part.quantity,
                unit_min_sell_plat: fill.unit_min_sell_plat,
                total_cost_plat: fill.total_cost_plat,
                available_sell_qty: fill.available_sell_qty,
                best_buy_plat,
                available: fill.available,
            });
        }

        let complete = missing_parts.is_empty();
        let parts_bid_cost_plat = if all_parts_have_bid {
            Some(bid_cost_sum)
        } else {
            None
        };

        let (parts_buy_cost_plat, profit_plat, roi_pct, instant_profit_plat, instant_roi_pct) =
            if complete {
                let cost = total_fill_cost;
                let profit = set_best_sell.map(|s| s - cost);
                let roi = profit.map(|p| {
                    if cost > 0 {
                        (p as f64 / cost as f64) * 100.0
                    } else {
                        0.0
                    }
                });
                let inst_profit = set_best_buy.map(|b| b - cost);
                let inst_roi = inst_profit.map(|p| {
                    if cost > 0 {
                        (p as f64 / cost as f64) * 100.0
                    } else {
                        0.0
                    }
                });
                (Some(cost), profit, roi, inst_profit, inst_roi)
            } else {
                (None, None, None, None, None)
            };

        if complete {
            let passes = match query.sort {
                ArbitrageSort::InstantProfit => {
                    instant_profit_plat.is_some_and(|p| p >= query.min_profit)
                        && instant_roi_pct.is_some_and(|r| r >= query.min_roi)
                }
                ArbitrageSort::Profit | ArbitrageSort::Roi => {
                    profit_plat.is_some_and(|p| p >= query.min_profit)
                        && roi_pct.is_some_and(|r| r >= query.min_roi)
                }
            };
            if !passes {
                continue;
            }
        } else if !query.include_incomplete {
            continue;
        }

        let fetched_at = fetches.get(set_url_name).copied().or(max_part_fetch);

        opportunities.push(SetArbitrageOpportunity {
            set_url_name: set_url_name.clone(),
            set_name,
            complete,
            parts_buy_cost_plat,
            parts_bid_cost_plat,
            set_best_sell,
            set_best_buy,
            profit_plat,
            roi_pct,
            instant_profit_plat,
            instant_roi_pct,
            missing_parts,
            parts: breakdowns,
            fetched_at,
        });
    }

    opportunities.sort_by(|a, b| {
        b.complete
            .cmp(&a.complete)
            .then_with(|| match query.sort {
                ArbitrageSort::Profit => cmp_opt_i64_desc(a.profit_plat, b.profit_plat)
                    .then_with(|| cmp_opt_f64_desc(a.roi_pct, b.roi_pct)),
                ArbitrageSort::Roi => cmp_opt_f64_desc(a.roi_pct, b.roi_pct)
                    .then_with(|| cmp_opt_i64_desc(a.profit_plat, b.profit_plat)),
                ArbitrageSort::InstantProfit => {
                    cmp_opt_i64_desc(a.instant_profit_plat, b.instant_profit_plat)
                        .then_with(|| cmp_opt_f64_desc(a.instant_roi_pct, b.instant_roi_pct))
                }
            })
            .then_with(|| cmp_opt_i64_desc(a.instant_profit_plat, b.instant_profit_plat))
            .then_with(|| cmp_opt_i64_desc(a.profit_plat, b.profit_plat))
            .then_with(|| a.set_url_name.cmp(&b.set_url_name))
    });

    if query.limit > 0 && opportunities.len() > query.limit {
        opportunities.truncate(query.limit);
    }

    opportunities
}

fn cmp_opt_i64_desc(a: Option<i64>, b: Option<i64>) -> Ordering {
    match (a, b) {
        (Some(av), Some(bv)) => bv.cmp(&av),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn cmp_opt_f64_desc(a: Option<f64>, b: Option<f64>) -> Ordering {
    match (a, b) {
        (Some(av), Some(bv)) => bv.total_cmp(&av),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}
