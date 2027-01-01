//! Optional native island, lifetime bounded by this LumaDeck instance.
use smooth_core::config::{FusionLayout, General};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Sender},
};

// The compact Rust capsule can be 40 px down, even when the WPF window
// is started only for Settings. Its own line accepts at most 16 px.
fn line_gap(g: &General) -> u32 {
    (g.island_gap_px() as u32).min(16)
}

#[derive(Default)]
pub struct Classic {
    child: Option<Child>,
    commands: Option<Sender<String>>,
    pub settings_hwnd: Option<isize>,
    showing: bool,
    deferred: bool,
    next_check: Option<std::time::Instant>,
    last_mode: Option<&'static str>,
}
impl Classic {
    pub fn poll(&mut self) -> bool {
        if self.child.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(Some(_)))) {
            self.child = None;
            self.commands = None;
            self.settings_hwnd = None;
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
    fn send(&self, cmd: &str) -> bool {
        self.commands.as_ref().is_some_and(|tx| tx.send(cmd.to_owned()).is_ok())
    }
    pub fn owns(&self, pid: u32) -> bool {
        self.child.as_ref().is_some_and(|p| p.id() == pid)
    }
    pub fn import_result(&self, ok: bool) {
        self.send(if ok { "profile-ok" } else { "profile-invalid" });
    }
    pub fn update_settings(&mut self, st: &crate::state::State) {
        if self.settings_hwnd.is_some() {
            self.send(&format!("snapshot {}", crate::deck_settings::snapshot(st)));
        }
    }
    pub fn open_settings(&mut self, g: &General, link: &crate::jobs::Link) -> bool {
        self.connect(g, link, true);
        self.settings_command("settings")
    }
    pub fn activate_settings(&self) -> bool {
        self.settings_hwnd.is_some() && self.settings_command("activate-settings")
    }
    fn settings_command(&self, command: &str) -> bool {
        if let Some(child) = &self.child {
            // A settings request is made by a user action on the Dock.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
            }
        }
        self.send(command)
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
    pub fn sync(&mut self, g: &General, link: &crate::jobs::Link) -> bool {
        self.connect(g, link, false)
    }
    fn connect(&mut self, g: &General, link: &crate::jobs::Link, for_settings: bool) -> bool {
        let want = g.classic_island && matches!(g.fusion, FusionLayout::Split | FusionLayout::Top);
        self.poll();
        // The installed settings host also schedules updates when the top bar is hidden.
        // Portable and test copies never start a companion just for updates.
        let needs_updates = crate::installed()
            && std::env::var_os("LOCALAPPDATA").is_some_and(|dir| {
                let installed = std::path::PathBuf::from(dir).join("Programs").join("LumaDeck").join("LumaDeck.exe");
                std::env::current_exe().is_ok_and(|exe| exe.as_os_str().eq_ignore_ascii_case(installed.as_os_str()))
            });
        if (want || for_settings || needs_updates) && self.child.is_none() {
            let Ok(path) = std::env::current_exe() else { return false };
            let component = path.with_file_name("Island").join("LumaIsland.exe");
            if !component.is_file() {
                return false;
            }
            let Ok(mut child) = Command::new(&component)
                .arg("--parent")
                .arg(std::process::id().to_string())
                .arg(line_gap(g).to_string())
                .arg(if g.show_quota { "1" } else { "0" })
                .arg(if want { "--deck" } else { "--deck-hidden" })
                .current_dir(component.parent().unwrap())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
            else {
                return false;
            };
            let pid = child.id();
            let mut input = child.stdin.take().expect("piped stdin");
            let output = child.stdout.take().expect("piped stdout");
            // A snapshot can include the system's font list. Do not block the Dock's
            // paint or taskbar recovery loop waiting for a WPF window to read it.
            let (tx, rx) = mpsc::channel::<String>();
            std::thread::spawn(move || {
                for line in rx {
                    if writeln!(input, "{line}").is_err() {
                        break;
                    }
                }
            });
            let link = link.clone();
            std::thread::spawn(move || {
                let mut source = BufReader::new(output);
                loop {
                    let mut line = String::new();
                    if !matches!(source.by_ref().take(65536).read_line(&mut line), Ok(1..=65535)) || !line.ends_with('\n') {
                        break;
                    }
                    link.send(crate::jobs::Msg::DeckSetting(pid, line.trim_end().to_owned()));
                }
            });
            self.commands = Some(tx);
            self.child = Some(child);
            self.showing = want;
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
    /// The parent owns layout, immersion and the usage opt-in.
    pub fn preferences(&mut self, g: &General) {
        self.send(&format!("preferences {} {}", line_gap(g), u8::from(g.show_quota)));
    }
    pub fn end(&mut self) {
        self.settings_hwnd = None;
        self.send("quit");
        self.commands = None;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_settings_hidden_window_preserves_the_full_capsule_gap() {
        let mut g = General { classic_island: false, island_gap: 37.0, ..General::default() };
        assert_eq!(line_gap(&g), 16);
        assert_eq!(g.island_gap_px(), 37.0);
        g.island_gap = 9.0;
        assert_eq!(line_gap(&g), 9);
    }
}
