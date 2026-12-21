use crate::models::{SeriesQuery, StatPoint, TrendSummary};

fn price_of(point: &StatPoint) -> Option<f64> {
    point.median.or(point.avg_price)
}

fn pct_change(old: Option<f64>, new: Option<f64>) -> Option<f64> {
    match (old, new) {
        (Some(o), Some(n)) if o != 0.0 => Some(((n - o) / o) * 100.0),
        _ => None,
    }
}

pub fn summarize(url_name: &str, series: &SeriesQuery, points: &[StatPoint]) -> TrendSummary {
    let total_volume = points.iter().filter_map(|p| p.volume).sum();
    let first = points.first();
    let last = points.last();
    let latest_price = last.and_then(price_of);
    let earliest_price = first.and_then(price_of);

    let change_7_pct = if points.len() >= 7 {
        pct_change(price_of(&points[points.len() - 7]), latest_price)
    } else {
        None
    };
    let change_30_pct = if points.len() >= 30 {
        pct_change(price_of(&points[points.len() - 30]), latest_price)
    } else {
        None
    };

    TrendSummary {
        url_name: url_name.to_string(),
        series: series.clone(),
        points: points.len(),
        start_date: first.map(|p| p.datetime.clone()),
        end_date: last.map(|p| p.datetime.clone()),
        total_volume,
        latest_median: last.and_then(|p| p.median),
        latest_avg: last.and_then(|p| p.avg_price),
        latest_min: last.and_then(|p| p.min_price),
        latest_max: last.and_then(|p| p.max_price),
        latest_volume: last.and_then(|p| p.volume),
        change_pct: pct_change(earliest_price, latest_price),
        change_7_pct,
        change_30_pct,
    }
}
