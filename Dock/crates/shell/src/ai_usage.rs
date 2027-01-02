//! Native Rust AI usage & pricing loader/saver (preserves Island\usage-last-seen.json and manual-model-prices.json).
use smooth_core::ai_history::{parse_usage_last_seen, ProviderUsage};
use smooth_core::date::Date;
use smooth_core::pricing::PricingCatalog;
use std::fs;
use std::path::PathBuf;

pub fn island_data_dir() -> PathBuf {
    smooth_platform::util::data_dir().join("Island")
}

pub fn ai_reminders_path() -> PathBuf {
    smooth_platform::util::data_dir().join("ai-reminders.json")
}

pub fn load_pricing() -> PricingCatalog {
    PricingCatalog::load_from_dir(&island_data_dir())
}

pub fn save_manual_pricing(catalog: &PricingCatalog) -> std::io::Result<()> {
    catalog.save_manual(&island_data_dir())
}

pub fn refresh_online_pricing(today_iso: &str) -> Result<PricingCatalog, String> {
    let text = smooth_platform::web::get(smooth_core::pricing::SOURCE_URL).map_err(|e| format!("无法获取在线价格表：{e}"))?;
    let mut cat = load_pricing();
    let count = cat.apply_openrouter_json(&text, today_iso);
    if count == 0 {
        return Err("在线价格表返回为空".into());
    }
    let _ = PricingCatalog::save_remote_cache(&island_data_dir(), &text, today_iso);
    Ok(cat)
}

pub fn load_usage_history() -> Vec<ProviderUsage> {
    let path = island_data_dir().join("usage-last-seen.json");
    let Ok(text) = fs::read_to_string(&path) else { return Vec::new() };
    parse_usage_last_seen(&text)
}

/// Loads `ai-reminders.json` disabled flags for Codex, Antigravity, DeepSeek, Gemini.
pub fn load_ai_reminder_enabled() -> [bool; 4] {
    let path = ai_reminders_path();
    let Ok(text) = fs::read_to_string(path) else { return [true; 4] };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text.strip_prefix('\u{feff}').unwrap_or(&text)) else { return [true; 4] };
    let ids = ["codex", "antigravity", "deepseek", "gemini"];
    ids.map(|id| {
        let dis = val.get("disabled").and_then(|v| v.as_array()).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(id)));
        let disc = val.get("disconnected").and_then(|v| v.as_array()).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(id)));
        !(dis || disc)
    })
}

pub fn save_ai_reminder_enabled(enabled: [bool; 4]) -> std::io::Result<()> {
    let ids = ["codex", "antigravity", "deepseek", "gemini"];
    let disabled: Vec<&str> = ids.iter().zip(enabled).filter_map(|(&id, on)| (!on).then_some(id)).collect();
    let json = serde_json::json!({ "disabled": disabled });
    let dir = smooth_platform::util::data_dir();
    fs::create_dir_all(&dir)?;
    fs::write(ai_reminders_path(), serde_json::to_string_pretty(&json).unwrap_or_default())
}

/// Helper returning today's local date from `smooth_platform::util::now()`.
pub fn today_date() -> Date {
    smooth_core::date::Date::from_days(smooth_platform::util::now() / smooth_core::date::DAY)
}
