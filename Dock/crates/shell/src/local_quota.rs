//! Read-only summaries for the non-WPF layouts. Called on a worker only when opted in.
//! No provider commands, auth files, network requests or writes.
use serde_json::Value;
use smooth_core::date::{Date, DAY};
use std::fs::{self, File, Metadata};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT};

const FILES: usize = 6;
const TAIL: usize = 256 * 1024;
const MAX_LINE: usize = 16 * 1024;
const SHORT: i64 = 300;
const WEEK: i64 = 10080;
type Sample = (i64, (u8, u8));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readings {
    pub codex: Option<(u8, u8)>,
    pub antigravity: Option<SavedQuota>,
    pub codex_off: bool,
    pub antigravity_off: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedQuota {
    pub remaining: u8,
    pub window: &'static str,
    pub gemini: bool,
}

impl SavedQuota {
    pub fn label(self) -> String {
        [if self.gemini { "Gemini" } else { "" }, self.window].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

pub fn read() -> Readings {
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else { return Readings::default() };
    let now = now.as_secs() as i64;
    let island = smooth_platform::util::data_dir().join("Island");
    let local = local_dir(&island);
    let prefs = local.then(|| island_json(&island.join("settings.json"))).flatten();
    let source = |key: &str| prefs.as_ref()?.get("Apps")?.as_array()?.iter().find(|app| app["QuotaSource"] == key);
    let codex_off = source("codex").is_some_and(|app| app["Enabled"] == false);
    let gravity = source("antigravity");
    let antigravity_off = gravity.is_some_and(|app| app["Enabled"] == false);
    let antigravity = if local && !antigravity_off {
        let cli = gravity.is_some_and(|app| app["LiveQuota"] == true);
        island_json(&island.join("usage-last-seen.json")).and_then(|cache| saved_quota(&cache, now, cli))
    } else {
        None
    };
    Readings { codex: if codex_off { None } else { codex(now) }, antigravity, codex_off, antigravity_off }
}

// Same read limit as UsageLastSeen. Ignore placeholders and links, including links to another profile.
fn island_json(path: &Path) -> Option<Value> {
    const LIMIT: u64 = 512 * 1024;
    let meta = fs::symlink_metadata(path).ok()?;
    if !plain(&meta) || !meta.is_file() || meta.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    File::open(path).ok()?.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

// The Windows island saves the *used* percentage. Its quota and history timestamps
// are independent, so a fresh history read cannot revive a stale account quota.
fn saved_quota(cache: &Value, now: i64, cli: bool) -> Option<SavedQuota> {
    if !cli || cache["Version"] != 1 {
        return None;
    }
    let row = cache["Providers"].as_array()?.iter().find(|p| p["Id"] == "Antigravity" && p["AntigravityCli"] == true)?;
    let time = if row["QuotaAt"].is_null() { &row["ReadAt"] } else { &row["QuotaAt"] };
    if !(0..=DAY).contains(&now.checked_sub(timestamp(time)?)?) {
        return None;
    }
    let available = row["Metrics"].as_array()?.iter().filter_map(|metric| {
        if metric["Kind"] != "Percent" || metric["Unlimited"] == true {
            return None;
        }
        for end in [&metric["ResetAt"], &metric["ExpiresAt"]] {
            if !end.is_null() && timestamp(end)? <= now {
                return None;
            }
        }
        let used = metric["Percent"].as_f64()?;
        if !(0.0..=100.0).contains(&used) {
            return None;
        }
        let gemini = metric["Label"].as_str()?.starts_with("Gemini");
        let minutes = metric["Window"].as_i64().filter(|v| *v > 0).unwrap_or(i64::MAX);
        let window = match minutes {
            SHORT => "5 小时",
            1440 => "每日",
            WEEK => "7 天",
            _ => "",
        };
        Some(((!gemini, minutes), SavedQuota { remaining: (100.0 - used).round() as u8, window, gemini }))
    });
    available.min_by_key(|(key, _)| *key).map(|(_, quota)| quota)
}

/// Remaining percentages, in order of 5 hours and 7 days. Refuse partial or
/// expired readings rather than assuming a window has just reset to 100%.
fn codex(now: i64) -> Option<(u8, u8)> {
    let home = std::env::var_os("CODEX_HOME").filter(|s| !s.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))?;
    let root = home.join("sessions");
    if !local_dir(&root) {
        return None;
    }
    let mut candidates = vec![];
    // Rollout paths can use the local date. Include both sides of UTC midnight.
    for offset in [-2, -1, 0, 1] {
        let day = Date::of(now).add(offset);
        let dir = root.join(format!("{:04}/{:02}/{:02}", day.y, day.m, day.d));
        if !local_dir(&dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.take(512).flatten() {
            let name = entry.file_name();
            if !name.to_str().is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl")) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() || !plain(&meta) {
                continue;
            }
            let Some(modified) = meta.modified().ok().and_then(|m| m.duration_since(UNIX_EPOCH).ok()) else { continue };
            if (0..SHORT * 60).contains(&(now - modified.as_secs() as i64)) {
                candidates.push((modified, entry.path()));
            }
        }
    }
    candidates.sort_unstable_by_key(|p| std::cmp::Reverse(p.0));
    candidates.into_iter().take(FILES).filter_map(|(_, path)| tail(&path, now)).max_by_key(|s| s.0).map(|s| s.1)
}

pub(super) fn plain(meta: &Metadata) -> bool {
    meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_OFFLINE.0) == 0
}

/// Skip UNC, mapped network drives, junctions and cloud placeholders.
pub(super) fn local_dir(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(p)) = parts.next() else { return false };
    let Prefix::Disk(drive) = p.kind() else { return false };
    if parts.next() != Some(Component::RootDir) {
        return false;
    }
    let mut at = PathBuf::from(format!("{}:\\", drive as char));
    const FIXED: u32 = 3;
    if unsafe { GetDriveTypeW(&HSTRING::from(at.as_os_str())) } != FIXED {
        return false;
    }
    for part in parts {
        let Component::Normal(name) = part else { return false };
        at.push(name);
        if !fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir() && plain(&m)) {
            return false;
        }
    }
    true
}

fn tail(path: &Path, now: i64) -> Option<Sample> {
    let mut file = File::open(path).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(TAIL as u64);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::with_capacity(TAIL);
    file.take(TAIL as u64).read_to_end(&mut bytes).ok()?;
    let lines = if start == 0 { &bytes[..] } else { &bytes[bytes.iter().position(|b| *b == b'\n')? + 1..] };
    latest(lines, now)
}

fn latest(bytes: &[u8], now: i64) -> Option<Sample> {
    bytes.rsplit(|b| *b == b'\n').filter(|l| l.len() <= MAX_LINE).filter_map(|l| sample(l, now)).max_by_key(|s| s.0)
}

fn sample(bytes: &[u8], now: i64) -> Option<Sample> {
    let line = std::str::from_utf8(bytes).ok()?;
    // Filter before JSON decoding. In particular, quoted JSON in a message
    // contains escaped quotes and never qualifies as a quota record.
    if !line.contains("\"token_count\"") || !line.contains("\"event_msg\"") || !line.contains("\"rate_limits\"") {
        return None;
    }
    let event: Value = serde_json::from_str(line).ok()?;
    let payload = event.get("payload")?;
    if event.get("type")? != "event_msg" || payload.get("type")? != "token_count" {
        return None;
    }
    let limits = payload.get("rate_limits")?;
    if limits.get("limit_id").is_some_and(|id| !id.is_null() && id != "codex") {
        return None;
    }
    for obj in [&event, payload, limits] {
        for key in ["provider", "model_provider", "provider_id"] {
            if obj.get(key).is_some_and(|v| v != "openai" && v != "codex") {
                return None;
            }
        }
    }
    let seen = timestamp(event.get("timestamp")?)?;
    if !(0..SHORT * 60).contains(&now.checked_sub(seen)?) {
        return None;
    }
    let first = limits.get("primary")?;
    let second = limits.get("secondary")?;
    let (short, week) = if first.get("window_minutes")?.as_i64()? == SHORT { (first, second) } else { (second, first) };
    let remaining = |w: &Value, minutes: i64| {
        if w.get("window_minutes")?.as_i64()? != minutes {
            return None;
        }
        let used = w.get("used_percent")?.as_f64()?;
        let reset = match w.get("resets_at") {
            Some(t) if !t.is_null() => t.as_i64()?,
            _ => seen.checked_add(w.get("resets_in_seconds")?.as_i64()?)?,
        };
        if !(0.0..=100.0).contains(&used) || reset <= now || reset > seen.checked_add(minutes * 60 + 1)? {
            return None;
        }
        Some((100.0 - used).round() as u8)
    };
    Some((seen, (remaining(short, SHORT)?, remaining(week, WEEK)?)))
}

fn timestamp(value: &Value) -> Option<i64> {
    if let Some(s) = value.as_i64() {
        return Some(if s > 100_000_000_000 { s / 1000 } else { s });
    }
    let raw = value.as_str()?;
    // System.Text.Json writes DateTimeOffset with the local UTC offset.
    let (s, offset) = if let Some(s) = raw.strip_suffix('Z') {
        (s, 0)
    } else {
        let (s, zone) = raw.split_at_checked(raw.len().checked_sub(6)?)?;
        let sign = match zone.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let h = zone.get(1..3)?.parse::<u8>().ok()?;
        let m = zone.get(4..)?.parse::<u8>().ok()?;
        if zone.as_bytes()[3] != b':' || h > 14 || m >= 60 || (h == 14 && m > 0) {
            return None;
        }
        (s, sign * (h as i64 * 3600 + m as i64 * 60))
    };
    let (whole, fraction) = s.split_once('.').unwrap_or((s, "0"));
    if whole.len() != 19 || fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let day = Date::parse(whole.get(..10)?)?;
    let clock = whole.get(10..)?.strip_prefix('T')?;
    let mut fields = clock.split(':').map(|f| f.parse::<u8>().ok());
    let (h, m, s) = (fields.next()??, fields.next()??, fields.next()??);
    (h < 24 && m < 60 && s < 60 && fields.next().is_none()).then(|| day.days() * DAY + h as i64 * 3600 + m as i64 * 60 + s as i64 - offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({"timestamp":"1970-01-01T00:01:40.500Z", "type":"event_msg","payload":{"type":"token_count","rate_limits":{
            "limit_id":"codex","primary":{"window_minutes":300,"used_percent":27.0,"resets_at":700},
            "secondary":{"window_minutes":10080,"used_percent":61,"resets_in_seconds":16000}
        }}})
    }

    #[test]
    fn luma_antigravity_uses_the_saved_quota_time_and_remaining_share() {
        let mut cache = json!({"Version":1,"Providers":[
            {"Id":"OpenCode","ReadAt":100, "Metrics":[{"Kind":"Percent","Percent":1,"Label":"OpenCode"}]},
            {"Id":"Antigravity","AntigravityCli":true,"ReadAt":120,"QuotaAt":"1970-01-01T08:01:40.1000000+08:00","Metrics":[
                {"Kind":"Percent","Label":"Claude · 5 小时","Window":300,"Percent":25},
                {"Kind":"Percent","Label":"Gemini · 7 天","Window":10080,"Percent":61},
                {"Kind":"Percent","Label":"Gemini · 5 小时","Window":300,"Percent":18,"ResetAt":"1970-01-01T00:05:00Z"}
            ]}
        ]});
        let five = Some(SavedQuota { remaining: 82, window: "5 小时", gemini: true });
        assert_eq!(saved_quota(&cache, 99, true), None);
        assert_eq!(saved_quota(&cache, 120, true), five);
        assert_eq!(saved_quota(&cache, 300, true), Some(SavedQuota { remaining: 39, window: "7 天", gemini: true }));
        assert_eq!(saved_quota(&cache, DAY + 101, true), None);
        cache["Providers"][1]["QuotaAt"] = Value::Null;
        assert_eq!(saved_quota(&cache, 121, true), five);
        assert_eq!(saved_quota(&cache, 121, false), None);
        cache["Providers"][1]["AntigravityCli"] = json!(false);
        assert_eq!(saved_quota(&cache, 121, true), None);
    }

    #[test]
    fn luma_antigravity_ignores_malformed_expired_and_unknown_data() {
        let mut cache = json!({"Version":1,"Providers":[{"Id":"Antigravity","AntigravityCli":true,"ReadAt":"1969-12-31T22:01:40-02:00","Metrics":[
            {"Kind":"Percent","Label":"Gemini","Percent":100,"ExpiresAt":121}
        ]}]});
        assert_eq!(saved_quota(&cache, 120, true).unwrap().remaining, 0);
        assert_eq!(saved_quota(&cache, 121, true), None);
        for (path, value) in [
            ("/Version", json!(2)),
            ("/Providers/0/Id", json!("OpenCode")),
            ("/Providers/0/ReadAt", json!("1970-01-01T00:01:40+25:00")),
            ("/Providers/0/Metrics/0/Kind", json!("Text")),
            ("/Providers/0/Metrics/0/Percent", json!(101)),
            ("/Providers/0/Metrics/0/Percent", json!(-1)),
            ("/Providers/0/Metrics/0/ExpiresAt", json!("not a date")),
        ] {
            let old = cache.pointer_mut(path).unwrap().take();
            *cache.pointer_mut(path).unwrap() = value;
            assert_eq!(saved_quota(&cache, 120, true), None, "{path}");
            *cache.pointer_mut(path).unwrap() = old;
        }
    }

    #[test]
    fn luma_reads_only_a_complete_current_pair() {
        let mut row = fixture();
        assert_eq!(sample(row.to_string().as_bytes(), 120), Some((100, (73, 39))));
        assert_eq!(sample(row.to_string().as_bytes(), 700), None);
        assert_eq!(sample(row.to_string().as_bytes(), 99), None);
        let limits = row["payload"]["rate_limits"].as_object_mut().unwrap();
        let a = limits.remove("primary").unwrap();
        let b = limits.remove("secondary").unwrap();
        limits.insert("primary".into(), b);
        limits.insert("secondary".into(), a);
        assert_eq!(sample(row.to_string().as_bytes(), 120), Some((100, (73, 39))));
    }

    #[test]
    fn luma_rejects_foreign_records_and_invalid_windows() {
        for (path, wrong) in [
            ("/type", json!("response_item")),
            ("/payload/type", json!("user_message")),
            ("/payload/rate_limits/limit_id", json!("codex_other")),
            ("/payload/rate_limits/primary/window_minutes", json!(301)),
            ("/payload/rate_limits/primary/used_percent", json!(-1)),
            ("/payload/rate_limits/secondary/used_percent", json!(101)),
            ("/payload/rate_limits/primary/resets_at", json!(1000000)),
            ("/payload/rate_limits/secondary/resets_in_seconds", json!(1)),
            ("/payload/rate_limits/secondary", Value::Null),
        ] {
            let mut row = fixture();
            *row.pointer_mut(path).unwrap() = wrong;
            assert_eq!(sample(row.to_string().as_bytes(), 120), None, "{path}");
        }
        let mut row = fixture();
        row["provider"] = json!("foreign");
        assert_eq!(sample(row.to_string().as_bytes(), 120), None);
    }

    #[test]
    fn luma_prefers_event_time_over_append_order_and_skips_torn_records() {
        let mut newer = fixture();
        newer["timestamp"] = json!(115);
        newer["payload"]["rate_limits"]["primary"]["used_percent"] = json!(99);
        let bytes = format!("{}\n{}\n{{\"type\":\"event_msg\",\"payload\":", newer, fixture());
        assert_eq!(latest(bytes.as_bytes(), 120), Some((115, (1, 39))));
        assert_eq!(latest(&[0xff, 0, 0], 120), None);
    }
}
