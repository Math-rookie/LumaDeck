//! One session, one primary monitor. Only the guard owns the temporary work-area change.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use smooth_platform::{taskbar, util, wins};
use std::io::{self, BufRead, Read, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE};
use windows::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    pid: u32,
    tray: isize,
    explorer: u32,
    attached: bool,
}

fn parse(line: &str) -> Option<Request> {
    let mut args = line.split_ascii_whitespace();
    if !line.ends_with('\n') || args.next()? != "start" {
        return None;
    }
    let pid = args.next()?.parse().ok()?;
    let tray = args.next()?.parse().ok()?;
    let explorer = args.next()?.parse().ok()?;
    let attached = match args.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    (args.next().is_none() && pid != 0 && tray > 0 && explorer != 0 && pid != explorer).then_some(Request { pid, tray, explorer, attached })
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
impl Handle {
    fn live(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
    }
}

fn owner(h: HWND) -> u32 {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut id));
    }
    id
}

fn authenticate(q: Request) -> Option<(Handle, Handle, Handle)> {
    unsafe {
        let parent = Handle(OpenProcess(PROCESS_SYNCHRONIZE, false, q.pid).ok()?);
        let explorer = Handle(OpenProcess(PROCESS_SYNCHRONIZE, false, q.explorer).ok()?);
        let exe = std::env::current_exe().ok()?.with_file_name("LumaDeck.exe");
        let home = HSTRING::from(util::data_dir().as_os_str());
        let host = FindWindowW(w!("LumaDeckHost"), &home).ok()?;
        let mut dir = [0u16; 512];
        let len = GetSystemWindowsDirectoryW(Some(&mut dir)) as usize;
        let shell = String::from_utf16(dir.get(..len)?).ok()? + "\\explorer.exe";
        if len == 0
            || owner(host) != q.pid
            || util::ancestry(std::process::id()).get(1) != Some(&q.pid)
            || !util::process_path(q.pid)?.eq_ignore_ascii_case(exe.to_str()?)
            || !util::process_path(q.explorer)?.eq_ignore_ascii_case(&shell)
            || !parent.live()
            || !explorer.live()
        {
            return None;
        }
        let lock = Handle(CreateMutexW(None, false, w!("Local\\LumaDeck-WorkArea")).ok()?);
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some((parent, explorer, lock))
    }
}

fn current(q: Request) -> Option<(RECT, bool)> {
    unsafe {
        let h = util::hwnd(q.tray);
        if FindWindowW(w!("Shell_TrayWnd"), None).ok()? != h || owner(h) != q.explorer {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).ok()?;
        Some((r, IsWindowVisible(h).as_bool()))
    }
}

// Compare physical coordinates, not an assumed 48 DIP taskbar or the overlay's projected screen.
fn target(screen: RECT, before: RECT, bar: RECT, dpi: u32) -> Option<RECT> {
    let depth = (bar.bottom as i64 - bar.top as i64) * 96;
    let d = i64::from(dpi);
    if !(96..=768).contains(&dpi)
        || !(24 * d..=96 * d).contains(&depth)
        || bar.left != screen.left
        || bar.right != screen.right
        || bar.bottom != screen.bottom
        || bar.top != before.bottom
        || before.left < screen.left
        || before.right > screen.right
        || before.top < screen.top
        || before.left >= before.right
        || before.top >= before.bottom
    {
        return None;
    }
    Some(RECT { bottom: screen.bottom, ..before })
}

fn area(id: isize) -> Option<RECT> {
    let (left, top, right, bottom) = taskbar::work_area(id)?;
    Some(RECT { left, top, right, bottom })
}

fn set_area(mut r: RECT, monitor: isize) -> bool {
    unsafe {
        if SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(std::ptr::from_mut(&mut r).cast()), Default::default()).is_err() {
            return false;
        }
        // This is a temporary change, without SPIF_UPDATEINIFILE or a global
        // WM_SETTINGCHANGE broadcast. The latter makes Explorer immediately
        // reserve the hidden taskbar's strip again. Both paths re-read rcWork.
        // Notify only maximized application frames on this display. No
        // activation, synthetic clicks, forced sizes or changes to placement.
        if area(monitor) == Some(r) {
            let until = std::time::Instant::now() + Duration::from_millis(950);
            let front = GetForegroundWindow();
            for h in std::iter::once(front).chain(wins::all().into_iter().filter(|w| *w != front)) {
                if std::time::Instant::now() >= until {
                    break;
                }
                if IsZoomed(h).as_bool() && wins::immersion_window(h.0 as isize, monitor) == Some(wins::ImmersionWindow::Maximized) {
                    let _ = SendMessageTimeoutW(h, WM_SETTINGCHANGE, WPARAM(SPI_SETWORKAREA.0 as usize), LPARAM(0), SMTO_ABORTIFHUNG, 80, None);
                }
            }
        }
        true
    }
}

#[derive(PartialEq, Debug)]
enum Restore {
    Done,
    Write,
    Conflict,
}

fn decide(same_display: bool, now: Option<RECT>, before: RECT, ours: RECT) -> Restore {
    if same_display && now == Some(before) {
        Restore::Done
    } else if same_display && now == Some(ours) {
        Restore::Write
    } else {
        Restore::Conflict
    }
}

struct Session {
    q: Request,
    parent: Handle,
    explorer: Handle,
    _lock: Handle,
    display: util::Monitor,
    bar: RECT,
    before: RECT,
    ours: RECT,
    hide_sent: bool,
    wrote: bool,
}
impl Session {
    fn new(q: Request) -> Option<Self> {
        let (parent, explorer, lock) = authenticate(q)?;
        let display = util::monitors().into_iter().find(|m| m.primary)?;
        let (bar, visible) = current(q)?;
        let dpi = unsafe { GetDpiForSystem() };
        let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
        let mut before = RECT::default();
        unsafe {
            if visible == q.attached || GetDpiForWindow(util::hwnd(q.tray)) != dpi || display.scale != dpi as f32 / 96.0 || SHAppBarMessage(ABM_GETSTATE, &mut data) & ABS_AUTOHIDE as usize != 0 {
                return None;
            }
            SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(std::ptr::from_mut(&mut before).cast()), Default::default()).ok()?;
        }
        if area(display.id)? != before {
            return None;
        }
        let screen = RECT { left: display.x, top: display.y, right: display.x + display.w, bottom: display.y + display.h };
        let ours = target(screen, before, bar, dpi)?;
        Some(Self { q, parent, explorer, _lock: lock, display, bar, before, ours, hide_sent: false, wrote: false })
    }

    fn same_display(&self) -> bool {
        util::monitors().iter().find(|m| m.primary) == Some(&self.display)
    }

    fn active(&self, expected: RECT) -> bool {
        self.parent.live() && self.explorer.live() && current(self.q) == Some((self.bar, false)) && self.same_display() && area(self.display.id) == Some(expected)
    }

    fn acquire(&mut self) -> bool {
        if !self.q.attached {
            if !self.parent.live() || !self.explorer.live() || !self.same_display() || area(self.display.id) != Some(self.before) || current(self.q) != Some((self.bar, true)) {
                return false;
            }
            self.hide_sent = unsafe { ShowWindowAsync(util::hwnd(self.q.tray), SW_HIDE).as_bool() };
            if !self.hide_sent {
                return false;
            }
            for _ in 0..35 {
                if current(self.q) != Some((self.bar, true)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        if !self.active(self.before) {
            return false;
        }
        self.wrote = set_area(self.ours, self.display.id);
        self.wrote && self.active(self.ours)
    }

    fn restore(&self) -> bool {
        let mut ok = !self.wrote;
        if self.wrote {
            for _ in 0..4 {
                match decide(self.same_display(), area(self.display.id), self.before, self.ours) {
                    Restore::Done => {
                        ok = true;
                        break;
                    }
                    Restore::Conflict => break,
                    Restore::Write => {
                        // Explorer can be replaced or the tray can move while the primary display stays the same.
                        if !self.explorer.live() || !current(self.q).is_some_and(|(bar, _)| bar == self.bar) {
                            break;
                        }
                        set_area(self.before, self.display.id);
                    }
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            ok |= self.same_display() && area(self.display.id) == Some(self.before);
        }
        if self.hide_sent && self.explorer.live() && current(self.q).is_some() {
            // Queue even if a delayed SW_HIDE is still in flight. Never act on a replacement Explorer.
            for attempt in 0..40 {
                if !self.explorer.live() || current(self.q).is_none() {
                    return false;
                }
                if attempt % 15 == 0 {
                    unsafe {
                        let _ = ShowWindowAsync(util::hwnd(self.q.tray), SW_SHOWNA);
                    }
                }
                std::thread::sleep(Duration::from_millis(25));
                if current(self.q).is_some_and(|(_, v)| v) {
                    return ok;
                }
            }
            return false;
        }
        ok && !self.hide_sent
    }
}

fn receive() -> Option<(Session, Receiver<()>)> {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        if !AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), DPI_AWARENESS_CONTEXT_SYSTEM_AWARE).as_bool()
            || GetFileType(GetStdHandle(STD_INPUT_HANDLE).ok()?) != FILE_TYPE_PIPE
            || GetFileType(GetStdHandle(STD_OUTPUT_HANDLE).ok()?) != FILE_TYPE_PIPE
        {
            return None;
        }
    }
    let mut line = String::new();
    io::stdin().lock().take(128).read_line(&mut line).ok()?;
    let session = Session::new(parse(&line)?)?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            // EOF, stop, malformed input and a broken pipe all end the lease.
            let _ = io::stdin().lock().take(32).read_until(b'\n', &mut Vec::new());
            let _ = tx.send(());
        })
        .ok()?;
    Some((session, rx))
}

fn reply(line: &[u8]) -> bool {
    let mut out = io::stdout().lock();
    out.write_all(line).and_then(|_| out.flush()).is_ok()
}

fn main() -> ExitCode {
    let Some((mut session, stop)) = receive() else {
        reply(b"error\n");
        return ExitCode::FAILURE;
    };
    let pending = || matches!(stop.try_recv(), Err(mpsc::TryRecvError::Empty));
    let started = pending() && session.acquire() && pending() && reply(b"ready\n");
    if started {
        while matches!(stop.recv_timeout(Duration::from_millis(400)), Err(RecvTimeoutError::Timeout)) && session.active(session.ours) {}
    }
    let restored = session.restore();
    if !started {
        reply(b"error\n");
    }
    if !restored {
        ExitCode::from(2)
    } else if !started {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: RECT = RECT { left: 0, top: 0, right: 3840, bottom: 2160 };
    const BEFORE: RECT = RECT { bottom: 2064, ..SCREEN };
    const BAR: RECT = RECT { top: 2064, ..SCREEN };

    #[test]
    fn luma_guard_rejects_ambiguous_start() {
        assert_eq!(parse("start 11 123 22 1\n"), Some(Request { pid: 11, tray: 123, explorer: 22, attached: true }));
        for line in ["start 11 123 22 2\n", "start 11 0 22 1\n", "start 11 123 11 1\n", "start 11 123 22 1 extra\n", "start 11 123 22 1"] {
            assert!(parse(line).is_none());
        }
    }

    #[test]
    fn luma_guard_releases_only_the_verified_bottom_strip() {
        let other = RECT { left: 90, top: 72, ..BEFORE };
        assert_eq!(target(SCREEN, other, BAR, 192), Some(RECT { left: 90, top: 72, ..SCREEN }));
        assert_eq!(target(SCREEN, SCREEN, BAR, 192), None);
        assert_eq!(target(SCREEN, RECT { bottom: 1930, ..BEFORE }, BAR, 192), None);
        assert_eq!(target(SCREEN, BEFORE, RECT { right: 1200, ..BAR }, 192), None);
        assert_eq!(target(SCREEN, BEFORE, RECT { bottom: 2161, ..BAR }, 192), None);
    }

    #[test]
    fn luma_guard_respects_external_changes_and_restores_once() {
        assert_eq!(decide(true, Some(SCREEN), BEFORE, SCREEN), Restore::Write);
        assert_eq!(decide(true, Some(BEFORE), BEFORE, SCREEN), Restore::Done);
        assert_eq!(decide(false, Some(SCREEN), BEFORE, SCREEN), Restore::Conflict);
        assert_eq!(decide(true, None, BEFORE, SCREEN), Restore::Conflict);
        assert_eq!(decide(true, Some(RECT { top: 60, ..SCREEN }), BEFORE, SCREEN), Restore::Conflict);
    }
}
