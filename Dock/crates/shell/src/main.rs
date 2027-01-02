#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod ai;
mod ai_codex;
mod ai_gemini;
mod ai_usage;
mod app;
mod ask;
mod chat;
mod chat_hint;
mod classic;
mod clips;
mod deck_settings;
mod drop;
mod guard;
mod icons;
mod immersion;
mod input;
mod install;
mod jobs;
mod layout;
mod local_quota;
mod music;
mod music_overlay;
mod notice_clock;
mod overlay;
mod pick;
mod portable;
mod power_menu;
mod search;
mod start;
mod startup;
mod state;
mod surface;
mod take;
mod trial_bar;
mod ui;
mod uia;
mod update;
mod views;
mod win;

use smooth_platform::util;
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

// An extracted executable without the setup marker stays portable. Both
// editions keep their own instance lock, data directory and guard.
pub(crate) fn installed() -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSTALLED.get_or_init(|| std::env::current_exe().ok().and_then(|exe| std::fs::read_to_string(exe.with_file_name("LumaDeck.install")).ok()).is_some_and(|s| s.trim() == "LumaDeck per-user v1"))
}

fn main() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(code) = ai::command(&args) {
        std::process::exit(code);
    }
    if args.len() > 1 {
        std::process::exit(2);
    }
    match args.first().map(|a| a.to_str().unwrap_or("?")).unwrap_or("") {
        "" | "--try" => run(false),
        "--startup" if installed() => {
            // Do not open Settings when the user already launched it during sign-in.
            if startup::enabled() {
                let since = Instant::now();
                while trial_bar::TrialBar::primary().is_none() && since.elapsed() < Duration::from_secs(15) {
                    std::thread::sleep(Duration::from_millis(350));
                }
                if startup::enabled() {
                    run(true);
                }
            }
        }
        // Only an attached trial can consume this after a successful handover.
        "--begin-immersion" => {
            if win::call(win::Call::Immerse).is_none() {
                std::process::exit(1);
            }
        }
        "--quit" => {
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
            guard::wait_work_area_free(Duration::from_secs(5));
        }
        "--version" | "-h" | "--help" => {
            let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
            println!("LumaDeck {} | --try | --quit", env!("CARGO_PKG_VERSION"));
        }
        _ => std::process::exit(2),
    }
}

fn run(quiet_start: bool) {
    let since = Instant::now();
    // Also block collision with older editions that predate the desktop mutex.
    if win::there_any() {
        if quiet_start || win::call(win::Call::Show).is_some() {
            return;
        }
    }
    while !guard::alone() {
        // One that is about to end no longer answers. Then this one takes its place.
        if quiet_start || win::call(win::Call::Show).is_some() || since.elapsed() > Duration::from_secs(5) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let how = app::Run { trial: true, hands_off: false, screens: 0 };
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", smooth_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
        panicked()
    }));
    if let Err(e) = app::start(how) {
        install::failed(&e);
        std::process::exit(1);
    }
}

/// Ends what cannot go on, without going back up the stack: the code for that would be a third of the program.
fn panicked() -> ! {
    // Our own threads have names, and each does one thing. That one stops then, the rest goes on.
    if std::thread::current().name().is_some_and(|n| n != "main") {
        util::end_thread();
    }
    smooth_core::store::finish_writing();
    util::end_process(guard::PANIC)
}
