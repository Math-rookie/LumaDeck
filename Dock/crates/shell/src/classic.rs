//! Optional native island, lifetime bounded by this LumaDeck instance.
use smooth_core::config::{FusionLayout, General};
use std::{
    io::Write,
    process::{Child, Command, Stdio},
};

#[derive(Default)]
pub struct Classic {
    child: Option<Child>,
    showing: bool,
    deferred: bool,
    next_check: Option<std::time::Instant>,
    last_mode: Option<&'static str>,
}
impl Classic {
    pub fn poll(&mut self) -> bool {
        if self.child.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(Some(_)))) {
            self.child = None;
            self.showing = false;
            self.last_mode = None;
        }
        self.yield_to_existing_island();
        self.showing
    }
    // Only our own child receives hide/show commands. An independent
    // BrimDeck may already be on the desktop when Windows starts this copy.
    fn yield_to_existing_island(&mut self) {
        if !self.showing || !crate::installed() || self.next_check.is_some_and(|when| when > std::time::Instant::now()) {
            return;
        }
        use smooth_platform::{taskbar, wins};
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};
        self.next_check = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
        let brim = wins::all().into_iter().any(|h| unsafe {
            let mut r = Default::default();
            IsWindowVisible(h).as_bool() && taskbar::is_brim(&wins::class(h)) && GetWindowRect(h, &mut r).is_ok() && r.top <= 90 && r.bottom > 0 && r.right > 0 && r.right > r.left
        });
        if brim != self.deferred && self.send(if brim { "hide" } else { "show" }) {
            self.deferred = brim;
        }
    }
    fn send(&mut self, cmd: &str) -> bool {
        self.child.as_mut().and_then(|p| p.stdin.as_mut()).is_some_and(|s| writeln!(s, "{cmd}").is_ok())
    }
    pub fn immersion(&mut self, active: bool, fullscreen: bool, maximized: bool) {
        let mode = match (active, fullscreen, maximized) {
            (false, _, _) => "immersion off",
            (_, true, _) => "immersion fullscreen",
            (_, _, true) => "immersion maximized",
            _ => "immersion normal",
        };
        if self.showing && self.last_mode != Some(mode) && self.send(mode) {
            self.last_mode = Some(mode);
        }
    }
    pub fn sync(&mut self, g: &General) -> bool {
        let want = g.classic_island && matches!(g.fusion, FusionLayout::Split | FusionLayout::Top);
        self.poll();
        if want && self.child.is_none() {
            let Ok(path) = std::env::current_exe() else { return false };
            let component = path.with_file_name("Island").join("LumaIsland.exe");
            if !component.is_file() {
                return false;
            }
            self.child = Command::new(&component)
                .arg("--parent")
                .arg(std::process::id().to_string())
                .arg((g.island_gap_px() as u32).to_string())
                .arg(if g.show_quota { "1" } else { "0" })
                .current_dir(component.parent().unwrap())
                .stdin(Stdio::piped())
                .spawn()
                .ok();
            self.showing = self.child.is_some();
            self.deferred = false;
            self.next_check = None;
        }
        if want != self.showing {
            self.last_mode = None;
            self.showing = self.send(if want { "show" } else { "hide" }) && want;
            self.deferred = false;
            self.next_check = None;
        }
        self.yield_to_existing_island();
        self.showing
    }
    /// Only layout, immersion and opt-in state cross the pipe.
    pub fn preferences(&mut self, g: &General) {
        self.send(&format!("preferences {} {}", g.island_gap_px() as u32, u8::from(g.show_quota)));
    }
    pub fn end(&mut self) {
        self.send("quit");
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            for _ in 0..24 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
        }
        self.showing = false;
    }
}
