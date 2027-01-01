//! All producers send exactly two small enums. Neither IPC nor the queue has a
//! field for a title, prompt, reply, file name, error details or session id.
use crate::{chat_hint::Flash, state::State, win};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

// Each local sampler must forget its prior observation after *any* switch,
// even when the switch was off and back on between two polling cycles.
// A single writer (the UI thread) toggles parity; odd generations are on.
static SAMPLERS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

fn set_sampler(channel: &AtomicU32, active: bool) {
    if channel.load(Ordering::Relaxed) & 1 != u32::from(active) {
        channel.fetch_add(1, Ordering::Relaxed);
    }
}
pub(super) fn generation(provider: Provider) -> Option<u32> {
    let n = SAMPLERS[provider as usize].load(Ordering::Relaxed);
    (n & 1 == 1).then_some(n)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Provider {
    Codex,
    Antigravity,
    DeepSeek,
    Gemini,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Status {
    Completed,
    Approval,
    Failed,
    Clear,
}
const PROVIDERS: [Provider; 4] = [Provider::Codex, Provider::Antigravity, Provider::DeepSeek, Provider::Gemini];
const STATES: [Status; 4] = [Status::Completed, Status::Approval, Status::Failed, Status::Clear];

const IDS: [&str; 4] = ["codex", "antigravity", "deepseek", "gemini"];

#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct Options {
    disabled: Vec<String>,
    disconnected: Vec<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Channels([bool; 4]);

impl Channels {
    fn parse(bytes: &[u8]) -> Self {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let Ok(p) = serde_json::from_slice::<Options>(bytes) else { return Self([true; 4]) };
        Self(IDS.map(|id| p.disabled.iter().chain(&p.disconnected).any(|v| v == id)))
    }
    fn read() -> Self {
        use std::{
            fs::OpenOptions,
            io::{ErrorKind, Read},
            os::windows::fs::OpenOptionsExt,
        };
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        const MAX: u64 = 64 * 1024;
        let dir = smooth_platform::util::data_dir();
        let fail_closed = Self([true; 4]);
        if !crate::local_quota::local_dir(&dir) {
            return fail_closed;
        }
        let file = match OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0).open(dir.join("ai-reminders.json")) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::NotFound => return Self::default(),
            _ => return fail_closed,
        };
        if !file.metadata().is_ok_and(|m| m.is_file() && crate::local_quota::plain(&m) && m.len() <= MAX) {
            return fail_closed;
        }
        let mut bytes = Vec::new();
        if file.take(MAX + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > MAX {
            return fail_closed;
        }
        Self::parse(&bytes)
    }
    fn allows(self, p: Provider) -> bool {
        !self.0[p as usize]
    }
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
            Self::DeepSeek => "DeepSeek Harness",
            Self::Gemini => "Gemini",
        }
    }
    pub fn matches(self, path: &str) -> bool {
        let file = path.rsplit(['\\', '/']).next().unwrap_or("");
        let names: &[&str] = match self {
            Self::Codex => &["Codex.exe"],
            Self::Antigravity => &["Antigravity.exe", "Antigravity IDE.exe", "Antigravity App.exe"],
            Self::DeepSeek => &["DeepSeek Harness.exe", "DeepSeekHarness.exe"],
            Self::Gemini => &["Gemini.exe"],
        };
        names.iter().any(|name| file.eq_ignore_ascii_case(name))
    }
}
impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "任务完成",
            Self::Approval => "等待确认",
            Self::Failed => "任务失败",
            Self::Clear => "",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Event {
    pub provider: Provider,
    pub status: Status,
}
impl Event {
    pub fn parse(provider: &str, status: &str) -> Option<Self> {
        let p = IDS.iter().position(|&s| s == provider)?;
        let s = ["completed", "approval", "failed", "clear"].iter().position(|&s| s == status)?;
        Self::decode(p, s as isize)
    }
    pub fn decode(p: usize, s: isize) -> Option<Self> {
        Some(Self { provider: *PROVIDERS.get(p)?, status: *STATES.get(s as usize)? })
    }
    pub fn target(self, st: &State) -> Option<Flash> {
        // Never guess a terminal/browser, window title, or which of two editors to activate.
        let mut windows = st.wins.iter().filter(|w| self.provider.matches(&w.exe) && st.owner.contains_key(&w.hwnd) && !st.away.contains(&w.hwnd));
        let w = windows.next()?;
        windows.next().is_none().then_some(Flash { hwnd: w.hwnd, pid: w.pid })
    }
    pub fn muted(self, st: &State) -> bool {
        st.wins.iter().any(|w| self.provider.matches(&w.exe) && st.owner.get(&w.hwnd).is_some_and(|id| st.cfg.alerts.muted.contains(id)))
    }
}

// Antigravity Stop includes other fields. Ignore them directly in the streaming
// deserializer (no Value, line buffer, session log or transcript lookup).
#[derive(serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Reason {
    NoToolCall,
    Error,
    MaxInvocations,
    MaxForcedInvocations,
    MaxTokenBudgetExceeded,
    UserCanceled,
    #[serde(other)]
    Other,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stop {
    termination_reason: Reason,
    fully_idle: bool,
    // Used only for comparison within this single hook invocation.
    conversation_id: Option<String>,
    root_conversation_id: Option<String>,
}
fn antigravity_stop(input: impl std::io::Read) -> Option<Status> {
    use std::io::BufReader;
    let s: Stop = serde_json::from_reader(BufReader::new(input.take(1024 * 1024))).ok()?;
    if s.root_conversation_id.as_ref().is_some_and(|root| !root.is_empty() && Some(root) != s.conversation_id.as_ref()) {
        return None;
    }
    match s.termination_reason {
        Reason::NoToolCall if s.fully_idle => Some(Status::Completed),
        Reason::Error | Reason::MaxInvocations | Reason::MaxForcedInvocations | Reason::MaxTokenBudgetExceeded => Some(Status::Failed),
        Reason::UserCanceled => Some(Status::Clear),
        _ => None,
    }
}

pub fn command(args: &[std::ffi::OsString]) -> Option<i32> {
    use std::io::Write;
    let arg = |i: usize| args.get(i).and_then(|s| s.to_str()).unwrap_or("");
    let hook = arg(0) == "--ai-hook";
    let preview = arg(0) == "--ai-test";
    if !hook && !preview && arg(0) != "--ai-event" {
        return None;
    }
    if args.len() != 3 {
        return Some(2);
    }
    let stop = hook && arg(1) == "antigravity" && arg(2) == "stop";
    let event = if stop {
        antigravity_stop(std::io::stdin().lock()).map(|status| Event { provider: Provider::Antigravity, status })
    } else {
        let Some(e) = Event::parse(arg(1), arg(2)) else { return Some(2) };
        if preview && e.status == Status::Clear {
            return Some(2);
        }
        Some(e)
    };
    // A missing or closed Dock must never launch a new instance, claim
    // foreground rights, block a provider, or change any approval decision.
    let sent = event.is_some_and(|e| win::send_ai(e, preview));
    if hook {
        let _ = std::io::stdout().lock().write_all(if stop { b"{\"decision\":\"stop\"}\n" } else { b"{}\n" });
    }
    Some(if hook || sent { 0 } else { 1 })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Notice {
    pub event: Event,
    pub target: Option<Flash>,
    pub serial: u32,
    pub preview: bool,
}

struct Entry {
    notice: Notice,
    arrived: Instant,
    left: Duration,
}
#[derive(Default)]
pub struct Inbox {
    channels: Channels,
    preview: Option<(Notice, Instant)>,
    entries: std::collections::VecDeque<Entry>,
    pub(super) badges: [Option<Notice>; 4],
    displayed: Option<Instant>,
    last: [Option<(Status, Instant)>; 4],
    serial: u32,
}
impl Inbox {
    pub fn reload(&mut self) -> bool {
        self.configure(Channels::read())
    }
    fn configure(&mut self, channels: Channels) -> bool {
        if self.channels == channels {
            return false;
        }
        self.channels = channels;
        if self.entries.front().is_some_and(|e| !channels.allows(e.notice.event.provider)) {
            self.displayed = None;
        }
        self.entries.retain(|e| channels.allows(e.notice.event.provider));
        for p in PROVIDERS {
            if !channels.allows(p) {
                self.last[p as usize] = None;
                self.badges[p as usize] = None;
            }
        }
        true
    }
    pub fn set_sampling(&self, active: bool) {
        for p in [Provider::Codex, Provider::Gemini] {
            set_sampler(&SAMPLERS[p as usize], active && self.channels.allows(p));
        }
    }
    pub fn clear(&mut self) {
        self.entries.clear();
        self.badges = [None; 4];
        self.preview = None;
        self.displayed = None;
        self.last = [None; 4];
    }
    // A brief test is only a preview. It cannot bind to a real window,
    // participate in deduplication or displace an outstanding task.
    pub fn preview(&mut self, event: Event, st: &State, now: Instant) -> bool {
        if !st.cfg.bar.badges || event.status == Status::Clear {
            return false;
        }
        self.serial = self.serial.wrapping_add(1);
        self.preview = Some((Notice { event, target: None, serial: self.serial, preview: true }, now + Duration::from_secs(5)));
        true
    }

    pub fn receive(&mut self, event: Event, st: &State, now: Instant) -> bool {
        let provider = event.provider;
        if !st.cfg.bar.badges || !self.channels.allows(provider) || event.muted(st) {
            return false;
        }
        let last = &mut self.last[provider as usize];
        if last.is_some_and(|(s, t)| s == event.status && now.saturating_duration_since(t) < Duration::from_secs(3)) {
            return false;
        }
        *last = Some((event.status, now));
        self.badges[provider as usize] = None;
        if self.entries.front().is_some_and(|a| a.notice.event.provider == provider) {
            self.displayed = None;
        }
        self.entries.retain(|e| e.notice.event.provider != provider);
        if event.status != Status::Clear {
            self.serial = self.serial.wrapping_add(1);
            let notice = Notice { event, target: event.target(st), serial: self.serial, preview: false };
            self.entries.push_back(Entry { notice, arrived: now, left: Duration::from_secs(if event.status == Status::Approval { 8 } else { 5 }) });
        }
        true
    }
    pub fn dismiss(&mut self, n: Notice) -> bool {
        if n.preview {
            if self.entries.is_empty() && self.preview.is_some_and(|(current, _)| current == n) {
                self.preview = None;
                return true;
            }
            return false;
        }
        let badge = &mut self.badges[n.event.provider as usize];
        if *badge == Some(n) {
            *badge = None;
            return true;
        }
        if !self.entries.front().is_some_and(|e| e.notice == n) {
            return false;
        }
        self.entries.pop_front();
        self.displayed = None;
        true
    }
    // Only visible time counts. One unresolved badge per provider, in memory only.
    pub fn next(&mut self, st: &State, now: Instant) -> Option<Notice> {
        if !st.cfg.bar.badges {
            self.clear();
            return None;
        }
        if let (Some(e), Some(t)) = (self.entries.front_mut(), self.displayed.take()) {
            e.left = e.left.saturating_sub(now.saturating_duration_since(t));
        }
        for badge in &mut self.badges {
            if badge.is_some_and(|n| n.event.muted(st)) {
                *badge = None;
            }
        }
        self.entries.retain(|e| {
            let n = e.notice;
            if n.event.muted(st) {
                return false;
            }
            if !e.left.is_zero() && now.saturating_duration_since(e.arrived) < Duration::from_secs(300) {
                return true;
            }
            if matches!(n.event.status, Status::Approval | Status::Failed) {
                self.badges[n.event.provider as usize] = Some(n);
            }
            false
        });
        self.preview = self.preview.filter(|&(_, end)| now < end);
        self.entries.front().map(|e| e.notice).or_else(|| self.preview.map(|(n, _)| n))
    }
    pub fn visible(&mut self, now: Instant) {
        self.displayed = (!self.entries.is_empty()).then_some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_ai_switches_are_independent_and_flush_only_their_source() {
        let mut st = crate::ui::tests::state();
        st.cfg.bar.badges = true;
        let at = Instant::now();
        let codex = Event::parse("codex", "failed").unwrap();
        let ag = Event::parse("antigravity", "completed").unwrap();
        let gemini = Event::parse("gemini", "approval").unwrap();
        let mut inbox = Inbox::default();
        assert!(!inbox.configure(Channels::parse(b"\xef\xbb\xbf{}")));
        for e in [codex, ag, gemini] {
            assert!(inbox.receive(e, &st, at));
        }
        let config = Channels::parse(br#"{"disabled":["codex"],"disconnected":["gemini"]}"#);
        assert!(inbox.configure(config));
        assert!(!inbox.configure(config));
        assert_eq!(inbox.next(&st, at).unwrap().event, ag);
        st.cfg.bar.badges = false;
        assert!(inbox.next(&st, at).is_none());
        st.cfg.bar.badges = true;
        for e in [codex, gemini] {
            assert!(!inbox.receive(e, &st, at));
        }
        assert!(inbox.configure(Channels::default()));
        assert!(inbox.next(&st, at).is_none());
        assert!(inbox.receive(codex, &st, at));
        assert!(inbox.configure(Channels::parse(br#"{"disabled":false}"#)));
        assert!(inbox.next(&st, at).is_none());
        assert!(!inbox.receive(ag, &st, at));
    }

    #[test]
    fn luma_ai_sampler_resets_its_baseline_even_between_polls() {
        let counter = AtomicU32::new(0);
        set_sampler(&counter, true);
        set_sampler(&counter, true);
        assert_eq!(counter.load(Ordering::Relaxed), 1);
        set_sampler(&counter, false);
        assert_eq!(counter.load(Ordering::Relaxed), 2);
        set_sampler(&counter, true);
        assert_eq!(counter.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn luma_ai_test_has_no_target_and_never_replaces_real_notices() {
        assert_eq!(command(&["--ai-test".into(), "codex".into(), "clear".into()]), Some(2));
        let mut st = crate::ui::tests::state();
        st.wins.push(smooth_platform::wins::Win { hwnd: 1, pid: 20, title: String::new(), aumid: String::new(), exe: "Codex.exe".into(), monitor: 1, minimized: false });
        st.owner.insert(1, "codex".into());
        let at = Instant::now();
        let event = Event::parse("codex", "completed").unwrap();
        let mut inbox = Inbox::default();
        inbox.configure(Channels::parse(br#"{"disconnected":["codex"]}"#));
        st.cfg.bar.badges = false;
        assert!(!inbox.preview(event, &st, at));
        st.cfg.bar.badges = true;
        assert!(!inbox.preview(Event { status: Status::Clear, ..event }, &st, at));
        assert!(inbox.preview(event, &st, at));
        let test = inbox.next(&st, at).unwrap();
        assert!(test.preview && test.target.is_none());
        inbox.configure(Channels::default());
        assert!(inbox.receive(event, &st, at));
        assert!(!inbox.dismiss(test));
        let real = inbox.next(&st, at).unwrap();
        assert!(!real.preview && real.target.is_some());
        assert!(inbox.preview(event, &st, at));
        assert_eq!(inbox.next(&st, at), Some(real));
        assert!(inbox.dismiss(real));
        assert!(inbox.next(&st, at).unwrap().preview);
        assert!(inbox.next(&st, at + Duration::from_secs(5)).is_none());
        assert!(inbox.preview(event, &st, at));
        let test = inbox.next(&st, at).unwrap();
        assert!(inbox.dismiss(test));
        assert!(inbox.next(&st, at).is_none());
    }

    #[test]
    fn luma_ai_allowlist_and_status_only() {
        for p in PROVIDERS {
            for s in STATES {
                let e = Event { provider: p, status: s };
                assert_eq!(Event::decode(p as usize, s as isize), Some(e));
                assert_eq!(Event::parse(["codex", "antigravity", "deepseek", "gemini"][p as usize], ["completed", "approval", "failed", "clear"][s as usize]), Some(e));
            }
        }
        assert!(Event::decode(4, 0).is_none() && Event::decode(0, -1).is_none());
        assert!(Event::parse("browser", "completed").is_none() && Event::parse("codex", "retry tool").is_none());
        assert!(!Provider::Gemini.matches("notgemini.exe") && !Provider::Codex.matches("cmd.exe"));
        assert!(Provider::DeepSeek.matches(r"D:\test\DeepSeek Harness.exe"));
    }
    #[test]
    fn luma_ai_ag_stop_requires_explicit_status() {
        assert_eq!(antigravity_stop(br#"{"rootConversationId":"root","conversationId":"child","fullyIdle":true,"terminationReason":"ERROR"}"#.as_slice()), None);
        assert_eq!(antigravity_stop(br#"{"rootConversationId":"root","conversationId":"root","fullyIdle":true,"terminationReason":"NO_TOOL_CALL"}"#.as_slice()), Some(Status::Completed));
        for (reason, idle, expected) in
            [("NO_TOOL_CALL", true, Some(Status::Completed)), ("NO_TOOL_CALL", false, None), ("ERROR", true, Some(Status::Failed)), ("USER_CANCELED", true, Some(Status::Clear)), ("OTHER", true, None)]
        {
            let s = format!(r#"{{"lastUserInput":"ERROR","transcriptPath":"not-opened","extra":{{"terminationReason":"ERROR"}},"terminationReason":"{reason}","fullyIdle":{idle}}}"#);
            assert_eq!(antigravity_stop(s.as_bytes()), expected);
        }
        for s in ["", "{}", "{\"fullyIdle\":true}", "{\"fullyIdle\":false,\"terminationReason\":\"ERROR\"}garbage"] {
            assert_eq!(antigravity_stop(s.as_bytes()), None);
        }
    }
    #[test]
    fn luma_ai_targets_only_unique_live_app_and_respects_mute() {
        let mut st = crate::ui::tests::state();
        st.cfg.bar.badges = true;
        let event = Event::parse("codex", "approval").unwrap();
        for h in 1..=2 {
            st.wins.push(smooth_platform::wins::Win { hwnd: h, pid: 21, title: "not inspected".into(), aumid: String::new(), exe: "Codex.exe".into(), monitor: 1, minimized: true });
            st.owner.insert(h, "codex-id".into());
            assert_eq!(event.target(&st), if h == 1 { Some(Flash { hwnd: h, pid: 21 }) } else { None });
        }
        st.cfg.alerts.muted.push("codex-id".into());
        assert!(!Inbox::default().receive(event, &st, Instant::now()));
    }
    #[test]
    fn luma_ai_badges_keep_unresolved_sources_and_drop_old_clicks() {
        let mut st = crate::ui::tests::state();
        st.cfg.bar.badges = true;
        let mut q = Inbox::default();
        let at = Instant::now();
        let a = Event::parse("codex", "approval").unwrap();
        let b = Event::parse("gemini", "failed").unwrap();
        q.receive(a, &st, at);
        q.receive(b, &st, at);
        let old = q.next(&st, at).unwrap();
        q.visible(at);
        let later = at + Duration::from_secs(8);
        assert_eq!(q.next(&st, later).unwrap().event, b);
        q.visible(later);
        let end = later + Duration::from_secs(7200);
        assert!(q.next(&st, end).is_none());
        assert_eq!(q.badges.iter().flatten().count(), 2);
        q.receive(Event { status: Status::Completed, ..a }, &st, end);
        assert!(!q.dismiss(old));
        assert_eq!(q.badges.iter().flatten().count(), 1);
        q.receive(Event { status: Status::Clear, ..b }, &st, end);
        q.next(&st, end);
        q.visible(end);
        assert!(q.next(&st, end + Duration::from_secs(5)).is_none());
        assert_eq!(q.badges, [None; 4]);
    }
    #[test]
    fn luma_ai_queue_suspends_supersedes_and_expires() {
        let mut st = crate::ui::tests::state();
        st.cfg.bar.badges = true;
        let mut q = Inbox::default();
        let a = Event { provider: Provider::Gemini, status: Status::Approval };
        let b = Event { provider: Provider::Codex, status: Status::Failed };
        let at = Instant::now();
        assert!(q.receive(a, &st, at));
        assert!(!q.receive(a, &st, at));
        let old = q.next(&st, at).unwrap();
        q.visible(at);
        q.receive(b, &st, at);
        assert_eq!(q.next(&st, at + Duration::from_secs(1)), Some(old));
        let later = at + Duration::from_secs(40);
        assert_eq!(q.next(&st, later), Some(old));
        q.receive(Event { status: Status::Completed, ..a }, &st, later);
        assert!(!q.dismiss(old));
        assert_eq!(q.next(&st, later).unwrap().event, b);
        q.visible(later);
        assert_eq!(q.next(&st, later + Duration::from_secs(6)).unwrap().event.status, Status::Completed);
        let stale = later + Duration::from_secs(301);
        assert!(q.next(&st, stale).is_none());
        let badge = q.badges[b.provider as usize].unwrap();
        assert_eq!(badge.event, b);
        assert!(q.dismiss(badge));
        assert!(!q.dismiss(badge));
        q.receive(a, &st, later);
        q.receive(Event { status: Status::Clear, ..a }, &st, later);
        assert!(q.next(&st, later).is_none());
        st.cfg.bar.badges = false;
        assert!(!q.receive(b, &st, later));
    }
}
