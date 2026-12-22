use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::Result;
use crate::catalysts::match_recurrence_hints;
use crate::models::{
    AnalyticsQuery, ArbitragePartBreakdown, ArbitrageQuery, ArbitrageSort, AyatanEndoEntry,
    CatalogItem, DucatEfficiencyEntry, MarketOrder, ModRarity, MultiUnitSpreadMetrics, OnlineScope,
    OrderSide, RankUpgradeOpportunity, RankUpgradeQuery, RecurrenceStatus, RelicRefinementSpread,
    SetArbitrageOpportunity, SetPart, SpreadOpportunity, SpreadQuery, SpreadSort,
};
use crate::store::{MarketStore, epoch_now};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct VariantKey {
    url_name: String,
    rank: i64,
    subtype: Option<String>,
    amber_stars: Option<i64>,
    cyan_stars: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SellFillResult {
    pub available: bool,
    pub unit_min_sell_plat: Option<i64>,
    pub total_cost_plat: Option<i64>,
    pub available_sell_qty: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuyFillResult {
    pub available: bool,
    pub unit_max_buy_plat: Option<i64>,
    pub total_revenue_plat: Option<i64>,
    pub available_buy_qty: i64,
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

/// Exact multi-quantity bid-side liquidation revenue across filtered buy orders.
///
/// Mirrors `fill_sell_cost` semantics including `per_trade` step validation.
pub fn fill_buy_revenue(orders: &[MarketOrder], required_qty: u32) -> BuyFillResult {
    let mut buys: Vec<&MarketOrder> = orders
        .iter()
        .filter(|o| o.order_type == OrderSide::Buy && o.visible && o.platinum > 0 && o.quantity > 0)
        .collect();
    buys.sort_by(|a, b| cmp_buy_desc(a, b));

    let available_buy_qty: i64 = buys.iter().map(|o| o.quantity).sum();
    let unit_max_buy_plat = buys.first().map(|o| o.platinum);

    if required_qty == 0 {
        return BuyFillResult {
            available: true,
            unit_max_buy_plat,
            total_revenue_plat: Some(0),
            available_buy_qty,
        };
    }

    let mut remaining = required_qty as i64;
    let mut total_rev = 0_i64;

    for order in buys {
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
            total_rev += take * order.platinum;
            remaining -= take;
        }
    }

    if remaining == 0 {
        BuyFillResult {
            available: true,
            unit_max_buy_plat,
            total_revenue_plat: Some(total_rev),
            available_buy_qty,
        }
    } else {
        BuyFillResult {
            available: false,
            unit_max_buy_plat,
            total_revenue_plat: None,
            available_buy_qty,
        }
    }
}

fn compute_multi_unit_metrics(
    group_orders: &[MarketOrder],
    best_buy: i64,
    best_sell: i64,
    spread_plat: i64,
    target_qty: u32,
) -> Vec<MultiUnitSpreadMetrics> {
    let mut qtys = vec![1_u32, 2, 5];
    if target_qty > 1 && !qtys.contains(&target_qty) {
        qtys.push(target_qty);
        qtys.sort_unstable();
    }

    qtys.into_iter()
        .map(|qty_u32| {
            let buy_fill = fill_buy_revenue(group_orders, qty_u32);
            let sell_fill = fill_sell_cost(group_orders, qty_u32);
            if buy_fill.available && sell_fill.available {
                let bid_rev = buy_fill.total_revenue_plat.unwrap_or(0);
                let ask_cost = sell_fill.total_cost_plat.unwrap_or(0);
                let q = qty_u32 as i64;
                let bid_slippage = (best_buy * q) - bid_rev;
                let ask_slippage = ask_cost - (best_sell * q);
                let total_slippage = bid_slippage + ask_slippage;
                let slippage_adjusted = (spread_plat * q) - total_slippage;
                let executable = slippage_adjusted - (2 * q);
                let avg_per_unit = slippage_adjusted as f64 / q as f64;
                MultiUnitSpreadMetrics {
                    qty: qty_u32,
                    available: true,
                    bid_revenue_plat: Some(bid_rev),
                    ask_cost_plat: Some(ask_cost),
                    total_slippage_plat: Some(total_slippage),
                    slippage_adjusted_spread_plat: Some(slippage_adjusted),
                    executable_spread_plat: Some(executable),
                    avg_spread_per_unit: Some(avg_per_unit),
                }
            } else {
                MultiUnitSpreadMetrics {
                    qty: qty_u32,
                    available: false,
                    bid_revenue_plat: buy_fill.total_revenue_plat,
                    ask_cost_plat: sell_fill.total_cost_plat,
                    total_slippage_plat: None,
                    slippage_adjusted_spread_plat: None,
                    executable_spread_plat: None,
                    avg_spread_per_unit: None,
                }
            }
        })
        .collect()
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
    let stats_90d = store.load_latest_90d_stats()?;
    let catalyst_statuses = store.load_catalyst_statuses(epoch_now())?;

    Ok(compute_spread_opportunities_from_data_with_context(
        &orders_by_item,
        &fetches,
        &catalog_map,
        watchlist_set.as_ref(),
        &stats_48h,
        &stats_90d,
        &catalyst_statuses,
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
    compute_spread_opportunities_from_data_with_context(
        orders_by_item,
        fetches,
        catalog_map,
        watchlist_set,
        stats_48h,
        &HashMap::new(),
        &[],
        query,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compute_spread_opportunities_from_data_with_context(
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    watchlist_set: Option<&HashSet<String>>,
    stats_48h: &HashMap<(String, i64), (Option<i64>, Option<f64>)>,
    stats_90d: &HashMap<(String, i64), Option<f64>>,
    catalyst_statuses: &[RecurrenceStatus],
    query: &SpreadQuery,
) -> Vec<SpreadOpportunity> {
    let target_qty = query.qty.clamp(1, 50);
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

        let multi_unit =
            compute_multi_unit_metrics(&group_orders, best_buy, best_sell, spread_plat, target_qty);

        if target_qty == 1 {
            if spread_plat < query.min_profit || roi_pct < query.min_roi {
                continue;
            }
        } else {
            let Some(m) = multi_unit.iter().find(|m| m.qty == target_qty) else {
                continue;
            };
            if !m.available {
                continue;
            }
            let Some(avg_unit) = m.avg_spread_per_unit else {
                continue;
            };
            let roi_q = (avg_unit / best_buy as f64) * 100.0;
            if avg_unit < query.min_profit as f64 || roi_q < query.min_roi {
                continue;
            }
        }

        let buy_order_count = buys.len();
        let sell_order_count = sells.len();
        let buy_quantity: i64 = buys.iter().map(|o| o.quantity).sum();
        let sell_quantity: i64 = sells.iter().map(|o| o.quantity).sum();

        let (volume_48h, avg_price_48h) = stats_48h
            .get(&(key.url_name.clone(), key.rank))
            .copied()
            .unwrap_or((None, None));

        let avg_price_90d = stats_90d
            .get(&(key.url_name.clone(), key.rank))
            .copied()
            .flatten()
            .filter(|v| v.is_finite() && *v > 0.0);
        let price_vs_90d_pct =
            avg_price_90d.map(|avg_90d| ((best_sell as f64 - avg_90d) / avg_90d) * 100.0);
        let trend_delta_pct = match (
            avg_price_48h.filter(|v| v.is_finite()),
            avg_price_90d,
        ) {
            (Some(avg_48h), Some(avg_90d)) => Some(((avg_48h - avg_90d) / avg_90d) * 100.0),
            _ => None,
        };

        let outlier_warning =
            second_sell.is_some_and(|s2| (s2 - best_sell) as f64 > (best_sell as f64) * 0.30);
        let liquidity_score = (buy_order_count.min(sell_order_count) as f64)
            * (1.0 + (volume_48h.unwrap_or(0).max(0) as f64).ln_1p());

        let cat = catalog_map.get(&key.url_name);
        let item_name = cat
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| key.url_name.clone());
        let tags = cat.map(|c| c.tags.clone()).unwrap_or_default();
        let recurrence_hints = match_recurrence_hints(&key.url_name, &tags, catalyst_statuses);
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
            multi_unit,
            avg_price_90d,
            price_vs_90d_pct,
            trend_delta_pct,
            recurrence_hints,
        });
    }

    opportunities.sort_by(|a, b| {
        let primary = if target_qty > 1 {
            let a_m = a.multi_unit.iter().find(|m| m.qty == target_qty);
            let b_m = b.multi_unit.iter().find(|m| m.qty == target_qty);
            match query.sort {
                SpreadSort::Profit => cmp_opt_i64_desc(
                    a_m.and_then(|m| m.slippage_adjusted_spread_plat),
                    b_m.and_then(|m| m.slippage_adjusted_spread_plat),
                ),
                SpreadSort::Roi => {
                    let a_roi = a_m
                        .and_then(|m| m.avg_spread_per_unit)
                        .map(|u| (u / a.best_buy as f64) * 100.0);
                    let b_roi = b_m
                        .and_then(|m| m.avg_spread_per_unit)
                        .map(|u| (u / b.best_buy as f64) * 100.0);
                    cmp_opt_f64_desc(a_roi, b_roi)
                }
                SpreadSort::Liquidity => b.liquidity_score.total_cmp(&a.liquidity_score),
                SpreadSort::Volume => b.volume_48h.unwrap_or(0).cmp(&a.volume_48h.unwrap_or(0)),
            }
        } else {
            match query.sort {
                SpreadSort::Profit => b.spread_plat.cmp(&a.spread_plat),
                SpreadSort::Roi => b.roi_pct.total_cmp(&a.roi_pct),
                SpreadSort::Liquidity => b.liquidity_score.total_cmp(&a.liquidity_score),
                SpreadSort::Volume => b.volume_48h.unwrap_or(0).cmp(&a.volume_48h.unwrap_or(0)),
            }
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
    let catalyst_statuses = store.load_catalyst_statuses(epoch_now())?;

    Ok(compute_arbitrage_opportunities_from_data_with_context(
        &set_parts,
        &orders_by_item,
        &fetches,
        &catalog_map,
        watchlist_set.as_ref(),
        &catalyst_statuses,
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
    compute_arbitrage_opportunities_from_data_with_context(
        set_parts,
        orders_by_item,
        fetches,
        catalog_map,
        watchlist_set,
        &[],
        query,
    )
}

pub fn compute_arbitrage_opportunities_from_data_with_context(
    set_parts: &BTreeMap<String, Vec<SetPart>>,
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    watchlist_set: Option<&HashSet<String>>,
    catalyst_statuses: &[RecurrenceStatus],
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
        let set_tags = catalog_map
            .get(set_url_name)
            .map(|c| c.tags.as_slice())
            .unwrap_or(&[]);
        let recurrence_hints = match_recurrence_hints(set_url_name, set_tags, catalyst_statuses);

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
            recurrence_hints,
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

// ---- P1.1: Mod-Rank Upgrade Simulator ----

pub fn infer_mod_rarity(item: &CatalogItem) -> ModRarity {
    let has_tag = |needle: &str| item.tags.iter().any(|t| t.eq_ignore_ascii_case(needle));

    if has_tag("legendary") || has_tag("primed") || has_tag("umbral") || has_tag("archon") {
        return ModRarity::Legendary;
    }
    if has_tag("rare") || has_tag("galvanized") || has_tag("corrupted") || has_tag("nightmare") {
        return ModRarity::Rare;
    }
    if has_tag("uncommon") {
        return ModRarity::Uncommon;
    }
    if has_tag("common") {
        return ModRarity::Common;
    }

    let name_lower = item.item_name.trim().to_ascii_lowercase();
    if name_lower.starts_with("primed ")
        || name_lower.starts_with("umbral ")
        || name_lower.starts_with("archon ")
    {
        ModRarity::Legendary
    } else {
        // Includes "galvanized " and default fallback rarity.
        ModRarity::Rare
    }
}

pub fn mod_upgrade_cost(rarity: ModRarity, target_rank: i64) -> (i64, i64) {
    let r = target_rank.clamp(0, 10) as u32;
    let factor = (1_i64 << r) - 1;
    match rarity {
        ModRarity::Common => (10 * factor, 483 * factor),
        ModRarity::Uncommon => (20 * factor, 966 * factor),
        ModRarity::Rare => (30 * factor, 1449 * factor),
        ModRarity::Legendary => (40 * factor, 1932 * factor),
    }
}

fn is_eligible_mod_catalog(cat: &CatalogItem) -> bool {
    let has_mod = cat.tags.iter().any(|t| t.eq_ignore_ascii_case("mod"));
    if !has_mod {
        return false;
    }
    let excluded = cat.tags.iter().any(|t| {
        t.eq_ignore_ascii_case("arcane_enhancement")
            || t.eq_ignore_ascii_case("arcane")
            || t.eq_ignore_ascii_case("set")
            || t.eq_ignore_ascii_case("relic")
    });
    !excluded
}

pub fn compute_rank_upgrade_opportunities(
    store: &MarketStore,
    query: &RankUpgradeQuery,
) -> Result<Vec<RankUpgradeOpportunity>> {
    let catalog_map = store.get_catalog_map()?;
    let watchlist_set = if query.watchlist_only {
        Some(store.watchlist_url_set()?)
    } else {
        None
    };
    let (fetches, orders_by_item) = store.load_all_orders()?;

    Ok(compute_rank_upgrade_opportunities_from_data(
        &orders_by_item,
        &fetches,
        &catalog_map,
        watchlist_set.as_ref(),
        query,
    ))
}

pub fn compute_rank_upgrade_opportunities_from_data(
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    watchlist_set: Option<&HashSet<String>>,
    query: &RankUpgradeQuery,
) -> Vec<RankUpgradeOpportunity> {
    let text_filter = query
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let endo_val = if query.endo_plat_per_1k.is_finite() {
        query.endo_plat_per_1k.max(0.0)
    } else {
        0.0
    };

    let mut opportunities = Vec::new();

    for (url_name, orders) in orders_by_item {
        if let Some(wl) = watchlist_set
            && !wl.contains(url_name)
        {
            continue;
        }

        let cat = catalog_map.get(url_name);
        if let Some(c) = cat
            && !is_eligible_mod_catalog(c)
        {
            continue;
        }

        let item_name = cat
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| url_name.clone());

        if let Some(ref q) = text_filter
            && !item_name.to_lowercase().contains(q)
            && !url_name.to_lowercase().contains(q)
        {
            continue;
        }

        let filtered: Vec<MarketOrder> = filter_orders(orders, query.status)
            .into_iter()
            .filter(|o| o.per_trade <= 1 && o.rank >= 0)
            .collect();
        if filtered.is_empty() {
            continue;
        }

        let max_rank = if let Some(c) = cat {
            match c.max_rank.filter(|&mr| mr > 0) {
                Some(mr) => mr,
                None => match filtered.iter().map(|o| o.rank).max().filter(|&r| r > 0) {
                    Some(r) => r,
                    None => continue,
                },
            }
        } else {
            let inferred = filtered.iter().map(|o| o.rank).max().unwrap_or(0);
            if inferred != 10 {
                continue;
            }
            inferred
        };

        let rarity = match cat {
            Some(c) => infer_mod_rarity(c),
            None => {
                let lower = url_name.to_ascii_lowercase();
                if lower.starts_with("primed_")
                    || lower.starts_with("umbral_")
                    || lower.starts_with("archon_")
                {
                    ModRarity::Legendary
                } else {
                    ModRarity::Rare
                }
            }
        };

        if query.rarity.is_some_and(|r| r != rarity) {
            continue;
        }

        let mut r0_sells: Vec<&MarketOrder> = filtered
            .iter()
            .filter(|o| o.rank == 0 && o.order_type == OrderSide::Sell)
            .collect();
        let mut r0_buys: Vec<&MarketOrder> = filtered
            .iter()
            .filter(|o| o.rank == 0 && o.order_type == OrderSide::Buy)
            .collect();
        let mut rmax_sells: Vec<&MarketOrder> = filtered
            .iter()
            .filter(|o| o.rank == max_rank && o.order_type == OrderSide::Sell)
            .collect();
        let mut rmax_buys: Vec<&MarketOrder> = filtered
            .iter()
            .filter(|o| o.rank == max_rank && o.order_type == OrderSide::Buy)
            .collect();

        if r0_sells.is_empty() || rmax_sells.is_empty() {
            continue;
        }

        r0_sells.sort_by(|a, b| cmp_sell_asc(a, b));
        r0_buys.sort_by(|a, b| cmp_buy_desc(a, b));
        rmax_sells.sort_by(|a, b| cmp_sell_asc(a, b));
        rmax_buys.sort_by(|a, b| cmp_buy_desc(a, b));

        let rank_0_buy = r0_sells[0].platinum;
        let rank_0_bid = r0_buys.first().map(|o| o.platinum);
        let rank_max_sell = rmax_sells[0].platinum;
        let rank_max_bid = rmax_buys.first().map(|o| o.platinum);

        let gross_margin_plat = rank_max_sell - rank_0_buy;
        let instant_margin_plat = rank_max_bid.map(|b| b - rank_0_buy);
        let (endo_cost, credit_cost) = mod_upgrade_cost(rarity, max_rank);
        let endo_k = endo_cost as f64 / 1000.0;
        let net_margin_plat = gross_margin_plat as f64 - endo_k * endo_val;

        if net_margin_plat < query.min_profit as f64 {
            continue;
        }

        let plat_per_1k_endo = if endo_cost > 0 {
            gross_margin_plat as f64 / endo_k
        } else {
            0.0
        };
        let instant_plat_per_1k_endo = instant_margin_plat.map(|im| {
            if endo_cost > 0 {
                im as f64 / endo_k
            } else {
                0.0
            }
        });

        opportunities.push(RankUpgradeOpportunity {
            url_name: url_name.clone(),
            item_name,
            rarity,
            max_rank,
            rank_0_buy,
            rank_0_bid,
            rank_max_sell,
            rank_max_bid,
            gross_margin_plat,
            instant_margin_plat,
            endo_cost,
            credit_cost,
            net_margin_plat,
            plat_per_1k_endo,
            instant_plat_per_1k_endo,
            rank_0_sell_count: r0_sells.len(),
            rank_max_sell_count: rmax_sells.len(),
            rank_max_buy_count: rmax_buys.len(),
            fetched_at: fetches.get(url_name).copied(),
        });
    }

    opportunities.sort_by(|a, b| {
        b.plat_per_1k_endo
            .total_cmp(&a.plat_per_1k_endo)
            .then_with(|| b.gross_margin_plat.cmp(&a.gross_margin_plat))
            .then_with(|| a.url_name.cmp(&b.url_name))
    });

    if query.limit > 0 && opportunities.len() > query.limit {
        opportunities.truncate(query.limit);
    }

    opportunities
}

// ---- P2.1: Ducats / Plat, Ayatan Endo / Plat, Void Relic Refinements ----

pub fn compute_ducat_efficiency(
    store: &MarketStore,
    query: &AnalyticsQuery,
) -> Result<Vec<DucatEfficiencyEntry>> {
    let set_parts = store.list_all_set_parts()?;
    let catalog_map = store.get_catalog_map()?;
    let (fetches, orders_by_item) = store.load_all_orders()?;

    Ok(compute_ducat_efficiency_from_data(
        &set_parts,
        &orders_by_item,
        &fetches,
        &catalog_map,
        query,
    ))
}

pub fn compute_ducat_efficiency_from_data(
    set_parts: &BTreeMap<String, Vec<SetPart>>,
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    query: &AnalyticsQuery,
) -> Vec<DucatEfficiencyEntry> {
    let mut part_ducats: HashMap<String, (String, i64)> = HashMap::new();
    for parts in set_parts.values() {
        for part in parts {
            let Some(ducats) = part.ducats.filter(|&d| d > 0) else {
                continue;
            };
            part_ducats
                .entry(part.part_url_name.clone())
                .and_modify(|(name, best_d)| {
                    if ducats > *best_d {
                        *best_d = ducats;
                    }
                    if name.is_empty() && !part.part_name.is_empty() {
                        *name = part.part_name.clone();
                    }
                })
                .or_insert_with(|| (part.part_name.clone(), ducats));
        }
    }

    let mut entries = Vec::new();
    for (part_url_name, (part_name, ducats)) in part_ducats {
        let Some(raw_orders) = orders_by_item.get(&part_url_name) else {
            continue;
        };
        let mut sells: Vec<MarketOrder> = filter_orders(raw_orders, query.status)
            .into_iter()
            .filter(|o| o.order_type == OrderSide::Sell && o.per_trade <= 1 && is_unranked_order(o))
            .collect();
        if sells.is_empty() {
            continue;
        }
        sells.sort_by(cmp_sell_asc);

        let best_sell_plat = sells[0].platinum;
        let ducats_per_plat = ducats as f64 / best_sell_plat as f64;
        let plat_per_100_ducats = (best_sell_plat as f64 / ducats as f64) * 100.0;
        let sell_order_count = sells.len();
        let sell_quantity: i64 = sells.iter().map(|o| o.quantity).sum();

        let item_name = catalog_map
            .get(&part_url_name)
            .map(|c| c.item_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or(part_name);

        entries.push(DucatEfficiencyEntry {
            url_name: part_url_name.clone(),
            item_name,
            ducats,
            best_sell_plat,
            ducats_per_plat,
            plat_per_100_ducats,
            sell_order_count,
            sell_quantity,
            fetched_at: fetches.get(&part_url_name).copied(),
        });
    }

    entries.sort_by(|a, b| {
        b.ducats_per_plat
            .total_cmp(&a.ducats_per_plat)
            .then_with(|| b.ducats.cmp(&a.ducats))
            .then_with(|| a.url_name.cmp(&b.url_name))
    });

    if query.limit > 0 && entries.len() > query.limit {
        entries.truncate(query.limit);
    }

    entries
}

const AYATAN_TABLE: &[(&str, i64, i64, i64, i64)] = &[
    ("ayatan_anasa_sculpture", 2000, 3450, 2, 2),
    ("ayatan_orta_sculpture", 650, 2700, 1, 3),
    ("ayatan_vaya_sculpture", 400, 1800, 1, 2),
    ("ayatan_piv_sculpture", 350, 1725, 1, 2),
    ("ayatan_valana_sculpture", 300, 1575, 1, 2),
    ("ayatan_sah_sculpture", 300, 1500, 1, 2),
    ("ayatan_ayr_sculpture", 325, 1425, 0, 3),
    ("ayatan_zambuka_sculpture", 650, 2600, 1, 2),
    ("ayatan_hemakara_sculpture", 650, 2600, 1, 2),
    ("ayatan_kitha_sculpture", 750, 3000, 1, 2),
];

pub fn ayatan_endo_yield(slug: &str, amber: i64, cyan: i64) -> Option<i64> {
    let (_, empty_endo, full_endo, max_a, max_c) =
        AYATAN_TABLE.iter().copied().find(|(s, ..)| *s == slug)?;
    if amber < 0 || amber > max_a || cyan < 0 || cyan > max_c {
        return None;
    }
    if amber == 0 && cyan == 0 {
        return Some(empty_endo);
    }
    if amber == max_a && cyan == max_c {
        return Some(full_endo);
    }
    let denom = max_a * 2 + max_c;
    if denom <= 0 {
        return Some(empty_endo);
    }
    Some(empty_endo + ((full_endo - empty_endo) * (amber * 2 + cyan)) / denom)
}

pub fn compute_ayatan_endo(
    store: &MarketStore,
    query: &AnalyticsQuery,
) -> Result<Vec<AyatanEndoEntry>> {
    let catalog_map = store.get_catalog_map()?;
    let (fetches, orders_by_item) = store.load_all_orders()?;

    Ok(compute_ayatan_endo_from_data(
        &orders_by_item,
        &fetches,
        &catalog_map,
        query,
    ))
}

pub fn compute_ayatan_endo_from_data(
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    query: &AnalyticsQuery,
) -> Vec<AyatanEndoEntry> {
    let mut entries = Vec::new();

    for &(slug, ..) in AYATAN_TABLE {
        let Some(raw_orders) = orders_by_item.get(slug) else {
            continue;
        };
        let filtered: Vec<MarketOrder> = filter_orders(raw_orders, query.status)
            .into_iter()
            .filter(|o| {
                o.order_type == OrderSide::Sell
                    && o.per_trade <= 1
                    && (o.amber_stars.is_some() || o.cyan_stars.is_some())
            })
            .collect();

        let mut by_stars: BTreeMap<(i64, i64), Vec<MarketOrder>> = BTreeMap::new();
        for o in filtered {
            let a = o.amber_stars.unwrap_or(0);
            let c = o.cyan_stars.unwrap_or(0);
            if ayatan_endo_yield(slug, a, c).is_some() {
                by_stars.entry((a, c)).or_default().push(o);
            }
        }

        let item_name = catalog_map
            .get(slug)
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| slug.to_string());

        for ((amber_stars, cyan_stars), mut sells) in by_stars {
            let Some(endo_yield) = ayatan_endo_yield(slug, amber_stars, cyan_stars) else {
                continue;
            };
            sells.sort_by(cmp_sell_asc);
            let best_sell_plat = sells[0].platinum;
            let endo_per_plat = endo_yield as f64 / best_sell_plat as f64;
            let plat_per_1k_endo = (best_sell_plat as f64 / endo_yield as f64) * 1000.0;
            let sell_order_count = sells.len();
            let sell_quantity: i64 = sells.iter().map(|o| o.quantity).sum();

            entries.push(AyatanEndoEntry {
                url_name: slug.to_string(),
                item_name: item_name.clone(),
                amber_stars,
                cyan_stars,
                variant_label: format!("{amber_stars}A / {cyan_stars}C"),
                endo_yield,
                best_sell_plat,
                endo_per_plat,
                plat_per_1k_endo,
                sell_order_count,
                sell_quantity,
                fetched_at: fetches.get(slug).copied(),
            });
        }
    }

    entries.sort_by(|a, b| {
        b.endo_per_plat
            .total_cmp(&a.endo_per_plat)
            .then_with(|| b.endo_yield.cmp(&a.endo_yield))
            .then_with(|| a.url_name.cmp(&b.url_name))
            .then_with(|| a.amber_stars.cmp(&b.amber_stars))
            .then_with(|| a.cyan_stars.cmp(&b.cyan_stars))
    });

    if query.limit > 0 && entries.len() > query.limit {
        entries.truncate(query.limit);
    }

    entries
}

pub fn compute_relic_refinement_spreads(
    store: &MarketStore,
    query: &AnalyticsQuery,
) -> Result<Vec<RelicRefinementSpread>> {
    let catalog_map = store.get_catalog_map()?;
    let (fetches, orders_by_item) = store.load_all_orders()?;

    Ok(compute_relic_refinement_spreads_from_data(
        &orders_by_item,
        &fetches,
        &catalog_map,
        query,
    ))
}

pub fn compute_relic_refinement_spreads_from_data(
    orders_by_item: &HashMap<String, Vec<MarketOrder>>,
    fetches: &HashMap<String, i64>,
    catalog_map: &HashMap<String, CatalogItem>,
    query: &AnalyticsQuery,
) -> Vec<RelicRefinementSpread> {
    let mut entries = Vec::new();

    for (url_name, raw_orders) in orders_by_item {
        let cat = catalog_map.get(url_name);
        let is_relic = url_name.ends_with("_relic")
            || cat.is_some_and(|c| c.tags.iter().any(|t| t.eq_ignore_ascii_case("relic")));
        if !is_relic {
            continue;
        }

        let filtered: Vec<MarketOrder> = filter_orders(raw_orders, query.status)
            .into_iter()
            .filter(|o| o.per_trade <= 1)
            .collect();

        let mut intact_sells: Vec<&MarketOrder> = Vec::new();
        let mut intact_buys: Vec<&MarketOrder> = Vec::new();
        let mut radiant_sells: Vec<&MarketOrder> = Vec::new();
        let mut radiant_buys: Vec<&MarketOrder> = Vec::new();

        for o in &filtered {
            let Some(sub) = o.subtype.as_deref().map(str::trim) else {
                continue;
            };
            if sub.eq_ignore_ascii_case("intact") {
                match o.order_type {
                    OrderSide::Sell => intact_sells.push(o),
                    OrderSide::Buy => intact_buys.push(o),
                }
            } else if sub.eq_ignore_ascii_case("radiant") {
                match o.order_type {
                    OrderSide::Sell => radiant_sells.push(o),
                    OrderSide::Buy => radiant_buys.push(o),
                }
            }
        }

        if intact_sells.is_empty() || radiant_sells.is_empty() {
            continue;
        }

        intact_sells.sort_by(|a, b| cmp_sell_asc(a, b));
        intact_buys.sort_by(|a, b| cmp_buy_desc(a, b));
        radiant_sells.sort_by(|a, b| cmp_sell_asc(a, b));
        radiant_buys.sort_by(|a, b| cmp_buy_desc(a, b));

        let intact_best_sell = intact_sells[0].platinum;
        let intact_best_buy = intact_buys.first().map(|o| o.platinum);
        let radiant_best_sell = radiant_sells[0].platinum;
        let radiant_best_buy = radiant_buys.first().map(|o| o.platinum);
        let refinement_spread_plat = radiant_best_sell - intact_best_sell;
        let instant_refinement_spread_plat = radiant_best_buy.map(|b| b - intact_best_sell);
        let item_name = cat
            .map(|c| c.item_name.clone())
            .unwrap_or_else(|| url_name.clone());

        entries.push(RelicRefinementSpread {
            url_name: url_name.clone(),
            item_name,
            intact_best_buy,
            intact_best_sell,
            radiant_best_buy,
            radiant_best_sell,
            refinement_spread_plat,
            instant_refinement_spread_plat,
            plat_per_100_traces: refinement_spread_plat as f64,
            intact_sell_count: intact_sells.len(),
            radiant_sell_count: radiant_sells.len(),
            fetched_at: fetches.get(url_name).copied(),
        });
    }

    entries.sort_by(|a, b| {
        b.refinement_spread_plat
            .cmp(&a.refinement_spread_plat)
            .then_with(|| a.url_name.cmp(&b.url_name))
    });

    if query.limit > 0 && entries.len() > query.limit {
        entries.truncate(query.limit);
    }

    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::UserStatus;

    fn mk_order(id: &str, slug: &str, side: OrderSide, plat: i64, qty: i64) -> MarketOrder {
        MarketOrder {
            id: id.into(),
            url_name: slug.into(),
            order_type: side,
            platinum: plat,
            quantity: qty,
            per_trade: 1,
            rank: -1,
            subtype: None,
            amber_stars: None,
            cyan_stars: None,
            visible: true,
            user_status: UserStatus::InGame,
            ingame_name: format!("tenno_{id}"),
            platform: "pc".into(),
            crossplay: true,
            reputation: 1,
            updated_at: "2026-12-21T00:00:00Z".into(),
        }
    }

    #[test]
    fn test_fill_buy_revenue_and_per_trade() {
        let mut b1 = mk_order("b1", "x", OrderSide::Buy, 20, 4);
        b1.per_trade = 2;
        let b2 = mk_order("b2", "x", OrderSide::Buy, 15, 2);

        let r3 = fill_buy_revenue(&[b1.clone(), b2.clone()], 3);
        assert!(r3.available);
        assert_eq!(r3.unit_max_buy_plat, Some(20));
        assert_eq!(r3.total_revenue_plat, Some(2 * 20 + 15));
        assert_eq!(r3.available_buy_qty, 6);

        let r1_unavail = fill_buy_revenue(&[b1], 1);
        assert!(!r1_unavail.available);
        assert_eq!(r1_unavail.total_revenue_plat, None);
    }

    #[test]
    fn test_mod_upgrade_cost_and_rarity_inference() {
        assert_eq!(mod_upgrade_cost(ModRarity::Common, 10), (10_230, 494_109));
        assert_eq!(mod_upgrade_cost(ModRarity::Uncommon, 10), (20_460, 988_218));
        assert_eq!(mod_upgrade_cost(ModRarity::Rare, 10), (30_690, 1_482_327));
        assert_eq!(mod_upgrade_cost(ModRarity::Legendary, 10), (40_920, 1_976_436));

        let primed = CatalogItem {
            id: None,
            url_name: "primed_continuity".into(),
            item_name: "Primed Continuity".into(),
            thumb: None,
            tags: vec!["mod".into(), "primed".into()],
            max_rank: Some(10),
        };
        assert_eq!(infer_mod_rarity(&primed), ModRarity::Legendary);

        let corrupted = CatalogItem {
            id: None,
            url_name: "blind_rage".into(),
            item_name: "Blind Rage".into(),
            thumb: None,
            tags: vec!["mod".into(), "corrupted".into()],
            max_rank: Some(10),
        };
        assert_eq!(infer_mod_rarity(&corrupted), ModRarity::Rare);
    }

    #[test]
    fn test_ayatan_endo_yield_exact_sockets() {
        assert_eq!(ayatan_endo_yield("ayatan_anasa_sculpture", 0, 0), Some(2000));
        assert_eq!(ayatan_endo_yield("ayatan_anasa_sculpture", 2, 2), Some(3450));
        assert_eq!(ayatan_endo_yield("ayatan_anasa_sculpture", 1, 1), Some(2725));
        assert_eq!(ayatan_endo_yield("ayatan_ayr_sculpture", 0, 3), Some(1425));
        assert_eq!(ayatan_endo_yield("ayatan_ayr_sculpture", 1, 3), None);
        assert_eq!(ayatan_endo_yield("unknown_item", 0, 0), None);
    }
}
