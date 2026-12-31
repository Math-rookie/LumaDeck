//! All producers send exactly two small enums. Neither IPC nor the queue has a
//! field for a title, prompt, reply, file name, error details or session id.
use crate::{chat_hint::Flash, state::State, win};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ENABLED: AtomicBool = AtomicBool::new(false);
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}
pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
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
        let p = ["codex", "antigravity", "deepseek", "gemini"].iter().position(|&s| s == provider)?;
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
    use std::io::{BufReader, Read};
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
    if !hook && arg(0) != "--ai-event" {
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
        Some(e)
    };
    // A missing or closed Dock must never launch a new instance, claim
    // foreground rights, block a provider, or change any approval decision.
    let sent = event.is_some_and(win::send_ai);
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
}

struct Entry {
    notice: Notice,
    arrived: Instant,
    left: Duration,
}
#[derive(Default)]
pub struct Inbox {
    entries: std::collections::VecDeque<Entry>,
    displayed: Option<Instant>,
    last: [Option<(Status, Instant)>; 4],
    serial: u32,
}
impl Inbox {
    pub fn receive(&mut self, event: Event, st: &State, now: Instant) -> bool {
        let provider = event.provider;
        if !st.cfg.bar.badges || event.muted(st) {
            return false;
        }
        let last = &mut self.last[provider as usize];
        if last.is_some_and(|(s, t)| s == event.status && now.saturating_duration_since(t) < Duration::from_secs(3)) {
            return false;
        }
        *last = Some((event.status, now));
        if self.entries.front().is_some_and(|a| a.notice.event.provider == provider) {
            self.displayed = None;
        }
        self.entries.retain(|e| e.notice.event.provider != provider);
        if event.status != Status::Clear {
            self.serial = self.serial.wrapping_add(1);
            let notice = Notice { event, target: event.target(st), serial: self.serial };
            self.entries.push_back(Entry { notice, arrived: now, left: Duration::from_secs(if event.status == Status::Approval { 8 } else { 5 }) });
        }
        true
    }
    pub fn dismiss(&mut self, n: Notice) -> bool {
        if !self.entries.front().is_some_and(|e| e.notice == n) {
            return false;
        }
        self.entries.pop_front();
        self.displayed = None;
        true
    }
    // Only visible time counts. Old items silently expire after five minutes.
    pub fn next(&mut self, st: &State, now: Instant) -> Option<Notice> {
        if !st.cfg.bar.badges {
            *self = Self::default();
            return None;
        }
        if let (Some(e), Some(t)) = (self.entries.front_mut(), self.displayed.take()) {
            e.left = e.left.saturating_sub(now.saturating_duration_since(t));
        }
        self.entries.retain(|e| !e.left.is_zero() && now.saturating_duration_since(e.arrived) < Duration::from_secs(300) && !e.notice.event.muted(st));
        self.entries.front().map(|e| e.notice)
    }
    pub fn visible(&mut self, now: Instant) {
        self.displayed = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(q.next(&st, later + Duration::from_secs(301)).is_none());
        q.receive(a, &st, later);
        q.receive(Event { status: Status::Clear, ..a }, &st, later);
        assert!(q.next(&st, later).is_none());
        st.cfg.bar.badges = false;
        assert!(!q.receive(b, &st, later));
    }
}
