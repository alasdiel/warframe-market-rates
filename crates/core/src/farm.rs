use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::models::{OnlineScope, OrderSide, UserStatus};
use crate::store::MarketStore;
use crate::trades::filter_orders;

/// A single drop entry inside a farm source (mission or activity).
#[derive(Debug, Clone, Serialize)]
pub struct FarmDropItem {
    pub url_name: String,
    pub item_name: String,
    pub chance_label: String,
    pub expected_per_hr: f64,
    pub best_sell_plat: Option<i64>,
    pub plat_contribution_per_hr: Option<f64>,
    pub volume_48h: Option<i64>,
}

/// Live-priced farming opportunity (0p upfront capital required).
#[derive(Debug, Clone, Serialize)]
pub struct FarmOpportunity {
    pub id: String,
    pub name: String,
    pub category: String,
    pub mode: String,
    pub pace_label: String,
    pub est_plat_per_hr: Option<f64>,
    pub priced_drops: usize,
    pub total_drops: usize,
    pub total_volume_48h: i64,
    pub avg_vs_90d_pct: Option<f64>,
    pub drops: Vec<FarmDropItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FarmResponse {
    pub scope: OnlineScope,
    pub items: Vec<FarmOpportunity>,
}

/// A single drop inside a Void Relic table.
#[derive(Debug, Clone, Serialize)]
pub struct RelicDropValue {
    pub url_name: String,
    pub item_name: String,
    pub rarity: String,
    pub rad_chance_pct: f64,
    pub best_sell_plat: Option<i64>,
    pub ev_contribution_plat: Option<f64>,
}

/// Intact sell price vs. Radiant expected drop value (100 Void Traces).
#[derive(Debug, Clone, Serialize)]
pub struct RelicEvEntry {
    pub url_name: String,
    pub name: String,
    pub era: String,
    pub intact_best_sell_plat: Option<i64>,
    pub radiant_ev_plat: Option<f64>,
    pub diff_plat: Option<f64>,
    pub priced_drops: usize,
    pub total_drops: usize,
    pub recommendation: String,
    pub drops: Vec<RelicDropValue>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RelicEvResponse {
    pub scope: OnlineScope,
    pub items: Vec<RelicEvEntry>,
}

/// Local manual/imported inventory entry (zero memory reading).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnedItemEntry {
    pub url_name: String,
    pub quantity: i64,
    pub updated_at: i64,
}

struct StaticFarmDrop {
    url_name: &'static str,
    item_name: &'static str,
    chance_label: &'static str,
    expected_per_hr: f64,
    required_rank: Option<i64>,
    required_subtype: Option<&'static str>,
}

struct StaticFarmSource {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    mode: &'static str,
    pace_label: &'static str,
    drops: &'static [StaticFarmDrop],
}

struct StaticRelicDrop {
    url_name: &'static str,
    item_name: &'static str,
    rarity: &'static str,
    rad_chance: f64,
}

struct StaticRelicDef {
    url_name: &'static str,
    name: &'static str,
    era: &'static str,
    drops: &'static [StaticRelicDrop],
}

const FARM_SOURCES: &[StaticFarmSource] = &[
    StaticFarmSource {
        id: "zariman_cascade",
        name: "Thrax Cascade",
        category: "arcane",
        mode: "Zariman",
        pace_label: "40m",
        drops: &[
            StaticFarmDrop {
                url_name: "molt_augmented",
                item_name: "Molt Augmented",
                chance_label: "R0",
                expected_per_hr: 1.8,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "molt_efficiency",
                item_name: "Molt Efficiency",
                chance_label: "R0",
                expected_per_hr: 1.4,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "eternal_eradicate",
                item_name: "Eternal Eradicate",
                chance_label: "R0",
                expected_per_hr: 1.2,
                required_rank: Some(0),
                required_subtype: None,
            },
        ],
    },
    StaticFarmSource {
        id: "deimos_vaults",
        name: "Deimos Vaults",
        category: "mod",
        mode: "Capture",
        pace_label: "3m / run",
        drops: &[
            StaticFarmDrop {
                url_name: "blind_rage",
                item_name: "Blind Rage",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "transient_fortitude",
                item_name: "Transient Fortitude",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "overextended",
                item_name: "Overextended",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "narrow_minded",
                item_name: "Narrow Minded",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
                required_subtype: None,
            },
        ],
    },
    StaticFarmSource {
        id: "arbitrations",
        name: "Arbitrations",
        category: "mod",
        mode: "Endless",
        pace_label: "30m",
        drops: &[
            StaticFarmDrop {
                url_name: "galvanized_chamber",
                item_name: "Galvanized Chamber",
                chance_label: "20v",
                expected_per_hr: 1.0,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "galvanized_diffusion",
                item_name: "Galvanized Diffusion",
                chance_label: "20v",
                expected_per_hr: 1.0,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "adaptation",
                item_name: "Adaptation",
                chance_label: "2%",
                expected_per_hr: 0.2,
                required_rank: Some(0),
                required_subtype: None,
            },
        ],
    },
    StaticFarmSource {
        id: "tyana_pass",
        name: "Tyana Pass",
        category: "arcane",
        mode: "Mirror Def",
        pace_label: "20m",
        drops: &[
            StaticFarmDrop {
                url_name: "secondary_encumber",
                item_name: "Secondary Encumber",
                chance_label: "60c",
                expected_per_hr: 1.4,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "arcane_steadfast",
                item_name: "Arcane Steadfast",
                chance_label: "60c",
                expected_per_hr: 1.4,
                required_rank: Some(0),
                required_subtype: None,
            },
        ],
    },
    StaticFarmSource {
        id: "deimos_op",
        name: "Deimos / Survival",
        category: "mod",
        mode: "Endless",
        pace_label: "20m",
        drops: &[
            StaticFarmDrop {
                url_name: "condition_overload",
                item_name: "Condition Overload",
                chance_label: "Drop",
                expected_per_hr: 0.5,
                required_rank: Some(0),
                required_subtype: None,
            },
            StaticFarmDrop {
                url_name: "blood_rush",
                item_name: "Blood Rush",
                chance_label: "Bounty",
                expected_per_hr: 0.8,
                required_rank: Some(0),
                required_subtype: None,
            },
        ],
    },
    StaticFarmSource {
        id: "apollo_lua",
        name: "Apollo (Lua)",
        category: "mission",
        mode: "Disruption",
        pace_label: "4m / rd",
        drops: &[
            StaticFarmDrop {
                url_name: "axi_g12_relic",
                item_name: "Axi G12 Relic",
                chance_label: "14%",
                expected_per_hr: 2.0,
                required_rank: None,
                required_subtype: Some("intact"),
            },
            StaticFarmDrop {
                url_name: "axi_w3_relic",
                item_name: "Axi W3 Relic",
                chance_label: "14%",
                expected_per_hr: 2.0,
                required_rank: None,
                required_subtype: Some("intact"),
            },
            StaticFarmDrop {
                url_name: "axi_l4_relic",
                item_name: "Axi L4 Relic",
                chance_label: "12%",
                expected_per_hr: 1.7,
                required_rank: None,
                required_subtype: Some("intact"),
            },
        ],
    },
    StaticFarmSource {
        id: "ukko_void",
        name: "Ukko (Void)",
        category: "mission",
        mode: "Capture",
        pace_label: "1m / run",
        drops: &[
            StaticFarmDrop {
                url_name: "neo_w1_relic",
                item_name: "Neo W1 Relic",
                chance_label: "7%",
                expected_per_hr: 2.2,
                required_rank: None,
                required_subtype: Some("intact"),
            },
            StaticFarmDrop {
                url_name: "meso_n14_relic",
                item_name: "Meso N14 Relic",
                chance_label: "7%",
                expected_per_hr: 2.2,
                required_rank: None,
                required_subtype: Some("intact"),
            },
        ],
    },
];

// Radiant probabilities: 50% common (3 slots = 16.67% each), 34% uncommon (2 slots = 17% each), 16% rare (10% slot in Warframe; normalized 0.16 for EV comparison).
const RELIC_DEFS: &[StaticRelicDef] = &[
    StaticRelicDef {
        url_name: "axi_l4_relic",
        name: "Axi L4",
        era: "Axi",
        drops: &[
            StaticRelicDrop {
                url_name: "wisp_prime_blueprint",
                item_name: "Wisp Prime Blueprint",
                rarity: "Rare",
                rad_chance: 0.10,
            },
            StaticRelicDrop {
                url_name: "larkspur_prime_stock",
                item_name: "Larkspur Prime Stock",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
            StaticRelicDrop {
                url_name: "fulmin_prime_receiver",
                item_name: "Fulmin Prime Receiver",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
        ],
    },
    StaticRelicDef {
        url_name: "neo_w1_relic",
        name: "Neo W1",
        era: "Neo",
        drops: &[
            StaticRelicDrop {
                url_name: "wisp_prime_chassis_blueprint",
                item_name: "Wisp Prime Chassis",
                rarity: "Rare",
                rad_chance: 0.10,
            },
            StaticRelicDrop {
                url_name: "fulmin_prime_barrel",
                item_name: "Fulmin Prime Barrel",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
            StaticRelicDrop {
                url_name: "revenant_prime_systems_blueprint",
                item_name: "Revenant Prime Systems",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
        ],
    },
    StaticRelicDef {
        url_name: "meso_n14_relic",
        name: "Meso N14",
        era: "Meso",
        drops: &[
            StaticRelicDrop {
                url_name: "gauss_prime_neuroptics_blueprint",
                item_name: "Gauss Prime Neuroptics",
                rarity: "Rare",
                rad_chance: 0.10,
            },
            StaticRelicDrop {
                url_name: "acceltra_prime_receiver",
                item_name: "Acceltra Prime Receiver",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
            StaticRelicDrop {
                url_name: "akarius_prime_link",
                item_name: "Akarius Prime Link",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
        ],
    },
    StaticRelicDef {
        url_name: "axi_g12_relic",
        name: "Axi G12",
        era: "Axi",
        drops: &[
            StaticRelicDrop {
                url_name: "grendel_prime_systems_blueprint",
                item_name: "Grendel Prime Systems",
                rarity: "Rare",
                rad_chance: 0.10,
            },
            StaticRelicDrop {
                url_name: "zylok_prime_barrel",
                item_name: "Zylok Prime Barrel",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
            StaticRelicDrop {
                url_name: "masseter_prime_blade",
                item_name: "Masseter Prime Blade",
                rarity: "Uncommon",
                rad_chance: 0.20,
            },
        ],
    },
];

fn best_sell_price(
    store: &MarketStore,
    cache: &mut HashMap<String, Vec<crate::models::MarketOrder>>,
    url_name: &str,
    scope: OnlineScope,
    required_rank: Option<i64>,
    required_subtype: Option<&str>,
) -> Result<Option<i64>> {
    if !cache.contains_key(url_name) {
        let (_, raw) = store.load_orders(url_name)?;
        cache.insert(url_name.to_string(), raw);
    }
    let orders = cache.get(url_name).map(Vec::as_slice).unwrap_or(&[]);
    let filtered = filter_orders(orders, scope);
    let min_ask = filtered
        .into_iter()
        .filter(|o| o.order_type == OrderSide::Sell && o.visible && o.per_trade <= 1)
        .filter(|o| {
            if let Some(r) = required_rank {
                o.rank == r
            } else {
                true
            }
        })
        .filter(|o| {
            if let Some(st) = required_subtype {
                o.subtype
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(st))
            } else {
                true
            }
        })
        .filter(|o| match scope {
            OnlineScope::InGame => o.user_status == UserStatus::InGame,
            OnlineScope::Online => {
                o.user_status == UserStatus::InGame || o.user_status == UserStatus::Online
            }
            OnlineScope::All => true,
        })
        .map(|o| o.platinum)
        .min();
    Ok(min_ask)
}

/// Computes live-priced farming opportunities from cached orders & stats (0p upfront capital).
pub fn compute_farm_opportunities(store: &MarketStore, scope: OnlineScope) -> Result<FarmResponse> {
    let mut cache = HashMap::new();
    let stats_48h = store.load_latest_48h_stats().unwrap_or_default();
    let stats_90d = store.load_latest_90d_stats().unwrap_or_default();
    let mut items = Vec::with_capacity(FARM_SOURCES.len());

    for src in FARM_SOURCES {
        let mut drops = Vec::with_capacity(src.drops.len());
        let mut total_pph = 0.0_f64;
        let mut priced_drops = 0_usize;
        let mut total_volume_48h = 0_i64;
        let mut vs_90d_sum = 0.0_f64;
        let mut vs_90d_count = 0_usize;

        for d in src.drops {
            let ask = best_sell_price(
                store,
                &mut cache,
                d.url_name,
                scope,
                d.required_rank,
                d.required_subtype,
            )?;
            let rank_key = d.required_rank.unwrap_or(-1);
            let vol_48h = stats_48h
                .get(&(d.url_name.to_string(), rank_key))
                .or_else(|| stats_48h.get(&(d.url_name.to_string(), -1)))
                .and_then(|(v, _)| *v);
            let avg_90d = stats_90d
                .get(&(d.url_name.to_string(), rank_key))
                .or_else(|| stats_90d.get(&(d.url_name.to_string(), -1)))
                .and_then(|a| *a);
            let vs_90d = match (ask, avg_90d) {
                (Some(p), Some(avg)) if avg > 0.0 => Some(((p as f64 - avg) / avg) * 100.0),
                _ => None,
            };
            if let Some(v) = vol_48h {
                total_volume_48h += v;
            }
            if let Some(pct) = vs_90d {
                vs_90d_sum += pct;
                vs_90d_count += 1;
            }
            let contrib = ask.map(|p| p as f64 * d.expected_per_hr);
            if let Some(c) = contrib {
                total_pph += c;
                priced_drops += 1;
            }
            drops.push(FarmDropItem {
                url_name: d.url_name.to_string(),
                item_name: d.item_name.to_string(),
                chance_label: d.chance_label.to_string(),
                expected_per_hr: d.expected_per_hr,
                best_sell_plat: ask,
                plat_contribution_per_hr: contrib,
                volume_48h: vol_48h,
            });
        }

        items.push(FarmOpportunity {
            id: src.id.to_string(),
            name: src.name.to_string(),
            category: src.category.to_string(),
            mode: src.mode.to_string(),
            pace_label: src.pace_label.to_string(),
            est_plat_per_hr: if priced_drops > 0 { Some(total_pph) } else { None },
            priced_drops,
            total_drops: src.drops.len(),
            total_volume_48h,
            avg_vs_90d_pct: if vs_90d_count > 0 {
                Some(vs_90d_sum / vs_90d_count as f64)
            } else {
                None
            },
            drops,
        });
    }

    items.sort_by(|a, b| match (b.est_plat_per_hr, a.est_plat_per_hr) {
        (Some(bp), Some(ap)) => bp.partial_cmp(&ap).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.cmp(&b.name),
    });

    Ok(FarmResponse { scope, items })
}

/// Computes Intact sell price vs. Radiant expected drop value from cached orders.
pub fn compute_relic_ev(store: &MarketStore, scope: OnlineScope) -> Result<RelicEvResponse> {
    let mut cache = HashMap::new();
    let mut items = Vec::with_capacity(RELIC_DEFS.len());

    for def in RELIC_DEFS {
        let intact_ask = best_sell_price(
            store,
            &mut cache,
            def.url_name,
            scope,
            None,
            Some("intact"),
        )?;
        let mut drops = Vec::with_capacity(def.drops.len());
        let mut ev_sum = 0.0_f64;
        let mut priced_drops = 0_usize;

        for d in def.drops {
            let ask = best_sell_price(store, &mut cache, d.url_name, scope, None, None)?;
            let contrib = ask.map(|p| p as f64 * d.rad_chance);
            if let Some(c) = contrib {
                ev_sum += c;
                priced_drops += 1;
            }
            drops.push(RelicDropValue {
                url_name: d.url_name.to_string(),
                item_name: d.item_name.to_string(),
                rarity: d.rarity.to_string(),
                rad_chance_pct: d.rad_chance * 100.0,
                best_sell_plat: ask,
                ev_contribution_plat: contrib,
            });
        }

        let rad_ev = if priced_drops > 0 { Some(ev_sum) } else { None };
        let diff = match (rad_ev, intact_ask) {
            (Some(ev), Some(intact)) => Some(ev - intact as f64),
            _ => None,
        };
        let recommendation = match diff {
            Some(d) if d >= 10.0 => "Crack Rad",
            Some(_) => "Sell Intact",
            None if rad_ev.is_some() => "Crack Rad",
            None => "Scan needed",
        };

        items.push(RelicEvEntry {
            url_name: def.url_name.to_string(),
            name: def.name.to_string(),
            era: def.era.to_string(),
            intact_best_sell_plat: intact_ask,
            radiant_ev_plat: rad_ev,
            diff_plat: diff,
            priced_drops,
            total_drops: def.drops.len(),
            recommendation: recommendation.to_string(),
            drops,
        });
    }

    items.sort_by(|a, b| match (b.diff_plat, a.diff_plat) {
        (Some(bd), Some(ad)) => bd.partial_cmp(&ad).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.cmp(&b.name),
    });

    Ok(RelicEvResponse { scope, items })
}
