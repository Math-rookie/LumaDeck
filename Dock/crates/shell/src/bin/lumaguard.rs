//! One session, one primary monitor. Only the guard owns the temporary work-area change.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use smooth_platform::{taskbar, util, wins};
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Start(Request),
    Recover { pid: u32, allow_legacy: bool },
}

fn parse_command(line: &str) -> Option<Command> {
    if !line.ends_with('\n') {
        return None;
    }
    let mut args = line.split_ascii_whitespace();
    match args.next()? {
        "start" => parse(line).map(Command::Start),
        "recover" => {
            let pid = args.next()?.parse().ok()?;
            let allow_legacy = match args.next()? {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            (args.next().is_none() && pid != 0).then_some(Command::Recover { pid, allow_legacy })
        }
        _ => None,
    }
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

fn lease_path() -> PathBuf {
    util::data_dir().join("immersion-lease.txt")
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LeaseRecord {
    tray: isize,
    explorer: u32,
    dpi: u32,
    screen: RECT,
    bar: RECT,
    before: RECT,
    ours: RECT,
    hide_sent: bool,
}

fn fmt_rect(r: RECT) -> String {
    format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
}

fn parse_rect(s: &str) -> Option<RECT> {
    let mut parts = s.split(',');
    let left = parts.next()?.parse().ok()?;
    let top = parts.next()?.parse().ok()?;
    let right = parts.next()?.parse().ok()?;
    let bottom = parts.next()?.parse().ok()?;
    (parts.next().is_none() && left < right && top < bottom).then_some(RECT { left, top, right, bottom })
}

impl LeaseRecord {
    fn format(&self) -> String {
        format!(
            "version=1\ntray={}\nexplorer={}\ndpi={}\nscreen={}\nbar={}\nbefore={}\nours={}\nhide_sent={}\n",
            self.tray,
            self.explorer,
            self.dpi,
            fmt_rect(self.screen),
            fmt_rect(self.bar),
            fmt_rect(self.before),
            fmt_rect(self.ours),
            u8::from(self.hide_sent)
        )
    }

    fn parse(text: &str) -> Option<Self> {
        let mut version = false;
        let mut tray = None;
        let mut explorer = None;
        let mut dpi = None;
        let mut screen = None;
        let mut bar = None;
        let mut before = None;
        let mut ours = None;
        let mut hide_sent = None;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { return None };
            match k.trim() {
                "version" if v.trim() == "1" => version = true,
                "tray" => tray = v.trim().parse::<isize>().ok().filter(|&x| x > 0),
                "explorer" => explorer = v.trim().parse::<u32>().ok().filter(|&x| x != 0),
                "dpi" => dpi = v.trim().parse::<u32>().ok().filter(|&d| (96..=768).contains(&d)),
                "screen" => screen = parse_rect(v.trim()),
                "bar" => bar = parse_rect(v.trim()),
                "before" => before = parse_rect(v.trim()),
                "ours" => ours = parse_rect(v.trim()),
                "hide_sent" => {
                    hide_sent = match v.trim() {
                        "0" => Some(false),
                        "1" => Some(true),
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        if !version {
            return None;
        }
        Some(Self { tray: tray?, explorer: explorer?, dpi: dpi?, screen: screen?, bar: bar?, before: before?, ours: ours?, hide_sent: hide_sent? })
    }
}

fn save_lease(record: &LeaseRecord) -> bool {
    let path = lease_path();
    let Some(parent) = path.parent() else { return false };
    let tmp = parent.join(format!("immersion-lease.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, record.format()).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return std::fs::write(&path, record.format()).is_ok();
    }
    true
}

fn load_lease() -> Option<LeaseRecord> {
    let text = std::fs::read_to_string(lease_path()).ok()?;
    LeaseRecord::parse(&text)
}

fn clear_lease() {
    let _ = std::fs::remove_file(lease_path());
}

fn explorer_path() -> Option<String> {
    let mut dir = [0u16; 512];
    let len = unsafe { GetSystemWindowsDirectoryW(Some(&mut dir)) } as usize;
    if len == 0 {
        return None;
    }
    Some(String::from_utf16(dir.get(..len)?).ok()? + "\\explorer.exe")
}

fn authenticate_parent(pid: u32) -> Option<(Handle, Handle)> {
    unsafe {
        let parent = Handle(OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok()?);
        let exe = std::env::current_exe().ok()?.with_file_name("LumaDeck.exe");
        let home = HSTRING::from(util::data_dir().as_os_str());
        let host = FindWindowW(w!("LumaDeckHost"), &home).ok()?;
        if owner(host) != pid || util::ancestry(std::process::id()).get(1) != Some(&pid) || !util::process_path(pid)?.eq_ignore_ascii_case(exe.to_str()?) || !parent.live() {
            return None;
        }
        let lock = Handle(CreateMutexW(None, false, w!("Local\\LumaDeck-WorkArea")).ok()?);
        (GetLastError() != ERROR_ALREADY_EXISTS).then_some((parent, lock))
    }
}

fn authenticate(q: Request) -> Option<(Handle, Handle, Handle)> {
    let (parent, lock) = authenticate_parent(q.pid)?;
    unsafe {
        let explorer = Handle(OpenProcess(PROCESS_SYNCHRONIZE, false, q.explorer).ok()?);
        let shell = explorer_path()?;
        if !util::process_path(q.explorer)?.eq_ignore_ascii_case(&shell) || !explorer.live() {
            return None;
        }
        Some((parent, explorer, lock))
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
    dpi: u32,
    screen: RECT,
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
        Some(Self { q, parent, explorer, _lock: lock, display, dpi, screen, bar, before, ours, hide_sent: false, wrote: false })
    }

    fn record(&self, hide_sent: bool) -> LeaseRecord {
        LeaseRecord { tray: self.q.tray, explorer: self.q.explorer, dpi: self.dpi, screen: self.screen, bar: self.bar, before: self.before, ours: self.ours, hide_sent }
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
            if !save_lease(&self.record(true)) {
                return false;
            }
            self.hide_sent = unsafe { ShowWindowAsync(util::hwnd(self.q.tray), SW_HIDE).as_bool() };
            if !self.hide_sent {
                clear_lease();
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
        if self.q.attached && !save_lease(&self.record(false)) {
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
                    if ok {
                        clear_lease();
                    }
                    return ok;
                }
            }
            return false;
        }
        let clean = ok && !self.hide_sent;
        if clean {
            clear_lease();
        }
        clean
    }
}

fn legacy_rescue_target(screen: RECT, work: RECT, bar: RECT, dpi: u32) -> Option<RECT> {
    let depth = (bar.bottom as i64 - bar.top as i64) * 96;
    let d = i64::from(dpi);
    if !(96..=768).contains(&dpi) || !(24 * d..=96 * d).contains(&depth) || work != screen || bar.left != screen.left || bar.right != screen.right || bar.bottom != screen.bottom {
        return None;
    }
    Some(RECT { bottom: bar.top, ..screen })
}

fn legacy_status_allows_rescue() -> bool {
    let Ok(text) = std::fs::read_to_string(util::data_dir().join("immersion-status.txt")) else { return false };
    matches!(text.trim(), "active" | "unavailable" | "retrying")
}

fn show_taskbar_until_visible(tray: HWND, expected_pid: u32) -> bool {
    for attempt in 0..40 {
        unsafe {
            if FindWindowW(w!("Shell_TrayWnd"), None).ok() != Some(tray) || owner(tray) != expected_pid {
                return false;
            }
            if attempt % 15 == 0 {
                let _ = ShowWindowAsync(tray, SW_SHOWNA);
            }
        }
        std::thread::sleep(Duration::from_millis(25));
        if unsafe { IsWindowVisible(tray).as_bool() } {
            return true;
        }
    }
    false
}

fn recover_orphan(allow_legacy: bool) -> &'static [u8] {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    let auto_hide = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) & ABS_AUTOHIDE as usize != 0 };
    if auto_hide {
        clear_lease();
        return b"clean\n";
    }
    let Some(display) = util::monitors().into_iter().find(|m| m.primary) else { return b"conflict\n" };
    let screen = RECT { left: display.x, top: display.y, right: display.x + display.w, bottom: display.y + display.h };
    let dpi = unsafe { GetDpiForSystem() };

    if let Some(rec) = load_lease() {
        let tray = util::hwnd(rec.tray);
        let mut live_bar = RECT::default();
        let tray_ok = unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok() == Some(tray) && owner(tray) == rec.explorer && GetWindowRect(tray, &mut live_bar).is_ok() && live_bar == rec.bar };
        if screen != rec.screen || dpi != rec.dpi || !tray_ok {
            clear_lease();
            return b"clean\n";
        }
        let mut changed = false;
        let mut area_ok = true;
        let now_area = area(display.id);
        if now_area == Some(rec.ours) {
            area_ok = false;
            for _ in 0..4 {
                match decide(true, area(display.id), rec.before, rec.ours) {
                    Restore::Done => {
                        area_ok = true;
                        break;
                    }
                    Restore::Conflict => break,
                    Restore::Write => {
                        set_area(rec.before, display.id);
                        changed = true;
                    }
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            area_ok |= area(display.id) == Some(rec.before);
        } else if now_area != Some(rec.before) {
            area_ok = false;
        }
        let mut vis_ok = true;
        if rec.hide_sent && unsafe { !IsWindowVisible(tray).as_bool() } {
            changed = true;
            vis_ok = show_taskbar_until_visible(tray, rec.explorer);
        }
        if area_ok && vis_ok {
            clear_lease();
            return if changed { b"recovered\n" } else { b"clean\n" };
        }
        return b"conflict\n";
    }

    if !allow_legacy || !legacy_status_allows_rescue() {
        return b"clean\n";
    }
    let Some(shell) = explorer_path() else { return b"clean\n" };
    let Ok(tray) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }) else { return b"clean\n" };
    let pid = owner(tray);
    if pid == 0 || !util::process_path(pid).is_some_and(|p| p.eq_ignore_ascii_case(&shell)) {
        return b"clean\n";
    }
    let visible = unsafe { IsWindowVisible(tray).as_bool() };
    if visible {
        return b"clean\n";
    }
    let mut bar = RECT::default();
    if unsafe { GetWindowRect(tray, &mut bar).is_err() } {
        return b"clean\n";
    }
    let Some(work) = area(display.id) else { return b"clean\n" };
    let Some(before) = legacy_rescue_target(screen, work, bar, dpi) else { return b"clean\n" };
    let _ = set_area(before, display.id);
    let area_ok = area(display.id) == Some(before);
    let vis_ok = show_taskbar_until_visible(tray, pid);
    if area_ok && vis_ok {
        let _ = std::fs::write(util::data_dir().join("immersion-status.txt"), "recovered");
        b"recovered\n"
    } else {
        b"conflict\n"
    }
}

enum Received {
    Start(Session, Receiver<()>),
    Recover { _parent: Handle, _lock: Handle, allow_legacy: bool },
}

fn receive() -> Option<Received> {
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
    match parse_command(&line)? {
        Command::Start(req) => {
            let session = Session::new(req)?;
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .spawn(move || {
                    // EOF, stop, malformed input and a broken pipe all end the lease.
                    let _ = io::stdin().lock().take(32).read_until(b'\n', &mut Vec::new());
                    let _ = tx.send(());
                })
                .ok()?;
            Some(Received::Start(session, rx))
        }
        Command::Recover { pid, allow_legacy } => {
            let (parent, lock) = authenticate_parent(pid)?;
            Some(Received::Recover { _parent: parent, _lock: lock, allow_legacy })
        }
    }
}

fn reply(line: &[u8]) -> bool {
    let mut out = io::stdout().lock();
    out.write_all(line).and_then(|_| out.flush()).is_ok()
}

fn main() -> ExitCode {
    let Some(received) = receive() else {
        reply(b"error\n");
        return ExitCode::FAILURE;
    };
    match received {
        Received::Recover { allow_legacy, .. } => {
            let result = recover_orphan(allow_legacy);
            reply(result);
            if result == b"conflict\n" {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Received::Start(mut session, stop) => {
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

    #[test]
    fn luma_guard_parses_recover_command() {
        assert_eq!(parse_command("recover 42 1\n"), Some(Command::Recover { pid: 42, allow_legacy: true }));
        assert_eq!(parse_command("recover 42 0\n"), Some(Command::Recover { pid: 42, allow_legacy: false }));
        for bad in ["recover 0 1\n", "recover 42 2\n", "recover 42 1 extra\n", "recover 42 1", "other 42 1\n"] {
            assert!(parse_command(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn luma_guard_lease_round_trip_and_strict_validation() {
        let rec = LeaseRecord { tray: 65874, explorer: 11916, dpi: 192, screen: SCREEN, bar: BAR, before: BEFORE, ours: SCREEN, hide_sent: true };
        let text = rec.format();
        assert_eq!(LeaseRecord::parse(&text), Some(rec));
        assert!(LeaseRecord::parse(&text.replace("version=1", "version=2")).is_none());
        assert!(LeaseRecord::parse(&text.replace("hide_sent=1", "hide_sent=yes")).is_none());
        assert!(LeaseRecord::parse(&format!("{text}extra=1\n")).is_none());
        assert!(LeaseRecord::parse(&text.replace("tray=65874\n", "")).is_none());
    }

    #[test]
    fn luma_guard_legacy_rescue_geometry_validation() {
        assert_eq!(legacy_rescue_target(SCREEN, SCREEN, BAR, 192), Some(BEFORE));
        assert_eq!(legacy_rescue_target(SCREEN, BEFORE, BAR, 192), None);
        assert_eq!(legacy_rescue_target(SCREEN, SCREEN, RECT { right: 1200, ..BAR }, 192), None);
        assert_eq!(legacy_rescue_target(SCREEN, SCREEN, RECT { top: 1500, ..BAR }, 192), None);
    }
}
