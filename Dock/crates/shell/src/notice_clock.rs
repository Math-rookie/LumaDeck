//! The time of the most recent native banner for a known, installed client.
//! Never open the notification store or read banner/notification text.
use crate::state::State;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_QWORD};

const CLIENTS: [&str; 2] = ["wechat", "qq"];
const TICKS: u64 = 10_000_000;

fn now() -> u64 {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    (d.as_secs() + 11_644_473_600) * TICKS + u64::from(d.subsec_nanos() / 100)
}
fn timestamp(id: &str) -> Option<u64> {
    if id.is_empty() || id.contains(['\0', ':', '/']) || id.split('\\').any(|s| matches!(s, "" | "." | "..")) {
        return None;
    }
    let key = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{id}"));
    let mut value = 0u64;
    let mut bytes = 8;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, windows::core::w!("LastNotificationAddedTime"), RRF_RT_REG_QWORD, None, Some(&mut value as *mut _ as _), Some(&mut bytes)) }.ok().ok()?;
    (bytes == 8).then_some(value)
}

#[derive(Default)]
pub struct Clock {
    last: [Option<u64>; 2],
    since: u64,
}

impl Clock {
    // A quick visit between polls counts too. Mark only this client and only
    // on confirmed activation, never on a request to open its window.
    pub fn activated(&mut self, client: &str) {
        if let Some(idx) = CLIENTS.iter().position(|&c| c == client) {
            self.updated(idx, None, true, now());
        }
    }

    fn updated(&mut self, idx: usize, time: Option<u64>, foreground: bool, current: u64) -> bool {
        let previous = self.last[idx].unwrap_or(self.since);
        let valid = time.filter(|&t| t > 0 && t <= current);
        self.last[idx] = Some(if foreground { current } else { previous.max(valid.unwrap_or(0)) });
        !foreground && valid.is_some_and(|t| t > previous && current.saturating_sub(t) <= TICKS * 20)
    }
    pub fn tick(&mut self, st: &mut State) -> bool {
        if !st.cfg.bar.badges {
            *self = Self::default();
            return false;
        }
        let current = now();
        if self.since == 0 {
            self.since = current;
        }
        for (idx, client) in CLIENTS.iter().copied().enumerate() {
            let Some(app) = st.chat_app(client) else { continue };
            let has_focus = st.wins.iter().any(|w| w.hwnd == st.active && !w.minimized && crate::chat::kind(&w.exe) == Some(client));
            let clock = timestamp(&app.id);
            if self.updated(idx, clock, has_focus, current) {
                st.signals.request(client);
            }
        }
        st.refresh_messages()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_native_notice_quick_visit_does_not_replay_a_flash_or_clear_qq() {
        let mut c = Clock::default();
        let message = now().saturating_sub(TICKS);
        c.activated("wechat");
        let after = now() + TICKS;
        assert!(!c.updated(0, Some(message), false, after));
        assert!(c.updated(1, Some(message), false, after));
        assert!(c.updated(0, Some(after), false, after));
    }
    #[test]
    fn luma_native_notice_clock_only_raises_new_background_events() {
        let mut c = Clock { since: 100 * TICKS, ..Default::default() };
        assert!(!c.updated(0, Some(99 * TICKS), false, 101 * TICKS));
        assert!(c.updated(0, Some(102 * TICKS), false, 103 * TICKS));
        assert!(!c.updated(0, Some(102 * TICKS), false, 105 * TICKS));
        assert!(!c.updated(0, None, false, 106 * TICKS));
        assert!(!c.updated(0, Some(102 * TICKS), false, 107 * TICKS));
        assert!(!c.updated(1, Some(108 * TICKS), true, 109 * TICKS));
        assert!(!c.updated(1, Some(108 * TICKS), false, 112 * TICKS));
        assert!(!c.updated(1, Some(120 * TICKS), false, 119 * TICKS));
        assert!(c.updated(1, Some(118 * TICKS), false, 120 * TICKS));
        assert!(!c.updated(1, Some(123 * TICKS), false, 230 * TICKS));
    }
}
