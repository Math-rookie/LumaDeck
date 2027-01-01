//! Cooperative exits only. Bind a request to one app window before offering it.
//! No registry commands, process termination or closing every window of a PID.
use crate::{util, wins};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct ExitTarget {
    pub hwnd: isize,
    pub pid: u32,
    command: Option<u32>,
}
impl ExitTarget {
    pub fn explicit(&self) -> bool {
        self.command.is_some()
    }
}

fn quit_label(s: &str) -> bool {
    let label = s.split('\t').next().unwrap_or("").replace('&', "").trim().to_lowercase();
    let label = label.strip_suffix("(x)").or_else(|| label.strip_suffix("(q)")).unwrap_or(&label).trim();
    matches!(label, "退出" | "退出程序" | "退出应用" | "退出软件" | "exit" | "quit")
}

fn quit_command(menu: HMENU, depth: u8) -> Option<u32> {
    if menu.is_invalid() || depth > 2 {
        return None;
    }
    unsafe {
        for i in 0..GetMenuItemCount(Some(menu)).min(100) {
            let state = GetMenuState(menu, i as u32, MF_BYPOSITION);
            if state & (MF_DISABLED | MF_GRAYED | MF_SEPARATOR).0 != 0 {
                continue;
            }
            let sub = GetSubMenu(menu, i);
            if !sub.is_invalid() {
                if let Some(cmd) = quit_command(sub, depth + 1) {
                    return Some(cmd);
                }
                continue;
            }
            let mut buf = [0u16; 128];
            let n = GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION);
            let id = GetMenuItemID(menu, i);
            if n > 0 && n < 127 && (1..=0xffff).contains(&id) && quit_label(&util::text(&buf)) {
                return Some(id);
            }
        }
    }
    None
}

fn eligible(path: &str) -> bool {
    let stem = util::file_stem(path).to_ascii_lowercase();
    std::path::Path::new(path).is_absolute()
        && path.to_ascii_lowercase().ends_with(".exe")
        && !matches!(
            stem.as_str(),
            "explorer"
                | "shellexperiencehost"
                | "startmenuexperiencehost"
                | "applicationframehost"
                | "securityhealthsystray"
                | "lumaguard"
                | "lumadeck"
                | "lumaisland"
                | "brimdeck"
                | "perchlite"
                | "dwm"
                | "taskhostw"
                | "rundll32"
                | "dllhost"
                | "svchost"
                | "conhost"
                | "cmd"
                | "pwsh"
                | "powershell"
                | "msedgewebview2"
                | "python"
                | "pythonw"
                | "javaw"
        )
}

// A tray-only app may have a hidden main window. Require a captioned,
// unowned application window with an enabled system close command and
// an exact running image match. Decline ambiguous app groups.
pub fn exit_target(path: &str) -> Option<ExitTarget> {
    if !eligible(path) {
        return None;
    }
    let mut candidates = Vec::new();
    for w in wins::all() {
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
            if !style.contains(WS_SYSMENU | WS_CAPTION)
                || style.0 & (WS_CHILD | WS_DISABLED).0 != 0
                || GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
                || GetWindow(w, GW_OWNER).is_ok()
                || !IsWindowEnabled(w).as_bool()
                || matches!(wins::class(w).as_str(), "#32770" | "Credential Dialog Xaml Host")
            {
                continue;
            }
            let pid = wins::pid(w);
            if pid == 0 || pid == std::process::id() || !util::process_path(pid).is_some_and(|s| s.eq_ignore_ascii_case(path)) || wins::is_shell(pid) {
                continue;
            }
            let menu = GetSystemMenu(w, false);
            if !menu.is_invalid() && GetMenuState(menu, SC_CLOSE, MF_BYCOMMAND) & (MF_DISABLED | MF_GRAYED).0 != 0 {
                continue;
            }
            let command = quit_command(GetMenu(w), 0);
            candidates.push(ExitTarget { hwnd: util::id(w), pid, command });
        }
    }
    if candidates.len() == 1 {
        candidates.pop()
    } else {
        None
    }
}

pub fn request_exit(path: &str, snapshot: &ExitTarget) -> bool {
    if exit_target(path).as_ref() != Some(snapshot) {
        return false;
    }
    let h = util::hwnd(snapshot.hwnd);
    let (message, cmd) = match snapshot.command {
        Some(id) => (WM_COMMAND, id),
        None => (WM_SYSCOMMAND, SC_CLOSE),
    };
    wins::pid(h) == snapshot.pid && unsafe { PostMessageW(Some(h), message, WPARAM(cmd as usize), LPARAM(0)).is_ok() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_exit_uses_the_apps_real_win32_menu_and_respects_disabled_items() {
        use windows::core::w;
        unsafe {
            let bar = CreateMenu().unwrap();
            let file = CreatePopupMenu().unwrap();
            AppendMenuW(file, MF_STRING, 15, w!("退出登录")).unwrap();
            AppendMenuW(file, MF_STRING | MF_GRAYED, 19, w!("退出")).unwrap();
            AppendMenuW(bar, MF_POPUP, file.0 as usize, w!("文件")).unwrap();
            assert_eq!(quit_command(bar, 0), None);
            AppendMenuW(file, MF_STRING, 25, w!("退出(&X)\tAlt+F4")).unwrap();
            assert_eq!(quit_command(bar, 0), Some(25));
            DestroyMenu(bar).unwrap();
        }
    }
    #[test]
    fn luma_exit_only_explicit_safe_labels() {
        for label in ["退出(&X)\tAlt+F4", "E&xit", "Quit", "退出应用"] {
            assert!(quit_label(label));
        }
        for label in ["退出登录", "退出全屏", "强制退出", "Exit account", "注销", "Log out", "关闭"] {
            assert!(!quit_label(label));
        }
        for path in [r"C:\Apps\BrimDeck.exe", r"C:\Windows\explorer.exe", "app.exe", r"C:\Apps\app.exe /exit"] {
            assert!(!eligible(path));
        }
    }
}
