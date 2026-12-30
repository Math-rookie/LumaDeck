//! LumaDeck indicators use Windows attention signals. No chat database or notification listener.
use crate::state::State;
use smooth_core::tasks::Task;
use smooth_platform::{apps, tray, wins};
use std::collections::HashMap;
use std::time::{Duration, Instant};

// An update can rename the running image. Strip a single known suffix for
// comparison only. The result is never a launch target.
fn image(path: &str) -> &str {
    if let Some((exe, suffix)) = path.rsplit_once('.') {
        if ["old", "bak", "tmp", "del"].iter().any(|s| suffix.eq_ignore_ascii_case(s)) && executable(exe) {
            return exe;
        }
    }
    path
}

fn executable(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"))
}

pub fn kind(path: &str) -> Option<&'static str> {
    let file = image(path).rsplit(['\\', '/']).next()?;
    if ["weixin.exe", "wechat.exe", "微信", "weixin", "wechat"].iter().any(|name| file.eq_ignore_ascii_case(name)) {
        Some("wechat")
    } else if ["qq.exe", "qqnt.exe", "qq", "qqnt", "腾讯qq"].iter().any(|name| file.eq_ignore_ascii_case(name)) {
        Some("qq")
    } else {
        None
    }
}

// Only an installed AppsFolder entry may become an automatic launcher.
// Neither a tray label nor a process path is executable authority.
fn installed(a: &apps::App) -> Option<&'static str> {
    if a.shared || a.id.is_empty() || a.id.contains(':') || a.id.starts_with(['\\', '/']) || image(&a.id) != a.id {
        return None;
    }
    let path = if a.target.is_empty() { &a.id } else { &a.target };
    if !executable(path) {
        return None;
    }
    let client = kind(path)?;
    (kind(&a.name) == Some(client) || kind(&a.id) == Some(client)).then_some(client)
}

// Some clients put just their unread count alongside the program name. Never inspect chat text.
fn counter(title: &str, client: &str) -> bool {
    let title = title.trim();
    for (left, right) in [('(', ')'), ('（', '）'), ('[', ']')] {
        let Some((prefix, rest)) = title.split_once(left) else { continue };
        let Some((n, suffix)) = rest.split_once(right) else { continue };
        if !(prefix.is_empty() && kind(suffix.trim()) == Some(client) || suffix.is_empty() && kind(prefix.trim()) == Some(client)) {
            continue;
        }
        let n = n.trim().trim_end_matches('+');
        if n.len() <= 6 && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok_and(|v| v > 0) {
            return true;
        }
    }
    false
}

#[derive(Default)]
pub struct Signals {
    flashed: HashMap<&'static str, Instant>,
    pending: [bool; 2],
    pub(crate) pulse: u8,
}

impl Signals {
    pub fn request(&mut self, name: &'static str) {
        self.flashed.insert(name, Instant::now());
    }
    pub fn seen(&mut self, name: &str) {
        self.flashed.remove(name);
    }
    pub(crate) fn pending(&self, k: &str) -> bool {
        match k {
            "wechat" => self.pending[0],
            "qq" => self.pending[1],
            _ => false,
        }
    }
    // Only used on a private test desktop, where no real clients should be running.
    pub(crate) fn reconcile_fixture(&mut self) {
        self.reconcile(&[], &[], 0, true, |_, _| false);
    }
    fn refresh(&mut self, windows: &[wins::Win], icons: &[tray::Icon], active: isize, enabled: bool) {
        self.reconcile(windows, icons, active, enabled, tray::chat_absent_after);
    }
    fn reconcile(&mut self, windows: &[wins::Win], icons: &[tray::Icon], active: isize, enabled: bool, exited: impl Fn(&str, Instant) -> bool) {
        if !enabled {
            *self = Self::default();
            return;
        }
        self.flashed.retain(|_, at| at.elapsed() < Duration::from_secs(1800));
        for (idx, client) in ["wechat", "qq"].iter().copied().enumerate() {
            let belongs = |w: &wins::Win| kind(&w.exe) == Some(client);
            let foreground = windows.iter().any(|w| w.hwnd == active && !w.minimized && belongs(w));
            // A hidden window, a missing UIA button, or a failed process
            // sample alone cannot cancel an alert that just arrived.
            let gone = self.flashed.get(client).is_some_and(|&at| !windows.iter().any(belongs) && !icons.iter().any(|i| tray::chat_kind(i) == Some(client)) && exited(client, at));
            if foreground || gone {
                self.seen(client);
            }
            self.pending[idx] = self.flashed.contains_key(client)
                || windows.iter().any(|w| belongs(w) && counter(&w.title, client))
                || icons.iter().any(|i| tray::chat_kind(i) == Some(client) && tray::wants_attention(i));
        }
    }
}

impl State {
    pub(crate) fn chat_app(&self, client: &str) -> Option<&apps::App> {
        self.apps.iter().find(|a| installed(a) == Some(client))
    }

    pub(crate) fn chat_client(&self, id: &str) -> Option<&'static str> {
        kind(id).or_else(|| self.app(id).and_then(installed)).or_else(|| {
            let shortcut = self.shortcuts.iter().find(|s| s.file.eq_ignore_ascii_case(id))?;
            self.app(&shortcut.id).and_then(installed)
        })
    }

    fn chat_task_id(&self, app: &apps::App) -> String {
        smooth_core::tasks::pinned_as(&app.id, self.pins(), &self.shortcuts).to_owned()
    }

    pub(crate) fn chat_owner(&self, exe: &str) -> Option<String> {
        let client = kind(exe)?;
        let path = image(exe);
        let app = self.apps.iter().find(|a| (a.target.eq_ignore_ascii_case(path) || a.target.is_empty() && kind(&a.id) == Some(client)) && installed(a) == Some(client))?;
        Some(self.chat_task_id(app))
    }

    // Add a transient Dock entry after per-monitor filtering. It vanishes
    // with its tray icon and never enters the user's saved list of pins.
    pub(crate) fn include_chat(&self, tasks: &mut Vec<Task>, client: &str) {
        let Some(app) = self.chat_app(client) else { return };
        let id = self.chat_task_id(app);
        if self.cfg.bar.hidden_apps.iter().any(|h| h == &id || h == &app.id || self.chat_client(h) == Some(client)) {
            return;
        }
        let same = |t: &Task| t.id == id || self.chat_client(&t.id) == Some(client);
        if tasks.iter().any(same) {
            return;
        }
        let at = tasks.iter().take_while(|t| t.pinned).count();
        tasks.insert(at, Task { id, windows: vec![], pinned: false });
    }

    pub fn refresh_messages(&mut self) -> bool {
        let old = self.signals.pending;
        self.signals.refresh(&self.wins, &self.tray, self.active, self.cfg.bar.badges);
        self.tray_attention = self.signals.pending.contains(&true);
        // Two quiet pulses on a rising edge. A steady badge needs no animation timer.
        if !self.tray_attention || !self.moves() || self.saving() {
            self.signals.pulse = 0;
        } else if self.signals.pending.iter().zip(old).any(|(&now, was)| now && !was) {
            self.signals.pulse = 4;
        }
        old != self.signals.pending
    }
    pub fn tray_alert(&self, index: usize) -> bool {
        self.cfg.bar.badges && self.tray.get(index).and_then(tray::chat_kind).is_some_and(|k| self.signals.pending(k))
    }
    pub fn chat_alert(&self, t: &Task) -> bool {
        if !self.tray_attention {
            return false;
        }
        let k = self
            .wins
            .iter()
            .find(|w| t.windows.contains(&w.hwnd))
            .and_then(|w| kind(&w.exe))
            .or_else(|| self.chat_client(&t.id))
            .or_else(|| self.app(&t.id).and_then(|a| kind(&a.target).or_else(|| kind(&a.name))));
        k.is_some_and(|k| self.signals.pending(k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_chat_markers_are_scoped() {
        assert_eq!(kind(r"C:\Test\Weixin.exe"), Some("wechat"));
        assert_eq!(kind("WECHAT.EXE"), Some("wechat"));
        assert_eq!(kind("Weixin.exe.old"), Some("wechat"));
        assert_eq!(kind("QQ.exe.tmp.exe"), None);
        assert_eq!(kind(r"D:\QQ\QQ.exe"), Some("qq"));
        assert_eq!(kind("QQMusic.exe"), None);
        assert!(counter("微信 (3)", "wechat") && counter("[99+] QQ", "qq"));
        for title in ["微信 (0)", "微信 (abc)", "群聊 (12)", "QQ (7)", "(1)微信消息", "微信 (3) Alice"] {
            assert!(!counter(title, "wechat"));
        }
    }
    #[test]
    fn luma_chat_never_promotes_a_name_or_temporary_file_to_a_launcher() {
        let app = |id: &str, target: &str| apps::App { id: id.into(), target: target.into(), name: "微信".into(), ..Default::default() };
        for a in [
            app("Other.App", ""),
            app("Other.App", r"C:\Apps\WeChatAppEx.exe"),
            app("Tencent.Weixin", r"C:\Apps\Weixin.exe.old"),
            app(r"C:\Apps\Weixin.exe", r"C:\Apps\Weixin.exe"),
            app("steam:Weixin.exe", r"C:\Apps\Weixin.exe"),
            apps::App { shared: true, ..app("Tencent.Weixin", r"C:\Apps\Weixin.exe") },
        ] {
            assert_eq!(installed(&a), None);
        }
        assert_eq!(installed(&app(r"{PROGRAMS}\Tencent\Weixin\Weixin.exe", "")), Some("wechat"));
    }

    #[test]
    fn luma_chat_removes_only_confirmed_exits_without_discarding_new_alerts() {
        let mut s = Signals::default();
        s.request("wechat");
        s.request("qq");
        s.reconcile(&[], &[], 0, true, |_, _| false);
        assert_eq!(s.pending, [true, true]);
        let w = wins::Win { hwnd: 1, title: "微信".into(), aumid: String::new(), exe: "Weixin.exe".into(), pid: 1, minimized: true, monitor: 0 };
        s.reconcile(&[w], &[], 0, true, |_, _| true);
        assert_eq!(s.pending, [true, false]);
        let old = Instant::now();
        s.request("qq");
        s.reconcile(&[], &[], 0, true, |name, at| name == "wechat" || at < old);
        assert_eq!(s.pending, [false, true]);
        s.reconcile(&[], &[], 0, true, |_, _| true);
        assert_eq!(s.pending, [false, false]);
        assert!(s.flashed.is_empty());
    }

    #[test]
    fn luma_two_independent_clients_and_clear_on_focus() {
        let mut s = Signals::default();
        let mut w = wins::Win { hwnd: 5, title: "微信".into(), aumid: String::new(), exe: "Weixin.exe".into(), pid: 1, minimized: true, monitor: 0 };
        s.request("wechat");
        s.request("qq");
        s.refresh(std::slice::from_ref(&w), &[], 0, true);
        assert!(s.pending("wechat") && s.pending("qq"));
        w.minimized = false;
        s.refresh(&[w], &[], 5, true);
        assert!(!s.pending("wechat") && s.pending("qq"));
        s.refresh(&[], &[], 0, false);
        assert_eq!(s.pending, [false, false]);
        s.refresh(&[], &[], 0, true);
        assert!(!s.pending("qq"));
    }
}
