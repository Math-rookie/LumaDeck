//! Pure-Rust online lyrics (Kugou KRC syllable -> NetEase -> LRCLIB) and cover fallback.
use crate::image::{self, Pixels};
use crate::web;
use serde_json::Value;
use smooth_core::lyrics::{self, Line};
use smooth_core::search::encode;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct FetchedLyrics {
    pub source: &'static str,
    pub lines: Arc<[Line]>,
}

/// Fetches best available lyrics for a track. Runs on a background thread.
pub fn fetch_lyrics(title: &str, artist: &str, duration: f64) -> Option<FetchedLyrics> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let artist = artist.trim();
    if let Some(k) = fetch_kugou_krc(title, artist, duration) {
        return Some(k);
    }
    if let Some(ne) = fetch_netease(title, artist, duration) {
        return Some(ne);
    }
    fetch_lrclib(title, artist, duration)
}

fn fetch_kugou_krc(title: &str, artist: &str, duration: f64) -> Option<FetchedLyrics> {
    let kw = if artist.is_empty() { title.to_string() } else { format!("{artist} {title}") };
    let search_url = format!(
        "https://mobilecdn.kugou.com/api/v3/search/song?format=json&keyword={}&page=1&pagesize=5&showtype=1",
        encode(&kw)
    );
    let body = web::fetch_headers(&search_url, &[("User-Agent", "Mozilla/5.0")], 512 * 1024, |_| {}).ok()?;
    let json: Value = serde_json::from_slice(&body).ok()?;
    let info = json.pointer("/data/info")?.as_array()?;
    let best = info
        .iter()
        .filter_map(|item| {
            let hash = item.get("hash").and_then(Value::as_str)?.trim();
            if hash.is_empty() {
                return None;
            }
            let d = item.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
            let diff = if duration > 0.0 && d > 0.0 { (d - duration).abs() } else { 0.0 };
            let name = item.get("songname").and_then(Value::as_str).unwrap_or("").to_lowercase();
            let title_penalty = if name.contains(&title.to_lowercase()) { 0.0 } else { 50.0 };
            Some((hash.to_string(), diff + title_penalty))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if best.1 > 45.0 {
        return None;
    }

    let cand_url = format!("https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&hash={}", encode(&best.0));
    let cand_body = web::fetch_headers(&cand_url, &[("User-Agent", "Mozilla/5.0")], 512 * 1024, |_| {}).ok()?;
    let cand_json: Value = serde_json::from_slice(&cand_body).ok()?;
    let candidates = cand_json.get("candidates")?.as_array()?;
    let cand = candidates
        .iter()
        .filter_map(|c| {
            let id = c.get("id").and_then(Value::as_str)?.trim();
            let key = c.get("accesskey").and_then(Value::as_str)?.trim();
            if id.is_empty() || key.is_empty() {
                return None;
            }
            let d_ms = c.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
            let diff = if duration > 0.0 && d_ms > 0.0 { (d_ms / 1000.0 - duration).abs() } else { 0.0 };
            let score = c.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            Some((id.to_string(), key.to_string(), diff - score * 0.02))
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))?;

    let dl_url = format!(
        "https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=krc&charset=utf8",
        encode(&cand.0),
        encode(&cand.1)
    );
    let dl_body = web::fetch_headers(&dl_url, &[("User-Agent", "Mozilla/5.0")], 1024 * 1024, |_| {}).ok()?;
    let dl_json: Value = serde_json::from_slice(&dl_body).ok()?;
    let content_b64 = dl_json.get("content").and_then(Value::as_str)?;
    let raw = lyrics::decode_base64(content_b64)?;
    let krc_text = lyrics::decrypt_krc(&raw)?;
    let lines = lyrics::parse_krc(&krc_text);
    (!lines.is_empty()).then(|| FetchedLyrics { source: "Kugou", lines: lines.into() })
}

fn fetch_netease(title: &str, artist: &str, duration: f64) -> Option<FetchedLyrics> {
    let kw = if artist.is_empty() { title.to_string() } else { format!("{title} {artist}") };
    let search_url = format!("https://music.163.com/api/search/get/web?s={}&type=1&limit=5", encode(&kw));
    let headers = [("Referer", "https://music.163.com/"), ("User-Agent", "Mozilla/5.0")];
    let body = web::fetch_headers(&search_url, &headers, 512 * 1024, |_| {}).ok()?;
    let json: Value = serde_json::from_slice(&body).ok()?;
    let songs = json.pointer("/result/songs")?.as_array()?;
    let best_id = songs
        .iter()
        .filter_map(|s| {
            let id = s.get("id").and_then(Value::as_u64)?;
            let d = s.get("duration").and_then(Value::as_f64).unwrap_or(0.0) / 1000.0;
            let diff = if duration > 0.0 && d > 0.0 { (d - duration).abs() } else { 0.0 };
            Some((id, diff))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    if duration > 0.0 && best_id.1 > 12.0 {
        return None;
    }

    let lrc_url = format!("https://music.163.com/api/song/lyric?id={}&lv=1&tv=1", best_id.0);
    let lrc_body = web::fetch_headers(&lrc_url, &headers, 512 * 1024, |_| {}).ok()?;
    let lrc_json: Value = serde_json::from_slice(&lrc_body).ok()?;
    let raw_lrc = lrc_json.pointer("/lrc/lyric").and_then(Value::as_str)?;
    let mut lines = lyrics::parse(raw_lrc);
    if lines.is_empty() {
        return None;
    }
    if let Some(tlyric) = lrc_json.pointer("/tlyric/lyric").and_then(Value::as_str) {
        lyrics::merge_translation(&mut lines, tlyric);
    }
    Some(FetchedLyrics { source: "NetEase", lines: lines.into() })
}

fn fetch_lrclib(title: &str, artist: &str, duration: f64) -> Option<FetchedLyrics> {
    let url = lyrics::address(title, artist, duration)?;
    let text = web::get(&url).ok()?;
    let list = lyrics::songs(&text);
    let picked = lyrics::pick(&list, duration).or_else(|| list.first())?;
    Some(FetchedLyrics { source: "LRCLIB", lines: picked.lines.clone() })
}

/// Fetches album artwork fallback when GSMTC doesn't supply one (capped to 160 px).
pub fn fetch_cover(title: &str, artist: &str) -> Option<Arc<Pixels>> {
    let term = if artist.trim().is_empty() { title.trim().to_string() } else { format!("{} {}", title.trim(), artist.trim()) };
    if term.is_empty() {
        return None;
    }
    let url = format!("https://itunes.apple.com/search?term={}&entity=song&limit=3", encode(&term));
    let body = web::fetch_headers(&url, &[("User-Agent", "Mozilla/5.0")], 256 * 1024, |_| {}).ok()?;
    let json: Value = serde_json::from_slice(&body).ok()?;
    let art_url = json
        .get("results")?
        .as_array()?
        .iter()
        .find_map(|r| r.get("artworkUrl100").and_then(Value::as_str))?;
    let hi_url = art_url.replace("100x100bb", "300x300bb");
    let img_bytes = web::fetch_headers(&hi_url, &[("User-Agent", "Mozilla/5.0")], 2 * 1024 * 1024, |_| {}).ok()?;
    image::decode(&img_bytes, 160).ok().map(Arc::new)
}
