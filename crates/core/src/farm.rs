use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::models::{OnlineScope, OrderSide, UserStatus};
use crate::store::{MarketStore, epoch_now};
use crate::trades::filter_orders;
use crate::{DEFAULT_USER_AGENT, Result};

pub const DROPS_MISSION_URL: &str = "https://drops.warframestat.us/data/missionRewards.json";
pub const DROPS_RELICS_URL: &str = "https://drops.warframestat.us/data/relics.json";
pub const DROPS_CACHE_TTL_SECS: i64 = 86_400; // 24 hours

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
    pub drops_synced: bool,
    pub drops_fetched_at: Option<i64>,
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
    pub drops_synced: bool,
    pub drops_fetched_at: Option<i64>,
    pub items: Vec<RelicEvEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DropRefreshReport {
    pub mission_sources: usize,
    pub active_relics: usize,
    pub fetched_at: i64,
}

/// Local manual/imported inventory entry (zero memory reading).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnedItemEntry {
    pub url_name: String,
    pub quantity: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMissionDrop {
    url_name: String,
    item_name: String,
    chance_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMissionSource {
    id: String,
    name: String,
    mode: String,
    pace_label: String,
    runs_per_hr: f64,
    drops: Vec<CachedMissionDrop>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRelicDrop {
    url_name: String,
    item_name: String,
    rarity: String,
    chance_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedRelicDef {
    url_name: String,
    name: String,
    era: String,
    drops: Vec<CachedRelicDrop>,
}

struct StaticFarmDrop {
    url_name: &'static str,
    item_name: &'static str,
    chance_label: &'static str,
    expected_per_hr: f64,
    required_rank: Option<i64>,
}

struct StaticFarmSource {
    id: &'static str,
    name: &'static str,
    category: &'static str,
    mode: &'static str,
    pace_label: &'static str,
    drops: &'static [StaticFarmDrop],
}

// Evergreen farms whose drop tables do NOT rotate with Prime Vaulting.
// Vaultable relic missions (Apollo, Ukko, Hepit) are loaded dynamically from drops.warframestat.us.
const EVERGREEN_FARM_SOURCES: &[StaticFarmSource] = &[
    StaticFarmSource {
        id: "omnia_cascade_sp",
        name: "Omnia Cascade (SP)",
        category: "arcane",
        mode: "SP Fissure",
        pace_label: "2m / exo",
        drops: &[
            StaticFarmDrop {
                url_name: "molt_augmented",
                item_name: "Molt Augmented",
                chance_label: "Thrax",
                expected_per_hr: 2.2,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "molt_efficiency",
                item_name: "Molt Efficiency",
                chance_label: "Thrax",
                expected_per_hr: 1.6,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "eternal_eradicate",
                item_name: "Eternal Eradicate",
                chance_label: "Thrax",
                expected_per_hr: 1.4,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "primary_merciless",
                item_name: "Primary Merciless",
                chance_label: "Acolyte",
                expected_per_hr: 1.8,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "secondary_merciless",
                item_name: "Secondary Merciless",
                chance_label: "Acolyte",
                expected_per_hr: 1.8,
                required_rank: Some(0),
            },
        ],
    },
    StaticFarmSource {
        id: "sanctum_netracells",
        name: "Netracells / Sanctum",
        category: "arcane",
        mode: "Melee Arc",
        pace_label: "10m / run",
        drops: &[
            StaticFarmDrop {
                url_name: "melee_influence",
                item_name: "Melee Influence",
                chance_label: "Arcane",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "melee_duplicate",
                item_name: "Melee Duplicate",
                chance_label: "Rare",
                expected_per_hr: 0.3,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "melee_crescendo",
                item_name: "Melee Crescendo",
                chance_label: "Rare",
                expected_per_hr: 0.3,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "melee_vortex",
                item_name: "Melee Vortex",
                chance_label: "Arcane",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
        ],
    },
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
            },
            StaticFarmDrop {
                url_name: "molt_efficiency",
                item_name: "Molt Efficiency",
                chance_label: "R0",
                expected_per_hr: 1.4,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "eternal_eradicate",
                item_name: "Eternal Eradicate",
                chance_label: "R0",
                expected_per_hr: 1.2,
                required_rank: Some(0),
            },
        ],
    },
    StaticFarmSource {
        id: "lua_conjunction",
        name: "Conjunction Survival",
        category: "arcane",
        mode: "Lua (SP)",
        pace_label: "20m",
        drops: &[
            StaticFarmDrop {
                url_name: "arcane_blessing",
                item_name: "Arcane Blessing",
                chance_label: "Thrax",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "arcane_rise",
                item_name: "Arcane Rise",
                chance_label: "Thrax",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "primary_frostbite",
                item_name: "Primary Frostbite",
                chance_label: "Thrax",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "conjunction_voltage",
                item_name: "Conjunction Voltage",
                chance_label: "Thrax",
                expected_per_hr: 1.0,
                required_rank: Some(0),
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
            },
            StaticFarmDrop {
                url_name: "transient_fortitude",
                item_name: "Transient Fortitude",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "overextended",
                item_name: "Overextended",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "narrow_minded",
                item_name: "Narrow Minded",
                chance_label: "4%",
                expected_per_hr: 0.8,
                required_rank: Some(0),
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
            },
            StaticFarmDrop {
                url_name: "galvanized_diffusion",
                item_name: "Galvanized Diffusion",
                chance_label: "20v",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "rolling_guard",
                item_name: "Rolling Guard",
                chance_label: "20v",
                expected_per_hr: 0.8,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "adaptation",
                item_name: "Adaptation",
                chance_label: "2%",
                expected_per_hr: 0.2,
                required_rank: Some(0),
            },
        ],
    },
    StaticFarmSource {
        id: "simaris_standing",
        name: "Cephalon Simaris",
        category: "mod",
        mode: "Standing",
        pace_label: "Passive",
        drops: &[
            StaticFarmDrop {
                url_name: "health_conversion",
                item_name: "Health Conversion",
                chance_label: "100k",
                expected_per_hr: 0.3,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "energy_conversion",
                item_name: "Energy Conversion",
                chance_label: "100k",
                expected_per_hr: 0.3,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "looter",
                item_name: "Looter",
                chance_label: "75k",
                expected_per_hr: 0.4,
                required_rank: Some(0),
            },
        ],
    },
    StaticFarmSource {
        id: "syndicate_augments",
        name: "Syndicate Augments",
        category: "mod",
        mode: "Standing",
        pace_label: "Passive",
        drops: &[
            StaticFarmDrop {
                url_name: "pilfering_strangledome",
                item_name: "Pilfering Strangledome",
                chance_label: "25k",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "despoil",
                item_name: "Despoil",
                chance_label: "25k",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "furious_javelin",
                item_name: "Furious Javelin",
                chance_label: "25k",
                expected_per_hr: 1.0,
                required_rank: Some(0),
            },
            StaticFarmDrop {
                url_name: "assimilate",
                item_name: "Assimilate",
                chance_label: "25k",
                expected_per_hr: 1.0,
                required_rank: Some(0),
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
            },
            StaticFarmDrop {
                url_name: "arcane_steadfast",
                item_name: "Arcane Steadfast",
                chance_label: "60c",
                expected_per_hr: 1.4,
                required_rank: Some(0),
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
            },
            StaticFarmDrop {
                url_name: "blood_rush",
                item_name: "Blood Rush",
                chance_label: "Bounty",
                expected_per_hr: 0.8,
                required_rank: Some(0),
            },
        ],
    },
];

/// Converts a Warframe drop name into a warframe.market `url_name` slug.
pub fn slugify_item_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn is_skip_drop(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("forma blueprint")
        || lower.contains("kuva")
        || lower.contains("endo")
        || lower.contains("credits")
        || lower.contains("ayatan")
}

/// Fetches DE's official public drop tables from `drops.warframestat.us` and caches them in SQLite.
pub async fn refresh_drop_tables(store: &MarketStore) -> Result<DropRefreshReport> {
    let client = reqwest::Client::builder()
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(Duration::from_secs(20))
        .build()?;

    let missions_json: serde_json::Value = client
        .get(DROPS_MISSION_URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let relics_json: serde_json::Value = client
        .get(DROPS_RELICS_URL)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let targets: &[(&str, &str, &str, &str, f64, &[&str])] = &[
        ("Lua", "Apollo", "Disruption", "4m / rd", 15.0, &["C", "B"]),
        ("Void", "Ukko", "Capture", "1m / run", 40.0, &["A"]),
        ("Void", "Hepit", "Capture", "1m / run", 40.0, &["A"]),
    ];

    let mut cached_missions = Vec::new();
    let mut active_relic_slugs = HashSet::new();

    if let Some(root) = missions_json.get("missionRewards").and_then(|v| v.as_object()) {
        for &(planet, node, mode, pace_label, runs_per_hr, rots) in targets {
            let Some(node_obj) = root.get(planet).and_then(|p| p.get(node)) else {
                continue;
            };
            let rewards_val = node_obj.get("rewards");
            let mut drop_map: HashMap<String, CachedMissionDrop> = HashMap::new();

            let mut collect_list = |arr: &[serde_json::Value]| {
                for r in arr {
                    let Some(name) = r.get("itemName").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if !name.contains("Relic") {
                        continue;
                    }
                    let chance = r.get("chance").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let slug = slugify_item_name(name);
                    active_relic_slugs.insert(slug.clone());
                    drop_map
                        .entry(slug.clone())
                        .and_modify(|e| {
                            if chance > e.chance_pct {
                                e.chance_pct = chance;
                            }
                        })
                        .or_insert(CachedMissionDrop {
                            url_name: slug,
                            item_name: name.to_string(),
                            chance_pct: chance,
                        });
                }
            };

            if let Some(arr) = rewards_val.and_then(|v| v.as_array()) {
                collect_list(arr);
            } else if let Some(obj) = rewards_val.and_then(|v| v.as_object()) {
                for rot in rots {
                    if let Some(arr) = obj.get(*rot).and_then(|v| v.as_array()) {
                        collect_list(arr);
                    }
                }
            }

            let mut drops: Vec<CachedMissionDrop> = drop_map.into_values().collect();
            drops.sort_by(|a, b| {
                b.chance_pct
                    .partial_cmp(&a.chance_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            if !drops.is_empty() {
                cached_missions.push(CachedMissionSource {
                    id: format!("live_{}_{}", planet.to_ascii_lowercase(), node.to_ascii_lowercase()),
                    name: format!("{node} ({planet})"),
                    mode: mode.to_string(),
                    pace_label: pace_label.to_string(),
                    runs_per_hr,
                    drops,
                });
            }
        }
    }

    let mut cached_relics = Vec::new();
    if let Some(arr) = relics_json.get("relics").and_then(|v| v.as_array()) {
        for rel in arr {
            let state = rel.get("state").and_then(|v| v.as_str()).unwrap_or("");
            if !state.eq_ignore_ascii_case("Radiant") {
                continue;
            }
            let tier = rel.get("tier").and_then(|v| v.as_str()).unwrap_or("");
            let relic_name = rel.get("relicName").and_then(|v| v.as_str()).unwrap_or("");
            if tier.is_empty() || relic_name.is_empty() {
                continue;
            }
            let display_name = format!("{tier} {relic_name}");
            let slug = slugify_item_name(&format!("{display_name} Relic"));

            // Keep only relics currently dropping from the synced mission tables (unvaulted!).
            if !active_relic_slugs.is_empty() && !active_relic_slugs.contains(&slug) {
                continue;
            }

            let mut drops = Vec::new();
            if let Some(rewards) = rel.get("rewards").and_then(|v| v.as_array()) {
                for r in rewards {
                    let Some(name) = r.get("itemName").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if is_skip_drop(name) {
                        continue;
                    }
                    let rarity = r.get("rarity").and_then(|v| v.as_str()).unwrap_or("Common");
                    let chance_pct = r.get("chance").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    drops.push(CachedRelicDrop {
                        url_name: slugify_item_name(name),
                        item_name: name.to_string(),
                        rarity: rarity.to_string(),
                        chance_pct,
                    });
                }
            }
            drops.sort_by(|a, b| {
                a.chance_pct
                    .partial_cmp(&b.chance_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            if !drops.is_empty() {
                cached_relics.push(CachedRelicDef {
                    url_name: slug,
                    name: display_name,
                    era: tier.to_string(),
                    drops,
                });
            }
        }
    }

    let now = epoch_now();
    store.save_external_feed_cache(
        "drops_missions",
        now,
        &serde_json::to_string(&cached_missions)?,
    )?;
    store.save_external_feed_cache(
        "drops_relics",
        now,
        &serde_json::to_string(&cached_relics)?,
    )?;

    Ok(DropRefreshReport {
        mission_sources: cached_missions.len(),
        active_relics: cached_relics.len(),
        fetched_at: now,
    })
}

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
        .filter(|o| required_rank.is_none_or(|r| o.rank == r))
        .filter(|o| {
            required_subtype.is_none_or(|st| {
                o.subtype
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(st))
            })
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

/// Computes live-priced farming opportunities from evergreen sources + synced DE drop tables.
pub fn compute_farm_opportunities(store: &MarketStore, scope: OnlineScope) -> Result<FarmResponse> {
    let mut cache = HashMap::new();
    let stats_48h = store.load_latest_48h_stats().unwrap_or_default();
    let stats_90d = store.load_latest_90d_stats().unwrap_or_default();
    let mut items = Vec::new();

    // 1. Evergreen non-vaulting farms
    for src in EVERGREEN_FARM_SOURCES {
        let mut drops = Vec::with_capacity(src.drops.len());
        let mut total_pph = 0.0_f64;
        let mut priced_drops = 0_usize;
        let mut total_volume_48h = 0_i64;
        let mut vs_90d_sum = 0.0_f64;
        let mut vs_90d_count = 0_usize;

        for d in src.drops {
            let ask = best_sell_price(store, &mut cache, d.url_name, scope, d.required_rank, None)?;
            let rank_key = d.required_rank.unwrap_or(-1);
            let vol_48h = stats_48h
                .get(&(d.url_name.to_string(), rank_key))
                .or_else(|| stats_48h.get(&(d.url_name.to_string(), -1)))
                .and_then(|(v, _)| *v);
            let avg_90d = stats_90d
                .get(&(d.url_name.to_string(), rank_key))
                .or_else(|| stats_90d.get(&(d.url_name.to_string(), -1)))
                .and_then(|a| *a);
            if let (Some(p), Some(avg)) = (ask, avg_90d)
                && avg > 0.0
            {
                vs_90d_sum += ((p as f64 - avg) / avg) * 100.0;
                vs_90d_count += 1;
            }
            if let Some(v) = vol_48h {
                total_volume_48h += v;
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

    // 2. Dynamic unvaulted relic missions from cached drops.warframestat.us
    let (drops_synced, drops_fetched_at) = match store.get_external_feed_cache("drops_missions")? {
        Some((ts, json)) => {
            if let Ok(live_missions) = serde_json::from_str::<Vec<CachedMissionSource>>(&json) {
                for m in live_missions {
                    let mut drops = Vec::new();
                    let mut total_pph = 0.0_f64;
                    let mut priced_drops = 0_usize;
                    let mut total_volume_48h = 0_i64;
                    let mut vs_90d_sum = 0.0_f64;
                    let mut vs_90d_count = 0_usize;

                    for d in &m.drops {
                        let expected_per_hr = m.runs_per_hr * (d.chance_pct / 100.0);
                        let ask = best_sell_price(
                            store,
                            &mut cache,
                            &d.url_name,
                            scope,
                            None,
                            Some("intact"),
                        )?;
                        let vol_48h = stats_48h
                            .get(&(d.url_name.clone(), -1))
                            .and_then(|(v, _)| *v);
                        let avg_90d = stats_90d.get(&(d.url_name.clone(), -1)).and_then(|a| *a);
                        if let (Some(p), Some(avg)) = (ask, avg_90d)
                            && avg > 0.0
                        {
                            vs_90d_sum += ((p as f64 - avg) / avg) * 100.0;
                            vs_90d_count += 1;
                        }
                        if let Some(v) = vol_48h {
                            total_volume_48h += v;
                        }
                        let contrib = ask.map(|p| p as f64 * expected_per_hr);
                        if let Some(c) = contrib {
                            total_pph += c;
                            priced_drops += 1;
                        }
                        drops.push(FarmDropItem {
                            url_name: d.url_name.clone(),
                            item_name: d.item_name.clone(),
                            chance_label: format!("{:.1}%", d.chance_pct),
                            expected_per_hr,
                            best_sell_plat: ask,
                            plat_contribution_per_hr: contrib,
                            volume_48h: vol_48h,
                        });
                    }

                    // Keep top 6 drops for display readability.
                    let total_drops = drops.len();
                    drops.truncate(6);

                    items.push(FarmOpportunity {
                        id: m.id,
                        name: m.name,
                        category: "mission".to_string(),
                        mode: m.mode,
                        pace_label: m.pace_label,
                        est_plat_per_hr: if priced_drops > 0 { Some(total_pph) } else { None },
                        priced_drops,
                        total_drops,
                        total_volume_48h,
                        avg_vs_90d_pct: if vs_90d_count > 0 {
                            Some(vs_90d_sum / vs_90d_count as f64)
                        } else {
                            None
                        },
                        drops,
                    });
                }
            }
            (true, Some(ts))
        }
        None => (false, None),
    };

    items.sort_by(|a, b| match (b.est_plat_per_hr, a.est_plat_per_hr) {
        (Some(bp), Some(ap)) => bp.partial_cmp(&ap).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.name.cmp(&b.name),
    });

    Ok(FarmResponse {
        scope,
        drops_synced,
        drops_fetched_at,
        items,
    })
}

/// Computes Intact sell price vs. Radiant expected drop value from synced DE drop tables.
pub fn compute_relic_ev(store: &MarketStore, scope: OnlineScope) -> Result<RelicEvResponse> {
    let mut cache = HashMap::new();
    let (drops_synced, drops_fetched_at, defs) =
        match store.get_external_feed_cache("drops_relics")? {
            Some((ts, json)) => {
                let parsed = serde_json::from_str::<Vec<CachedRelicDef>>(&json).unwrap_or_default();
                (true, Some(ts), parsed)
            }
            None => (false, None, Vec::new()),
        };

    let mut items = Vec::with_capacity(defs.len());
    for def in defs {
        let intact_ask =
            best_sell_price(store, &mut cache, &def.url_name, scope, None, Some("intact"))?;
        let mut drops = Vec::with_capacity(def.drops.len());
        let mut ev_sum = 0.0_f64;
        let mut priced_drops = 0_usize;

        for d in &def.drops {
            let ask = best_sell_price(store, &mut cache, &d.url_name, scope, None, None)?;
            let contrib = ask.map(|p| p as f64 * (d.chance_pct / 100.0));
            if let Some(c) = contrib {
                ev_sum += c;
                priced_drops += 1;
            }
            drops.push(RelicDropValue {
                url_name: d.url_name.clone(),
                item_name: d.item_name.clone(),
                rarity: d.rarity.clone(),
                rad_chance_pct: d.chance_pct,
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
            url_name: def.url_name,
            name: def.name,
            era: def.era,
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

    Ok(RelicEvResponse {
        scope,
        drops_synced,
        drops_fetched_at,
        items,
    })
}
