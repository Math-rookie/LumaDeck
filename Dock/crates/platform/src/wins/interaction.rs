//! Explicit Dock actions. Follow owned prompts only to give them focus. A
//! close always belongs to the exact window and PID captured by the UI.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowIssue {
    Dialog,
    CloseDisabled,
    SystemPrompt,
    Denied,
    Busy,
    NotSent,
}

fn live(w: HWND, expected: u32) -> bool {
    expected != 0 && unsafe { IsWindowVisible(w).as_bool() } && window_app_pid(w) == expected
}

fn enabled(w: HWND) -> bool {
    unsafe { IsWindowEnabled(w).as_bool() }
}

fn system_prompt(w: HWND) -> bool {
    matches!(class(w).as_str(), "Credential Dialog Xaml Host" | "ConsentUx" | "CredentialUIBroker")
        || process_path(pid(w)).is_some_and(|p| matches!(file_stem(&p).to_ascii_lowercase().as_str(), "consent" | "credentialuibroker"))
}

// Ownership, not a shared executable or title, is the link between a
// document and its confirmation. Bound the walk even if windows disappear.
fn owned_by(mut child: HWND, owner: HWND) -> bool {
    for _ in 0..12 {
        let Ok(next) = (unsafe { GetWindow(child, GW_OWNER) }) else { return false };
        if next.is_invalid() || child == next {
            break;
        }
        if next == owner {
            return true;
        }
        child = next;
    }
    false
}

fn usable_popup(owner: HWND, w: HWND) -> bool {
    if w.is_invalid() || owner == w || !owned_by(w, owner) || !unsafe { IsWindowVisible(w).as_bool() } || cloaked(w) {
        return false;
    }
    let ex = WINDOW_EX_STYLE(unsafe { GetWindowLongW(w, GWL_EXSTYLE) } as u32);
    !ex.contains(WS_EX_NOACTIVATE) && !click_through(ex)
}

fn prompt_for(root: HWND) -> HWND {
    let mut w = root;
    for _ in 0..12 {
        let last = unsafe { GetLastActivePopup(w) };
        let next = if usable_popup(w, last) && enabled(last) {
            last
        } else if !enabled(w) {
            // A disabled owner can have a stale, hidden last-active popup.
            let candidate = unsafe { GetWindow(w, GW_ENABLEDPOPUP) }.unwrap_or_default();
            if usable_popup(w, candidate) && enabled(candidate) {
                candidate
            } else if usable_popup(w, last) {
                last
            } else {
                break;
            }
        } else {
            break;
        };
        w = next;
    }
    if enabled(w) {
        w
    } else {
        root
    }
}

pub fn dock_minimizable(h: isize, expected: u32) -> bool {
    let w = hwnd(h);
    foreground() == h && live(w, expected) && enabled(w) && prompt_for(w) == w && !system_prompt(w)
}

fn restore(w: HWND) {
    unsafe {
        if IsIconic(w).as_bool() && !ShowWindowAsync(w, SW_RESTORE).as_bool() {
            let _ = PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0));
        }
    }
}

/// Called only from a user's Dock action. Do not inject keystrokes, attach
/// input queues, or repeatedly take focus after the user has switched away.
pub fn switch_from_dock(h: isize, expected: u32) -> bool {
    let root = hwnd(h);
    if !live(root, expected) || hung(h) {
        return false;
    }
    restore(root);
    let w = prompt_for(root);
    if w != root {
        restore(w);
    }
    if !live(root, expected) || (w != root && !usable_popup(root, w)) || !enabled(w) || hung(id(w)) {
        return false;
    }
    unsafe {
        // A successful input call is not evidence of a successful switch.
        // Use the existing Windows switch fallback even for a non-iconic target.
        if !SetForegroundWindow(w).as_bool() && GetForegroundWindow() != w {
            SwitchToThisWindow(w, true);
        }
    }
    true
}

pub fn dock_foreground(h: isize, expected: u32) -> Option<bool> {
    let root = hwnd(h);
    if !live(root, expected) {
        return None;
    }
    let now = unsafe { GetForegroundWindow() };
    Some(now == prompt_for(root) && enabled(now) && !unsafe { IsIconic(now).as_bool() } && !cloaked(now))
}

fn close_result(result: windows::core::Result<()>) -> Option<WindowIssue> {
    match result {
        Ok(()) => None,
        Err(e) if e.code() == E_ACCESSDENIED => Some(WindowIssue::Denied),
        Err(_) => Some(WindowIssue::NotSent),
    }
}

/// None means accepted or no longer our window. An existing prompt is never
/// dismissed, even in a group close. Do not retry a posted close.
pub fn close(h: isize, expected: u32) -> Option<WindowIssue> {
    let w = hwnd(h);
    if !live(w, expected) || expected == std::process::id() || !stays(h) || shell_overlay(h) {
        return None;
    }
    if system_prompt(w) {
        return Some(WindowIssue::SystemPrompt);
    }
    if hung(h) {
        return Some(WindowIssue::Busy);
    }
    let active = prompt_for(w);
    if !enabled(w) || (active != w && class(active) == "#32770") {
        return Some(WindowIssue::Dialog);
    }
    unsafe {
        let menu = GetSystemMenu(w, false);
        if !menu.is_invalid() && GetMenuState(menu, SC_CLOSE, MF_BYCOMMAND) & (MF_DISABLED | MF_GRAYED).0 != 0 {
            return Some(WindowIssue::CloseDisabled);
        }
        if !live(w, expected) || !enabled(w) {
            return None;
        }
        close_result(PostMessageW(Some(w), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_close_distinguishes_access_denied_from_queued_and_other_errors() {
        assert_eq!(close_result(Ok(())), None);
        assert_eq!(close_result(Err(Error::from_hresult(E_ACCESSDENIED))), Some(WindowIssue::Denied));
        assert_eq!(close_result(Err(Error::from_hresult(E_FAIL))), Some(WindowIssue::NotSent));
    }

    #[test]
    fn luma_stale_window_is_not_a_target() {
        assert!(!switch_from_dock(0, 0));
        assert!(!dock_minimizable(0, 0));
        assert_eq!(dock_foreground(0, 0), None);
        assert_eq!(close(0, 0), None);
    }
}
