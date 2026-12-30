//! Read-only smoke check of the actual status sampler. Never sends audio commands.
use smooth_platform::dock_status::Sampler;
use std::time::{Duration, Instant};
fn main() {
    let sampler = Sampler::new(|| {});
    sampler.refresh();
    let deadline = Instant::now() + Duration::from_secs(7);
    let mut seen = None;
    while let Ok(s) = sampler.updates.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let ready = s.sound.is_some() && s.online.is_some();
        seen = Some(s);
        if ready {
            break;
        }
    }
    let Some(s) = seen else { std::process::exit(1) };
    println!(
        "internet={:?}, wifi={:?}, wired={:?}, bars={:?}, audio_present={}",
        s.online.map(|v| v.label()),
        s.online.map(|v| v.is_wifi()),
        s.online.map(|v| v.wired()),
        s.online.and_then(|v| v.wifi()),
        s.sound.is_some()
    );
}
