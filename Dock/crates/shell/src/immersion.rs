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

    /// Keep pumping shell messages while the guard checks and changes the work area.
    pub fn poll(&mut self, active: bool, attached: Option<TrialBar>) -> Phase {
        if self.fixture {
            return if active { Phase::Active } else { Phase::Idle };
        }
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
        let Some(mut lease) = self.lease.take() else { return };
        lease.stop();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if !matches!(lease.child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        // Never terminate a restorer. It can finish independently after UI exit.
    }

    pub fn note(&self, state: &str) {
        let _ = std::fs::write(util::data_dir().join("immersion-status.txt"), state);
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
        assert_eq!(control.poll(true, None), Phase::Active);
        assert_eq!(control.poll(false, None), Phase::Idle);
        assert!(!control.engaged());
    }
}
