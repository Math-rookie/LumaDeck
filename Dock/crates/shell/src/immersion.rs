//! A session-only lease on the primary display's native taskbar space.
//! The guard owns the snapshot and rollback, including if the UI exits abnormally.
use crate::trial_bar::TrialBar;
use smooth_platform::{util, wins::ImmersionWindow};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub const DWELL_MS: u64 = 125;
pub const EDGE_PX: i32 = 2;
// Explorer may take several seconds to recreate its tray and work area at
// sign-in or after Modern Standby. Never contend indefinitely with another bar.
const RETRY_MS: [u64; 5] = [700, 1500, 3000, 6000, 9000];

// Inactive desktop tests have no foreground input queue. Use the real window
// on the test desktop and apply the same style and geometry checks to it.
pub fn fixture_window() -> Option<isize> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(None, w!("LumaDeck private window")).ok().map(|h| h.0 as isize) }
}

#[derive(Default)]
pub struct Control {
    pub fixture: bool,
    lease: Option<Lease>,
    pub show_after_release: bool,
    retries: usize,
    healthy_since: Option<Instant>,
    recovered_this_cycle: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Recovery {
    Clean,
    Recovered,
    Busy,
    Failed,
}

pub fn has_orphan_lease() -> bool {
    util::data_dir().join("immersion-lease.txt").is_file()
}

pub fn has_legacy_orphan_marker() -> bool {
    std::fs::read_to_string(util::data_dir().join("immersion-status.txt")).is_ok_and(|s| matches!(s.trim(), "active" | "unavailable" | "retrying"))
}

pub fn recover_orphan(allow_legacy: bool) -> Recovery {
    let Ok(exe) = std::env::current_exe().map(|p| p.with_file_name("LumaGuard.exe")) else { return Recovery::Failed };
    let Some(dir) = exe.parent() else { return Recovery::Failed };
    let Ok(mut child) = Command::new(&exe)
        .current_dir(dir)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Recovery::Failed;
    };
    let Some(stdout) = child.stdout.take() else { return Recovery::Failed };
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("work-area-recover".into()).spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    if let Some(mut input) = child.stdin.take() {
        let _ = writeln!(input, "recover {} {}", std::process::id(), u8::from(allow_legacy));
        let _ = input.flush();
    }
    let reply = rx.recv_timeout(Duration::from_millis(3500)).unwrap_or_default();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    match reply.trim() {
        "recovered" => Recovery::Recovered,
        "clean" => Recovery::Clean,
        "conflict" => Recovery::Busy,
        _ => Recovery::Failed,
    }
}

struct Lease {
    child: Child,
    ack: Receiver<bool>,
    since: Instant,
    ready: bool,
    stopping: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Idle,
    Changing,
    Active,
    Retrying(u64),
    Failed,
}

impl Lease {
    fn start(attached: Option<TrialBar>) -> Option<Self> {
        let bar = attached.or_else(TrialBar::primary)?;
        if bar.visible()? != attached.is_none() {
            return None;
        }
        let (h, pid) = bar.identity();
        let exe = std::env::current_exe().ok()?.with_file_name("LumaGuard.exe");
        let mut child = Command::new(&exe)
            .current_dir(exe.parent()?)
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let (tx, ack) = mpsc::channel();
        std::thread::Builder::new()
            .name("work-area-ready".into())
            .spawn(move || {
                let mut line = String::new();
                let _ = BufReader::new(stdout).read_line(&mut line);
                let _ = tx.send(line.trim() == "ready");
            })
            .ok()?;
        let input = child.stdin.as_mut()?;
        writeln!(input, "start {} {h} {pid} {}", std::process::id(), u8::from(attached.is_some())).ok()?;
        input.flush().ok()?;
        Some(Self { child, ack, since: Instant::now(), ready: false, stopping: false })
    }

    fn stop(&mut self) {
        self.stopping = true;
        if let Some(mut input) = self.child.stdin.take() {
            let _ = writeln!(input, "stop");
        }
    }
}

impl Control {
    pub fn new() -> Self {
        Self { fixture: std::env::var_os("LUMADECK_IMMERSION_FIXTURE").is_some_and(|v| v == "1"), ..Self::default() }
    }

    pub fn reset_retries(&mut self) {
        self.retries = 0;
        self.healthy_since = None;
        self.recovered_this_cycle = false;
    }

    pub fn recover_if_needed(&mut self, allow_legacy: bool) -> Recovery {
        if self.fixture || self.engaged() {
            return Recovery::Clean;
        }
        if has_orphan_lease() || (allow_legacy && has_legacy_orphan_marker()) {
            recover_orphan(allow_legacy)
        } else {
            Recovery::Clean
        }
    }

    fn recover(&mut self, phase: Phase, enabled: bool, now: Instant) -> Phase {
        if !enabled {
            self.reset_retries();
        } else if phase == Phase::Active {
            // A brief acquisition followed by another failure must not create
            // a never-ending cycle of hiding and restoring the taskbar.
            if now.duration_since(*self.healthy_since.get_or_insert(now)) >= Duration::from_secs(30) {
                self.retries = 0;
                self.recovered_this_cycle = false;
            }
        } else if phase == Phase::Failed {
            self.healthy_since = None;
            if self.engaged() {
                // The child rejected the lease and is still restoring. Wait
                // for it to exit before counting this as one failed attempt.
                return Phase::Retrying(160);
            }
            if let Some(&delay) = RETRY_MS.get(self.retries) {
                self.retries += 1;
                return Phase::Retrying(delay);
            }
        }
        phase
    }

    /// Keep pumping shell messages while the guard checks and changes the work area.
    pub fn poll(&mut self, active: bool, attached: Option<TrialBar>, installed: bool) -> Phase {
        if self.fixture {
            return if active { Phase::Active } else { Phase::Idle };
        }
        let phase = self.poll_once(active, attached);
        self.recover(phase, active && installed, Instant::now())
    }

    fn poll_once(&mut self, active: bool, attached: Option<TrialBar>) -> Phase {
        if let Some(lease) = &mut self.lease {
            if !active {
                lease.stop();
            }
            if let Ok(Some(code)) = lease.child.try_wait() {
                let ended_as_requested = lease.stopping && code.success();
                self.lease = None;
                if !ended_as_requested {
                    return Phase::Failed;
                }
            }
        }
        if self.lease.is_none() && active {
            if attached.is_none() && !self.recovered_this_cycle && TrialBar::primary().and_then(|b| b.visible()) == Some(false) && (has_orphan_lease() || has_legacy_orphan_marker()) {
                self.recovered_this_cycle = true;
                let _ = recover_orphan(true);
            }
            self.lease = Lease::start(attached);
            if self.lease.is_none() {
                return Phase::Failed;
            }
        }
        let Some(lease) = &mut self.lease else { return Phase::Idle };
        if lease.stopping {
            return Phase::Changing;
        }
        if !lease.ready {
            match lease.ack.try_recv() {
                Ok(true) => lease.ready = true,
                Err(mpsc::TryRecvError::Empty) if lease.since.elapsed() < Duration::from_secs(9) => return Phase::Changing,
                _ => {
                    lease.stop();
                    return Phase::Failed;
                }
            }
        }
        Phase::Active
    }

    pub fn engaged(&self) -> bool {
        self.lease.is_some()
    }

    pub fn finish(&mut self) {
        if let Some(mut lease) = self.lease.take() {
            lease.stop();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if !matches!(lease.child.try_wait(), Ok(None)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        if !self.fixture && has_orphan_lease() {
            let _ = recover_orphan(false);
        }
        // Never terminate a restorer. It can finish independently after UI exit.
    }

    pub fn note(&self, state: &str) {
        let _ = std::fs::write(util::data_dir().join("immersion-status.txt"), state);
    }
}

pub(crate) fn program(path: &str) -> Option<String> {
    let exe = path.rsplit(['/', '\\']).next()?.trim().to_lowercase();
    (exe.len() > 4 && exe.len() <= 255 && exe.ends_with(".exe") && !exe.contains(':') && !exe.contains(char::is_control) && !crate::acts::desktop_companion(&exe)).then_some(exe)
}

pub(crate) fn hide_for(kind: ImmersionWindow, rule: u8) -> bool {
    use ImmersionWindow::*;
    match kind {
        Fullscreen => true,
        Desktop => false,
        Normal => rule == 2,
        Maximized => rule != 1,
    }
}

#[test]
fn luma_app_rules_never_override_fullscreen_or_the_desktop() {
    use ImmersionWindow::*;
    assert_eq!(program(r"C:\Users\Fixture\Example.EXE").as_deref(), Some("example.exe"));
    assert!(program("LumaDeck.exe").is_none());
    assert!(hide_for(Maximized, 0) && !hide_for(Normal, 0));
    assert!(!hide_for(Maximized, 1) && hide_for(Normal, 2));
    for r in 0..3 {
        assert!(hide_for(Fullscreen, r) && !hide_for(Desktop, r));
    }
}
pub fn classify(front: Option<ImmersionWindow>, behind: impl FnOnce() -> Option<ImmersionWindow>) -> ImmersionWindow {
    front.or_else(behind).unwrap_or(ImmersionWindow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ImmersionWindow::*;

    #[test]
    fn luma_immersive_prioritizes_visible_foreground_and_desktop() {
        for front in [Normal, Desktop, Maximized, Fullscreen] {
            assert_eq!(classify(Some(front), || panic!("foreground is known")), front);
        }
        assert_eq!(classify(None, || Some(Maximized)), Maximized);
        assert_eq!(classify(None, || None), Normal);
    }

    #[test]
    fn luma_immersive_fixture_never_spawns_a_guard() {
        let mut control = Control { fixture: true, ..Default::default() };
        assert_eq!(control.poll(true, None, true), Phase::Active);
        assert_eq!(control.poll(false, None, true), Phase::Idle);
        assert!(!control.engaged());
    }

    #[test]
    fn luma_immersion_recovers_after_standby_without_an_unbounded_loop() {
        let mut c = Control::default();
        let t = Instant::now();
        assert_eq!(c.recover(Phase::Active, true, t), Phase::Active);
        for delay in RETRY_MS {
            assert_eq!(c.recover(Phase::Failed, true, t), Phase::Retrying(delay));
            assert_eq!(c.recover(Phase::Changing, true, t), Phase::Changing);
            assert_eq!(c.recover(Phase::Active, true, t), Phase::Active);
        }
        assert_eq!(c.recover(Phase::Failed, true, t), Phase::Failed);
        c.reset_retries();
        assert_eq!(c.recover(Phase::Failed, true, t), Phase::Retrying(RETRY_MS[0]));
        c.recover(Phase::Active, true, t);
        let wake = t + Duration::from_secs(60);
        c.recover(Phase::Active, true, wake);
        assert_eq!(c.recover(Phase::Failed, true, wake), Phase::Retrying(RETRY_MS[0]));
    }

    #[test]
    fn luma_immersion_never_retries_a_trial_or_a_cancelled_request() {
        let mut c = Control::default();
        let t = Instant::now();
        assert_eq!(c.recover(Phase::Failed, false, t), Phase::Failed);
        assert_eq!(c.recover(Phase::Failed, true, t), Phase::Retrying(RETRY_MS[0]));
        assert_eq!(c.recover(Phase::Idle, false, t), Phase::Idle);
        assert_eq!(c.recover(Phase::Failed, true, t), Phase::Retrying(RETRY_MS[0]));
    }

    #[test]
    fn luma_immersion_recovery_flag_resets_after_healthy_window() {
        let mut c = Control { recovered_this_cycle: true, ..Default::default() };
        let t = Instant::now();
        c.recover(Phase::Active, true, t);
        assert!(c.recovered_this_cycle);
        c.recover(Phase::Active, true, t + Duration::from_secs(31));
        assert!(!c.recovered_this_cycle);
    }
}
