use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CooldownConfig {
    pub scan_secs: u64,
    pub catalog_refresh_secs: u64,
    pub item_orders_secs: u64,
    pub item_stats_secs: u64,
    pub catalysts_refresh_secs: u64,
    pub stream_control_secs: u64,
}

impl Default for CooldownConfig {
    fn default() -> Self {
        Self {
            scan_secs: 5,
            catalog_refresh_secs: 30,
            item_orders_secs: 10,
            item_stats_secs: 10,
            catalysts_refresh_secs: 60,
            stream_control_secs: 3,
        }
    }
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

impl CooldownConfig {
    pub fn from_env() -> Self {
        let d = Self::default();
        Self {
            scan_secs: env_u64("WFM_COOLDOWN_SCAN_SECS", d.scan_secs),
            catalog_refresh_secs: env_u64("WFM_COOLDOWN_CATALOG_SECS", d.catalog_refresh_secs),
            item_orders_secs: env_u64("WFM_COOLDOWN_ORDERS_SECS", d.item_orders_secs),
            item_stats_secs: env_u64("WFM_COOLDOWN_STATS_SECS", d.item_stats_secs),
            catalysts_refresh_secs: env_u64(
                "WFM_COOLDOWN_CATALYSTS_SECS",
                d.catalysts_refresh_secs,
            ),
            stream_control_secs: env_u64("WFM_COOLDOWN_STREAM_SECS", d.stream_control_secs),
        }
    }

    pub fn disabled() -> Self {
        Self {
            scan_secs: 0,
            catalog_refresh_secs: 0,
            item_orders_secs: 0,
            item_stats_secs: 0,
            catalysts_refresh_secs: 0,
            stream_control_secs: 0,
        }
    }
}

pub fn cooldown_message(secs: u64) -> String {
    if secs == 1 {
        "You're making requests too fast. Please wait 1 second.".to_string()
    } else {
        format!("You're making requests too fast. Please wait {secs} seconds.")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CooldownError {
    pub retry_after_seconds: u64,
    pub action: String,
    pub message: String,
}

impl CooldownError {
    pub fn new(action: impl Into<String>, retry_after_seconds: u64) -> Self {
        let secs = retry_after_seconds.max(1);
        Self {
            retry_after_seconds: secs,
            action: action.into(),
            message: cooldown_message(secs),
        }
    }
}

impl fmt::Display for CooldownError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CooldownError {}

#[derive(Debug, Default)]
struct CooldownState {
    last_used: HashMap<String, Instant>,
    penalties: HashMap<String, Instant>,
}

#[derive(Debug, Default)]
pub struct RequestCooldown {
    state: Mutex<CooldownState>,
}

fn ceil_remaining_secs(remaining: Duration) -> u64 {
    (remaining.as_millis() as u64).div_ceil(1000).max(1)
}

fn compute_remaining(state: &CooldownState, key: &str, duration: Duration, now: Instant) -> Duration {
    let bucket_rem = state
        .last_used
        .get(key)
        .and_then(|&last| {
            let elapsed = now.saturating_duration_since(last);
            duration.checked_sub(elapsed)
        })
        .unwrap_or(Duration::ZERO);

    let penalty_rem = state
        .penalties
        .get(key)
        .and_then(|&until| until.checked_duration_since(now))
        .unwrap_or(Duration::ZERO);

    bucket_rem.max(penalty_rem)
}

impl RequestCooldown {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self, key: &str, duration: Duration) -> std::result::Result<(), u64> {
        if duration.is_zero() {
            return Ok(());
        }
        let now = Instant::now();
        let mut state = self.state.lock().expect("cooldown mutex poisoned");
        let rem = compute_remaining(&state, key, duration, now);
        if !rem.is_zero() {
            return Err(ceil_remaining_secs(rem));
        }
        state.penalties.remove(key);
        state.last_used.insert(key.to_string(), now);
        Ok(())
    }

    pub fn check_remaining(&self, key: &str, duration: Duration) -> std::result::Result<(), u64> {
        if duration.is_zero() {
            return Ok(());
        }
        let now = Instant::now();
        let state = self.state.lock().expect("cooldown mutex poisoned");
        let rem = compute_remaining(&state, key, duration, now);
        if !rem.is_zero() {
            return Err(ceil_remaining_secs(rem));
        }
        Ok(())
    }

    pub fn check(&self, key: &str, duration: Duration) -> std::result::Result<(), u64> {
        self.check_remaining(key, duration)
    }

    pub fn record(&self, key: &str) {
        let now = Instant::now();
        let mut state = self.state.lock().expect("cooldown mutex poisoned");
        state.last_used.insert(key.to_string(), now);
    }

    pub fn penalize(&self, key: &str, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let now = Instant::now();
        let until = now + duration;
        let mut state = self.state.lock().expect("cooldown mutex poisoned");
        state.last_used.insert(key.to_string(), now);
        state
            .penalties
            .entry(key.to_string())
            .and_modify(|existing| {
                if until > *existing {
                    *existing = until;
                }
            })
            .or_insert(until);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cooldown_zero_duration_is_noop() {
        let cd = RequestCooldown::new();
        assert!(cd.try_acquire("scan", Duration::ZERO).is_ok());
        assert!(cd.try_acquire("scan", Duration::ZERO).is_ok());
        assert!(cd.check_remaining("scan", Duration::ZERO).is_ok());
    }

    #[test]
    fn test_cooldown_try_acquire_blocks_with_ceil_rounding() {
        let cd = RequestCooldown::new();
        let dur = Duration::from_millis(1500);
        assert!(cd.try_acquire("catalog_refresh", dur).is_ok());
        let err = cd.try_acquire("catalog_refresh", dur).unwrap_err();
        // ~1500ms remaining -> ceil = 2s
        assert!((1..=2).contains(&err));
        assert_eq!(
            cooldown_message(1),
            "You're making requests too fast. Please wait 1 second."
        );
        assert_eq!(
            cooldown_message(5),
            "You're making requests too fast. Please wait 5 seconds."
        );
    }

    #[test]
    fn test_cooldown_check_record_and_penalize() {
        let cd = RequestCooldown::new();
        let dur = Duration::from_secs(5);
        assert!(cd.check_remaining("scan", dur).is_ok());
        // check_remaining should not record
        assert!(cd.check_remaining("scan", dur).is_ok());

        cd.record("scan");
        let rem = cd.check_remaining("scan", dur).unwrap_err();
        assert!((4..=5).contains(&rem));

        cd.penalize("scan", Duration::from_secs(30));
        let pen_rem = cd.check_remaining("scan", dur).unwrap_err();
        assert!((29..=30).contains(&pen_rem));
    }

    #[test]
    fn test_cooldown_config_defaults_and_disabled() {
        let def = CooldownConfig::default();
        assert_eq!(def.scan_secs, 5);
        assert_eq!(def.catalog_refresh_secs, 30);
        assert_eq!(def.item_orders_secs, 10);
        assert_eq!(def.item_stats_secs, 10);
        assert_eq!(def.catalysts_refresh_secs, 60);
        assert_eq!(def.stream_control_secs, 3);

        let dis = CooldownConfig::disabled();
        assert_eq!(dis.scan_secs, 0);
        assert_eq!(dis.catalog_refresh_secs, 0);
        assert_eq!(dis.item_orders_secs, 0);
        assert_eq!(dis.item_stats_secs, 0);
        assert_eq!(dis.catalysts_refresh_secs, 0);
        assert_eq!(dis.stream_control_secs, 0);
    }
}
