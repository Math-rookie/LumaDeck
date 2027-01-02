//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::agents::Phase;
use smooth_core::bluetooth::DeviceKind;
use smooth_core::color::{rgb, Color, Palette};
use smooth_core::config::{Ai, Bar, Count, Desks, Detail, DiskShows, Edge, FusionLayout, GpuShows, Island, Marks, Meters, Several, Showing, Status, Symbol, TrayDrop};
use smooth_core::date::{minutes, Date};
use smooth_core::feeds::Sky;
use smooth_core::i18n::{comma, pair, plural, span, tr};
use smooth_core::stash::StashKind;
use smooth_core::usage::{seats, Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform::stats::{Disk, Gpu};
use smooth_platform::tray::Pace;

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;
/// The sprite of the mark, among those of the apps, and the picture for it among the chosen ones.
pub const START: &str = "start:";
pub const BIN: &str = "shell:RecycleBinFolder";

pub(super) fn preview_settings() -> &'static str {
    if smooth_core::i18n::language_code() == "zh-cn" {
        "LumaDeck 设置"
    } else {
        tr("Settings")
    }
}

/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out along the bar: from left to right, or `down`. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    /// How far it has got, and how thick the island is.
    x: f32,
    h: f32,
    down: bool,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    /// An island that runs down is as wide as others are high, so texts have a line each.
    fn new<'u>(ui: Option<&'u mut Ui<'a, 'p>>, sh: &'u Shared, st: &State, ctx: Ctx, i: Island) -> Flow<'u, 'a, 'p> {
        let down = st.cfg.bar.edge.upright() && (i != Island::Pill || !st.pill_lies(ctx.monitor));
        let h = match i {
            Island::Pill if down => PILL_H,
            Island::Pill => pill_height(st, ctx.monitor),
            _ => H,
        };
        Flow { ui, sh, c: st.pal, x: 0.0, h, down }
    }
    fn size(&self) -> (f32, f32) {
        if self.down {
            (self.h, self.x.ceil())
        } else {
            (self.x.ceil(), self.h)
        }
    }
    /// All from there to here, but not the outermost `side` of it.
    fn since(&self, from: f32, side: f32) -> Rect {
        if self.down {
            rect(side, from, self.h - 2.0 * side, self.x - from)
        } else {
            rect(from, side, self.x - from, self.h - 2.0 * side)
        }
    }
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = if self.down { rect(0.0, self.x, self.h, w) } else { rect(self.x, 0.0, w, self.h) };
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        if self.down {
            // Smaller, if it has to be, but with the same height.
            let fit = (self.h - 7.0) / self.wide(s, size, weight).max(self.wide(like, size, weight)).max(1.0);
            return self.add((size * 1.2).ceil(), |ui, r| ui.center(s, r, (size * fit.min(1.0) * 4.0).floor().max(32.0) / 4.0, weight, col));
        }
        let w = self.wide(s, size, weight).max(self.wide(like, size, weight)).ceil() + 1.0;
        let sh = self.sh;
        self.add(w, |ui, r| {
            // Each in the middle of the island, two sizes next to each other could be a pixel apart. What is bigger stands alone.
            let up = if size < 14.0 { sh.baseline(s, size, weight) - sh.baseline("0", 13.0, 400) } else { 0.0 };
            ui.text(s, r.offset(0.0, -up), size, weight, col)
        });
    }
    fn wide(&self, s: &str, size: f32, weight: u16) -> f32 {
        self.sh.measure(s, size, weight, None).0
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
    /// Between a sign and its number. They are closer below each other.
    fn step(&mut self, w: f32) {
        self.x += if self.down { 2.0 } else { w };
    }
}

fn uses_top_line(st: &State) -> bool {
    let g = &st.cfg.general;
    !st.classic_open && g.classic_island && matches!(g.fusion, FusionLayout::Split | FusionLayout::Top)
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    if i == Island::Pill && !st.cfg.bar.edge.upright() && uses_top_line(st) {
        return (st.cfg.general.island_line_w.clamp(36.0, 140.0) + 28.0, 14.0);
    }
    let mut f = Flow::new(None, sh, st, ctx, i);
    island(&mut f, st, ctx, i);
    f.size()
}
/// How much of an upright bar the pill keeps, whatever it says and however large it is for that.
pub fn pill_slot(_: &State, _: &Shared) -> f32 {
    PILL_H
}
/// How wide the pill is when it lies, also while it does not.
pub fn pill_width(st: &State, sh: &Shared, ctx: Ctx) -> f32 {
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h: PILL_H, down: false };
    pill(&mut f, st, ctx);
    f.x.ceil()
}
pub fn pill_height(_: &State, _: isize) -> f32 {
    PILL_H
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx) = (ui.st, ui.ctx);
    let (sh, upright) = (ui.p.shared(), st.cfg.bar.edge.upright());
    if let Some(whole) = whole(st, i, ctx.monitor) {
        let a = ui.p.area();
        let s = ui.spot(a, &whole.0, super::radius(st, &What::Island(i), (a.w, a.h)), whole.1);
        s.alt = if i == Island::Pill && uses_top_line(st) { Act::Open(What::Settings(Page::Islands)) } else { Act::Open(What::Menu(Menu::Bar)) };
        s.detail = detail(st, i, ctx.monitor);
        s.tip = match i {
            // A number alone says neither which limit it is nor whether that much is used or left.
            Island::Ai => Some(s.detail.clone()).filter(|d| !d.is_empty()),
            Island::ShowDesktop => Some(s.label.clone()),
            // What was left out, and which number it is.
            i if i.meter() && (upright || st.cfg.bar.meters != Meters::Full) => Some(format!("{} · {}", s.label, s.detail)),
            Island::ScreenTime | Island::Github if upright => Some([s.label.as_str(), &s.detail].join(" · ").trim_end_matches(" · ").into()),
            _ => None,
        };
    }
    island(&mut Flow::new(Some(ui), sh, st, ctx, i), st, ctx, i);
}

/// The meters, which need no new picture while what they say stays the same.
pub fn meters(st: &State) -> [(u32, String); 5] {
    use super::topic::*;
    [(MEMORY, Island::Memory), (CPU, Island::Cpu), (GPU, Island::Gpu), (DISKS, Island::Disk), (TRAFFIC, Island::Network)].map(|(t, i)| (t, detail(st, i, 0)))
}
/// Those with a curve. It moves on even then.
pub fn curves(st: &State) -> u32 {
    use super::topic::*;
    match st.cfg.bar.meters {
        _ if st.cfg.bar.edge.upright() => 0,
        Meters::Full if gpu(st).1 == GpuShows::Load => CPU | GPU,
        Meters::Full => CPU,
        _ => 0,
    }
}
/// The letter of all drives together.
const ALL: char = '*';
/// What the disk island is about. Several drives are as busy as the busiest.
fn disk(st: &State) -> Option<Disk> {
    let mut all = st.cfg.bar.drives(&st.stats.disks, |d| d.letter).iter().cloned();
    let one = all.next()?;
    Some(all.fold(one, |a, d| Disk { letter: ALL, free: a.free + d.free, total: a.total + d.total, busy: a.busy.max(d.busy), ..a }))
}
/// The graphics card, and what there is to tell about it. Not every one knows its temperature.
fn gpu(st: &State) -> (Option<&Gpu>, GpuShows) {
    let g = st.stats.gpus.first();
    (g, if g.is_some_and(|g| g.celsius.is_none()) && st.cfg.bar.gpu == GpuShows::Temperature { GpuShows::Load } else { st.cfg.bar.gpu })
}
/// The downloaded file the pill tells about, in the list of what was copied.
pub fn offered(st: &State) -> Option<u64> {
    let To::File(p) = &st.toast.as_ref()?.to else { return None };
    st.stash.items.iter().find(|i| matches!(&i.kind, StashKind::Files(f) if f[..] == [p.clone()])).map(|i| i.id)
}

/// What an island says, in words.
fn detail(st: &State, i: Island, _: isize) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => percent(part(s.mem_used, s.mem_total)) + comma() + &bytes(s.mem_used),
        Island::Cpu => percent(s.cpu),
        Island::Gpu => match gpu(st) {
            (None, _) => String::new(),
            (Some(g), GpuShows::Load) => percent(g.load),
            (Some(g), GpuShows::Memory) => percent(part(g.used, g.total)) + comma() + &bytes(g.used),
            (Some(g), GpuShows::Temperature) => g.celsius.map(|t| temperature(st, t)).unwrap_or_default(),
        },
        Island::Disk => disk(st).map_or(String::new(), |d| {
            let which = if d.letter == ALL { String::new() } else { format!("{}: ", d.letter) };
            which
                + &match st.cfg.bar.disk {
                    DiskShows::Free => tr("{} free").replace("{}", &bytes(d.free)),
                    DiskShows::Activity => tr("{} active").replace("{}", &percent(d.busy)),
                }
        }),
        Island::Network => format!("{} {}{}{} {}", tr("Download"), speed(&st.cfg.bar, s.down), comma(), tr("Upload"), speed(&st.cfg.bar, s.up)),
        Island::Ai => {
            let all: Vec<_> = on_bar(st)
                .flat_map(|(p, all)| {
                    let b = p.balance.as_ref().filter(|_| all.is_empty()).map(|b| pair(&p.name, tr("{} left").replace("{}", &b.text())));
                    all.into_iter().map(|w| pair(format!("{} {}", p.name, super::widgets::window_name(&w)), limit(&st.cfg.ai, w.used))).chain(b)
                })
                .collect();
            all.join(comma())
        }
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        Island::Pill => pill_detail(st),
        _ => String::new(),
    }
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island, _: isize) -> Option<(String, Act)> {
    let w = |s: &'static str| Some((tr(s).to_string(), Act::Toggle(What::Widget(i))));
    match i {
        Island::Pill => Some((DASHBOARD.into(), if uses_top_line(st) { Act::Toggle(What::IslandHub) } else { Act::Toggle(What::Home) })),
        Island::Memory => w("Memory"),
        Island::Cpu => w("Processor"),
        Island::Gpu => w("Graphics card"),
        Island::Disk => w("Disks"),
        Island::Network => w("Network"),
        Island::Ai => w("AI limits"),
        Island::Github => w("GitHub"),
        Island::ScreenTime => w("Screen time"),
        Island::Wallpaper => w("Wallpaper"),
        Island::ShowDesktop => Some((super::settings::island_name(i).into(), Act::ShowDesktop)),
        Island::Status | Island::Launcher | Island::Apps | Island::Tray | Island::Desktops => None,
    }
}

/// The AI accounts on the bar, each with the limits that stand for it. One that has none has a balance.
fn on_bar(st: &State) -> impl Iterator<Item = (&Plan, Vec<Window>)> {
    st.accounts.iter().zip(seats(&st.cfg.ai, &st.accounts)).filter(|x| x.1 == Showing::Bar).map(|(p, _)| (p, p.shown(&st.cfg.ai, utc(st))))
}
/// Limits around each other, the first one outside, in this colour until one is nearly used up.
fn limit_rings(ui: &Ui, r: Rect, all: &[Window], radius: f32, width: f32, quiet: Color) {
    for (i, w) in all.iter().enumerate() {
        let (c, v) = (&ui.c, w.used / 100.0);
        let col = if v > 0.8 { load_color(c, v) } else { quiet };
        ui.p.ring(r.cx(), r.cy(), radius - (width + 1.4) * i as f32, width, ui.st.cfg.ai.shown(v), col, load_track(c, v));
    }
}

/// 0–1, also of nothing.
pub fn part(used: u64, total: u64) -> f32 {
    used as f32 / total.max(1) as f32
}
pub fn percent(v: f32) -> String {
    smooth_core::i18n::percent((v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
pub fn words(ai: &Ai) -> &'static str {
    if ai.count == Count::Left {
        tr("{} left")
    } else {
        tr("{} used")
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    words(ai).replace("{}", &percent(ai.shown(used / 100.0)))
}
/// Bytes in a second, told in bits if that is what is wanted.
pub fn speed(bar: &Bar, v: f64) -> String {
    if !bar.bits {
        return format!("{}{}", bytes(v as u64), tr("/s"));
    }
    // Not in steps of 1024: that is how connections are sold and Windows tells their speed.
    let (v, unit) = match v * 8.0 {
        v if v >= 1e9 => (v / 1e9, tr("Gbps")),
        v if v >= 1e6 => (v / 1e6, tr("Mbps")),
        v => (v / 1e3, tr("Kbps")),
    };
    let v = if v >= 100.0 || unit == tr("Kbps") { format!("{v:.0}") } else { tenths(v) };
    format!("{v} {unit}")
}
/// One that is as wide as they usually get, so that the island does not change its size all the time.
fn wide_speed(bar: &Bar) -> String {
    speed(bar, if bar.bits { 11.1e6 } else { 93.1e6 })
}

/// Stands for the graphics card, for which the font has no sign.
const CARD: char = '\0';
fn sign(ui: &Ui, glyph: char, r: Rect, size: f32, col: Color) {
    if glyph != CARD {
        return ui.p.icon(glyph, r, size, col);
    }
    // A board with two fans, and its connector below.
    let k = size / 15.0;
    let (w, line) = (1.2 * k.max(0.8), |x, y, w, h| rect(r.cx() + x * k, r.cy() + y * k, w * k, h * k));
    ui.p.stroke(line(-7.5, -5.0, 15.0, 9.5), 1.8 * k, w, col);
    for x in [-5.7, 0.7] {
        ui.p.stroke(line(x, -2.8, 5.0, 5.0), 2.5 * k, w, col);
    }
    ui.p.fill(line(-5.0, 5.3, 6.5, 1.6), 0.5 * k, col);
}
fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        sign(ui, glyph, r, 10.0, c.dim);
    });
}
/// The last `n` loads.
pub fn curve(ui: &Ui, r: Rect, loads: &std::collections::VecDeque<f32>, n: usize, width: f32) {
    let last = loads.back().copied().unwrap_or(0.0);
    let all: Vec<f32> = std::iter::repeat_n(0.0, n.saturating_sub(loads.len())).chain(loads.iter().skip(loads.len().saturating_sub(n)).copied()).collect();
    ui.p.chart(r, &all, width, load_color(&ui.c, last), true);
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
fn in_units(st: &State, t: f32) -> (i32, &'static str) {
    let (t, unit) = if st.cfg.weather.units == smooth_core::config::Units::Fahrenheit { (t * 1.8 + 32.0, "°F") } else { (t, "°C") };
    (t.round() as i32, unit)
}
pub fn degrees(st: &State, t: f32) -> String {
    format!("{}°", in_units(st, t).0)
}
/// That of a part of the computer. Beside loads and sizes the unit is part of it.
pub fn temperature(st: &State, t: f32) -> String {
    let (t, unit) = in_units(st, t);
    format!("{t} {unit}")
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    if st.sound.muted {
        g::MUTE
    } else {
        loud(st.sound.volume)
    }
}
pub fn loud(v: f32) -> char {
    match (v * 100.0) as u32 {
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
pub fn battery_glyph(b: &smooth_platform::power::Battery) -> char {
    let i = (b.percent as usize + 5) / 10;
    if b.plugged {
        g::CHARGING[i.min(10)]
    } else if b.saver {
        g::SAVER[i.min(10)]
    } else {
        g::BATTERY[i.min(10)]
    }
}

/// What stands out about a battery. `rest` is for one that is simply there.
pub fn battery_color(b: &smooth_platform::power::Battery, c: &Palette, rest: Color) -> Color {
    if b.percent <= 10 && !b.plugged {
        c.bad
    } else if b.saver {
        c.warn
    } else if b.charging {
        c.good
    } else {
        rest
    }
}

pub fn device_glyph(k: DeviceKind) -> char {
    match k {
        DeviceKind::Other => g::BLUETOOTH,
        DeviceKind::Headphones => g::HEADPHONES,
        DeviceKind::Speaker => g::SPEAKER,
        DeviceKind::Keyboard => g::KEYBOARD,
        DeviceKind::Mouse => g::MOUSE,
        DeviceKind::Gamepad => g::GAMEPAD,
        DeviceKind::Phone => g::PHONE,
    }
}
/// The battery of a device is nobody's business until it runs out.
pub fn device_color(percent: u8, c: &Palette) -> Color {
    match percent {
        0..=10 => c.bad,
        11..=Status::LOW => c.warn,
        _ => c.dim,
    }
}

/// The symbols that open the preview settings, from left to right.
fn symbols(st: &State) -> Vec<Symbol> {
    let all = [
        (Symbol::Microphone, !st.in_use.microphone.is_empty()),
        (Symbol::Camera, !st.in_use.camera.is_empty()),
        (Symbol::Network, true),
        (Symbol::Sound, true),
        (Symbol::Battery, st.battery.is_some()),
    ];
    all.into_iter().filter(|(s, there)| *there && st.cfg.status.shows(*s)).map(|(s, _)| s).collect()
}
/// Is there always one of them to click on? What is only in use now and then does not count.
pub fn opens_quick(st: &State) -> bool {
    symbols(st).iter().any(|s| !matches!(s, Symbol::Microphone | Symbol::Camera))
}
/// What they say, in words.
pub fn status(st: &State) -> Vec<String> {
    let words = |s: &Symbol| match s {
        Symbol::Microphone => Some(tr("{} is listening").replace("{}", &st.app_name(st.in_use.microphone.first()?))),
        Symbol::Camera => Some(pair(tr("Camera in use"), st.app_name(st.in_use.camera.first()?))),
        Symbol::Network if st.net.flight => Some([tr("Airplane mode"), &st.net.name].join(" ").trim_end().to_string()),
        Symbol::Network if st.net.name.is_empty() => Some(tr("Not connected").to_string()),
        Symbol::Network => Some(st.net.name.clone()),
        Symbol::Sound if st.sound.muted => Some(tr("Muted").to_string()),
        Symbol::Sound => Some(format!("{} {}", tr("Volume"), percent(st.sound.volume))),
        Symbol::Battery => st.battery.as_ref().map(|b| smooth_core::i18n::percent(b.percent) + comma() + &super::quick::battery(b)),
        _ => None,
    };
    symbols(st).iter().filter_map(words).collect()
}

/// The pinned icons, and how many of them a screen has room for. Without the arrow one place is for the number of the others.
fn pinned_tray(st: &State, ctx: Ctx) -> (Vec<usize>, usize) {
    let (pins, slots) = (st.tray_pins(), ((st.cfg.bar.edge.turn((ctx.w, ctx.h)).0 * 0.18 / 32.0) as usize).max(2));
    let visible = if pins.len() > slots && !st.cfg.bar.tray_arrow { slots - 1 } else { pins.len().min(slots) };
    (pins, visible)
}
/// What is behind the arrow.
pub fn other_tray(st: &State, ctx: Ctx) -> Vec<usize> {
    let (pins, visible) = pinned_tray(st, ctx);
    let mut all = if st.cfg.bar.tray_arrow { st.tray_icons() } else { vec![] };
    all.retain(|i| !pins[..visible].contains(i));
    all
}

/// The edge of the screen the bar is at, for what is painted: in a language that is read from right to left the painter turns
/// both sides around, but an upright bar stays where it is.
fn edge(st: &State) -> Edge {
    match st.cfg.bar.edge {
        Edge::Left if st.rtl => Edge::Right,
        Edge::Right if st.rtl => Edge::Left,
        e => e,
    }
}
/// The middle of a slot, so long along the bar and so deep.
fn cell(slot: Rect, edge: Edge, long: f32, deep: f32) -> Rect {
    let (w, h) = edge.turn((long, deep));
    slot.center(w, h)
}

fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let ((pins, visible), arrow) = (pinned_tray(st, ctx), st.cfg.bar.tray_arrow);
    let others = !other_tray(st, ctx).is_empty();
    if pins.is_empty() && !others {
        return;
    }
    let edge = edge(st);
    f.gap(5.0);
    if others {
        f.add(28.0, |ui, r| {
            let q = cell(r, edge, 28.0, 32.0);
            // To where they open.
            let way = match edge {
                Edge::Bottom => g::UP,
                Edge::Top => g::DOWN,
                Edge::Left => g::RIGHT,
                Edge::Right => g::LEFT,
            };
            ui.p.icon(way, q, 11.0, ui.c.dim);
            ui.spot(q, preview_settings(), 11.0, Act::Toggle(What::Settings(Page::General))).alt = Act::Open(What::Menu(Menu::Bar));
        });
    }
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() && !arrow {
        f.add(36.0, |ui, r| {
            let q = cell(r, edge, 36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            ui.spot(q, preview_settings(), 11.0, Act::Toggle(What::Settings(Page::General))).alt = Act::Open(What::Menu(Menu::Bar));
        });
    }
    f.gap(5.0);
}

/// What a virtual desktop is called.
pub fn desk_name(st: &State, n: usize) -> String {
    match st.desks.all.get(n).map_or("", |d| &d.name) {
        "" => tr("Desktop {}").replace("{}", &(n + 1).to_string()),
        name => format!("{} · {name}", n + 1),
    }
}
fn desks(f: &mut Flow, st: &State) {
    let (c, edge) = (f.c, st.cfg.bar.edge);
    f.gap(8.0);
    for (n, d) in st.desks.all.iter().enumerate() {
        let on = n == st.desks.shown;
        let w = if st.cfg.bar.desktops == Desks::Numbers || on { 26.0 } else { 18.0 };
        f.add(w, |ui, r| {
            let name = desk_name(st, n);
            let s = ui.spot(cell(r, edge, w, 30.0), &name, 10.0, Act::Desktop(n));
            s.alt = Act::Open(What::Menu(Menu::Desktops));
            s.role = Role::Radio(on);
            s.tip = Some(name);
            if st.cfg.bar.desktops == Desks::Dots {
                let (w, col) = if on { (20.0, c.accent) } else { (7.0, c.faint) };
                // It keeps its identity, so it stretches when it becomes the one that is shown.
                return ui.out.sprites.push(Sprite { key: format!("desk:{}", d.id), r: cell(r, edge, w, 7.0), draw: Drawn::Dot(col), badge: None, magnify: false });
            }
            if on {
                ui.p.fill(r.center(22.0, 22.0), 11.0, c.accent);
            }
            ui.center(&(n + 1).to_string(), r, 12.0, 600, if on { c.on_accent } else { c.dim });
        });
    }
    f.gap(8.0);
}

/// One number with a ring around the sign, or all by itself. Then its colour has to say when it is too much.
fn short(f: &mut Flow, form: Meters, glyph: char, v: f32, says: &str, like: &str) {
    let c = f.c;
    if form == Meters::Number {
        let w = f.wide(says, 13.0, 600).max(f.wide(like, 13.0, 600)).ceil() + 1.0;
        return f.add(w, |ui, r| ui.center(says, r, 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text }));
    }
    gauge(f, v, glyph);
    f.step(6.0);
    f.sized(says, like, 13.0, 600, c.text);
}
/// How much of some memory is taken.
fn filled(f: &mut Flow, form: Meters, glyph: char, used: u64, total: u64) {
    let (c, v) = (f.c, part(used, total));
    if form != Meters::Full {
        return short(f, form, glyph, v, &percent(v), &percent(1.0));
    }
    gauge(f, v, glyph);
    f.gap(8.0);
    f.sized(&percent(v), &percent(1.0), 13.0, 600, c.text);
    f.gap(6.0);
    // As wide as with a digit after the point, which is not always there.
    const GB: u64 = 1 << 30;
    f.sized(&bytes(used), &bytes(total / GB * GB + GB * 4 / 5), 12.5, 400, c.dim);
}
/// How hard something works, now and lately. `None`: nobody knows.
fn busy(f: &mut Flow, form: Meters, glyph: char, load: Option<f32>, lately: &std::collections::VecDeque<f32>) {
    let (c, says) = (f.c, load.map_or("–".into(), percent));
    if form != Meters::Full {
        return short(f, form, glyph, load.unwrap_or(0.0), &says, &percent(1.0));
    }
    f.add(17.0, |ui, r| sign(ui, glyph, r, 15.0, c.dim));
    f.gap(7.0);
    f.sized(&says, &percent(1.0), 13.0, 600, c.text);
    f.gap(8.0);
    f.add(52.0, |ui, r| curve(ui, rect(r.x, 11.0, r.w, r.h - 22.0), lately, 30, 1.6));
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    match i {
        Island::Pill if f.down => return f.add(PILL_H, |ui, r| luma_mark(ui, r)),
        Island::Pill => return pill(f, st, ctx),
        Island::Launcher => return launcher(f, st, ctx),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray => return tray(f, st, ctx),
        Island::Desktops => return desks(f, st),
        Island::ShowDesktop => return f.add(H, |ui, r| ui.p.icon(g::SCREEN, r, 18.0, c.text)),
        Island::Status => return dock_status(f, st, ctx),
        _ => {}
    }
    let form = match i.meter() {
        true if f.down => Meters::Compact,
        true => st.cfg.bar.meters,
        false => Meters::Full,
    };
    // A ring is as far from the round end as from the edges.
    let (before, after) = match form {
        _ if f.down => (8.0, 9.0),
        Meters::Full => (10.0, 14.0),
        Meters::Compact if i != Island::Network => (8.0, 11.0),
        _ => (12.0, 12.0),
    };
    f.gap(before);
    match i {
        Island::Memory => filled(f, form, g::MEMORY, st.stats.mem_used, st.stats.mem_total),
        Island::Cpu => busy(f, form, g::CPU, Some(st.stats.cpu), &st.cpu),
        Island::Gpu => match gpu(st) {
            (Some(g), GpuShows::Memory) => filled(f, form, CARD, g.used, g.total),
            (Some(Gpu { celsius: Some(t), .. }), GpuShows::Temperature) => {
                if form != Meters::Number {
                    f.gap(12.0 - before);
                    f.add(17.0, |ui, r| sign(ui, CARD, r, 15.0, c.dim));
                    f.step(7.0);
                }
                f.sized(&temperature(st, *t), &temperature(st, 88.0), 13.0, 600, c.text);
            }
            (g, _) => busy(f, form, CARD, g.map(|g| g.load), st.gpu.of(g.map_or(0, |g| g.id))),
        },
        Island::Disk => {
            let d = disk(st).unwrap_or_default();
            let v = if d.total > 0 { 1.0 - part(d.free, d.total) } else { 0.0 };
            match st.cfg.bar.disk {
                DiskShows::Free if form != Meters::Full => short(f, form, g::DISK, v, &bytes(d.free), ""),
                DiskShows::Activity if form != Meters::Full => short(f, form, g::DISK, d.busy, &percent(d.busy), &percent(1.0)),
                DiskShows::Free => {
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), &percent(1.0), 13.0, 600, c.text);
                }
            }
        }
        // The unit has a line of its own.
        Island::Network if f.down => {
            for (way, v) in [('↑', st.stats.up), ('↓', st.stats.down)] {
                let says = speed(&st.cfg.bar, v);
                let (n, unit) = says.rsplit_once(' ').unwrap_or((&says, ""));
                let w = f.wide(n, 12.0, 600).ceil() + 1.0;
                f.gap(if way == '↓' { 4.0 } else { 1.0 });
                f.add(14.0, |ui, r| {
                    let mut l = r.center(w + 9.0, r.h);
                    ui.text(&way.to_string(), l.cut_left(9.0), 11.0, 600, c.accent);
                    ui.text(n, l, 12.0, 600, c.text);
                });
                f.text(unit, 10.0, 400, c.dim);
            }
        }
        // One above the other, and the one that comes in at the bottom.
        Island::Network if form != Meters::Full => {
            let lines = [('↑', st.stats.up, -14.5), ('↓', st.stats.down, 0.5)].map(|(way, v, y)| (way.to_string(), speed(&st.cfg.bar, v), y));
            let w = lines.iter().map(|l| f.wide(&l.1, 11.5, 400)).fold(f.wide(&wide_speed(&st.cfg.bar), 11.5, 400), f32::max).ceil() + 1.0;
            f.add(13.0 + w, |ui, r| {
                for (way, v, y) in &lines {
                    let l = rect(r.x, r.cy() + y, r.w, 14.0);
                    ui.text(way, l, 11.5, 600, c.accent);
                    ui.text(v, rect(l.x + 13.0, l.y, w, l.h), 11.5, 400, c.text);
                }
            });
        }
        Island::Network => {
            for (glyph, v) in [('↓', st.stats.down), ('↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.sized(&speed(&st.cfg.bar, v), &wide_speed(&st.cfg.bar), 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let cfg = &st.cfg.ai;
            // Small things, quiet until a limit is nearly used up. The rest is a click away.
            let quiet = matches!(cfg.detail, Detail::Rings | Detail::Apart);
            let marks = matches!(cfg.detail, Detail::Apart | Detail::Marks);
            // The rings, their lines, and the mark in them.
            let (size, width, mark) = match (marks, cfg.both) {
                (true, true) => (29.0, 2.2, 11.0),
                (true, false) => (26.0, 2.3, 13.0),
                (false, both) if quiet || both => (23.5, 2.3, 0.0),
                _ => (20.0, 3.0, 0.0),
            };
            let mut all: Vec<_> = on_bar(st).filter(|(p, w)| !w.is_empty() || p.balance.is_some()).map(|(p, w)| (Some(p), w)).collect();
            if cfg.detail == Detail::Rings && !cfg.both {
                let first: Vec<_> = all.iter().filter_map(|x| x.1.first().cloned()).take(3).collect();
                all.retain(|x| x.1.is_empty());
                if !first.is_empty() {
                    all.insert(0, (None, first));
                }
            }
            if all.is_empty() {
                if f.down {
                    f.add(24.0, |ui, r| ui.p.icon(g::BOLT, r, 15.0, c.dim));
                } else {
                    f.icon(g::BOLT, 14.0, c.dim);
                    f.gap(7.0);
                    f.text(tr("AI limits"), 12.5, 400, c.dim);
                }
            }
            let edge = (f.h - size) / 2.0;
            for (i, (p, windows)) in all.iter().enumerate() {
                let ringed = !windows.is_empty();
                match i {
                    0 if quiet && ringed => f.x = edge,
                    0 => f.gap(if f.down { 3.0 } else { 0.0 }),
                    _ => f.gap(if quiet && ringed { 8.0 } else { 12.0 }),
                }
                let mark = if ringed { mark } else { 16.0 };
                if ringed || marks {
                    f.add(if ringed { size } else { mark }, |ui, r| {
                        limit_rings(ui, r, windows, (size - width) / 2.0, width, if quiet { c.dim } else { c.accent });
                        if let Some(p) = p.filter(|_| marks) {
                            super::marks::draw(ui.p, &p.maker, r.center(mark, mark), c.text);
                        }
                    });
                }
                let Some(p) = p.filter(|_| !(quiet && ringed)) else { continue };
                f.step(if ringed || marks { 7.0 } else { 0.0 });
                if cfg.detail == Detail::Names && !f.down {
                    f.text(&p.name, 12.5, 400, c.dim);
                    f.gap(5.0);
                }
                for (i, w) in windows.iter().enumerate() {
                    f.step(if i > 0 { 6.0 } else { 0.0 });
                    // A limit changes every few minutes, not all the time like a load, so no room is kept for more digits.
                    f.sized(&percent(cfg.shown(w.used / 100.0)), "", 13.0, 600, if i > 0 { c.dim } else { c.text });
                }
                if let Some(b) = p.balance.as_ref().filter(|_| !ringed) {
                    f.text(&b.text(), 13.0, 600, if b.amount > 0.0 { c.text } else { c.bad });
                }
            }
            if quiet && all.last().is_some_and(|x| !x.1.is_empty()) {
                f.x += edge;
                return;
            }
        }
        // The week is a line below the number.
        Island::Github if f.down => {
            let (today, week) = week(st, day);
            f.gap(3.0);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(2.0);
            f.text(&today.to_string(), 13.0, 600, c.text);
            f.gap(4.0);
            f.add(10.0, |ui, r| {
                for (i, level) in week.into_iter().enumerate() {
                    ui.p.fill(rect(r.cx() - 16.5 + 5.0 * i as f32, r.y, 3.0, r.h), 1.5, level_color(&c, level));
                }
            });
            f.gap(4.0);
        }
        Island::Github => {
            let (today, week) = week(st, day);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            f.text(&today.to_string(), 13.0, 600, c.text);
            f.gap(5.0);
            f.text(tr("today"), 12.5, 400, c.dim);
            f.gap(9.0);
            for (i, level) in week.into_iter().enumerate() {
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i < 6 { 3.0 } else { 0.0 });
            }
        }
        // Only the app used most, and the hours above the minutes.
        Island::ScreenTime if f.down => {
            for (id, _) in st.screen.top(day, 1) {
                f.add(24.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(2.0);
            }
            for part in span(st.screen.total(day)).split(' ') {
                f.text(part, 12.5, 600, c.text);
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Wallpaper => {
            f.x = 5.0;
            let down = f.down;
            f.add(if down { 30.0 } else { 74.0 }, |ui, r| {
                let r = if down { r.inset(5.0, 0.0) } else { r.inset(0.0, 5.0) };
                match st.desktops.get(&ctx.monitor) {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(after);
}

/// What was done on GitHub today, and how much on each of the last seven days.
fn week(st: &State, day: Date) -> (u32, [u8; 7]) {
    let on = |d: Date| st.github.iter().find(|x| x.0 == d);
    (on(day).map_or(0, |d| d.2), std::array::from_fn(|i| on(day.add(i as i64 - 6)).map_or(0, |d| d.1)))
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    smooth_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

/// Where the icon of an app goes.
fn place(r: Rect, icon: f32, edge: Edge) -> Rect {
    let (x, y) = edge.inward(1.0);
    rect(r.cx() - icon / 2.0 + x, r.cy() - icon / 2.0 + y, icon, icon)
}
/// The place of a mark that begins there along the bar. Icons grow away from the edge of the screen, so it is on the side
/// of the edge.
fn mark(r: Rect, edge: Edge, from: f32, len: f32) -> Rect {
    match edge {
        Edge::Bottom => rect(from, r.bottom() - 6.0, len, 3.4),
        Edge::Top => rect(from, r.y + 2.6, len, 3.4),
        Edge::Left => rect(r.x + 2.6, from, 3.4, len),
        Edge::Right => rect(r.right() - 6.0, from, 3.4, len),
    }
}

/// What the icon of a task is about: its app, or one window when each has its own.
pub struct AppButton {
    pub name: String,
    pub act: Act,
    pub menu: Act,
    key: String,
}
pub fn button(st: &State, t: &smooth_core::tasks::Task) -> AppButton {
    let id = t.id.clone();
    match st.one(t) {
        Some(w) => AppButton { name: w.title.clone(), act: Act::One(id.clone(), w.hwnd), key: st.icon_of(&id, w.hwnd), menu: Act::Open(What::Menu(Menu::One(id, w.hwnd))) },
        None => AppButton { name: st.app_name(&id), act: Act::App(id.clone()), key: id.clone(), menu: Act::Open(What::Menu(Menu::App(id))) },
    }
}

/// How wide the title next to an icon is, and all of them together. They share what the icons leave of a good part of the
/// screen, and go when that is too little to read.
pub fn titles(st: &State, ctx: Ctx) -> (f32, f32) {
    if !st.cfg.bar.titles || st.cfg.bar.several != Several::Apart || st.cfg.bar.edge.upright() {
        return (0.0, 0.0);
    }
    let all = st.tasks_on(ctx.monitor);
    let n = all.iter().filter(|t| !t.windows.is_empty()).count() as f32;
    let each = ((ctx.w * 0.42 - dock_base(st, ctx) - all.len() as f32 * SLOT) / n.max(1.0)).min(130.0).floor();
    if each < 44.0 {
        (0.0, 0.0)
    } else {
        (each, each * n)
    }
}

const DOCK_PAD: f32 = 5.0;

/// Only the end padding belongs to the centered row of app icons.
pub fn dock_base(_: &State, _: Ctx) -> f32 {
    2.0 * DOCK_PAD
}

const TRAY_WIDTH: f32 = 40.0;
const STATUS_GAP: f32 = 8.0;
const STATUS_CELL: f32 = 28.0;
const IME_CELL: f32 = 26.0;
const QUICK_CELL: f32 = 26.0;
const BATTERY_INSIDE_CELL: f32 = 38.0;
const BATTERY_OUTSIDE_CELL: f32 = 58.0;
const CLOCK_24_WIDTH: f32 = 58.0;
const CLOCK_12_WIDTH: f32 = 72.0;

const COMPACT_HOME: f32 = 22.0;
/// Leave room for even the smallest attached group. The limit does not
/// depend on launcher position or task count, so the status bar stays put.
fn side_limit(st: &State, ctx: Ctx) -> f32 {
    let home = if st.cfg.general.fusion == FusionLayout::Merged { COMPACT_HOME + DIVIDER } else { 0.0 };
    let min_group = home + H + crate::layout::GAP + dock_base(st, ctx) + SLOT;
    ((ctx.w - min_group) * 0.5 - crate::layout::SIDE_INSET).floor()
}

fn dashboard_room(st: &State, ctx: Ctx) -> f32 {
    if st.cfg.general.fusion == FusionLayout::Merged {
        // Keep the overview the same size on either side of a snap. Reserve
        // the widest status readout (including a twelve-hour clock).
        let max_status = TRAY_WIDTH
            + STATUS_GAP
            + STATUS_CELL * st.pinned_indices().len() as f32
            + IME_CELL
            + QUICK_CELL * 2.0
            + BATTERY_OUTSIDE_CELL
            + CLOCK_12_WIDTH;
        let status = side_limit(st, ctx).min(max_status);
        let room = ctx.w - 2.0 * crate::layout::SIDE_INSET - dock_base(st, ctx) - SLOT;
        let launcher = (room - 2.0 * status - crate::layout::GAP).min(room * 0.5);
        launcher.floor() - H - DIVIDER
    } else {
        f32::INFINITY
    }
}

fn dashboard_clock_width(st: &State) -> f32 {
    if st.h24() && st.timer.is_none() {
        54.0
    } else {
        84.0
    }
}

fn status_spot(ui: &mut Ui, r: Rect, label: &str, act: Act, detail: String, tip: String) {
    let s = ui.spot(r.inset(1.0, 3.0), label, 11.0, act);
    s.alt = Act::Open(What::Menu(Menu::Bar));
    s.detail = detail;
    s.tip = Some(tip);
}

pub(super) fn dock_network_status(st: &State, c: &Palette) -> (char, Color, String) {
    let Some(n) = st.dock_online else {
        return (g::GLOBE, c.dim, "网络状态不可用".to_owned());
    };
    let (glyph, ink) = if !n.connected() {
        (g::OFFLINE, c.warn)
    } else if n.is_wifi() {
        (n.wifi().map_or(g::GLOBE, |v| g::WIFI[v.min(4) as usize]), c.text)
    } else if n.wired() {
        (g::ETHERNET, c.text)
    } else {
        (g::GLOBE, c.text)
    };
    (glyph, ink, n.label())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StatusPinKind {
    Normal,
    Preview,
    Leaving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StatusPin {
    pub index: usize,
    pub kind: StatusPinKind,
}

pub(crate) fn status_pin_limit(st: &State, ctx: Ctx) -> usize {
    // Keep the full quick group, clock and IME available first. Overflow remains in the popup.
    let shows = |s| st.cfg.status.shows(s);
    let mut left = side_limit(st, ctx) - TRAY_WIDTH - STATUS_GAP;
    if shows(Symbol::Clock) {
        left -= if st.h24() { CLOCK_24_WIDTH } else { CLOCK_12_WIDTH };
    }
    let battery_cell = if st.cfg.status.battery_percent == smooth_core::config::Percentage::Inside {
        BATTERY_INSIDE_CELL
    } else {
        QUICK_CELL
    };
    for width in [
        shows(Symbol::Sound).then_some(QUICK_CELL),
        shows(Symbol::Network).then_some(QUICK_CELL),
        (shows(Symbol::Battery) && st.battery.is_some()).then_some(battery_cell),
        (st.cfg.general.input_status && st.keyboard.layout().is_some()).then_some(IME_CELL),
    ]
    .into_iter()
    .flatten()
    {
        left -= width;
    }
    (left / STATUS_CELL).floor().max(0.) as usize
}

pub(crate) fn status_pins(st: &State, ctx: Ctx) -> Vec<usize> {
    if st.cfg.bar.tray_pins.is_empty() {
        return vec![];
    }
    let mut pins = st.pinned_indices();
    pins.truncate(status_pin_limit(st, ctx));
    pins
}

pub(crate) fn preview_status_pins(st: &State, ctx: Ctx) -> Vec<StatusPin> {
    let limit = status_pin_limit(st, ctx);
    let committed = status_pins(st, ctx);
    let Some(drag) = &st.tray_drag else {
        return committed.into_iter().map(|index| StatusPin { index, kind: StatusPinKind::Normal }).collect();
    };
    let drag_key = crate::state::tray_order_key(&drag.key);
    let drag_idx = st
        .tray
        .iter()
        .position(|t| t.available() && t.pin_key == drag.key)
        .or_else(|| st.tray.iter().position(|t| t.available() && crate::state::tray_order_key(&t.pin_key) == drag_key));
    match &drag.to {
        TrayDrop::Pin(before) => {
            let mut out: Vec<StatusPin> = committed
                .into_iter()
                .filter(|&i| crate::state::tray_order_key(&st.tray[i].pin_key) != drag_key)
                .map(|index| StatusPin { index, kind: StatusPinKind::Normal })
                .collect();
            if let Some(di) = drag_idx.filter(|_| out.len() < limit) {
                let pos = before
                    .as_deref()
                    .and_then(|b| {
                        let bk = crate::state::tray_order_key(b);
                        out.iter().position(|p| crate::state::tray_order_key(&st.tray[p.index].pin_key) == bk)
                    })
                    .unwrap_or(out.len());
                out.insert(pos, StatusPin { index: di, kind: StatusPinKind::Preview });
            }
            out
        }
        TrayDrop::Out | TrayDrop::Keep | TrayDrop::Among(_) => committed
            .into_iter()
            .map(|index| {
                let leaving = drag.pinned && crate::state::tray_order_key(&st.tray[index].pin_key) == drag_key;
                StatusPin { index, kind: if leaving { StatusPinKind::Leaving } else { StatusPinKind::Normal } }
            })
            .collect(),
    }
}

pub(crate) fn status_over_chevron(sr: Rect, x: f32, rtl: bool) -> bool {
    let chevron_end = (TRAY_WIDTH - STATUS_CELL) * 0.5 + STATUS_CELL;
    if rtl {
        x >= sr.right() - chevron_end
    } else {
        x < sr.x + chevron_end
    }
}

pub(crate) fn status_drop_slot(sr: Rect, x: f32, n_slots: usize, expanding: bool, rtl: bool) -> usize {
    if n_slots <= 1 {
        return 0;
    }
    let chevron_end = (TRAY_WIDTH - STATUS_CELL) * 0.5 + STATUS_CELL;
    let offset = if rtl {
        let pins_right = sr.right() - chevron_end + if expanding { STATUS_CELL } else { 0.0 };
        pins_right - x
    } else {
        let pins_start = sr.x + chevron_end - if expanding { STATUS_CELL } else { 0.0 };
        x - pins_start
    };
    (offset / STATUS_CELL).floor().clamp(0.0, (n_slots - 1) as f32) as usize
}

fn draw_battery_inside(ui: &mut Ui, r: Rect, b: &smooth_platform::power::Battery, c: &Palette) {
    let body_w = 27.0;
    let body_h = 15.0;
    let nub_w = 2.0;
    let nub_gap = 1.5;
    let total_w = body_w + nub_gap + nub_w;
    let bx = r.cx() - total_w * 0.5;
    let by = r.cy() - body_h * 0.5;
    let body = rect(bx, by, body_w, body_h);
    let nub = rect(bx + body_w + nub_gap, r.cy() - 2.75, nub_w, 5.5);
    let tint = if b.percent <= 15 && !b.plugged {
        c.bad
    } else if b.saver {
        c.warn
    } else if b.charging || b.plugged {
        c.good
    } else {
        c.text
    };
    let highlight = b.charging || b.plugged || b.percent <= 15 || b.saver;
    let border = tint.alpha(if highlight { 0.85 } else { 0.58 });
    let inner = body.inset(2.0, 2.0);
    let fill_w = (inner.w * (b.percent as f32 / 100.0).clamp(0.0, 1.0)).max(if b.percent > 0 { 2.0 } else { 0.0 });
    if fill_w > 0.0 {
        ui.p.clip(rect(inner.x, inner.y, fill_w, inner.h));
        ui.p.fill(inner, 2.2, tint.alpha(if c.dark { 0.38 } else { 0.28 }));
        ui.p.unclip();
    }
    ui.p.stroke(body, 4.0, 1.2, border);
    ui.p.fill(nub, 1.0, border);
    let size = if b.percent >= 100 { 8.5 } else { 10.0 };
    ui.center(&b.percent.to_string(), body.offset(0.0, -0.3), size, 700, c.text);
}

fn dock_status(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let merged = st.cfg.general.fusion == FusionLayout::Merged && dashboard_room(st, ctx) >= dashboard_clock_width(st) + 15.0;
    let mut room = side_limit(st, ctx) - TRAY_WIDTH - STATUS_GAP;
    let mut reserve = |symbol, width| {
        if st.cfg.status.shows(symbol) && room >= width {
            room -= width;
            true
        } else {
            false
        }
    };
    let bp = st.cfg.status.battery_percent;
    let want_inside = bp == smooth_core::config::Percentage::Inside;
    let sound = reserve(Symbol::Sound, QUICK_CELL);
    let clock_width = if merged || st.h24() { CLOCK_24_WIDTH } else { CLOCK_12_WIDTH };
    let clock = reserve(Symbol::Clock, clock_width);
    let network = reserve(Symbol::Network, QUICK_CELL);
    let battery_cell_min = if want_inside { BATTERY_INSIDE_CELL } else { QUICK_CELL };
    let battery = st.battery.as_ref().filter(|_| reserve(Symbol::Battery, battery_cell_min));
    let keyboard = st.keyboard.layout().filter(|_| st.cfg.general.input_status && room >= IME_CELL);
    if keyboard.is_some() {
        room -= IME_CELL;
    }
    let pins = preview_status_pins(st, ctx);
    room -= pins.len() as f32 * STATUS_CELL;
    let want_outside = matches!(bp, smooth_core::config::Percentage::Always)
        || (bp == smooth_core::config::Percentage::Low && battery.is_some_and(|b| b.percent <= Status::LOW));
    let show_inside = battery.is_some() && want_inside;
    let show_percent = battery.is_some() && want_outside && room >= BATTERY_OUTSIDE_CELL - QUICK_CELL;

    let margin = (TRAY_WIDTH - STATUS_CELL) * 0.5;
    f.gap(margin);
    f.add(STATUS_CELL, |ui, r| {
        let btn = r.inset(4.0, 3.0);
        if let Some(d) = st.tray_drag.as_ref().filter(|d| d.pinned) {
            let frame = r.inset(4.0, 4.0);
            if d.to == TrayDrop::Out {
                ui.chosen(frame, 8.5, 0.36);
                ui.p.stroke(frame.inset(0.5, 0.5), 8.0, 1.5, c.accent);
            } else {
                ui.chosen(frame, 8.5, 0.22);
            }
        }
        ui.p.icon(g::UP, r, 12.0, c.text);
        if st.tray_attention {
            super::quick::tray_dot(ui, r.cx() + 6.5, r.cy() - 8.0);
        }
        let detail = if st.tray_attention { "有应用需要注意" } else { "查看后台应用" };
        let s = ui.spot(btn, "系统托盘", 9.0, Act::Toggle(What::Widget(Island::Tray)));
        s.alt = Act::Open(What::Menu(Menu::Bar));
        s.detail = detail.into();
        s.tip = Some(format!("系统托盘 · {detail}"));
    });
    for pin in pins {
        f.add(STATUS_CELL, |ui, r| super::quick::status_icon(ui, pin.index, r, pin.kind));
    }
    if let Some(layout) = keyboard {
        f.add(IME_CELL, |ui, r| {
            let sign = st.keyboard.sign.unwrap_or(match layout.language.as_str() {
                "en" => "英",
                "zh" => "ZH",
                _ => &layout.short,
            });
            ui.center(sign, r, 13., 600, c.text);
            let hint = if st.keyboard.refused { "未能切换，请右键选择输入法" } else { "点击切换，右键选择输入法" };
            let spot = ui.spot(r.inset(1., 3.), "输入法", 11., Act::SwitchInput);
            spot.alt = Act::Open(What::Menu(Menu::Keyboard));
            spot.detail = format!("{} · {sign}", layout.name);
            spot.tip = Some(format!("{}\n{hint}", spot.detail));
        });
    }
    if network || sound || battery.is_some() || clock {
        f.add(STATUS_GAP, |ui, r| ui.p.fill(r.center(1.0, 19.0), 0.5, c.track));
    }
    // One hit target and hover frame, sized to the indicators that actually fit.
    let start = f.x;
    let mut details = Vec::new();
    if network {
        f.add(QUICK_CELL, |ui, r| {
            let (glyph, ink, label) = dock_network_status(st, &c);
            ui.p.icon(glyph, r, 16.0, ink);
            details.push(label);
        });
    }
    if sound {
        f.add(QUICK_CELL, |ui, r| {
            let (glyph, ink, label) = match st.dock_sound {
                Some((level, true)) => (g::MUTE, c.dim, format!("已静音 · 音量 {level}%")),
                Some((level, false)) => (loud(level as f32 / 100.0), c.text, format!("音量 {level}%")),
                None => (g::VOLUME[0], c.dim, "音频不可用".to_owned()),
            };
            // Low/medium speaker glyphs are left-weighted in their em-box; nudge 1px right for optical balance.
            let icon_r = if matches!(st.dock_sound, Some((1..=66, false))) { r.offset(1.0, 0.0) } else { r };
            ui.p.icon(glyph, icon_r, 16.0, ink);
            ui.out.speaker = Some(r.inset(1.0, 3.0));
            details.push(label);
        });
    }
    if let Some(b) = battery {
        let cell_w = if show_percent { BATTERY_OUTSIDE_CELL } else if show_inside { BATTERY_INSIDE_CELL } else { QUICK_CELL };
        f.add(cell_w, |ui, r| {
            let ink = battery_color(b, &c, c.text);
            let level = format!("{}%", b.percent);
            if show_inside {
                draw_battery_inside(ui, r, b, &c);
            } else {
                let mut row = r;
                let icon = if show_percent { row.cut_left(24.0) } else { r };
                ui.p.icon(battery_glyph(b), icon, 18.0, ink);
                if show_percent {
                    ui.center(&level, row, 12.0, 600, ink);
                }
            }
            details.push(format!("电量 {level} · {}", super::quick::battery(b)));
        });
    }
    let group = f.since(start, 0.0);
    if let Some(ui) = f.ui.as_deref_mut().filter(|_| !details.is_empty()) {
        let detail = details.join("  ·  ");
        let tip = format!("快捷设置  |  {detail}");
        status_spot(ui, group, "快捷设置", Act::Toggle(What::Widget(Island::Status)), detail, tip);
    }
    if clock {
        f.add(clock_width, |ui, r| {
            let d = st.today();
            let day = ["一", "二", "三", "四", "五", "六", "日"][d.weekday()];
            let date = format!("{}/{} 周{day}", d.m, d.d);
            let time = st.clock(minutes(st.now));
            if merged {
                ui.center(&date, r, 12.5, 500, c.text);
            } else {
                ui.center(&time, rect(r.x, r.cy() - 17.0, r.w, 18.0), 14.0, 600, c.text);
                ui.center(&date, rect(r.x, r.cy(), r.w, 16.0), 11.0, 500, c.dim);
            }
            let detail = format!("{} · {time}", st.long_date(d));
            let tip = format!("{detail}\n点击打开月历");
            status_spot(ui, r, "月历", Act::Toggle(What::Calendar), detail, tip);
        });
    }
    f.gap(margin);
}

const DIVIDER: f32 = 1.0;
pub fn merged_extra(st: &State, sh: &Shared, ctx: Ctx) -> f32 {
    if st.cfg.general.fusion == FusionLayout::Merged {
        pill_width(st, sh, ctx) + DIVIDER
    } else {
        0.0
    }
}

fn launcher(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    if st.cfg.general.fusion == FusionLayout::Merged {
        let start = f.x;
        pill(f, st, ctx);
        let hit = f.since(start, 2.0);
        if let Some(ui) = &mut f.ui {
            let s = ui.spot(hit, DASHBOARD, 16.0, Act::Toggle(What::Home));
            s.alt = Act::Open(What::Menu(Menu::Bar));
            s.detail = pill_detail(st);
        }
        f.add(DIVIDER, |ui, r| ui.p.fill(r.center(1.0, 20.0), 0.5, c.track));
    }
    // The launcher is a single circle. Its attachment point only affects layout.
    f.add(H, |ui, r| {
        let pane = 7.6;
        let gap = 1.8;
        let total = pane * 2.0 + gap;
        let ox = r.cx() - total * 0.5;
        let oy = r.cy() - total * 0.5;
        let (tl, br) = if c.edge.is_some() {
            (c.text, c.text)
        } else if c.dark {
            (rgb(0x60cdff), rgb(0x0078d4))
        } else {
            (rgb(0x2899f5), rgb(0x005fb8))
        };
        for y in 0..2 {
            for x in 0..2 {
                let square = rect(ox + x as f32 * (pane + gap), oy + y as f32 * (pane + gap), pane, pane);
                ui.p.fill(square, 1.1, tl.mix(br, (x + y) as f32 * 0.5));
            }
        }
        let s = ui.spot(r, "应用启动台", H * 0.5, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Bar));
        s.tip = Some("点击搜索应用，长按拖动启动台".into());
    });
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let (c, edge) = (f.c, edge(st));
    let icon = st.cfg.bar.icon_size;
    let title = titles(st, ctx).0;
    let tasks = st.tasks_on(ctx.monitor);
    f.gap(DOCK_PAD);
    let n = tasks.len().min(ctx.apps);
    for (i, t) in tasks[..n].iter().enumerate() {
        let title = if t.windows.is_empty() { 0.0 } else { title };
        f.add(SLOT + title, |ui, all| {
            let r = rect(all.x, all.y, all.w - title, all.h);
            let AppButton { name, act, menu, key } = button(st, t);
            let on = t.windows.contains(&st.active);
            let recent = |t: &smooth_core::tasks::Task| t.windows.is_empty() && !t.pinned;
            if i > 0 && recent(t) && !recent(&tasks[i - 1]) {
                let line = if edge.upright() { rect(all.cx() - 9.0, all.y - 0.5, 18.0, 1.0) } else { rect(all.x - 0.5, all.cy() - 9.0, 1.0, 18.0) };
                ui.p.fill(line, 0.5, c.track);
            }
            if title > 0.0 {
                ui.text(&name, rect(r.right() - 2.0, r.y, title - 6.0, r.h), 12.5, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
            }
            let alert = st.alert(t);
            let open = if t.windows.is_empty() || key != t.id { String::new() } else { comma().to_string() + &plural(t.windows.len() as u64, "window", "windows") };
            let s = ui.spot(cell(all, edge, SLOT + title - 4.0, 34.0), &format!("{name}{open}"), 11.0, act);
            s.alt = menu;
            let progress = st.progress(t);
            let far = progress.map(|p| smooth_core::i18n::percent(p.percent));
            s.tip = st.cfg.bar.labels.then(|| far.as_ref().map_or(name.clone(), |p| format!("{name} · {p}")));
            s.drag = Some(key.clone());
            s.pic = s.drag.clone();
            let badge = st.badge(t);
            s.detail = match (far, &badge) {
                (Some(p), _) => p,
                (_, Some(Badge::Number(n))) => n.clone(),
                _ if alert => tr("Wants your attention").into(),
                _ => String::new(),
            };
            let icon = place(r, icon, edge);
            let draw = match st.app_icon(&t.id) {
                Some(b) => Drawn::Icon(b, 1.0),
                None => Drawn::Letter(name),
            };
            ui.out.sprites.push(Sprite { key: key.clone(), r: icon, draw, badge, magnify: true });
            if alert {
                ui.p.fill(cell(r, edge, 36.0, 34.0), 11.0, c.warn.alpha(0.22));
            }
            if let Some(p) = progress {
                // The dot grows along a line below it, or next to it from the bottom up. It comes first, since each goes
                // beneath the ones before.
                let col = match p.pace {
                    Pace::Going => c.accent,
                    Pace::Paused => c.warn,
                    Pace::Failed => c.bad,
                };
                let mut line = |key: String, w, col| {
                    let from = if edge.upright() { icon.bottom() - w } else { icon.x };
                    ui.out.sprites.push(Sprite { key, r: mark(r, edge, from, w), draw: Drawn::Dot(col), badge: None, magnify: false })
                };
                line(format!("dot:{key}"), (icon.w * p.percent as f32 / 100.0).max(4.0), col);
                line(format!("line:{key}"), icon.w, c.faint.alpha(c.faint.a * 0.6));
            } else if !t.windows.is_empty() && (alert || st.cfg.bar.marks != Marks::None) {
                let lines = st.cfg.bar.marks == Marks::Lines;
                let w = match t.windows.len() {
                    _ if lines => icon.w * if on || alert { 1.0 } else { 0.6 },
                    _ if on || alert => 16.0,
                    1 => 4.0,
                    _ => 9.0,
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{key}"), r: mark(r, edge, edge.turn(r.center_point()).0 - w / 2.0, w), draw: Drawn::Dot(col), badge: None, magnify: false });
            }
        });
    }
    if n < tasks.len() {
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            let s = ui.spot(cell(r, edge, 36.0, 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
            s.alt = Act::Open(What::Menu(Menu::Bar));
        });
    }
    f.gap(DOCK_PAD);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(_: &State) -> String {
    "LumaDeck".into()
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover.as_ref().and_then(|c| c.2).filter(|_| st.cfg.look.album_colour && st.pal.edge.is_none()).unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    let w = (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round();
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

pub fn singing(_: &State) -> bool {
    false
}

const DASHBOARD: &str = "LumaDeck · 桌面概览";

pub(super) fn luma_colors(c: &Palette) -> [Color; 3] {
    if c.edge.is_some() {
        [c.text; 3]
    } else if c.dark {
        [rgb(0x67e6c7), rgb(0xb7a5ff), rgb(0x82caff)]
    } else {
        [rgb(0x087664), rgb(0x6348ac), rgb(0x1768a5)]
    }
}

/// Three offset beams also identify the dashboard in the settings header.
pub(super) fn luma_mark(ui: &Ui, r: Rect) {
    let [mint, _, sky] = luma_colors(&ui.c);
    for (x, y, h, tint) in [(-8.5, -4.0, 11.0, mint), (-2.5, -9.0, 18.0, mint.mix(sky, 0.4)), (3.5, -7.0, 11.0, sky)] {
        ui.p.fill(rect(r.cx() + x, r.cy() + y, 5.0, h), 2.5, tint);
    }
}

fn pill_detail(st: &State) -> String {
    let mut words = vec![st.clock(minutes(st.now))];
    if let Some(t) = &st.timer {
        words.push(format!("计时 {}", t.shown().0));
    }
    if st.cfg.general.show_load {
        words.push(format!("CPU {}", percent(st.stats.cpu)));
        if st.stats.mem_total > 0 {
            words.push(format!("内存 {}", percent(part(st.stats.mem_used, st.stats.mem_total))));
        }
    }
    let quotas = st.local_quota;
    if st.cfg.general.show_quota && !quotas.codex_off {
        words.push(match quotas.codex {
            Some((hours, week)) => format!("Codex 剩余 5 小时 {hours}% · 7 天 {week}%"),
            None => "Codex 暂无本地数据".to_string(),
        });
    }
    if st.cfg.general.show_quota && !quotas.antigravity_off {
        words.push(match quotas.antigravity {
            Some(q) => format!("Antigravity 上次剩余 {}", format!("{} {}%", q.label(), q.remaining).trim()),
            None => "Antigravity 暂无本地数据".to_string(),
        });
    }
    words.join(" · ")
}

fn reading(f: &mut Flow, name: &str, fraction: Option<f32>, col: Color) {
    let c = f.c;
    f.add(74.0, |ui, r| {
        let v = fraction.unwrap_or_default().clamp(0.0, 1.0);
        let number = if fraction.is_some() { percent(v) } else { "—".into() };
        ui.p.ring(r.x + 11.0, r.cy(), 9.0, 2.5, v, col, col.alpha(0.19));
        let text = rect(r.x + 27.0, r.cy() - 15.0, r.w - 27.0, 13.0);
        ui.text(name, text, 10.0, 600, col);
        ui.text(&number, rect(text.x, text.y + 13.0, text.w, 17.0), 14.0, 600, c.text);
    });
}

/// The slot widths depend only on enabled controls, clock format and timer visibility.
/// A numerical change or temporarily missing data must not move the dock.
fn pill(f: &mut Flow, st: &State, ctx: Ctx) {
    if uses_top_line(st) {
        let line_w = st.cfg.general.island_line_w.clamp(36.0, 140.0);
        let line_h = st.cfg.general.island_line_h.clamp(2.0, 8.0);
        let total_w = line_w + 28.0;
        let c = f.c;
        f.h = 14.0;
        f.add(total_w, |ui, r| {
            let line = r.center(line_w, line_h);
            let fill = if c.dark { rgb(0x141417).alpha(0.92) } else { rgb(0x182235).alpha(0.72) };
            let rim = if c.dark { Color::WHITE.alpha(0.24) } else { Color::WHITE.alpha(0.35) };
            ui.p.fill(line, line_h * 0.5, fill);
            ui.p.stroke(line.inset(0.5, 0.5), (line_h * 0.5 - 0.5).max(0.0), 1.0, rim);
        });
        return;
    }
    let c = f.c;
    let [mint, violet, sky] = luma_colors(&c);
    let available = dashboard_room(st, ctx);
    let clock_width = dashboard_clock_width(st);
    if available < clock_width + 15.0 {
        // A narrow merged launcher still opens Home from its identifiable mark.
        return f.add(available.clamp(COMPACT_HOME, 36.0), |ui, r| luma_mark(ui, r));
    }
    if available >= 46.0 + clock_width {
        f.gap(15.0);
        f.add(18.0, |ui, r| luma_mark(ui, r));
        f.gap(4.0);
    } else {
        f.gap(6.0);
    }
    f.add(clock_width, |ui, r| {
        let time = st.clock(minutes(st.now));
        if let Some(timer) = &st.timer {
            let tint = if timer.paused.is_some() { c.warn } else { mint };
            ui.center(&time, rect(r.x, r.cy() - 16.0, r.w, 14.0), 11.0, 600, c.dim);
            ui.center(&timer.shown().0, rect(r.x, r.cy() - 2.0, r.w, 18.0), 15.5, 600, tint);
        } else {
            ui.center(&time, r, 16.5, 600, c.text);
        }
    });
    let meter_room = available - f.x - 15.0 - 9.0;
    let load = st.cfg.general.show_load && meter_room >= 148.0;
    let quotas = st.local_quota;
    let quota_room = meter_room - if load { 148.0 } else { 0.0 };
    let quota = st.cfg.general.show_quota && !(quotas.codex_off && quotas.antigravity_off) && quota_room >= 74.0;
    if load || quota {
        f.add(15.0, |ui, r| ui.p.fill(rect(r.x + 4.0, r.cy() - 10.0, 1.0, 20.0), 0.5, c.track));
    }
    if load {
        reading(f, "CPU", Some(st.stats.cpu), mint);
        let memory = (st.stats.mem_total > 0).then(|| part(st.stats.mem_used, st.stats.mem_total));
        reading(f, "RAM", memory, violet);
    }
    if quota {
        let codex = quotas.codex.map(|(v, _)| v as f32 / 100.0);
        let gravity = quotas.antigravity.map(|q| q.remaining as f32 / 100.0);
        if quota_room < 148.0 && !quotas.codex_off && !quotas.antigravity_off {
            f.add(74.0, |ui, r| {
                for (y, name, left, tint) in [(r.cy() - 16.0, "Codex", codex, mint), (r.cy(), "AG 上次", gravity, sky)] {
                    let line = rect(r.x, y, r.w, 16.0);
                    ui.text(name, line, 10.0, 600, tint);
                    ui.right(&left.map_or_else(|| "—".into(), percent), line, 11.5, 600, c.text);
                }
            });
        } else {
            if !quotas.codex_off {
                reading(f, "Codex", codex, mint);
            }
            if !quotas.antigravity_off {
                reading(f, "AG 上次", gravity, sky);
            }
        }
    }
    f.gap(9.0);
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&tr("Code from {}").replace("{}", &k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = ui.fixed(rect(x, row.y, w, row.h), row);
        ui.plate(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        let ch = ch.to_string();
        ui.p.typed(&ch, r.center(ui.p.shared().typed(&ch, 28.0, 600, false), r.h), 28.0, 600, if k.copied { c.good } else { c.text }, false);
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

#[cfg(test)]
mod tests {
    fn plain() -> smooth_platform::util::SystemLook {
        smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None }
    }
    #[test]
    fn show_desktop_is_a_button_without_a_panel() {
        use super::*;
        let st = State::new(Default::default(), plain());
        assert!(matches!(whole(&st, Island::ShowDesktop, 0), Some((_, Act::ShowDesktop))));
    }

    #[test]
    fn luma_pill_keeps_its_width_between_samples() {
        use super::*;
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let mut st = State::new(Default::default(), plain());
        st.cfg.general.classic_island = false;
        st.cfg.general.show_load = true;
        st.cfg.general.show_quota = true;
        let width = |st: &State| size(st, &gfx, crate::ui::tests::screen(1080.0), Island::Pill).0;
        let wide = width(&st);
        assert!(pill_detail(&st).contains("暂无本地数据"));
        st.stats.cpu = 1.0;
        st.stats.mem_used = 9;
        st.stats.mem_total = 10;
        assert!(pill_detail(&st).contains("Antigravity 暂无本地数据"));
        st.local_quota.codex = Some((92, 53));
        st.local_quota.antigravity = Some(crate::local_quota::SavedQuota { remaining: 76, window: "5 小时", gemini: true });
        assert!(pill_detail(&st).contains("92%") && pill_detail(&st).contains("53%"));
        assert!(pill_detail(&st).contains("Antigravity 上次剩余 Gemini 5 小时 76%"));
        assert_eq!(wide, width(&st));
        st.cfg.general.show_quota = false;
        assert_eq!(wide - width(&st), 148.0);
        assert!(!pill_detail(&st).contains("Codex") && !pill_detail(&st).contains("Antigravity"));
        st.cfg.general.show_load = false;
        assert!(width(&st) < 140.0);
        assert!(!pill_detail(&st).contains("CPU"));
        st.timer = Some(Timer::new(60, false));
        assert!(pill_detail(&st).contains("计时"));
    }

    #[test]
    fn luma_merged_launcher_has_dashboard_and_search_without_app_slots() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.general.fusion = FusionLayout::Merged;
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let ctx = screen(1080.0);
        let easel = Easel::new();
        for at_edge in [false, true] {
            st.cfg.general.launcher_at_edge = at_edge;
            let dim = size(&st, &gfx, ctx, Island::Launcher);
            assert_eq!(dim, (40.0 + merged_extra(&st, &gfx, ctx), H));
            let out = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Launcher));
            assert_eq!(out.spots.len(), 2);
            let first = out.spots.first().unwrap();
            assert!(matches!(first.act, Act::Toggle(What::Home)));
            let button = &out.spots[1];
            assert!(matches!(button.act, Act::Toggle(What::Start)));
            assert_eq!((button.r.w, button.r.h), (40.0, 40.0));
            assert!(first.r.right() <= button.r.x);
            assert!(out.spots.iter().all(|s| matches!(s.alt, Act::Open(What::Menu(Menu::Bar)))));
            assert_eq!(size(&st, &gfx, ctx, Island::Apps), (10.0, H));
        }
        st.cfg.general.fusion = FusionLayout::Split;
        st.cfg.general.classic_island = false;
        assert_eq!(merged_extra(&st, &gfx, ctx), 0.0);
        let out = easel.draw(&st, ctx, size(&st, &gfx, ctx, Island::Pill), |ui| draw(ui, Island::Pill));
        assert_eq!(out.spots.len(), 1);
        assert!(matches!(out.spots[0].act, Act::Toggle(What::Home)));
        st.cfg.general.classic_island = true;
        let strip_out = easel.draw(&st, ctx, size(&st, &gfx, ctx, Island::Pill), |ui| draw(ui, Island::Pill));
        assert_eq!(strip_out.spots.len(), 1);
        assert!(matches!(strip_out.spots[0].act, Act::Toggle(What::IslandHub)));
    }

    #[test]
    fn luma_standalone_launcher_has_one_round_search_entry_and_menu() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let ctx = screen(1080.0);
        let easel = Easel::new();
        for layout in [FusionLayout::Split, FusionLayout::Dock] {
            st.cfg.general.fusion = layout;
            let dim = size(&st, &gfx, ctx, Island::Launcher);
            assert_eq!(dim, (40.0, 40.0));
            let out = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Launcher));
            assert_eq!(out.spots.len(), 1);
            let s = &out.spots[0];
            assert_eq!((s.r.w, s.r.h), dim);
            assert_eq!(s.glow, Some(20.0));
            assert_eq!(crate::views::radius(&st, &What::Island(Island::Launcher), dim), 20.0);
            assert!(matches!(s.act, Act::Toggle(What::Start)));
            assert!(matches!(s.alt, Act::Open(What::Menu(Menu::Bar))));
            assert!(s.tip.as_deref().is_some_and(|tip| tip.contains("搜索") && tip.contains("长按")));
        }
    }

    #[test]
    fn luma_center_apps_have_only_symmetric_task_slots_and_preserve_menus() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        st.tasks = (0..3).map(|i| smooth_core::tasks::Task { id: i.to_string(), pinned: true, ..Default::default() }).collect();
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let ctx = Ctx { apps: 3, ..screen(900.0) };
        let easel = Easel::new();
        for layout in [FusionLayout::Split, FusionLayout::Dock, FusionLayout::Merged] {
            st.cfg.general.fusion = layout;
            for at_edge in [false, true] {
                st.cfg.general.launcher_at_edge = at_edge;
                let dim = size(&st, &gfx, ctx, Island::Apps);
                assert_eq!(dim, (136.0, H));
                let out = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Apps));
                assert_eq!(out.spots.len(), 3);
                assert_eq!(out.spots[1].r.cx(), dim.0 * 0.5);
                assert_eq!(out.spots[0].r.x, dim.0 - out.spots[2].r.right());
                for s in &out.spots {
                    assert!(matches!((&s.act, &s.alt), (Act::App(a), Act::Open(What::Menu(Menu::App(b)))) if a == b));
                    assert!(s.drag.is_some());
                }
                assert_eq!(out.sprites.iter().filter(|s| s.magnify).count(), 3);
            }
        }
    }
    #[test]
    fn the_island_of_the_desktops_stays_as_wide_whichever_is_shown() {
        use super::*;
        use smooth_platform::desks;
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let mut st = State::new(Default::default(), plain());
        st.desks.all = ["", "Work", ""].iter().enumerate().map(|(n, name)| desks::Desk { id: n.to_string(), name: name.to_string() }).collect();
        for look in [Desks::Dots, Desks::Numbers] {
            st.cfg.bar.desktops = look;
            let w = [0, 1, 2].map(|n| {
                st.desks.shown = n;
                size(&st, &sh, Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 }, Island::Desktops).0
            });
            assert!(w[0] == w[1] && w[1] == w[2], "{w:?}");
        }
        assert_eq!((desk_name(&st, 0), desk_name(&st, 1)), ("Desktop 1".into(), "2 · Work".into()));
    }

    #[test]
    fn temperatures_follow_the_chosen_units() {
        use super::*;
        let mut st = State::new(Default::default(), plain());
        assert_eq!((degrees(&st, 20.4), temperature(&st, 51.6)), ("20°".into(), "52 °C".into()));
        st.cfg.weather.units = smooth_core::config::Units::Fahrenheit;
        assert_eq!((degrees(&st, 20.0), temperature(&st, 52.0)), ("68°".into(), "126 °F".into()));
    }
    #[test]
    fn a_limit_says_whether_it_is_used_or_left() {
        use super::*;
        let says = |count| limit(&Ai { count, ..Default::default() }, 62.0);
        assert_eq!((says(Count::Used), says(Count::Left)), ("62% used".into(), "38% left".into()));
    }

    #[test]
    fn a_meter_is_painted_again_only_when_it_says_something_else() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        (st.stats.mem_total, st.stats.mem_used) = (32 << 30, 8 << 30);
        let was = meters(&st);
        st.stats.mem_used += 1000;
        assert_eq!(meters(&st), was);
        st.stats.mem_used += 1 << 30;
        let now = meters(&st);
        assert_ne!(now[0], was[0]);
        assert_eq!(now[1..], was[1..]);
    }

    #[test]
    fn the_disk_island_is_about_the_drive_that_was_chosen() {
        use super::*;
        let mut st = State::new(Default::default(), plain());
        let one = |letter, free: u64, busy| Disk { letter, free: free << 30, total: 500 << 30, busy, ..Default::default() };
        st.stats.disks = vec![one('A', 4, 0.5), one('D', 60, 0.25)];
        let mut says = |drive: &str| {
            st.cfg.bar.drive = drive.into();
            DiskShows::ALL.iter().map(|shows| (st.cfg.bar.disk = *shows, detail(&st, Island::Disk, 0)).1).collect::<Vec<_>>()
        };
        assert_eq!(says(""), ["A: 4 GB free", "A: 50% active"]);
        assert_eq!(says("D"), ["D: 60 GB free", "D: 25% active"]);
        assert_eq!(says("all"), ["64 GB free", "50% active"]);
    }

    #[test]
    fn a_connection_in_bits_is_what_it_was_sold_as() {
        use smooth_core::config::Bar;
        let says = |bits| {
            let bar = Bar { bits, ..Default::default() };
            [0.0, 9e4, 1.4e6, 125e6 / 8.0, 312.5e6].map(|v| super::speed(&bar, v))
        };
        assert_eq!(says(false), ["0 KB/s", "88 KB/s", "1.3 MB/s", "14.9 MB/s", "298 MB/s"]);
        assert_eq!(says(true), ["0 Kbps", "720 Kbps", "11.2 Mbps", "125 Mbps", "2.5 Gbps"]);
        assert_eq!([false, true].map(|bits| super::wide_speed(&Bar { bits, ..Default::default() })), ["88.8 MB/s", "88.8 Mbps"]);
    }

    #[test]
    fn luma_tray_is_distinct_from_overflow_and_settings() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        st.tasks = (0..8).map(|i| smooth_core::tasks::Task { id: i.to_string(), ..Default::default() }).collect();
        let ctx = Ctx { apps: 2, ..screen(800.0) };
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let easel = Easel::new();
        for attention in [false, true] {
            st.tray_attention = attention;
            let dim = size(&st, &sh, ctx, Island::Apps);
            assert_eq!(dim.0, dock_base(&st, ctx) + 3.0 * SLOT);
            let out = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Apps));
            assert_eq!(out.spots.len(), 3);
            let more = out.spots.last().unwrap();
            assert!(matches!(more.act, Act::Toggle(What::Widget(Island::Apps))));
            assert!(matches!(more.alt, Act::Open(What::Menu(Menu::Bar))));
            assert!(out.spots.iter().all(|s| !matches!(s.act, Act::Toggle(What::Widget(Island::Tray)) | Act::Open(What::Settings(_)))));
            assert!(out.spots.windows(2).all(|a| a[0].r.right() <= a[1].r.x));
            assert!(more.r.right() <= dim.0);

            let status = easel.draw(&st, ctx, size(&st, &sh, ctx, Island::Status), |ui| draw(ui, Island::Status));
            let arrow = status.spots.first().unwrap();
            assert!(matches!(arrow.act, Act::Toggle(What::Widget(Island::Tray))));
            assert_eq!(arrow.detail.contains("注意"), attention);
        }
    }

    #[test]
    fn luma_ime_toggle_is_separate_from_tray_and_quick_group() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        let ctx = screen(900.);
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let easel = Easel::new();
        let base = size(&st, &gfx, ctx, Island::Status);
        st.keyboard.id = 0x804;
        st.keyboard.layouts.push(smooth_core::keyboard::Layout { id: 0x804, name: "中文输入法".into(), language: "zh".into(), ..Default::default() });
        for label in ["英", "中"] {
            st.keyboard.sign = Some(label);
            let dim = size(&st, &gfx, ctx, Island::Status);
            assert_eq!(dim.0, base.0 + IME_CELL);
            let o = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Status));
            assert_eq!(o.spots.len(), 4);
            assert!(matches!(o.spots[1].act, Act::SwitchInput));
            assert!(matches!(o.spots[1].alt, Act::Open(What::Menu(Menu::Keyboard))));
            assert!(o.spots[1].detail.ends_with(label));
            assert!(o.spots[1].r.right() <= o.spots[2].r.x);
            assert!(matches!(o.spots[2].act, Act::Toggle(What::Widget(Island::Status))));
        }
        st.cfg.general.input_status = false;
        assert_eq!(size(&st, &gfx, ctx, Island::Status), base);
    }

    #[test]
    fn luma_pinned_tray_icons_sit_between_chevron_and_ime() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.bar.tray_pins = vec![HONOR_PC_MANAGER_PIN.into()];
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "running:pcmanagertray".into();
        icon.tip = "荣耀电脑管家".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray = vec![icon];
        st.keyboard.id = 0x804;
        st.keyboard.layouts.push(smooth_core::keyboard::Layout { id: 0x804, name: "中文输入法".into(), language: "zh".into(), ..Default::default() });
        st.keyboard.sign = Some("中");
        let ctx = screen(1080.);
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let o = Easel::new().draw(&st, ctx, size(&st, &gfx, ctx, Island::Status), |ui| draw(ui, Island::Status));
        assert_eq!(o.spots.len(), 5);
        assert!(matches!(o.spots[0].act, Act::Toggle(What::Widget(Island::Tray))));
        assert_eq!(o.spots[1].label, "荣耀电脑管家");
        assert!(matches!(o.spots[2].act, Act::SwitchInput));
        assert!(matches!(o.spots[3].act, Act::Toggle(What::Widget(Island::Status))));
        assert!(o.spots[0].r.right() <= o.spots[1].r.x);
        assert!(o.spots[1].r.right() <= o.spots[2].r.x);
    }
    #[test]
    fn luma_status_slots_follow_power_calendar_and_display_preferences() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        st.battery = Some(smooth_platform::power::Battery { percent: 100, charging: true, plugged: true, saver: false, minutes: None });
        st.dock_sound = Some((55, false));
        st.dock_online = Some(smooth_platform::dock_status::Network::wired_online());
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let easel = Easel::new();
        for layout in [FusionLayout::Split, FusionLayout::Dock, FusionLayout::Merged] {
            st.cfg.general.fusion = layout;
            for w in [900.0, 1280.0] {
                let ctx = Ctx { w, ..screen(800.0) };
                let dim = size(&st, &gfx, ctx, Island::Apps);
                assert_eq!(dim.0, dock_base(&st, ctx));
                let dim = size(&st, &gfx, ctx, Island::Status);
                assert_eq!(dim, (216.0, H));
                let o = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Status));
                assert_eq!(o.spots.len(), 3);
                assert!(o.spots.windows(2).all(|x| x[0].r.right() <= x[1].r.x));
                assert!(o.spots.iter().all(|s| matches!(s.alt, Act::Open(What::Menu(Menu::Bar))) && s.tip.is_some()));
                assert!(matches!(o.spots[0].act, Act::Toggle(What::Widget(Island::Tray))));
                assert_eq!(o.spots[0].r.w, 20.0);
                assert_eq!(o.spots[0].r.cx(), 20.0);
                let group = &o.spots[1];
                assert!(matches!(group.act, Act::Toggle(What::Widget(Island::Status))));
                assert!(group.detail.contains("有线网络") && group.detail.contains("55%") && group.detail.contains("100%"));
                assert_eq!(group.glow, Some(11.0));
                // One unbroken highlight including both joins and the percentage, excluding tray and calendar.
                for x in [55.0, 68.0, 81.0, 94.0, 118.0, 145.0] {
                    assert!(group.r.contains(x, 20.0));
                    assert_eq!(o.speaker.unwrap().contains(x, 20.0), x == 81.0);
                }
                assert!(matches!(o.spots[2].act, Act::Toggle(What::Calendar)));
                assert!(o.spots[2].r.right() <= dim.0);
            }
        }
        st.cfg.general.fusion = FusionLayout::Dock;
        st.battery = None;
        st.dock_online = None;
        st.dock_sound = None;
        let ctx = screen(880.0);
        let dim = size(&st, &gfx, ctx, Island::Status);
        let o = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Status));
        assert_eq!(o.spots.len(), 3);
        assert!(o.spots[1].detail.contains("网络状态不可用") && o.spots[1].detail.contains("音频不可用"));
        assert!(matches!(o.spots[1].act, Act::Toggle(What::Widget(Island::Status))));
        assert_eq!(o.spots[1].r.w, 50.0);
        for symbol in [Symbol::Sound, Symbol::Clock, Symbol::Network] {
            st.cfg.status.show(symbol, false);
        }
        st.cfg.for_preview();
        assert_eq!(size(&st, &gfx, ctx, Island::Status), (TRAY_WIDTH, H));
    }

    #[test]
    fn luma_quick_group_fits_visible_icons_and_moves_only_the_speaker_wheel_zone() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.general.fusion = FusionLayout::Split;
        crate::app::setup_quick_fixture(&mut st);
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let easel = Easel::new();
        let indicators = [Symbol::Network, Symbol::Sound, Symbol::Battery];
        for mask in 0u8..8 {
            for (bit, &symbol) in indicators.iter().enumerate() {
                st.cfg.status.show(symbol, mask & (1 << bit) != 0);
            }
            let ctx = Ctx { w: 900.0, ..screen(800.0) };
            let o = easel.draw(&st, ctx, size(&st, &gfx, ctx, Island::Status), |ui| draw(ui, Island::Status));
            assert_eq!(o.spots.len(), if mask == 0 { 2 } else { 3 });
            assert_eq!(o.speaker.is_some(), mask & 2 != 0);
            if mask == 0 {
                continue;
            }
            let group = &o.spots[1];
            assert!(matches!(group.act, Act::Toggle(What::Widget(Island::Status))));
            let net_w = if mask & 1 != 0 { QUICK_CELL } else { 0.0 };
            let sound_w = if mask & 2 != 0 { QUICK_CELL } else { 0.0 };
            let bat_w = if mask & 4 != 0 { BATTERY_OUTSIDE_CELL } else { 0.0 };
            assert_eq!(group.r.w, net_w + sound_w + bat_w - 2.0);
            let mut cursor = 42.0;
            if mask & 1 != 0 {
                let x = cursor + QUICK_CELL * 0.5;
                assert!(group.r.contains(x, 20.0));
                assert!(!o.speaker.is_some_and(|r| r.contains(x, 20.0)));
                cursor += QUICK_CELL;
            }
            if mask & 2 != 0 {
                let x = cursor + QUICK_CELL * 0.5;
                assert!(group.r.contains(x, 20.0));
                assert!(o.speaker.is_some_and(|r| r.contains(x, 20.0)));
                cursor += QUICK_CELL;
            }
            if mask & 4 != 0 {
                let x = cursor + BATTERY_OUTSIDE_CELL * 0.5;
                assert!(group.r.contains(x, 20.0));
                assert!(!o.speaker.is_some_and(|r| r.contains(x, 20.0)));
            }
        }
        // At this width the battery remains but its percentage is hidden.
        let ctx = Ctx { w: 540.0, ..screen(800.0) };
        let dim = size(&st, &gfx, ctx, Island::Status);
        assert_eq!(dim, (184.0, H));
        let o = easel.draw(&st, ctx, dim, |ui| draw(ui, Island::Status));
        assert!(o.spots[1].r.contains(107.0, 20.0));
        assert!(!o.spots[1].r.contains(125.0, 20.0));
        assert!(o.spots[2].r.contains(125.0, 20.0));
    }

    #[test]
    fn luma_battery_percent_supports_off_inside_and_outside() {
        use super::*;
        use crate::ui::tests::{screen, state, Easel};
        use smooth_core::config::Percentage;
        let mut st = state();
        st.cfg.for_preview();
        st.battery = Some(smooth_platform::power::Battery { percent: 82, charging: false, plugged: false, saver: false, minutes: None });
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let ctx = screen(1080.0);
        let easel = Easel::new();

        st.cfg.status.battery_percent = Percentage::Never;
        let w_off = size(&st, &gfx, ctx, Island::Status).0;
        easel.draw(&st, ctx, (w_off, H), |ui| draw(ui, Island::Status));

        st.cfg.status.battery_percent = Percentage::Inside;
        let w_in = size(&st, &gfx, ctx, Island::Status).0;
        easel.draw(&st, ctx, (w_in, H), |ui| draw(ui, Island::Status));

        st.cfg.status.battery_percent = Percentage::Always;
        let w_out = size(&st, &gfx, ctx, Island::Status).0;
        easel.draw(&st, ctx, (w_out, H), |ui| draw(ui, Island::Status));

        assert!(w_in > w_off && w_out > w_in, "off={w_off} in={w_in} out={w_out}");
    }

    #[test]
    fn luma_status_reserves_tray_and_overflow_on_narrow_monitors() {
        use super::*;
        use crate::ui::tests::{screen, state};
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.general.show_load = true;
        st.cfg.general.show_quota = true;
        st.tasks = (0..12).map(|i| smooth_core::tasks::Task { id: i.to_string(), ..Default::default() }).collect();
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        for layout in [FusionLayout::Split, FusionLayout::Dock, FusionLayout::Merged] {
            st.cfg.general.fusion = layout;
            for w in [320.0, 400.0, 540.0, 640.0, 900.0] {
                let ctx = Ctx { w, apps: 0, ..screen(720.0) };
                let apps = size(&st, &gfx, ctx, Island::Apps).0;
                let launcher = size(&st, &gfx, ctx, Island::Launcher).0;
                let status = size(&st, &gfx, ctx, Island::Status).0;
                assert_eq!(apps, 52.0);
                assert_eq!(launcher, 40.0 + merged_extra(&st, &gfx, ctx));
                assert!(status >= TRAY_WIDTH && apps + 2.0 * (launcher.max(status) + 16.0) <= w, "{w} {launcher} {apps} {status}");
                assert!(launcher + 8.0 + apps + 2.0 * (status + 16.0) <= w, "attached {w} {launcher} {apps} {status}");
            }
        }
    }
    #[test]
    fn luma_launcher_position_preserves_dock_sizes_with_many_apps() {
        use super::*;
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let mut st = State::new(Default::default(), plain());
        st.cfg.general.launcher_at_edge = false;
        st.tasks = (0..40).map(|i| smooth_core::tasks::Task { id: i.to_string(), ..Default::default() }).collect();
        let mut ctx = Ctx { apps: 0, monitor: 1, w: 900.0, h: 600.0 };
        let all = crate::layout::islands(&st, &sh, &mut ctx, None);
        assert!((4..40).contains(&ctx.apps) && all.iter().all(|(_, r)| r.x >= 0.0 && r.right() <= ctx.w), "{} in {all:?}", ctx.apps);
        let apps = size(&st, &sh, ctx, Island::Apps);
        let status = size(&st, &sh, ctx, Island::Status);
        assert_eq!(size(&st, &sh, ctx, Island::Launcher), (40.0, H));
        st.cfg.general.launcher_at_edge = true;
        assert_eq!(size(&st, &sh, ctx, Island::Launcher), (40.0, H));
        assert_eq!(size(&st, &sh, ctx, Island::Status), status);
        assert_eq!(size(&st, &sh, ctx, Island::Apps), apps);
    }

    #[test]
    fn less_to_say_takes_less_room() {
        use super::*;
        use smooth_core::config::GpuShows;
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let ctx = Ctx { apps: 0, monitor: 1, w: 1920.0, h: 1080.0 };
        let mut st = State::new(Default::default(), plain());
        st.stats.gpus = vec![Gpu { celsius: Some(50.0), total: 8 << 30, ..Default::default() }];
        for shows in GpuShows::ALL {
            st.cfg.bar.gpu = *shows;
            for i in Island::ALL.iter().copied().filter(|i| i.meter()) {
                let mut width = |form| {
                    st.cfg.bar.meters = form;
                    size(&st, &sh, ctx, i).0
                };
                let [full, compact, number] = [Meters::Full, Meters::Compact, Meters::Number].map(&mut width);
                assert!(compact < full || *shows == GpuShows::Temperature && i == Island::Gpu, "{i:?} {compact} {full}");
                assert!(number < compact || i == Island::Network, "{i:?} {number} {compact}");
            }
        }
    }

    #[test]
    fn nothing_on_an_upright_bar_is_wider_than_the_bar() {
        use super::*;
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let ctx = Ctx { apps: 4, monitor: 0, w: 1920.0, h: 1080.0 };
        let mut st = State::new(Default::default(), plain());
        st.cfg.status.seconds = true;
        st.battery = Some(smooth_platform::power::Battery { percent: 100, charging: false, plugged: true, saver: false, minutes: None });
        st.track = Some(crate::state::tests::track("player", true));
        for edge in [Edge::Left, Edge::Right] {
            st.cfg.bar.edge = edge;
            st.keys = None;
            for i in Island::ALL.iter().copied() {
                let (w, h) = size(&st, &sh, ctx, i);
                assert_eq!(w, if i == Island::Pill { PILL_H } else { H }, "{i:?}");
                assert!(h > 0.0 || i == Island::Tray, "{i:?}");
            }
            assert_eq!(size(&st, &sh, ctx, Island::Pill).1, pill_slot(&st, &sh));
            // Pointed at it says all, and is as wide as on a bar that lies.
            st.keys = Some(Keys { monitor: 0, width: pill_width(&st, &sh, ctx), hold: false });
            let told = size(&st, &sh, ctx, Island::Pill);
            st.cfg.bar.edge = Edge::Bottom;
            assert_eq!(told, size(&st, &sh, ctx, Island::Pill));
        }
    }

    #[test]
    fn a_magnified_icon_leaves_its_dot_free() {
        use super::*;
        use smooth_core::config::Bar;
        for size in [Bar::ICON_SIZE_MIN, 26.0, Bar::ICON_SIZE_MAX] {
            let big = size * Bar::GROWTH_MAX;
            for edge in Edge::ALL.iter().copied() {
                let on = edge.turn((SLOT, PILL_H));
                let slot = rect(0.0, 0.0, on.0, on.1);
                let (icon, dot) = (place(slot, size, edge), mark(slot, edge, 10.0, 16.0));
                let (icon, dot) = (edge.seat(on, icon), edge.seat(on, dot));
                assert!(dot.off > 0.0 && dot.far() <= icon.off + 0.01, "{edge:?} {size}: {dot:?} {icon:?}");
                assert!(icon.off + big > icon.far(), "it grows away from the edge");
            }
        }
    }

    #[test]
    fn the_island_says_only_what_it_shows() {
        use super::*;
        let mut st = State::new(Default::default(), plain());
        st.sound.volume = 0.4;
        let says = |st: &State| status(st).join(" · ");
        assert_eq!(says(&st), "Not connected · Volume 40%");
        st.battery = Some(smooth_platform::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: Some(125) });
        assert_eq!(says(&st), "Not connected · Volume 40% · 78%, 2h 5m left");
        (st.battery, st.sound.muted) = (None, true);
        assert_eq!(says(&st), "Not connected · Muted");
        st.net.name = "Lighthouse".into();
        st.cfg.status.show(Symbol::Sound, false);
        assert_eq!((says(&st), opens_quick(&st)), ("Lighthouse".into(), true));
        st.net.flight = true;
        assert_eq!(says(&st), "Airplane mode Lighthouse");
        st.cfg.status.show(Symbol::Network, false);
        st.in_use.microphone = vec!["C:\\Recorder.exe".into()];
        assert_eq!((symbols(&st), opens_quick(&st)), (vec![Symbol::Microphone], false), "a program that listens does not do so for ever");
        assert_eq!(says(&st), "Recorder is listening");
        // Even with every optional indicator hidden, the tray stays reachable.
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let ctx = Ctx { apps: 0, monitor: 1, w: 1920.0, h: 1080.0 };
        st.cfg.status.date = smooth_core::config::DateShows::Off;
        st.cfg.status.hidden = vec![Symbol::Clock];
        let whole = size(&st, &sh, ctx, Island::Status).0;
        st.cfg.status.hidden = Symbol::ALL.to_vec();
        let time = size(&st, &sh, ctx, Island::Status).0;
        assert!(time == TRAY_WIDTH && time < whole, "{time} {whole}");
    }
    #[test]
    fn a_battery_stands_out_when_something_is_up() {
        use super::*;
        let c = State::new(Default::default(), plain()).pal;
        let look = |percent, charging, plugged, saver| {
            let b = smooth_platform::power::Battery { percent, charging, plugged, saver, minutes: None };
            (battery_glyph(&b), battery_color(&b, &c, c.text))
        };
        assert_eq!(look(48, false, false, false), (g::BATTERY[5], c.text));
        assert_eq!(look(62, true, true, false), (g::CHARGING[6], c.good));
        assert_eq!(look(100, false, true, false), (g::CHARGING[10], c.text), "full and plugged in all day is no news");
        assert_eq!(look(18, false, false, true), (g::SAVER[2], c.warn));
        assert_eq!(look(8, false, false, true), (g::SAVER[1], c.bad), "nearly empty counts for more");
    }
    #[test]
    fn luma_status_preview_pins_inserts_reorders_and_marks_leaving() {
        use super::*;
        use crate::ui::tests::{screen, state};
        let mut st = state();
        let icon = |key: &str| {
            let mut i = smooth_platform::tray::Icon::default();
            i.pin_key = key.to_owned();
            i.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
            i
        };
        st.tray = vec![icon("a"), icon("b"), icon("c")];
        st.cfg.bar.tray_pins = vec!["a".into(), "b".into()];
        let gfx = smooth_compose::Gfx::fonts().unwrap();
        let ctx = screen(1080.0);
        let base_w = size(&st, &gfx, ctx, Island::Status).0;

        // Resting state.
        assert_eq!(
            preview_status_pins(&st, ctx),
            vec![StatusPin { index: 0, kind: StatusPinKind::Normal }, StatusPin { index: 1, kind: StatusPinKind::Normal }]
        );

        // Preview inserting unpinned "c" before "a" widens status bar by one cell without changing committed pins.
        st.tray_drag = Some(TrayDrag { key: "c".into(), pinned: false, to: TrayDrop::Pin(Some("a".into())) });
        assert_eq!(status_pins(&st, ctx), vec![0, 1]);
        assert_eq!(
            preview_status_pins(&st, ctx),
            vec![
                StatusPin { index: 2, kind: StatusPinKind::Preview },
                StatusPin { index: 0, kind: StatusPinKind::Normal },
                StatusPin { index: 1, kind: StatusPinKind::Normal },
            ]
        );
        assert_eq!(size(&st, &gfx, ctx, Island::Status).0, base_w + STATUS_CELL);

        // Preview inserting unpinned "c" at the end.
        st.tray_drag = Some(TrayDrag { key: "c".into(), pinned: false, to: TrayDrop::Pin(None) });
        assert_eq!(
            preview_status_pins(&st, ctx),
            vec![
                StatusPin { index: 0, kind: StatusPinKind::Normal },
                StatusPin { index: 1, kind: StatusPinKind::Normal },
                StatusPin { index: 2, kind: StatusPinKind::Preview },
            ]
        );

        // Reordering pinned "a" to the end keeps the same width.
        st.tray_drag = Some(TrayDrag { key: "a".into(), pinned: true, to: TrayDrop::Pin(None) });
        assert_eq!(
            preview_status_pins(&st, ctx),
            vec![StatusPin { index: 1, kind: StatusPinKind::Normal }, StatusPin { index: 0, kind: StatusPinKind::Preview }]
        );
        assert_eq!(size(&st, &gfx, ctx, Island::Status).0, base_w);

        // Dragging pinned "a" to Out or Keep marks it Leaving and keeps the exact same width so chevron stays put.
        for to in [TrayDrop::Out, TrayDrop::Keep] {
            st.tray_drag = Some(TrayDrag { key: "a".into(), pinned: true, to });
            assert_eq!(
                preview_status_pins(&st, ctx),
                vec![StatusPin { index: 0, kind: StatusPinKind::Leaving }, StatusPin { index: 1, kind: StatusPinKind::Normal }]
            );
            assert_eq!(size(&st, &gfx, ctx, Island::Status).0, base_w);
        }
    }

    #[test]
    fn luma_status_drop_slot_is_stable_across_expansion() {
        use super::*;
        let sr_old = rect(800.0, 1000.0, 200.0, H);
        // LTR: expanding leftward keeps right-anchored pins fixed.
        let sr_new_ltr = rect(sr_old.x - STATUS_CELL, sr_old.y, sr_old.w + STATUS_CELL, H);
        for x in [790.0, 810.0, 833.0, 834.0, 848.0, 861.0, 862.0, 876.0, 889.0, 890.0, 950.0] {
            let before = status_drop_slot(sr_old, x, 3, true, false);
            let after = status_drop_slot(sr_new_ltr, x, 3, false, false);
            assert_eq!(before, after, "LTR x={x}");
        }
        // RTL: expanding rightward keeps left-anchored chevron fixed.
        let sr_new_rtl = rect(sr_old.x, sr_old.y, sr_old.w + STATUS_CELL, H);
        for x in [850.0, 909.0, 910.0, 924.0, 937.0, 938.0, 952.0, 965.0, 966.0, 980.0, 1010.0] {
            let before = status_drop_slot(sr_old, x, 3, true, true);
            let after = status_drop_slot(sr_new_rtl, x, 3, false, true);
            assert_eq!(before, after, "RTL x={x}");
        }
        assert!(status_over_chevron(sr_old, sr_old.x + 20.0, false));
        assert!(!status_over_chevron(sr_old, sr_old.x + 35.0, false));
        assert!(status_over_chevron(sr_old, sr_old.right() - 20.0, true));
        assert!(!status_over_chevron(sr_old, sr_old.right() - 35.0, true));
    }

    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }
}
