//! A temporary trial's restore helper can identify the one taskbar it already hid.
//! A normal standalone launch has no such record and never changes Explorer visibility.
use smooth_platform::{taskbar, util};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::*;
#[derive(Clone, Copy)]
pub struct TrialBar {
    handle: isize,
    pid: u32,
}

impl TrialBar {
    pub fn primary() -> Option<Self> {
        let h = unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok()? };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let bar = Self { handle: h.0 as isize, pid };
        (pid != 0 && bar.visible().is_some()).then_some(bar)
    }
    pub fn identity(self) -> (isize, u32) {
        (self.handle, self.pid)
    }
    pub fn attached() -> Option<Self> {
        let raw = std::env::var("LUMADECK_TRIAL_BAR").ok()?;
        let (h, p) = raw.split_once(',')?;
        let saved = Self { handle: h.parse().ok()?, pid: p.parse().ok()? };
        if saved.handle == 0 || saved.pid == 0 || saved.visible() != Some(false) {
            return None;
        }
        Some(saved)
    }
    pub fn visible(self) -> Option<bool> {
        let h = util::hwnd(self.handle);
        unsafe {
            if FindWindowW(w!("Shell_TrayWnd"), None).ok() != Some(h) || !taskbar::explorer_bars().contains(&h) {
                return None;
            }
            let mut owner = 0;
            GetWindowThreadProcessId(h, Some(&mut owner));
            (owner == self.pid).then(|| IsWindowVisible(h).as_bool())
        }
    }
    pub fn request(self, was_visible: bool) {
        if self.visible() != Some(was_visible) {
            return;
        }
        unsafe {
            let _ = ShowWindowAsync(util::hwnd(self.handle), if was_visible { SW_HIDE } else { SW_SHOWNA });
        }
    }
}
