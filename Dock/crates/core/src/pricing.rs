//! Pure-Rust model pricing catalog compatible with BrimDeck/LumaDeck Island JSON caches.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const SOURCE_URL: &str = "https://openrouter.ai/api/v1/models";
const BUNDLED_CATALOG: &str = include_str!("../catalog.json");

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TokenPrices {
    /// USD per single token.
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_hour: Option<f64>,
}

impl TokenPrices {
    pub fn per_million(input: f64, output: f64, cache_read: Option<f64>) -> Self {
        Self {
            input: input / 1_000_000.0,
            output: output / 1_000_000.0,
            cache_read: cache_read.map(|v| v / 1_000_000.0),
            cache_write: Some(input / 1_000_000.0),
            cache_write_hour: Some(input / 1_000_000.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PriceTier {
    pub min_prompt_tokens: u64,
    pub prices: TokenPrices,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelPrice {
    pub model: String,
    pub prices: TokenPrices,
    #[serde(default)]
    pub tiers: Vec<PriceTier>,
    #[serde(default)]
    pub off_peak: Option<TokenPrices>,
    #[serde(default)]
    pub manual: bool,
}

impl ModelPrice {
    pub fn active_prices(&self, prompt_tokens: u64, unix_secs: Option<i64>) -> TokenPrices {
        let mut base = self.prices;
        if let Some(off) = self.off_peak {
            if let Some(ts) = unix_secs {
                if !is_deepseek_peak(ts) {
                    base = off;
                }
            }
        }
        let mut chosen = base;
        for tier in &self.tiers {
            if prompt_tokens >= tier.min_prompt_tokens {
                chosen = tier.prices;
            }
        }
        chosen
    }
}

/// Beijing weekday peak hours: Mon–Fri 09:00–12:00 and 14:00–18:00 UTC+8.
pub fn is_deepseek_peak(unix_secs: i64) -> bool {
    let bj = unix_secs.saturating_add(8 * 3600);
    let days = bj.div_euclid(86_400);
    // 1970-01-01 was Thursday (index 3 when Monday = 0).
    let weekday = (days + 3).rem_euclid(7);
    if weekday >= 5 {
        return false;
    }
    let sec_of_day = bj.rem_euclid(86_400);
    let hour = sec_of_day / 3600;
    (9..12).contains(&hour) || (14..18).contains(&hour)
}

fn built_in_models() -> Vec<ModelPrice> {
    let deepseek = |id: &str, inp: f64, out: f64, cr: f64| ModelPrice {
        model: id.to_string(),
        prices: TokenPrices::per_million(inp, out, Some(cr)),
        tiers: Vec::new(),
        off_peak: Some(TokenPrices::per_million(inp * 0.5, out * 0.5, Some(cr * 0.5))),
        manual: false,
    };
    vec![
        deepseek("deepseek-flash", 0.30, 1.20, 0.006),
        deepseek("deepseek-v4.1-flash", 0.30, 1.20, 0.006),
        deepseek("deepseek-v4-flash", 0.30, 1.20, 0.006),
        deepseek("deepseek-v4-pro", 1.32, 3.96, 0.044),
        ModelPrice {
            model: "seed-2.1-pro".to_string(),
            prices: TokenPrices::per_million(1.00, 5.00, Some(0.20)),
            tiers: Vec::new(),
            off_peak: None,
            manual: false,
        },
        ModelPrice {
            model: "seed-2.0-code".to_string(),
            prices: TokenPrices::per_million(0.50, 3.00, Some(0.10)),
            tiers: vec![PriceTier { min_prompt_tokens: 128_000, prices: TokenPrices::per_million(1.00, 6.00, Some(0.20)) }],
            off_peak: None,
            manual: false,
        },
    ]
}

pub fn normalize_id(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for suffix in [" (low)", " (medium)", " (high)", " (xhigh)", " (max)"] {
        if let Some(base) = s.strip_suffix(suffix) {
            s = base.trim().to_string();
        }
    }
    if let Some(idx) = s.find(":free") {
        s.truncate(idx);
    }
    s
}

fn strip_vendor(s: &str) -> &str {
    s.rsplit_once('/').map_or(s, |(_, tail)| tail)
}

fn strip_effort(s: &str) -> &str {
    for suf in ["-low", "-medium", "-high", "-xhigh", "-max", "-s", "-control", "-tiered-high"] {
        if let Some(base) = s.strip_suffix(suf) {
            if base.len() >= 4 {
                return base;
            }
        }
    }
    s
}

fn strip_date(s: &str) -> &str {
    if s.len() > 9 {
        let tail = &s[s.len() - 8..];
        if s.as_bytes()[s.len() - 9] == b'-' && tail.bytes().all(|b| b.is_ascii_digit()) {
            return &s[..s.len() - 9];
        }
    }
    s
}

fn parse_num(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    v.as_str()?.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

fn parse_openrouter_prices(p: &Value) -> Option<TokenPrices> {
    let input = parse_num(&p["prompt"])?.max(0.0);
    let output = parse_num(&p["completion"])?.max(0.0);
    let cache_read = parse_num(&p["input_cache_read"]).map(|v| v.max(0.0));
    let cache_write = parse_num(&p["input_cache_write"]).map(|v| v.max(0.0));
    let cache_write_hour = parse_num(&p["input_cache_write_1h"]).map(|v| v.max(0.0)).or(cache_write);
    Some(TokenPrices { input, output, cache_read, cache_write, cache_write_hour })
}

pub fn parse_openrouter_catalog(json: &str) -> Vec<ModelPrice> {
    let Ok(root) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(items) = root.get("data").and_then(Value::as_array) else { return Vec::new() };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else { continue };
        let id = normalize_id(id);
        if id.is_empty() {
            continue;
        }
        let Some(pricing) = item.get("pricing") else { continue };
        let Some(prices) = parse_openrouter_prices(pricing) else { continue };
        let mut tiers = Vec::new();
        if let Some(overrides) = pricing.get("overrides").and_then(Value::as_array) {
            for ov in overrides {
                if let (Some(min_t), Some(tp)) = (ov.get("min_prompt_tokens").and_then(Value::as_u64), parse_openrouter_prices(ov)) {
                    tiers.push(PriceTier { min_prompt_tokens: min_t, prices: tp });
                }
            }
            tiers.sort_by_key(|t| t.min_prompt_tokens);
        }
        out.push(ModelPrice { model: id, prices, tiers, off_peak: None, manual: false });
    }
    out
}

fn parse_island_models(val: &Value, manual: bool) -> Vec<ModelPrice> {
    let Some(arr) = val.as_array() else { return Vec::new() };
    let mut out = Vec::new();
    for item in arr {
        let Some(model) = item.get("Model").or_else(|| item.get("model")).and_then(Value::as_str) else { continue };
        let model = normalize_id(model);
        let p = item.get("Prices").or_else(|| item.get("prices")).unwrap_or(&Value::Null);
        let Some(input) = parse_num(p.get("Input").or_else(|| p.get("input")).unwrap_or(&Value::Null)) else { continue };
        let Some(output) = parse_num(p.get("Output").or_else(|| p.get("output")).unwrap_or(&Value::Null)) else { continue };
        let cache_read = parse_num(p.get("CacheRead").or_else(|| p.get("cache_read")).unwrap_or(&Value::Null));
        let cache_write = parse_num(p.get("CacheWrite").or_else(|| p.get("cache_write")).unwrap_or(&Value::Null));
        let cache_write_hour = parse_num(p.get("CacheWriteHour").or_else(|| p.get("cache_write_hour")).unwrap_or(&Value::Null));
        let mut tiers = Vec::new();
        if let Some(t_arr) = item.get("Tiers").or_else(|| item.get("tiers")).and_then(Value::as_array) {
            for t in t_arr {
                let min_t = t.get("MinimumPromptTokens").or_else(|| t.get("min_prompt_tokens")).and_then(Value::as_u64).unwrap_or(0);
                let tp = t.get("Prices").or_else(|| t.get("prices")).unwrap_or(&Value::Null);
                if let (Some(ti), Some(to)) = (parse_num(tp.get("Input").or_else(|| tp.get("input")).unwrap_or(&Value::Null)), parse_num(tp.get("Output").or_else(|| tp.get("output")).unwrap_or(&Value::Null))) {
                    tiers.push(PriceTier {
                        min_prompt_tokens: min_t,
                        prices: TokenPrices {
                            input: ti,
                            output: to,
                            cache_read: parse_num(tp.get("CacheRead").or_else(|| tp.get("cache_read")).unwrap_or(&Value::Null)),
                            cache_write: parse_num(tp.get("CacheWrite").or_else(|| tp.get("cache_write")).unwrap_or(&Value::Null)),
                            cache_write_hour: parse_num(tp.get("CacheWriteHour").or_else(|| tp.get("cache_write_hour")).unwrap_or(&Value::Null)),
                        },
                    });
                }
            }
            tiers.sort_by_key(|t| t.min_prompt_tokens);
        }
        out.push(ModelPrice { model, prices: TokenPrices { input, output, cache_read, cache_write, cache_write_hour }, tiers, off_peak: None, manual });
    }
    out
}

#[derive(Clone, Debug)]
pub struct PricingCatalog {
    remote: HashMap<String, ModelPrice>,
    manual: HashMap<String, ModelPrice>,
    models: Vec<ModelPrice>,
    by_short: HashMap<String, String>,
    pub updated_at: Option<String>,
}

impl Default for PricingCatalog {
    fn default() -> Self {
        Self::bundled()
    }
}

impl PricingCatalog {
    pub fn bundled() -> Self {
        let mut remote = HashMap::new();
        for m in built_in_models() {
            remote.insert(m.model.clone(), m);
        }
        for m in parse_openrouter_catalog(BUNDLED_CATALOG) {
            remote.entry(m.model.clone()).or_insert(m);
        }
        let mut cat = Self { remote, manual: HashMap::new(), models: Vec::new(), by_short: HashMap::new(), updated_at: Some("2026-12-27".into()) };
        cat.rebuild();
        cat
    }

    pub fn load_from_dir(dir: &Path) -> Self {
        let mut cat = Self::bundled();
        if let Ok(text) = fs::read_to_string(dir.join("model-prices.json")) {
            if let Ok(root) = serde_json::from_str::<Value>(&text) {
                if let Some(ts) = root.get("updatedAt").and_then(Value::as_str) {
                    cat.updated_at = Some(ts.chars().take(10).collect());
                }
                let loaded = if root.get("data").is_some() {
                    parse_openrouter_catalog(&text)
                } else if let Some(models) = root.get("models") {
                    parse_island_models(models, false)
                } else if let Some(catalog) = root.get("catalog") {
                    parse_openrouter_catalog(&catalog.to_string())
                } else {
                    Vec::new()
                };
                for m in loaded {
                    cat.remote.insert(m.model.clone(), m);
                }
            }
        }
        if let Ok(text) = fs::read_to_string(dir.join("manual-model-prices.json")) {
            if let Ok(val) = serde_json::from_str::<Value>(&text) {
                let arr = val.get("models").or(Some(&val)).unwrap();
                for m in parse_island_models(arr, true) {
                    cat.manual.insert(m.model.clone(), m);
                }
            }
        }
        cat.rebuild();
        cat
    }

    fn rebuild(&mut self) {
        let mut merged: HashMap<String, ModelPrice> = self.remote.clone();
        for (k, v) in &self.manual {
            let mut m = v.clone();
            m.manual = true;
            merged.insert(k.clone(), m);
        }
        self.by_short.clear();
        let mut list: Vec<ModelPrice> = merged.into_values().collect();
        list.sort_by(|a, b| b.manual.cmp(&a.manual).then_with(|| a.model.cmp(&b.model)));
        for m in &list {
            let short = strip_vendor(&m.model).to_string();
            self.by_short.entry(short).or_insert_with(|| m.model.clone());
        }
        self.models = list;
    }

    pub fn len(&self) -> usize {
        self.models.len()
    }

    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    pub fn apply_openrouter_json(&mut self, json: &str, today_iso: &str) -> usize {
        let list = parse_openrouter_catalog(json);
        let n = list.len();
        if n > 0 {
            for m in list {
                self.remote.insert(m.model.clone(), m);
            }
            self.updated_at = Some(today_iso.to_string());
            self.rebuild();
        }
        n
    }

    pub fn save_remote_cache(dir: &Path, openrouter_json: &str, updated_at_iso: &str) -> std::io::Result<()> {
        let parsed = parse_openrouter_catalog(openrouter_json);
        if parsed.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let out = serde_json::json!({
            "updatedAt": updated_at_iso,
            "stamp": "rust-v1",
            "models": parsed.iter().map(|m| serde_json::json!({
                "Model": m.model,
                "Prices": {
                    "Input": m.prices.input,
                    "Output": m.prices.output,
                    "CacheRead": m.prices.cache_read,
                    "CacheWrite": m.prices.cache_write,
                    "CacheWriteHour": m.prices.cache_write_hour,
                },
                "Tiers": m.tiers.iter().map(|t| serde_json::json!({
                    "MinimumPromptTokens": t.min_prompt_tokens,
                    "Prices": {
                        "Input": t.prices.input,
                        "Output": t.prices.output,
                        "CacheRead": t.prices.cache_read,
                        "CacheWrite": t.prices.cache_write,
                        "CacheWriteHour": t.prices.cache_write_hour,
                    }
                })).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        });
        fs::write(dir.join("model-prices.json"), serde_json::to_string_pretty(&out).unwrap_or_default())
    }

    pub fn upsert_manual(&mut self, model: &str, input_per_m: f64, output_per_m: f64, cache_read_per_m: Option<f64>) -> bool {
        let id = normalize_id(model);
        if id.is_empty() || !input_per_m.is_finite() || !output_per_m.is_finite() || input_per_m < 0.0 || output_per_m < 0.0 {
            return false;
        }
        let cr = cache_read_per_m.filter(|v| v.is_finite() && *v >= 0.0);
        self.manual.insert(
            id.clone(),
            ModelPrice { model: id, prices: TokenPrices::per_million(input_per_m, output_per_m, cr), tiers: Vec::new(), off_peak: None, manual: true },
        );
        self.rebuild();
        true
    }

    pub fn remove_manual(&mut self, model: &str) -> bool {
        let id = normalize_id(model);
        let removed = self.manual.remove(&id).is_some();
        if removed {
            self.rebuild();
        }
        removed
    }

    pub fn save_manual(&self, dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let list: Vec<Value> = self
            .manual
            .values()
            .map(|m| {
                serde_json::json!({
                    "Model": m.model,
                    "Prices": {
                        "Input": m.prices.input,
                        "Output": m.prices.output,
                        "CacheRead": m.prices.cache_read,
                        "CacheWrite": m.prices.cache_write,
                        "CacheWriteHour": m.prices.cache_write_hour,
                    },
                    "Tiers": []
                })
            })
            .collect();
        let json = serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".into());
        fs::write(dir.join("manual-model-prices.json"), json)
    }

    fn lookup_one(&self, raw: &str) -> Option<&ModelPrice> {
        let norm = normalize_id(raw);
        if norm.is_empty() {
            return None;
        }
        let candidates = [
            norm.as_str(),
            strip_vendor(&norm),
            strip_date(&norm),
            strip_date(strip_vendor(&norm)),
            strip_effort(&norm),
            strip_effort(strip_vendor(&norm)),
        ];
        for cand in candidates {
            if let Some(m) = self.manual.get(cand) {
                return Some(m);
            }
            if let Some(m) = self.remote.get(cand) {
                return Some(m);
            }
            if let Some(full) = self.by_short.get(cand) {
                if let Some(m) = self.manual.get(full).or_else(|| self.remote.get(full)) {
                    return Some(m);
                }
            }
        }
        let dotted = strip_vendor(&norm).replace("-4-", "-4.").replace("-5-", "-5.").replace("-6-", "-6.");
        if let Some(full) = self.by_short.get(&dotted) {
            return self.manual.get(full).or_else(|| self.remote.get(full));
        }
        None
    }

    pub fn find(&self, model: &str, price_model: Option<&str>) -> Option<&ModelPrice> {
        price_model.and_then(|pm| self.lookup_one(pm)).or_else(|| self.lookup_one(model))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cost_for(
        &self,
        model: &str,
        price_model: Option<&str>,
        input: u64,
        cache_read: u64,
        cache_write: u64,
        cache_write_hour: u64,
        output: u64,
        fast: bool,
        unix_secs: Option<i64>,
    ) -> Option<f64> {
        let entry = self.find(model, price_model)?;
        let prompt_total = input.saturating_add(cache_read).saturating_add(cache_write).saturating_add(cache_write_hour);
        let p = entry.active_prices(prompt_total, unix_secs);
        let mut usd = input as f64 * p.input + output as f64 * p.output;
        if let Some(cr) = p.cache_read {
            usd += cache_read as f64 * cr;
        } else {
            usd += cache_read as f64 * p.input;
        }
        if let Some(cw) = p.cache_write {
            usd += cache_write as f64 * cw;
        }
        if let Some(cwh) = p.cache_write_hour {
            usd += cache_write_hour as f64 * cwh;
        }
        if fast {
            usd *= 2.0;
        }
        Some(usd)
    }

    pub fn search(&self, query: &str) -> Vec<&ModelPrice> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.models.iter().collect();
        }
        self.models.iter().filter(|m| m.model.contains(&q)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_pricing_loads_catalog_and_supports_builtin_tiers_and_manual() {
        let mut cat = PricingCatalog::bundled();
        assert!(cat.len() > 100, "expected bundled catalog >100, got {}", cat.len());

        // DeepSeek peak (Mon 10:00 Beijing = 02:00 UTC) vs off-peak (Sat).
        let mon_10_bj = 1767578400; // 2026-01-05 02:00:00 UTC (Mon 10:00 UTC+8)
        let sat_10_bj = 1767405600; // 2026-01-03 02:00:00 UTC (Sat 10:00 UTC+8)
        assert!(is_deepseek_peak(mon_10_bj));
        assert!(!is_deepseek_peak(sat_10_bj));
        let peak = cat.cost_for("deepseek-flash", None, 1_000_000, 0, 0, 0, 0, false, Some(mon_10_bj)).unwrap();
        let off = cat.cost_for("deepseek-flash", None, 1_000_000, 0, 0, 0, 0, false, Some(sat_10_bj)).unwrap();
        assert!((peak - 0.30).abs() < 1e-6);
        assert!((off - 0.15).abs() < 1e-6);

        // Seed 2.0 code tier jump above 128k prompt tokens.
        let low = cat.cost_for("seed-2.0-code", None, 100_000, 0, 0, 0, 0, false, None).unwrap();
        let high = cat.cost_for("seed-2.0-code", None, 200_000, 0, 0, 0, 0, false, None).unwrap();
        assert!((low - 0.05).abs() < 1e-6);
        assert!((high - 0.20).abs() < 1e-6);

        // Manual override takes priority and survives search.
        assert!(cat.upsert_manual("my-custom-model", 2.0, 8.0, Some(0.5)));
        let custom = cat.cost_for("my-custom-model", None, 500_000, 500_000, 0, 0, 250_000, false, None).unwrap();
        assert!((custom - 3.25).abs() < 1e-6);
        assert!(cat.search("my-custom").first().is_some_and(|m| m.manual));
        assert!(cat.remove_manual("my-custom-model"));
    }
}
