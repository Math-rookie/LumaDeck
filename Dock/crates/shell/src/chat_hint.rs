//! A passive reminder while the bottom Dock is out of view. Never consumes a toast.
use crate::chat::Signals;
use crate::state::State;
use smooth_platform::{util, wins};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Hint {
    pub wechat: bool,
    pub qq: bool,
    pub expanded: bool,
}

impl Hint {
    pub fn size(self) -> (f32, f32) {
        (
            if self.wechat && self.qq {
                77.0
            } else if self.expanded {
                144.0
            } else {
                40.0
            },
            40.0,
        )
    }
    pub fn contains(self, client: &str) -> bool {
        matches!(client, "wechat") && self.wechat || matches!(client, "qq") && self.qq
    }
}

// Never start a three-second countdown behind an app or a native banner.
// A return from a brief hover keeps the previous deadline. Two pending apps
// share the small pill immediately, and neither is reannounced on a click.
#[derive(Default)]
struct Timing {
    shown: u8,
    until: Option<Instant>,
}

impl Timing {
    fn update(&mut self, pending: u8, free: bool, now: Instant) -> Option<Hint> {
        self.shown &= pending;
        if self.shown == 0 || pending == 3 {
            self.until = None;
        }
        if pending == 0 || !free {
            return None;
        }
        if pending != self.shown && pending != 3 {
            self.until = Some(now + Duration::from_secs(3));
        }
        self.shown = pending;
        self.until = self.until.filter(|&t| t > now);
        Some(Hint { wechat: pending & 1 != 0, qq: pending & 2 != 0, expanded: self.until.is_some() })
    }
}

#[derive(Default)]
pub struct Controller {
    timing: Timing,
    corner: Option<(isize, Instant, bool)>,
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

    pub fn click_fixture(&mut self, client: &str) -> bool {
        let Some(test) = &mut self.fixture else { return false };
        if test.signals.pending(client) && Fixture::window() {
            test.signals.seen(client);
            test.signals.reconcile_fixture();
            let _ = std::fs::write(util::data_dir().join("chat-click.txt"), client);
        }
        true
    }

    pub fn update(&mut self, st: &State, monitor: isize, eligible: bool, now: Instant) -> (Option<Hint>, Option<Instant>) {
        let signals = self.fixture.as_ref().map_or(&st.signals, |f| &f.signals);
        let foreground = st.wins.iter().find(|w| w.hwnd == st.active && !w.minimized).and_then(|w| crate::chat::kind(&w.exe));
        let wants = |name| st.cfg.bar.badges && signals.pending(name) && (self.simulated() || foreground != Some(name));
        let pending = u8::from(wants("wechat")) | (u8::from(wants("qq")) << 1);
        if pending == 0 || !eligible {
            self.corner = None;
            return (self.timing.update(pending, false, now), None);
        }
        let (_, check, busy) = match self.corner {
            Some(c) if c.0 == monitor && c.1 > now => c,
            _ => {
                let blocked = self.fixture.as_ref().map_or_else(|| wins::chat_corner_busy(monitor) || (st.cfg.alerts.quiet_shared && smooth_platform::privacy::shared()), |f| f.busy);
                (monitor, now + Duration::from_millis(450), blocked)
            }
        };
        self.corner = Some((monitor, check, busy));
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

    #[test]
    fn luma_chat_hint_quiet_until_free_and_collapses_once() {
        let mut t = Timing::default();
        let now = Instant::now();
        let at = |s| now + Duration::from_secs(s);
        assert_eq!(t.update(1, false, now), None);
        assert_eq!(t.update(1, true, at(25)).unwrap().size(), (144.0, 40.0));
        assert!(t.update(1, true, at(27)).unwrap().expanded);
        assert!(!t.update(1, true, at(28)).unwrap().expanded);
        assert_eq!(t.update(1, false, at(29)), None);
        assert!(!t.update(1, true, at(30)).unwrap().expanded);
        assert_eq!(t.update(0, true, at(31)), None);
        assert!(t.update(1, true, at(32)).unwrap().expanded);
    }

    #[test]
    fn luma_chat_hint_pair_remaining_client_is_compact() {
        for (mask, left) in [(1, "wechat"), (2, "qq")] {
            let mut t = Timing::default();
            let now = Instant::now();
            assert!(t.update(mask, true, now).unwrap().expanded);
            let pair = t.update(3, true, now).unwrap();
            assert_eq!(pair.size(), (77.0, 40.0));
            assert!(pair.contains("wechat") && pair.contains("qq") && !pair.contains("other"));
            let single = t.update(mask, true, now).unwrap();
            assert!(single.contains(left) && !single.expanded);
            assert_eq!(t.update(0, true, now), None);
        }
    }
}
