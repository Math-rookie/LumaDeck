//! Narrow indicators for clients that display their own banners. Only the HWND,
//! owner executable, class, styles and screen position are consulted.
use crate::{util, wins};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

fn client(path: &str) -> Option<&'static str> {
    let file = path.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    let name = match file.rsplit_once('.') {
        Some((exe, "old" | "bak" | "tmp" | "del")) => exe,
        _ => file.as_str(),
    };
    match name {
        "wechat.exe" | "weixin.exe" => Some("wechat"),
        "qq.exe" | "qqnt.exe" => Some("qq"),
        _ => None,
    }
}
pub fn author(h: HWND) -> Option<&'static str> {
    let path = util::process_path(wins::pid(h))?;
    client(&path)
}
fn app_window(class: &str) -> bool {
    (class.starts_with("Qt") && (class.ends_with("QWindowIcon") || class.ends_with("QWindowToolSaveBits") || class.ends_with("QWindowTool")))
        || matches!(class, "Chrome_WidgetWin_1" | "WeChatMainWndForPC" | "WeChatNotifyWnd" | "TXGuiFoundation")
}
pub fn main_window_changed(h: HWND) -> bool {
    let class = wins::class(h);
    if !app_window(&class) {
        return false;
    }
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) {
            return false;
        }
    }
    author(h).is_some()
}
fn corner_banner(w: &RECT, work: &RECT, scale: f32) -> bool {
    let width = (w.right - w.left) as f32 / scale;
    let height = (w.bottom - w.top) as f32 / scale;
    let right = (work.right - w.right) as f32 / scale;
    let below = (work.bottom - w.bottom) as f32 / scale;
    (208.0..=460.0).contains(&width) && (54.0..=195.0).contains(&height) && (-8.0..=44.0).contains(&right) && (-65.0..=96.0).contains(&below)
}
pub fn banner(h: HWND) -> Option<&'static str> {
    unsafe {
        if GetAncestor(h, GA_ROOT) != h || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if !ex.contains(WS_EX_TOPMOST) || !(ex.contains(WS_EX_NOACTIVATE) || ex.contains(WS_EX_TOOLWINDOW)) || ex.contains(WS_EX_APPWINDOW) {
            return None;
        }
        let cls = wins::class(h);
        if !app_window(&cls) {
            return None;
        }
        let kind = author(h)?;
        let front = GetForegroundWindow();
        if front == h || wins::pid(front) == wins::pid(h) {
            return None;
        }
        // Do not interpret client menus, the taskbar hover card, or tooltips as notices.
        let mut rect = RECT::default();
        GetWindowRect(h, &mut rect).ok()?;
        let mut monitor = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut monitor).ok().ok()?;
        let scale = (GetDpiForWindow(h) as f32 / 96.).max(1.);
        if !corner_banner(&rect, &monitor.rcWork, scale) {
            return None;
        }
        let mut point = Default::default();
        if GetCursorPos(&mut point).is_ok() && point.x >= rect.left - 12 && point.x <= rect.right + 12 && point.y >= rect.top - 12 && point.y <= rect.bottom + (60. * scale) as i32 {
            return None;
        }
        Some(kind)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_client_popup_does_not_match_menus_or_other_apps() {
        assert_eq!(client(r"C:\example\Weixin.exe.old"), Some("wechat"));
        assert_eq!(client("QQMusic.exe"), None);
        assert_eq!(client("Weixin.exe.old.exe"), None);
        assert!(app_window("Qt51514QWindowIcon"));
        assert!(!app_window("Qt51514WxTrayIconMessageWindowClass") && !app_window("#32768"));
        let monitor = RECT { left: 0, top: 0, right: 3840, bottom: 2064 };
        let banner = RECT { left: 3180, top: 1830, right: 3820, bottom: 2040 };
        assert!(corner_banner(&banner, &monitor, 2.0));
        for other in [RECT { left: 120, ..banner }, RECT { right: 3470, ..banner }, RECT { top: 650, ..banner }, RECT { top: 2020, ..banner }] {
            assert!(!corner_banner(&other, &monitor, 2.0));
        }
    }
}
