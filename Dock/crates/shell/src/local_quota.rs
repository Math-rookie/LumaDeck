//! Optional, read-only Codex plan indicator. Called on a worker only when opted in.
//! No provider commands, auth files, network requests or persistent cache.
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

/// Remaining percentages, in order of 5 hours and 7 days. Refuse partial or
/// expired readings rather than assuming a window has just reset to 100%.
pub fn read() -> Option<(u8, u8)> {
    let home = std::env::var_os("CODEX_HOME").filter(|s| !s.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))?;
    let root = home.join("sessions");
    if !local_dir(&root) {
        return None;
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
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

fn plain(meta: &Metadata) -> bool {
    meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_OFFLINE.0) == 0
}

/// Skip UNC, mapped network drives, junctions and cloud placeholders.
fn local_dir(path: &Path) -> bool {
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
    let s = raw.strip_suffix('Z').or_else(|| raw.strip_suffix("+00:00"))?;
    let (whole, fraction) = s.split_once('.').unwrap_or((s, "0"));
    if whole.len() != 19 || fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let day = Date::parse(whole.get(..10)?)?;
    let clock = whole.get(10..)?.strip_prefix('T')?;
    let mut fields = clock.split(':').map(|f| f.parse::<u8>().ok());
    let (h, m, s) = (fields.next()??, fields.next()??, fields.next()??);
    (h < 24 && m < 60 && s < 60 && fields.next().is_none()).then(|| day.days() * DAY + h as i64 * 3600 + m as i64 * 60 + s as i64)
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
