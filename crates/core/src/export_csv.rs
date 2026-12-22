use crate::models::{SetArbitrageOpportunity, SpreadOpportunity};

fn csv_escape(field: &str) -> String {
    if field.contains(',')
        || field.contains('"')
        || field.contains('\n')
        || field.contains('\r')
    {
        let escaped = field.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        field.to_string()
    }
}

fn push_row(out: &mut String, fields: &[String]) {
    for (idx, field) in fields.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&csv_escape(field));
    }
    out.push('\n');
}

fn opt_i64(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

fn opt_f64(v: Option<f64>) -> String {
    v.filter(|n| n.is_finite())
        .map(|n| format!("{n:.2}"))
        .unwrap_or_default()
}

pub fn spreads_to_csv(opportunities: &[SpreadOpportunity]) -> String {
    let mut out = String::from(
        "url_name,item_name,variant_label,rank,subtype,amber_stars,cyan_stars,best_buy,best_sell,spread_plat,executable_spread_plat,roi_pct,buy_order_count,sell_order_count,buy_quantity,sell_quantity,volume_48h,avg_price_48h,avg_price_90d,price_vs_90d_pct,outlier_warning,fetched_at\n",
    );

    for op in opportunities {
        let fields = vec![
            op.url_name.clone(),
            op.item_name.clone(),
            op.variant_label.clone().unwrap_or_default(),
            op.rank.to_string(),
            op.subtype.clone().unwrap_or_default(),
            opt_i64(op.amber_stars),
            opt_i64(op.cyan_stars),
            op.best_buy.to_string(),
            op.best_sell.to_string(),
            op.spread_plat.to_string(),
            op.executable_spread_plat.to_string(),
            format!("{:.2}", op.roi_pct),
            op.buy_order_count.to_string(),
            op.sell_order_count.to_string(),
            op.buy_quantity.to_string(),
            op.sell_quantity.to_string(),
            opt_i64(op.volume_48h),
            opt_f64(op.avg_price_48h),
            opt_f64(op.avg_price_90d),
            opt_f64(op.price_vs_90d_pct),
            op.outlier_warning.to_string(),
            opt_i64(op.fetched_at),
        ];
        push_row(&mut out, &fields);
    }

    out
}

pub fn arbitrage_to_csv(opportunities: &[SetArbitrageOpportunity]) -> String {
    let mut out = String::from(
        "set_url_name,set_name,complete,parts_buy_cost_plat,parts_bid_cost_plat,set_best_sell,set_best_buy,profit_plat,roi_pct,instant_profit_plat,instant_roi_pct,missing_parts,parts_summary,fetched_at\n",
    );

    for op in opportunities {
        let missing_parts = op.missing_parts.join("; ");
        let parts_summary = op
            .parts
            .iter()
            .map(|p| match p.unit_min_sell_plat {
                Some(unit) => format!("{}x {} ({}p)", p.quantity, p.part_name, unit),
                None => format!("{}x {} (missing)", p.quantity, p.part_name),
            })
            .collect::<Vec<_>>()
            .join("; ");

        let fields = vec![
            op.set_url_name.clone(),
            op.set_name.clone(),
            op.complete.to_string(),
            opt_i64(op.parts_buy_cost_plat),
            opt_i64(op.parts_bid_cost_plat),
            opt_i64(op.set_best_sell),
            opt_i64(op.set_best_buy),
            opt_i64(op.profit_plat),
            opt_f64(op.roi_pct),
            opt_i64(op.instant_profit_plat),
            opt_f64(op.instant_roi_pct),
            missing_parts,
            parts_summary,
            opt_i64(op.fetched_at),
        ];
        push_row(&mut out, &fields);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ArbitragePartBreakdown;

    #[test]
    fn test_csv_rfc4180_escaping() {
        let spread = SpreadOpportunity {
            url_name: "comma_item".into(),
            item_name: "Item, \"Special\"\nEdition".into(),
            rank: 0,
            subtype: None,
            amber_stars: None,
            cyan_stars: None,
            variant_label: Some("Rank 0".into()),
            tags: vec![],
            best_buy: 10,
            best_sell: 20,
            second_buy: None,
            second_sell: None,
            spread_plat: 10,
            executable_spread_plat: 8,
            roi_pct: 100.0,
            buy_order_count: 1,
            sell_order_count: 1,
            buy_quantity: 1,
            sell_quantity: 1,
            volume_48h: Some(50),
            avg_price_48h: Some(15.5),
            outlier_warning: false,
            liquidity_score: 2.0,
            fetched_at: Some(1_700_000_000),
            multi_unit: vec![],
            avg_price_90d: Some(14.0),
            price_vs_90d_pct: Some(42.857),
            trend_delta_pct: Some(10.714),
            recurrence_hints: vec![],
        };
        let csv = spreads_to_csv(&[spread]);
        assert!(csv.starts_with("url_name,item_name,variant_label,"));
        assert!(csv.contains("\"Item, \"\"Special\"\"\nEdition\""));
        assert!(csv.contains("14.00,42.86,false,1700000000"));
    }

    #[test]
    fn test_arbitrage_csv_columns() {
        let arb = SetArbitrageOpportunity {
            set_url_name: "volt_prime_set".into(),
            set_name: "Volt Prime, Set".into(),
            complete: true,
            parts_buy_cost_plat: Some(40),
            parts_bid_cost_plat: Some(30),
            set_best_sell: Some(60),
            set_best_buy: Some(50),
            profit_plat: Some(20),
            roi_pct: Some(50.0),
            instant_profit_plat: Some(10),
            instant_roi_pct: Some(25.0),
            missing_parts: vec![],
            parts: vec![ArbitragePartBreakdown {
                part_url_name: "volt_prime_blueprint".into(),
                part_name: "Volt Prime Blueprint".into(),
                quantity: 1,
                unit_min_sell_plat: Some(40),
                total_cost_plat: Some(40),
                available_sell_qty: 2,
                best_buy_plat: Some(30),
                available: true,
            }],
            fetched_at: Some(12345),
            recurrence_hints: vec![],
        };
        let csv = arbitrage_to_csv(&[arb]);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("\"Volt Prime, Set\""));
        assert!(lines[1].contains("1x Volt Prime Blueprint (40p)"));
    }
}
