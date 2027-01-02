//! AI usage history model, Island JSON reader, and date-range aggregation.
use crate::date::Date;
use crate::pricing::PricingCatalog;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaMetric {
    pub label: String,
    pub window_minutes: i64,
    pub used_pct: f64,
    pub remaining_pct: f64,
    pub reset_at: Option<String>,
    pub unlimited: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DayModelUsage {
    pub day: Date,
    pub provider: String,
    pub model: String,
    pub price_model: Option<String>,
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cache_write_hour: u64,
    pub output: u64,
    pub fast: bool,
}

impl DayModelUsage {
    pub fn total_tokens(&self) -> u64 {
        self.input.saturating_add(self.cache_read).saturating_add(self.cache_write).saturating_add(self.cache_write_hour).saturating_add(self.output)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProviderUsage {
    pub id: String,
    pub plan: String,
    pub read_at: Option<String>,
    pub quota_at: Option<String>,
    pub antigravity_cli: bool,
    pub metrics: Vec<QuotaMetric>,
    pub days: Vec<DayModelUsage>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DateFilter {
    Today,
    #[default]
    Last7Days,
    Last30Days,
    All,
    SingleDay(Date),
    Range(Date, Date),
}

impl DateFilter {
    pub fn contains(self, d: Date, today: Date) -> bool {
        match self {
            Self::Today => d == today,
            Self::Last7Days => {
                let diff = today.days() - d.days();
                (0..7).contains(&diff)
            }
            Self::Last30Days => {
                let diff = today.days() - d.days();
                (0..30).contains(&diff)
            }
            Self::All => true,
            Self::SingleDay(one) => d == one,
            Self::Range(a, b) => {
                let (lo, hi) = if a.days() <= b.days() { (a, b) } else { (b, a) };
                d.days() >= lo.days() && d.days() <= hi.days()
            }
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Today => "今日".into(),
            Self::Last7Days => "近 7 天".into(),
            Self::Last30Days => "近 30 天".into(),
            Self::All => "全部".into(),
            Self::SingleDay(d) => format!("{}-{:02}-{:02}", d.y, d.m, d.d),
            Self::Range(a, b) => format!("{}/{}- {}/{}", a.m, a.d, b.m, b.d),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelSummary {
    pub provider: String,
    pub model: String,
    pub price_model: Option<String>,
    pub input: u64,
    pub cache_read: u64,
    pub output: u64,
    pub total_tokens: u64,
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageSummary {
    pub total_input: u64,
    pub total_cache_read: u64,
    pub total_output: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
    pub priced_models: usize,
    pub unpriced_models: usize,
    pub models: Vec<ModelSummary>,
    pub active_days: BTreeSet<Date>,
}

pub fn parse_iso_date(s: &str) -> Option<Date> {
    let head = s.trim().get(..10)?;
    let mut parts = head.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u8 = parts.next()?.parse().ok()?;
    let d: u8 = parts.next()?.parse().ok()?;
    if (2020..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
        Some(Date::new(y, m, d))
    } else {
        None
    }
}

pub fn parse_usage_last_seen(json: &str) -> Vec<ProviderUsage> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(providers) = root.get("Providers").and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::with_capacity(providers.len());
    for p in providers {
        let id = p.get("Id").and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        let plan = p.get("Plan").and_then(Value::as_str).unwrap_or("").to_string();
        let read_at = p.get("ReadAt").and_then(Value::as_str).map(str::to_string);
        let quota_at = p.get("QuotaAt").and_then(Value::as_str).map(str::to_string);
        let antigravity_cli = p.get("AntigravityCli").and_then(Value::as_bool).unwrap_or(false);
        let mut metrics = Vec::new();
        if let Some(ms) = p.get("Metrics").and_then(Value::as_array) {
            for m in ms {
                let kind = m.get("Kind").and_then(Value::as_str).unwrap_or("");
                if kind != "Percent" {
                    continue;
                }
                let unlimited = m.get("Unlimited").and_then(Value::as_bool).unwrap_or(false);
                let used = m.get("Percent").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 100.0);
                metrics.push(QuotaMetric {
                    label: m.get("Label").and_then(Value::as_str).unwrap_or("").to_string(),
                    window_minutes: m.get("Window").and_then(Value::as_i64).unwrap_or(0),
                    used_pct: used,
                    remaining_pct: (100.0 - used).clamp(0.0, 100.0),
                    reset_at: m.get("ResetAt").and_then(Value::as_str).map(str::to_string),
                    unlimited,
                });
            }
        }
        let mut days = Vec::new();
        if let Some(ds) = p.get("Days").and_then(Value::as_array) {
            for d in ds {
                let Some(day) = d.get("Day").and_then(Value::as_str).and_then(parse_iso_date) else { continue };
                let model = d.get("Model").and_then(Value::as_str).unwrap_or("").trim();
                let model = if model.is_empty() { "unknown".to_string() } else { model.to_string() };
                days.push(DayModelUsage {
                    day,
                    provider: id.clone(),
                    model,
                    price_model: d.get("PriceModel").and_then(Value::as_str).map(str::to_string),
                    input: d.get("Input").and_then(Value::as_u64).unwrap_or(0),
                    cache_read: d.get("CacheRead").and_then(Value::as_u64).unwrap_or(0),
                    cache_write: d.get("CacheWrite").and_then(Value::as_u64).unwrap_or(0),
                    cache_write_hour: d.get("CacheWriteHour").and_then(Value::as_u64).unwrap_or(0),
                    output: d.get("Output").and_then(Value::as_u64).unwrap_or(0),
                    fast: d.get("Fast").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        out.push(ProviderUsage { id, plan, read_at, quota_at, antigravity_cli, metrics, days });
    }
    out
}

pub fn format_tokens(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1e6)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

pub fn summarize(providers: &[ProviderUsage], filter: DateFilter, today: Date, pricing: &PricingCatalog) -> UsageSummary {
    let mut summary = UsageSummary::default();
    let mut by_model: BTreeMap<(String, String), ModelSummary> = BTreeMap::new();
    for p in providers {
        for d in &p.days {
            if d.total_tokens() > 0 {
                summary.active_days.insert(d.day);
            }
            if !filter.contains(d.day, today) {
                continue;
            }
            summary.total_input = summary.total_input.saturating_add(d.input);
            summary.total_cache_read = summary.total_cache_read.saturating_add(d.cache_read);
            summary.total_output = summary.total_output.saturating_add(d.output);
            summary.total_tokens = summary.total_tokens.saturating_add(d.total_tokens());

            let cost = pricing.cost_for(&d.model, d.price_model.as_deref(), d.input, d.cache_read, d.cache_write, d.cache_write_hour, d.output, d.fast, None);
            let entry = by_model.entry((p.id.clone(), d.model.clone())).or_insert_with(|| ModelSummary {
                provider: p.id.clone(),
                model: d.model.clone(),
                price_model: d.price_model.clone(),
                input: 0,
                cache_read: 0,
                output: 0,
                total_tokens: 0,
                cost_usd: None,
            });
            entry.input = entry.input.saturating_add(d.input);
            entry.cache_read = entry.cache_read.saturating_add(d.cache_read);
            entry.output = entry.output.saturating_add(d.output);
            entry.total_tokens = entry.total_tokens.saturating_add(d.total_tokens());
            if let Some(c) = cost {
                entry.cost_usd = Some(entry.cost_usd.unwrap_or(0.0) + c);
            }
        }
    }
    let mut models: Vec<ModelSummary> = by_model.into_values().collect();
    for m in &models {
        if let Some(c) = m.cost_usd {
            summary.total_cost_usd += c;
            summary.priced_models += 1;
        } else {
            summary.unpriced_models += 1;
        }
    }
    models.sort_by(|a, b| {
        b.cost_usd.unwrap_or(-1.0).total_cmp(&a.cost_usd.unwrap_or(-1.0)).then_with(|| b.total_tokens.cmp(&a.total_tokens))
    });
    summary.models = models;
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_ai_history_parses_and_filters_dates() {
        let json = r#"{
            "Version": 1,
            "Providers": [{
                "Id": "Codex",
                "Plan": "pro",
                "Metrics": [{"Kind": "Percent", "Label": "每周额度", "Window": 10080, "Percent": 25.0, "Unlimited": false}],
                "Days": [
                    {"Day": "2027-01-02T00:00:00", "Model": "deepseek-flash", "Input": 1000000, "CacheRead": 0, "Output": 0, "Fast": false},
                    {"Day": "2026-12-20T00:00:00", "Model": "deepseek-flash", "Input": 2000000, "CacheRead": 0, "Output": 0, "Fast": false}
                ]
            }]
        }"#;
        let providers = parse_usage_last_seen(json);
        assert_eq!(providers.len(), 1);
        assert_eq!(providers[0].metrics[0].remaining_pct, 75.0);
        let pricing = PricingCatalog::bundled();
        let today = Date::new(2027, 1, 2);

        let s_today = summarize(&providers, DateFilter::Today, today, &pricing);
        assert_eq!(s_today.total_input, 1_000_000);
        assert_eq!(s_today.active_days.len(), 2);

        let s_all = summarize(&providers, DateFilter::All, today, &pricing);
        assert_eq!(s_all.total_input, 3_000_000);
        assert!(s_all.total_cost_usd > 0.0);

        let s_one = summarize(&providers, DateFilter::SingleDay(Date::new(2026, 12, 20)), today, &pricing);
        assert_eq!(s_one.total_input, 2_000_000);
    }
}
