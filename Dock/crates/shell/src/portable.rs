//! Deliberately closed transfer schema. No user-controlled strings are
//! interpreted as paths, executable names, extension commands or URLs.
use crate::state::State;
use serde::{Deserialize, Serialize};
use smooth_core::config::*;
use std::collections::{BTreeMap, HashMap};

pub const LIMIT: usize = 49152;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileFile {
    format: String,
    desktop: Desktop,
    status: [bool; 4],
    accent: String,
    pins: Vec<String>,
    hidden: Vec<String>,
    tray: Vec<String>,
    rules: BTreeMap<String, u8>,
}
const FORMAT: &str = "LumaDeck.preferences/1";
const SYMBOLS: [Symbol; 4] = [Symbol::Clock, Symbol::Network, Symbol::Battery, Symbol::Sound];
macro_rules! preferences{
    ($($group:ident.$field:ident:$ty:ty),* $(,)?)=>{
        #[derive(Serialize,Deserialize,PartialEq)]
        #[serde(deny_unknown_fields)]
        struct Desktop{$($field:$ty),*}
        impl Desktop{
            fn read(c:&Config)->Self{Self{$($field:c.$group.$field),*}}
            fn write(&self,c:&mut Config){$(c.$group.$field=self.$field;)*}
        }
    }
}
preferences! {
    general.fusion:FusionLayout,general.size:f32,general.island_gap:f32,general.island_x:f32,
    general.classic_island:bool,general.launcher_at_edge:bool,general.input_status:bool,general.desktop_corner:bool,
    general.clock:Clock,general.calendar:Calendar,general.week:Week,general.recent_items:bool,
    look.theme:Theme,look.glass:Glass,look.tint:f32,look.shadows:f32,look.corners:f32,look.border:Border,
    look.animations:Animations,look.style:MotionStyle,look.speed:MotionSpeed,look.marquee:bool,look.saving:Saving,
    bar.locked:bool,bar.distance:f32,bar.icon_size:f32,bar.magnify:bool,bar.growth:f32,bar.hop:bool,
    bar.round_icons:bool,bar.marks:Marks,bar.several:Several,bar.previews:Previews,bar.titles:bool,bar.labels:bool,
    bar.badges:bool,search.start_size:StartSize,search.pinned:bool,search.all_apps:bool,search.apps_as:AppsAs,
    search.folders:bool,home.focus_minutes:i64,home.break_minutes:i64
}
// Stable lookup tokens for locally known applications. They are identifiers,
// not secrets. Neither directory names nor launch parameters participate.
fn token(name: &str) -> String {
    let value = name.bytes().fold(0xcbf29ce484222325u64, |hash, b| (hash ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{value:016x}")
}
fn accent(s: &str) -> bool {
    s.is_empty() || s == "windows" || (s.len() == 7 && s.starts_with('#') && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit))
}
fn program(st: &State, id: &str) -> Option<String> {
    let a = st.app(id)?;
    crate::immersion::program(&a.target).map(|name| token(&name))
}
impl ProfileFile {
    pub(crate) fn export(st: &State) -> Self {
        let c = &st.cfg;
        Self {
            format: FORMAT.into(),
            desktop: Desktop::read(c),
            status: SYMBOLS.map(|s| c.status.shows(s)),
            accent: if accent(&c.look.accent) { c.look.accent.clone() } else { String::new() },
            pins: st.pins().iter().filter_map(|id| program(st, id)).take(128).collect(),
            hidden: c.bar.hidden_apps.iter().filter_map(|id| program(st, id)).take(128).collect(),
            tray: c.bar.tray_pins.iter().map(|s| token(&crate::state::tray_order_key(s))).take(128).collect(),
            rules: c.general.dock_rules.iter().map(|(exe, mode)| (token(exe), *mode)).take(128).collect(),
        }
    }
    pub(crate) fn import(st: &State, text: &str) -> Option<Config> {
        if text.len() > LIMIT {
            return None;
        }
        let data = serde_json::from_str::<Self>(text).ok()?;
        if data.format != FORMAT
            || !accent(&data.accent)
            || data.rules.values().any(|v| !matches!(*v, 1 | 2))
            || [&data.pins, &data.tray, &data.hidden].iter().any(|v| v.len() > 128)
            || data.rules.len() > 128
            || data.pins.iter().chain(&data.tray).chain(&data.hidden).chain(data.rules.keys()).any(|v| v.len() != 16 || !v.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return None;
        }
        let mut next = st.cfg.clone();
        data.desktop.write(&mut next);
        next.look.accent = data.accent;
        for (symbol, value) in SYMBOLS.into_iter().zip(data.status) {
            next.status.show(symbol, value);
        }
        // Unknown or ambiguous installations never gain a pin. Keep local-only entries.
        let mut local = HashMap::<String, Option<&str>>::new();
        for a in &st.apps {
            if a.id.is_empty() || a.shared {
                continue;
            }
            if let Some(name) = crate::immersion::program(&a.target) {
                local
                    .entry(token(&name))
                    .and_modify(|id| {
                        if *id != Some(&a.id) {
                            *id = None;
                        }
                    })
                    .or_insert(Some(&a.id));
                if let Some(mode) = data.rules.get(&token(&name)) {
                    next.general.dock_rules.insert(name, *mode);
                }
            }
        }
        for w in &st.wins {
            if let Some(name) = crate::immersion::program(&w.exe) {
                if let Some(mode) = data.rules.get(&token(&name)) {
                    next.general.dock_rules.insert(name, *mode);
                }
            }
        }
        let mut pins = vec![];
        for k in &data.pins {
            if let Some(Some(id)) = local.get(k) {
                if !pins.iter().any(|p| p == id) {
                    pins.push((*id).to_string());
                }
            }
        }
        if !pins.is_empty() {
            for id in st.pins() {
                if !pins.contains(id) {
                    pins.push(id.clone());
                }
            }
            next.bar.pins = Some(pins);
        }
        for k in &data.hidden {
            if let Some(Some(id)) = local.get(k) {
                if !next.bar.hidden_apps.iter().any(|p| p == id) {
                    next.bar.hidden_apps.push((*id).to_string());
                }
            }
        }
        for key in &data.tray {
            if let Some(k) = st.tray.iter().filter(|i| i.available() && !i.pin_key.is_empty()).map(|i| crate::state::tray_order_key(&i.pin_key)).find(|k| token(k) == *key) {
                if !next.bar.tray_pins.contains(&k) {
                    next.bar.tray_pins.push(k);
                }
            }
        }
        next.for_preview();
        (Desktop::read(&next) == data.desktop).then_some(next)
    }
}
pub(crate) fn replace(root: &std::path::Path, current: &Config, next: &Config) -> std::io::Result<()> {
    use std::{fs, io::Write};
    let folder = root.join("Backups").join(format!("import-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()));
    fs::create_dir_all(folder.parent().unwrap())?;
    fs::create_dir(&folder)?;
    let path = folder.join("config.toml");
    let old = current.text()?;
    let mut backup = fs::File::create_new(&path)?;
    backup.write_all(old.as_bytes())?;
    backup.sync_all()?;
    drop(backup);
    if fs::read_to_string(&path)? != old {
        return Err(std::io::Error::other("snapshot mismatch"));
    }
    next.save(&root.join("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn luma_portable_preferences_use_only_known_fields_and_match_local_targets() {
        let mut st = crate::ui::tests::state();
        st.cfg.for_preview();
        st.cfg.general.name = "Sensitive Person".into();
        st.cfg.look.font = "Sensitive Font".into();
        st.cfg.tools.settings = r"C:\Sensitive\runner.exe".into();
        st.cfg.general.dock_rules.insert("demo.exe".into(), 1);
        st.apps.push(smooth_platform::apps::App { id: "private-id".into(), target: r"C:\Sensitive\Demo.exe".into(), ..Default::default() });
        st.cfg.bar.pins = Some(vec!["private-id".into()]);
        st.cfg.look.tint = 0.52;
        let text = serde_json::to_string(&ProfileFile::export(&st)).unwrap();
        for key in ["Sensitive", "Demo", "demo.exe", "private-id", "account", "token", "smart_immersion", "show_quota", "live_quota"] {
            assert!(!text.contains(key));
        }
        let mut other = crate::ui::tests::state();
        other.cfg.for_preview();
        other.apps.push(smooth_platform::apps::App { id: "local".into(), target: r"D:\Different\demo.exe".into(), ..Default::default() });
        other.cfg.bar.pins = Some(vec!["other".into()]);
        other.cfg.general.smart_immersion = false;
        other.cfg.look.font = "My font".into();
        let n = ProfileFile::import(&other, &text).unwrap();
        assert_eq!(n.look.tint, 0.52);
        assert_eq!(n.look.font, "My font");
        assert_eq!(n.general.dock_rules.get("demo.exe"), Some(&1));
        assert_eq!(n.bar.pins.unwrap(), ["local", "other"]);
        assert!(!n.general.smart_immersion);
        let mut bad = serde_json::from_str::<serde_json::Value>(&text).unwrap();
        bad["desktop"]["tools"] = "x".into();
        assert!(ProfileFile::import(&other, &bad.to_string()).is_none());
        assert!(ProfileFile::import(&other, &text.replace("0.52", "9.99")).is_none());
        assert!(ProfileFile::import(&other, &text.replace(FORMAT, "unrelated")).is_none());
    }
    #[test]
    fn luma_import_takes_verified_backup_before_write() {
        let path = std::env::temp_dir().join(format!("ld-profile-test-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let a = Config::default();
        let mut b = a.clone();
        b.look.tint = 0.5;
        replace(&path, &a, &b).unwrap();
        assert_eq!(std::fs::read_to_string(path.join("config.toml")).unwrap(), b.text().unwrap());
        let backup = std::fs::read_dir(path.join("Backups")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(backup.join("config.toml")).unwrap(), a.text().unwrap());
        std::fs::remove_dir_all(&path).unwrap();
    }
}
