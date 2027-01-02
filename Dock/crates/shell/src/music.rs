//! On-demand Melos companion for 3D Lyric Panel, 29-Scene Focus Mode, and Melos Advanced Settings.
//! Uses 0 MB at rest: only spawned when the user opens one of those surfaces, and auto-exits 15s after closing.
use smooth_core::config::General;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Sender},
};

#[derive(Default)]
pub struct Music {
    child: Option<Child>,
    commands: Option<Sender<String>>,
}

impl Music {
    pub fn poll(&mut self) {
        if self.child.as_mut().is_some_and(|p| matches!(p.try_wait(), Ok(Some(_)))) {
            self.child = None;
            self.commands = None;
        }
    }

    pub fn owns(&self, pid: u32) -> bool {
        self.child.as_ref().is_some_and(|p| p.id() == pid)
    }

    fn send(&self, cmd: &str) -> bool {
        self.commands.as_ref().is_some_and(|tx| tx.send(cmd.to_owned()).is_ok())
    }

    /// Never auto-starts Melos at rest; only reaps exited children or stops if music is disabled.
    pub fn sync(&mut self, g: &General, _link: &crate::jobs::Link, _state_line: &str) -> bool {
        self.poll();
        if !g.music_enabled && self.child.is_some() {
            self.end();
        }
        self.child.is_some()
    }

    pub fn prefs(&mut self, _g: &General) {}

    fn ensure_ondemand(&mut self, target: &str, link: &crate::jobs::Link, anchor: Option<(i32, i32, i32, i32)>) -> bool {
        self.poll();
        if !crate::installed() {
            return false;
        }
        if self.child.is_none() {
            let Ok(path) = std::env::current_exe() else { return false };
            let component = path.with_file_name("Music").join("AFMediaBar.exe");
            if !component.is_file() {
                return false;
            }
            let data_dir = smooth_platform::util::data_dir().join("Music");
            let mut cmd = Command::new(&component);
            cmd.arg("--luma-parent")
                .arg(std::process::id().to_string())
                .arg("--luma-data-dir")
                .arg(&data_dir)
                .arg("--luma-ondemand")
                .arg(target);
            if let Some((x, y, w, h)) = anchor {
                cmd.arg("--luma-anchor").arg(format!("{x},{y},{w},{h}"));
            }
            let Ok(mut child) = cmd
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
                    if !matches!(source.by_ref().take(4096).read_line(&mut line), Ok(1..=4095)) || !line.ends_with('\n') {
                        break;
                    }
                    link.send(crate::jobs::Msg::MusicEvent(pid, line.trim_end().to_owned()));
                }
            });
            self.commands = Some(tx);
            self.child = Some(child);
            return true;
        }
        if target == "panel" {
            if let Some((x, y, w, h)) = anchor {
                return self.send(&format!("open-panel {x} {y} {w} {h}"));
            }
        }
        self.send(&format!("open-{target}"))
    }

    pub fn open_panel(&mut self, link: &crate::jobs::Link, anchor: Option<(i32, i32, i32, i32)>) -> bool {
        self.ensure_ondemand("panel", link, anchor)
    }

    pub fn open_focus(&mut self, link: &crate::jobs::Link) -> bool {
        self.ensure_ondemand("focus", link, None)
    }

    pub fn open_settings(&mut self, link: &crate::jobs::Link) -> bool {
        self.ensure_ondemand("settings", link, None)
    }

    pub fn reset_global_pos(&self) {}

    pub fn end(&mut self) {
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
    }
}
