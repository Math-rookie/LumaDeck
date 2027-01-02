//! The words of a song and when each line (and syllable) of them is sung.
use crate::search::encode;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    /// Seconds from the start of the song.
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Seconds from the start.
    pub at: f64,
    /// End time in seconds (0.0 when unknown).
    pub end: f64,
    /// Empty while nobody sings.
    pub text: String,
    /// Optional syllable-level timings (from KRC).
    pub words: Vec<Word>,
    /// Optional translated line.
    pub translation: Option<String>,
}

impl Line {
    pub fn plain(at: f64, text: String) -> Self {
        Self { at, end: 0.0, text, words: Vec::new(), translation: None }
    }
}

/// One recording of a song.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub duration: f64,
    pub lines: Arc<[Line]>,
}

/// Seconds in `mm:ss`, `mm:ss.xx` or `mm:ss:xx`.
fn time(s: &str) -> Option<f64> {
    let (m, rest) = s.split_once(':')?;
    let m: u32 = m.trim().parse().ok()?;
    let s: f64 = rest.trim().replacen(':', ".", 1).parse().ok()?;
    (s.is_finite() && (0.0..60.0).contains(&s)).then_some(m as f64 * 60.0 + s)
}

/// Lines like `[01:02.50] words`, with several times in front if they are sung again.
pub fn parse(lrc: &str) -> Vec<Line> {
    let (mut out, mut offset) = (vec![], 0.0);
    for l in lrc.lines() {
        let (mut rest, mut times) = (l.trim(), vec![]);
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(t) = time(tag) {
                times.push(t);
            } else if let Some(ms) = tag.strip_prefix("offset:").and_then(|o| o.trim().parse::<i32>().ok()) {
                offset = ms as f64 / 1000.0;
            } else {
                break;
            }
            rest = after.trim_start();
        }
        out.extend(times.into_iter().map(|at| Line::plain(at, rest.trim().to_string())));
    }
    // A positive offset means the words come sooner.
    out.iter_mut().for_each(|l| l.at = (l.at - offset).max(0.0));
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    for i in 0..out.len() {
        if i + 1 < out.len() {
            out[i].end = out[i + 1].at;
        }
    }
    out
}

/// RFC 4648 base64 decoder (ignores ASCII whitespace).
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in input.as_bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let v = val(b)?;
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits) - 1;
        }
    }
    Some(out)
}

/// Decrypts Kugou `krc1` binary lyric payload into UTF-8 text.
pub fn decrypt_krc(raw: &[u8]) -> Option<String> {
    const KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];
    if raw.len() <= 4 || &raw[..4] != b"krc1" {
        return None;
    }
    let decrypted: Vec<u8> = raw[4..].iter().enumerate().map(|(i, &b)| b ^ KEY[i % KEY.len()]).collect();
    let inflated = miniz_oxide::inflate::decompress_to_vec_zlib(&decrypted).ok()?;
    let bytes = inflated.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&inflated);
    String::from_utf8(bytes.to_vec()).ok()
}

/// Parses Kugou KRC format `[start_ms,dur_ms]<w_off_ms,w_dur_ms,0>syllable...`.
pub fn parse_krc(krc: &str) -> Vec<Line> {
    let mut out = Vec::new();
    let mut offset_sec = 0.0f64;
    for raw_line in krc.lines() {
        let line = raw_line.trim();
        let Some((head, body)) = line.strip_prefix('[').and_then(|r| r.split_once(']')) else { continue };
        if let Some(ms) = head.strip_prefix("offset:").and_then(|o| o.trim().parse::<i32>().ok()) {
            offset_sec = ms as f64 / 1000.0;
            continue;
        }
        let Some((start_s, dur_s)) = head.split_once(',') else { continue };
        let (Ok(start_ms), Ok(dur_ms)) = (start_s.trim().parse::<f64>(), dur_s.trim().parse::<f64>()) else { continue };
        let line_start = (start_ms / 1000.0 - offset_sec).max(0.0);
        let line_end = line_start + (dur_ms / 1000.0).max(0.0);

        let mut words = Vec::new();
        let mut text = String::new();
        let mut rest = body;
        while let Some(lt) = rest.find('<') {
            if lt > 0 && words.is_empty() {
                text.push_str(&rest[..lt]);
            }
            let after_lt = &rest[lt + 1..];
            let Some(gt) = after_lt.find('>') else { break };
            let tag = &after_lt[..gt];
            let after_gt = &after_lt[gt + 1..];
            let next_lt = after_gt.find('<').unwrap_or(after_gt.len());
            let chunk = &after_gt[..next_lt];
            let mut parts = tag.split(',');
            if let (Some(w_off), Some(w_dur)) = (parts.next().and_then(|s| s.parse::<f64>().ok()), parts.next().and_then(|s| s.parse::<f64>().ok())) {
                let ws = (line_start + w_off / 1000.0).max(0.0);
                let we = (ws + (w_dur / 1000.0).max(0.0)).max(ws);
                if !chunk.is_empty() {
                    words.push(Word { start: ws, end: we, text: chunk.to_string() });
                }
            }
            text.push_str(chunk);
            rest = &after_gt[next_lt..];
        }
        if words.is_empty() && !body.is_empty() && !body.contains('<') {
            text = body.trim().to_string();
        }
        if text.trim().is_empty() {
            continue;
        }
        out.push(Line { at: line_start, end: line_end, text, words, translation: None });
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

/// Attaches translated LRC lines to existing lines by closest timestamp (within 0.45s).
pub fn merge_translation(lines: &mut [Line], trans_lrc: &str) {
    let trans = parse(trans_lrc);
    if trans.is_empty() {
        return;
    }
    for line in lines.iter_mut() {
        if let Some(best) = trans.iter().filter(|t| !t.text.is_empty() && (t.at - line.at).abs() <= 0.45).min_by(|a, b| (a.at - line.at).abs().total_cmp(&(b.at - line.at).abs())) {
            line.translation = Some(best.text.clone());
        }
    }
}

/// Returns the active line and its normalized karaoke fill progress `[0.0, 1.0]`.
pub fn progress_at(lines: &[Line], t: f64) -> Option<(&Line, f32)> {
    let idx = line_at(lines, t)?;
    let line = &lines[idx];
    if !line.words.is_empty() {
        let total_chars = line.text.chars().count().max(1) as f64;
        let mut lit_chars = 0.0;
        for w in &line.words {
            let wlen = w.text.chars().count() as f64;
            if t >= w.end {
                lit_chars += wlen;
            } else if t > w.start && w.end > w.start {
                lit_chars += wlen * ((t - w.start) / (w.end - w.start));
                break;
            } else {
                break;
            }
        }
        return Some((line, (lit_chars / total_chars).clamp(0.0, 1.0) as f32));
    }
    let next_at = lines.get(idx + 1).map(|n| n.at).unwrap_or(0.0);
    let end = if line.end > line.at { line.end } else { next_at };
    if end > line.at {
        let span = (end - line.at).max(0.2);
        Some((line, ((t - line.at) / span).clamp(0.0, 1.0) as f32))
    } else {
        Some((line, 1.0))
    }
}

/// The title without what shops and video sites add to it.
fn plain(title: &str) -> String {
    const WORDS: [&str; 8] = ["feat", "featuring", "ft", "audio", "áudio", "explicit", "4k", "hd"];
    const BEGINNINGS: [&str; 7] = ["official", "video", "vídeo", "clipe", "lyric", "remaster", "visuali"];
    let extra = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| WORDS.contains(&w) || BEGINNINGS.iter().any(|b| w.starts_with(b)));
    let mut t = title.trim().to_string();
    while let Some(open) = t.char_indices().filter(|c| matches!(c.1, '(' | '[')).map(|c| c.0).find(|i| extra(t[*i..].split([')', ']']).next().unwrap_or(""))) {
        let end = t[open..].find([')', ']']).map_or(t.len(), |e| open + e + 1);
        t.replace_range(open..end, "");
    }
    if let Some((song, more)) = t.rsplit_once(" - ") {
        if extra(more) {
            t = song.to_string();
        }
    }
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        title.trim().to_string()
    } else {
        t
    }
}

/// Where to ask for a song; `None` for what is hardly one.
pub fn address(title: &str, artist: &str, duration: f64) -> Option<String> {
    let artist = artist.trim().trim_end_matches(" - Topic").trim_end_matches("VEVO").trim();
    if title.trim().is_empty() || artist.is_empty() || duration > 0.0 && !(40.0..1200.0).contains(&duration) {
        return None;
    }
    // Video sites put the artist in front, and some channels leave out the spaces of the name. This goes before
    // anything else is cut away: "Video Games" behind it is the song.
    let name = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
    let (artist, title) = title.split_once(" - ").filter(|(a, _)| name(a) == name(artist)).unwrap_or((artist, title));
    Some(format!("https://lrclib.net/api/search?track_name={}&artist_name={}", encode(&plain(title)), encode(artist.trim())))
}

/// The recordings in an answer that say when each line is sung.
pub fn songs(json: &str) -> Vec<Song> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let song = |x: &Value| {
        let lines = parse(x["syncedLyrics"].as_str()?);
        (lines.len() > 1).then_some(Song { duration: x["duration"].as_f64()?, lines: lines.into() })
    };
    v.as_array().into_iter().flatten().filter_map(song).collect()
}

/// The recording that is as long as what is playing. In another one the words would come at the wrong time.
pub fn pick(songs: &[Song], duration: f64) -> Option<&Song> {
    let off = |s: &Song| (s.duration - duration).abs();
    songs.iter().filter(|s| duration > 0.0 && off(s) <= 3.0).min_by(|a, b| off(a).total_cmp(&off(b)))
}

/// The line at `t`, unless the first one is still to come.
pub fn line_at(lines: &[Line], t: f64) -> Option<usize> {
    lines.partition_point(|l| l.at <= t).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lines_in_order() {
        let l = parse("[ar:Somebody]\n[00:12.50] First\n[01:02.00][00:30:25] Again \n[00:20.00]\nno time\n[99] [00:61.0] odd\n[00:01.5");
        let want = [(12.5, "First"), (20.0, ""), (30.25, "Again"), (62.0, "Again")];
        assert_eq!(l.iter().map(|x| (x.at, x.text.as_str())).collect::<Vec<_>>(), want);
        assert_eq!(parse("[offset:500]\n[00:02.00]a\n[00:00.10]b").iter().map(|l| l.at).collect::<Vec<_>>(), [0.0, 1.5]);
        assert_eq!([0.0, 12.5, 29.0, 500.0].map(|t| line_at(&l, t)), [None, Some(0), Some(1), Some(3)]);
    }

    #[test]
    fn asks_for_the_song_itself() {
        for (title, want) in [
            ("Song (feat. Other) [Official Video]", "Song"),
            ("Song - 2011 Remaster", "Song"),
            ("Song (Part 2)", "Song (Part 2)"),
            ("Song - Live", "Song - Live"),
            ("Canção (Clipe Oficial", "Canção"),
            ("(Official Video)", "(Official Video)"),
            ("Song (Defeated)", "Song (Defeated)"),
            ("Song (Remastered 2009) [HD]", "Song"),
        ] {
            assert_eq!(plain(title), want);
        }
        assert_eq!(address("Band - A Song (Official Audio)", "Band - Topic", 200.0).unwrap(), "https://lrclib.net/api/search?track_name=A%20Song&artist_name=Band");
        // The words that are cut away can also be a part of the song.
        assert_eq!(address("A Band - Video Games (Official Video)", "A Band", 200.0).unwrap(), "https://lrclib.net/api/search?track_name=Video%20Games&artist_name=A%20Band");
        // Such channels are written without spaces.
        assert_eq!(address("A Band - Song", "ABandVEVO", 200.0).unwrap(), "https://lrclib.net/api/search?track_name=Song&artist_name=A%20Band");
        assert_eq!((address("Talk", "", 200.0), address("Talk", "Channel", 5000.0), address(" ", "x", 200.0)), (None, None, None));
    }

    #[test]
    fn takes_the_recording_of_the_same_length() {
        let s = songs(
            r#"[{"duration":200.0,"syncedLyrics":"[00:01.00]a\n[00:02.00]b"},{"duration":203.4,"syncedLyrics":"[00:03.00]c\n[00:04.00]d"},{"duration":201,"syncedLyrics":null},{"duration":201,"syncedLyrics":""}]"#,
        );
        assert_eq!(s.len(), 2);
        assert_eq!([199.0, 202.9, 210.0, 0.0].map(|d| pick(&s, d).map(|s| s.lines[0].text.as_str())), [Some("a"), Some("c"), None, None]);
        assert!(songs("<html>").is_empty());
    }

    #[test]
    fn luma_krc_decrypt_parse_and_progress() {
        const KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];
        let sample = "[ti:Test]\n[1000,2000]<0,1000,0>你<1000,1000,0>好\n";
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(sample.as_bytes(), 6);
        let mut raw = b"krc1".to_vec();
        raw.extend(compressed.iter().enumerate().map(|(i, &b)| b ^ KEY[i % KEY.len()]));
        let decoded = decrypt_krc(&raw).expect("decrypt krc");
        let lines = parse_krc(&decoded);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "你好");
        assert_eq!(lines[0].words.len(), 2);
        let (_, p) = progress_at(&lines, 1.5).unwrap();
        assert!((p - 0.25).abs() < 0.01, "expected 0.25 got {p}");
        let (_, p2) = progress_at(&lines, 2.5).unwrap();
        assert!((p2 - 0.75).abs() < 0.01, "expected 0.75 got {p2}");
        assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(b"hello".as_slice()));
    }

    #[test]
    fn luma_merge_translation_matches_closest() {
        let mut lines = parse("[00:10.00]Hello\n[00:20.00]World");
        merge_translation(&mut lines, "[00:10.12]你好\n[00:25.00]跳过");
        assert_eq!(lines[0].translation.as_deref(), Some("你好"));
        assert_eq!(lines[1].translation, None);
    }
}
