//! A passive reminder while the bottom Dock is out of view. Never consumes a toast.
use crate::chat::Signals;
use crate::state::State;
use smooth_platform::{util, wins};
use std::time::{Duration, Instant};

/// A taskbar flash is a request for attention, not proof of an unread
/// message. Bind the target to its process as well as its window handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Flash {
    pub hwnd: isize,
    pub pid: u32,
}

impl Flash {
    pub fn live(self) -> bool {
        self.pid != 0 && wins::pid(util::hwnd(self.hwnd)) == self.pid
    }
}

impl State {
    // Keep one entry per window, newest first. Repeated shell pulses from
    // the same window must not restart the expanded reminder.
    pub(crate) fn record_flash(&mut self, flash: Flash) -> bool {
        if self.attention.contains(&flash) {
            return false;
        }
        self.attention.retain(|w| w.hwnd != flash.hwnd);
        self.attention.insert(0, flash);
        true
    }
}

const PAGE: usize = 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Hint {
    pub ai: Option<crate::ai::Notice>,
    pub badges: [Option<crate::ai::Notice>; 4],
    pub wechat: bool,
    pub qq: bool,
    pub windows: [Option<Flash>; PAGE],
    pub more: usize,
    pub expanded: bool,
}

impl Hint {
    pub fn has_ai(self) -> bool {
        self.ai.is_some() || self.badges.iter().any(Option::is_some)
    }
    pub fn has_notice(self, n: crate::ai::Notice) -> bool {
        self.ai == Some(n) || self.badges.contains(&Some(n))
    }
    pub(crate) fn count(self) -> usize {
        self.badges.iter().flatten().count() + usize::from(self.ai.is_some()) + usize::from(self.wechat) + usize::from(self.qq) + self.windows.iter().flatten().count() + usize::from(self.more > 0)
    }
    pub fn size(self) -> (f32, f32) {
        if self.ai.is_some() {
            return (270.0, 40.0);
        }
        let count = self.count();
        let width = if self.expanded && count == 1 && !self.has_ai() {
            if self.windows[0].is_some() {
                200.0
            } else {
                144.0
            }
        } else {
            40.0 + 37.0 * count.saturating_sub(1) as f32
        };
        (width, 40.0)
    }
    pub fn contains(self, client: &str) -> bool {
        matches!(client, "wechat") && self.wechat || matches!(client, "qq") && self.qq
    }
    fn includes_single(self, other: Hint) -> bool {
        (other.wechat && self.wechat) || (other.qq && self.qq) || (other.windows[0].is_some() && self.windows.contains(&other.windows[0]))
    }
}

// Don't count down behind a native banner or a fullscreen app. A single
// pending item expands once. Returning from a group keeps the compact icon.
#[derive(Default)]
struct Timing {
    shown: Hint,
    until: Option<Instant>,
}

impl Timing {
    fn update(&mut self, mut pending: Hint, free: bool, now: Instant) -> Option<Hint> {
        let n = pending.count();
        if n == 0 {
            *self = Self::default();
            return None;
        }
        if !free {
            return None;
        }
        if n > 1 || pending.has_ai() {
            self.until = None;
        } else if !self.shown.includes_single(pending) {
            self.until = Some(now + Duration::from_secs(3));
        }
        self.shown = pending;
        self.until = self.until.filter(|&t| t > now);
        pending.expanded = self.until.is_some();
        Some(pending)
    }
}

#[derive(Default)]
pub struct Controller {
    pub ai: crate::ai::Inbox,
    timing: Timing,
    offset: usize,
    newest: Option<Flash>,
    corner: Option<(isize, f32, Instant, bool)>,
    fixture: Option<Fixture>,
}

impl Controller {
    pub fn new() -> Self {
        let fixture = Fixture::private().then(Fixture::default);
        Self { fixture, ..Self::default() }
    }

    pub fn simulated(&self) -> bool {
        self.fixture.is_some()
    }

    pub fn poll_fixture(&mut self) -> bool {
        if let Some(test) = &mut self.fixture {
            if test.poll() {
                self.corner = None;
                return true;
            }
        }
        false
    }

    // The private desktop test can acknowledge only its own synthetic
    // foreground window. It never switches to an outside application.
    pub fn flash_fixture(&self, flash: Flash) -> bool {
        if !self.simulated() || !Fixture::window() || crate::immersion::fixture_window() != Some(flash.hwnd) {
            return false;
        }
        std::fs::write(util::data_dir().join("chat-click.txt"), "flash").is_ok()
    }
    pub fn click_fixture(&mut self, client: &str) -> bool {
        let Some(test) = &mut self.fixture else { return false };
        if test.signals.pending(client) && Fixture::window() {
            test.signals.seen(client);
            test.signals.reconcile_fixture();
            let _ = std::fs::write(util::data_dir().join("chat-click.txt"), client);
        }
        true
    }

    pub fn next_page(&mut self) {
        self.offset = self.offset.saturating_add(PAGE);
    }

    fn pending(&mut self, st: &State) -> Hint {
        if !st.cfg.bar.badges {
            self.offset = 0;
            return Hint::default();
        }
        let signals = self.fixture.as_ref().map_or(&st.signals, |f| &f.signals);
        let foreground = st.wins.iter().find(|w| w.hwnd == st.active && !w.minimized).and_then(|w| crate::chat::kind(&w.exe));
        let wants = |name| signals.pending(name) && (self.simulated() || foreground != Some(name));
        let mut hint = Hint { wechat: wants("wechat"), qq: wants("qq"), ..Default::default() };
        // Select the newest outstanding window per app. An older one can
        // return when the first is visited. Never infer a sender from a title.
        let mut apps = std::collections::HashSet::new();
        let mut windows = Vec::new();
        for &flash in &st.attention {
            let Some(w) = st.wins.iter().find(|w| w.hwnd == flash.hwnd && w.pid == flash.pid) else { continue };
            let Some(id) = st.owner.get(&w.hwnd) else { continue };
            if (w.hwnd == st.active && !w.minimized) || crate::chat::kind(&w.exe).is_some() || st.chat_client(id).is_some() {
                continue;
            }
            if st.away.contains(&w.hwnd) || st.cfg.alerts.muted.contains(id) || crate::acts::desktop_companion(&w.exe) || crate::acts::desktop_companion(id) {
                continue;
            }
            if apps.insert(id) {
                windows.push(flash);
            }
        }
        if self.offset >= windows.len() || self.newest != windows.first().copied() {
            self.offset = 0;
        }
        self.newest = windows.first().copied();
        hint.more = windows.len().saturating_sub(PAGE);
        for (slot, &flash) in hint.windows.iter_mut().zip(windows.iter().cycle().skip(self.offset).take(windows.len().min(PAGE))) {
            *slot = Some(flash);
        }
        hint
    }

    pub fn update(&mut self, st: &State, monitor: isize, eligible: bool, dock_hidden: bool, now: Instant) -> (Option<Hint>, Option<Instant>) {
        let mut ai = self.ai.next(st, now);
        let mut pending = if dock_hidden && ai.is_some_and(|n| n.preview) {
            let real = self.pending(st);
            if real.count() > 0 {
                ai = None;
                real
            } else {
                Hint { ai, expanded: true, ..Default::default() }
            }
        } else if ai.is_some() {
            Hint { ai, expanded: true, ..Default::default() }
        } else if dock_hidden {
            self.pending(st)
        } else {
            Hint::default()
        };
        if ai.is_none() {
            pending.badges = self.ai.badges;
        }
        if pending.count() == 0 || !eligible {
            self.corner = None;
            return (self.timing.update(pending, false, now), None);
        }
        let width = Hint { expanded: true, ..pending }.size().0;
        let (_, _, check, busy) = match self.corner {
            Some(c) if c.0 == monitor && c.1 == width && c.2 > now => c,
            _ => {
                let blocked = self.fixture.as_ref().map_or_else(|| wins::chat_corner_busy(monitor, width) || (st.cfg.alerts.quiet_shared && smooth_platform::privacy::shared()), |f| f.busy);
                (monitor, width, now + Duration::from_millis(450), blocked)
            }
        };
        self.corner = Some((monitor, width, check, busy));
        if ai.is_some() {
            if !busy {
                self.ai.visible(now);
            }
            return ((!busy).then_some(pending), Some(check));
        }
        let hint = self.timing.update(pending, !busy, now);
        let next = self.timing.until.filter(|&t| t > now).unwrap_or(check).min(check);
        (hint, Some(next))
    }
}

// Synthetic events use a separate Signals instance and never run a real click.
// Both flags, the randomly named inactive desktop and its fixture HWND are required.
#[derive(Default)]
struct Fixture {
    signals: Signals,
    busy: bool,
}

impl Fixture {
    fn private() -> bool {
        if !["LUMADECK_CHAT_FIXTURE", "LUMADECK_IMMERSION_FIXTURE"].iter().all(|v| std::env::var_os(v).is_some_and(|s| s == "1")) {
            return false;
        }
        use windows::Win32::System::Threading::GetCurrentThreadId;
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetThreadDesktop(tid: u32) -> isize;
            fn GetUserObjectInformationW(handle: isize, index: i32, buf: *mut u16, len: u32, needed: *mut u32) -> i32;
        }
        let mut buf = [0u16; 64];
        let mut needed = 0;
        unsafe {
            let desk = GetThreadDesktop(GetCurrentThreadId());
            if desk == 0 || GetUserObjectInformationW(desk, 2, buf.as_mut_ptr(), std::mem::size_of_val(&buf) as u32, &mut needed) == 0 {
                return false;
            }
        }
        let name = String::from_utf16_lossy(&buf[..buf.iter().position(|&n| n == 0).unwrap_or(0)]);
        name.strip_prefix("LumaDeckPrivate").is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    }
    fn window() -> bool {
        use windows::Win32::Foundation::HWND;
        crate::immersion::fixture_window().is_some_and(|w| {
            let class = wins::class(HWND(w as _));
            class.starts_with("LumaDeckPrivate") && class.ends_with("Fixture") && class.len() == "LumaDeckPrivateFixture".len() + 24
        })
    }
    fn poll(&mut self) -> bool {
        if !Self::window() {
            return false;
        }
        let path = util::data_dir().join("chat-fixture.txt");
        let Ok(command) = std::fs::read_to_string(&path) else { return false };
        if std::fs::remove_file(&path).is_err() {
            return false;
        }
        match command.trim() {
            "wechat" => self.signals.request("wechat"),
            "qq" => self.signals.request("qq"),
            "native-on" => self.busy = true,
            "native-off" => self.busy = false,
            "clear" => *self = Self::default(),
            _ => return false,
        }
        self.signals.reconcile_fixture();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flash(st: &mut State, app: &str, hwnd: isize) -> Flash {
        let pid = hwnd as u32 + 10;
        let item = Flash { hwnd, pid };
        st.wins.push(wins::Win { hwnd, pid, title: "not a signal".into(), aumid: String::new(), exe: app.into(), monitor: 1, minimized: false });
        st.owner.insert(hwnd, app.into());
        assert!(st.record_flash(item));
        item
    }

    #[test]
    fn luma_ai_test_yields_to_real_chat_and_respects_quiet_corner() {
        let mut st = crate::ui::tests::state();
        st.cfg.bar.badges = true;
        let mut c = Controller { fixture: Some(Fixture::default()), ..Default::default() };
        let at = Instant::now();
        let e = crate::ai::Event::parse("deepseek", "approval").unwrap();
        c.ai.preview(e, &st, at);
        assert!(c.update(&st, 0, false, true, at).0.is_none());
        c.fixture.as_mut().unwrap().busy = true;
        assert!(c.update(&st, 0, true, true, at).0.is_none());
        let later = at + Duration::from_secs(1);
        c.fixture.as_mut().unwrap().busy = false;
        assert!(c.update(&st, 0, true, true, later).0.unwrap().ai.unwrap().preview);
        let signals = &mut c.fixture.as_mut().unwrap().signals;
        signals.request("wechat");
        signals.reconcile_fixture();
        let real = c.update(&st, 0, true, true, later).0.unwrap();
        assert!(real.wechat && real.ai.is_none());
    }

    #[test]
    fn luma_attention_groups_and_validates_task_windows_without_titles() {
        let mut st = crate::ui::tests::state();
        st.cfg.for_preview();
        let mut c = Controller::default();
        let a = flash(&mut st, "Codex.exe", 1);
        let b = flash(&mut st, "Antigravity.exe", 2);
        let d = flash(&mut st, "DeepSeek Harness.exe", 3);
        let newer = flash(&mut st, "Codex.exe", 4);
        assert!(!st.record_flash(d));
        assert_eq!(c.pending(&st).windows, [Some(newer), Some(d), Some(b), None]);
        // A closed window, a reused HWND, and a foreground task must not be offered.
        st.owner.remove(&4);
        st.wins[1].pid += 1;
        st.active = 3;
        assert_eq!(c.pending(&st).windows, [Some(a), None, None, None]);
        flash(&mut st, "Weixin.exe", 5);
        flash(&mut st, "QQ.exe", 6);
        flash(&mut st, "LumaDeck.exe", 7);
        st.cfg.alerts.muted.push("Codex.exe".into());
        assert_eq!(c.pending(&st), Hint::default());
        st.cfg.alerts.muted.clear();
        st.cfg.bar.badges = false;
        assert_eq!(c.pending(&st), Hint::default());
        assert!(!st.cfg.reads_notifications() && !st.cfg.hides_banners());
    }

    #[test]
    fn luma_flash_pages_make_all_pending_apps_reachable() {
        let mut st = crate::ui::tests::state();
        st.cfg.for_preview();
        let mut c = Controller::default();
        let all: std::collections::HashSet<_> = (1..=9).map(|w| flash(&mut st, &format!("App{w}.exe"), w)).collect();
        let first = c.pending(&st);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..3 {
            let page = c.pending(&st);
            assert_eq!(page.more, 5);
            assert_eq!(page.size(), (188.0, 40.0));
            seen.extend(page.windows.into_iter().flatten());
            c.next_page();
        }
        assert_eq!(all, seen);
        assert_eq!(first, c.pending(&st));
    }

    #[test]
    fn luma_flash_waits_for_space_and_does_not_reannounce_repeated_pulses() {
        let mut t = Timing::default();
        let now = Instant::now();
        let a = Flash { hwnd: 44, pid: 77 };
        let one = Hint { windows: [Some(a), None, None, None], ..Default::default() };
        assert!(t.update(one, false, now).is_none());
        let visible = now + Duration::from_secs(10);
        assert_eq!(t.update(one, true, visible).unwrap().size(), (200.0, 40.0));
        assert_eq!(t.update(one, true, visible + Duration::from_secs(3)).unwrap().size(), (40.0, 40.0));
        let pair = Hint { qq: true, ..one };
        assert_eq!(t.update(pair, true, visible + Duration::from_secs(4)).unwrap().size(), (77.0, 40.0));
        assert!(!t.update(one, true, visible + Duration::from_secs(5)).unwrap().expanded);
    }

    fn chat(mask: u8) -> Hint {
        Hint { wechat: mask & 1 != 0, qq: mask & 2 != 0, ..Default::default() }
    }

    #[test]
    fn luma_chat_hint_quiet_until_free_and_collapses_once() {
        let mut t = Timing::default();
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        assert_eq!(t.update(chat(1), false, now), None);
        assert_eq!(t.update(chat(1), true, at(25)).unwrap().size(), (144.0, 40.0));
        assert!(t.update(chat(1), true, at(27)).unwrap().expanded);
        assert!(!t.update(chat(1), true, at(28)).unwrap().expanded);
        assert_eq!(t.update(chat(1), false, at(29)), None);
        assert!(!t.update(chat(1), true, at(30)).unwrap().expanded);
        assert_eq!(t.update(chat(0), true, at(31)), None);
        assert!(t.update(chat(1), true, at(32)).unwrap().expanded);
    }

    #[test]
    fn luma_chat_hint_pair_remaining_client_is_compact() {
        for (mask, left) in [(1, "wechat"), (2, "qq")] {
            let mut t = Timing::default();
            let now = Instant::now();
            assert!(t.update(chat(mask), true, now).unwrap().expanded);
            let pair = t.update(chat(3), true, now).unwrap();
            assert_eq!(pair.size(), (77.0, 40.0));
            assert!(pair.contains("wechat") && pair.contains("qq") && !pair.contains("other"));
            let single = t.update(chat(mask), true, now).unwrap();
            assert!(single.contains(left) && !single.expanded);
            assert_eq!(t.update(chat(0), true, now), None);
        }
    }
}
