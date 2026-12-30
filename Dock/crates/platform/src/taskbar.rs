//! LumaDeck's read-only projection of Windows desktop geometry.
//! No appbar registration, Explorer state changes, hide/restore logic or recovery writes.
use smooth_core::config::Edge;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn hidden() -> bool {
    false
}

/// Recognize BrimDeck's visible WPF windows by class alone. No process handle is needed.
pub fn is_brim(class: &str) -> bool {
    class.starts_with("HwndWrapper[BrimDeck;") || class == "BrimDeck"
}

fn top_limit(m: &crate::util::Monitor, rc: RECT) -> i32 {
    let y = m.y;
    if rc.right > m.x && rc.left < m.x + m.w && rc.top < y + (88.0 * m.scale) as i32 && rc.bottom > y {
        rc.bottom.min(y + (160.0 * m.scale) as i32)
    } else {
        y
    }
}

/// Explorer's taskbars. The tray host of this app has the same class name and must not be touched.
pub fn explorer_bars() -> Vec<HWND> {
    let mut out = vec![];
    unsafe {
        for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, class, None) {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != GetCurrentProcessId() && crate::util::process_path(pid).is_some_and(|p| p.to_lowercase().ends_with("\\explorer.exe")) {
                    out.push(h);
                }
                after = Some(h);
            }
        }
    }
    out
}

/// The part of `m` along an edge, that many pixels deep.
pub fn strip_rect(m: &crate::util::Monitor, edge: Edge, deep: i32) -> RECT {
    let (d, all) = (deep.max(0), RECT { left: m.x, top: m.y, right: m.x + m.w, bottom: m.y + m.h });
    match edge {
        Edge::Bottom => RECT { top: all.bottom - d, ..all },
        Edge::Top => RECT { bottom: all.top + d, ..all },
        Edge::Left => RECT { right: all.left + d, ..all },
        Edge::Right => RECT { left: all.right - d, ..all },
    }
}

/// Current work area of `monitor` as `(left, top, right, bottom)`.
pub fn work_area(monitor: isize) -> Option<(i32, i32, i32, i32)> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(HMONITOR(monitor as _), &mut info).as_bool() }.then(|| {
        let r = info.rcWork;
        (r.left, r.top, r.right, r.bottom)
    })
}

/// Projection for the trial overlay only. Preserve the physical monitor ID for full-screen detection.
/// Read the taskbar window bounds without registering an appbar or changing Explorer's state.
pub fn trial_screen(m: crate::util::Monitor) -> Option<crate::util::Monitor> {
    if !m.primary {
        return None;
    }
    let (l, t, r, b) = work_area(m.id)?;
    let mut visible = true;
    let taskbar = unsafe {
        FindWindowW(w!("Shell_TrayWnd"), None).ok().and_then(|h| {
            visible = IsWindowVisible(h).as_bool();
            let mut rect = RECT::default();
            GetWindowRect(h, &mut rect).ok()?;
            Some([rect.left, rect.top, rect.right, rect.bottom])
        })
    };
    let screen = [m.x, m.y, m.x + m.w, m.y + m.h];
    // Read only the frame of a visible BrimDeck top bar, never its configuration.
    let mut safe_top = t;
    for window in crate::wins::all() {
        if !unsafe { IsWindowVisible(window) }.as_bool() {
            continue;
        }
        let class = crate::wins::class(window);
        if !is_brim(&class) {
            continue;
        }
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(window, &mut rc) }.is_ok() {
            safe_top = safe_top.max(top_limit(&m, rc));
        }
    }
    let [x, y, right, bottom] = projection(screen, [l, safe_top, r, b], taskbar, visible, m.scale)?;
    Some(crate::util::Monitor { x, y, w: right - x, h: bottom - y, ..m })
}

// A hidden bottom taskbar may still reserve its old rectangle in rcWork. Reclaim just
// that strip for the overlay. Keep unrelated appbars and visible/auto-hidden trays intact.
fn projection(screen: [i32; 4], work: [i32; 4], tray: Option<[i32; 4]>, visible: bool, scale: f32) -> Option<[i32; 4]> {
    if let (false, Some([left, top, right, bottom])) = (visible, tray) {
        // In a guarded immersion session the strip is already returned to rcWork.
        // Do not reserve another fallback strip in front of the physical edge.
        let reclaimed = work[3] == screen[3] && top < screen[3];
        if left <= screen[0] && right >= screen[2] && top > screen[1] + (screen[3] - screen[1]) / 2 && bottom >= screen[3] && ((work[3] - top).abs() <= 2 || reclaimed) {
            let y = work[1].max(screen[1]);
            if y < screen[3] && work[0] < work[2] {
                return Some([work[0], y, work[2], screen[3]]);
            }
        }
    }
    smooth_core::layout::trial_area(screen, work, tray, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_flush_only_over_a_hidden_taskbar() {
        let screen = [0, 0, 3840, 2160];
        let tray = Some([0, 2064, 3840, 2160]);
        let work = [0, 0, 3840, 2064];
        assert_eq!(projection(screen, work, tray, false, 2.0), Some(screen));
        assert_eq!(projection(screen, screen, tray, false, 2.0), Some(screen));
        let top = [0, 128, 3840, 2160];
        assert_eq!(projection(screen, top, tray, false, 2.0), Some(top));
        assert_eq!(projection(screen, work, tray, true, 2.0), Some(work));
        let other = [0, 128, 3840, 1910];
        assert_eq!(projection(screen, other, tray, false, 2.0), Some(other));
    }
    #[test]
    fn trial_skips_secondary_monitors() {
        let m = crate::util::Monitor { id: 0, name: String::new(), x: -1920, y: 0, w: 1920, h: 1080, scale: 1.0, primary: false };
        assert_eq!(trial_screen(m), None);
    }

    #[test]
    fn luma_respects_brim_and_native_bar_at_two_hundred_percent() {
        let m = crate::util::Monitor { id: 0, name: String::new(), x: 0, y: 0, w: 3840, h: 2160, scale: 2.0, primary: true };
        assert!(is_brim("HwndWrapper[BrimDeck;;example]"));
        assert!(!is_brim("HwndWrapper[SomeOtherProgram;;example]"));
        let y = top_limit(&m, RECT { left: 0, top: 0, right: 1920, bottom: 128 });
        assert_eq!(y, 128);
        let available = smooth_core::layout::trial_area([0, 0, m.w, m.h], [0, y, m.w, 2064], Some([0, 2064, m.w, m.h]), m.scale);
        assert_eq!(available, Some([0, 128, 3840, 2064]));
        assert_eq!(top_limit(&m, RECT { left: 3840, top: 0, right: 5760, bottom: 188 }), 0);
    }
}
