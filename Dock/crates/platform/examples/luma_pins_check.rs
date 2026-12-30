//! Read-only check of Windows Start layout matching. No application names or paths in the output.
use smooth_platform::{apps, util};
use std::{sync::mpsc, time::Duration};
fn main() {
    let (tx, rx) = mpsc::channel();
    util::thread("pins-check", move || {
        std::fs::create_dir_all(util::data_dir()).unwrap();
        let installed = apps::installed();
        let Some(v) = apps::start_pins() else {
            println!("Layout unavailable.");
            let _ = tx.send(false);
            return;
        };
        let mut ids = Vec::new();
        for e in &v {
            let by_id = |id: &str| installed.iter().find(|a| !a.id.is_empty() && a.id.eq_ignore_ascii_case(id));
            let by_target = || {
                let mut same = installed.iter().filter(|a| !a.shared && !e.program.is_empty() && a.target.eq_ignore_ascii_case(&e.program));
                let first = same.next()?;
                same.next().is_none().then_some(first)
            };
            if let Some(a) = by_id(&e.id).or_else(|| by_id(&e.file)).or_else(by_target) {
                ids.push(a.id.clone());
            }
        }
        let mut ok = !ids.is_empty() && ids.len() == v.len();
        println!("Windows entries={} matched={}", v.len(), ids.len());
        if let Some(path) = std::env::args_os().nth(1) {
            let cfg = smooth_core::config::Config::parse(&std::fs::read_to_string(path).expect("private configuration"));
            let pins = cfg.bar.start_pins.unwrap_or_default();
            let ordered = pins == smooth_core::start::StartPins::from_bar(&ids);
            let pins_only = cfg.search.pinned && !cfg.search.all_apps;
            println!("LumaDeck pins={} same_order={ordered} pins_only={pins_only}", pins.0.len());
            ok &= ordered && pins_only;
        }
        let _ = tx.send(ok);
    });
    if rx.recv_timeout(Duration::from_secs(35)) != Ok(true) {
        std::process::exit(1);
    }
}
