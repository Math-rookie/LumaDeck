//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, luma_mark, utc};
use crate::ask::{Outcome, Who};
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{capital, english, percent, plural, tr, weekday_alone};
use smooth_core::release::Version;
use smooth_core::search::mentions;
use smooth_core::stash::Stash;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

// Unified native pure-Rust settings sidebar pages (replacing the retired C# LumaIsland settings window).
const PREVIEW_PAGES: [Page; 10] = [Page::General, Page::Look, Page::Bar, Page::Islands, Page::Apps, Page::Music, Page::Ai, Page::Home, Page::Search, Page::About];

fn preview_page(p: Page) -> Page {
    if PREVIEW_PAGES.contains(&p) {
        p
    } else {
        Page::General
    }
}

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, "常规"),
        Page::Look => (g::BRUSH, "外观"),
        Page::Bar => (g::BAR, "Dock 栏"),
        Page::Islands => (g::ISLANDS, "灵动岛"),
        Page::Apps => (g::APPS, "应用与窗口"),
        Page::Music => (g::MUSIC, "音乐与歌词"),
        Page::Home => (g::HOME, "日历与计时"),
        Page::Quick => (g::SLIDERS, tr("Quick settings")),
        Page::Search => (g::SEARCH, "启动器"),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, "AI 用量与提醒"),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, "关于与备份"),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let p = preview_page(p);
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    luma_mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text("LumaDeck", top, 15.0, 600, c.text);
    nav.cut_top(4.0);
    ui.field(nav.cut_top(34.0), Field::Find, tr("Find a setting"), Some(g::SEARCH), 13.0);
    nav.cut_top(8.0);
    let step = (nav.h / PREVIEW_PAGES.len() as f32).min(38.0);
    let finding = finding(ui.st);
    for x in PREVIEW_PAGES {
        let r = nav.cut_top(step).inset(0.0, 1.0);
        let on = x == p && !finding;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(if finding { tr("Find a setting") } else { page(p).1 }, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = 1e5 - fill(ui, rect(0.0, 0.0, a.w, 1e5), true, p);
    if finding && h == 0.0 {
        ui.center(tr("Nothing found"), a.center(a.w, 60.0), 13.5, 400, c.dim);
    }
    // Keep the overview, including the launcher hint, within the default viewport.
    let bottom = if !finding && p == Page::General { 4.0 } else { 12.0 };
    ui.out.body = Some((a, h + bottom));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    fill(ui, a, false, preview_page(p));
}

/// Whether something is looked for, instead of a page being shown.
pub fn finding(st: &State) -> bool {
    !st.draft(Field::Find).trim().is_empty()
}
/// The rows of a page, or those of all pages that have to do with what is looked for. Returns the height that is left.
fn fill(ui: &mut Ui, a: Rect, dry: bool, p: Page) -> f32 {
    let mut l = List { ui, a, dry, warn: false, lost: None, find: None };
    if !finding(l.ui.st) {
        rows(&mut l, p);
        return l.a.h;
    }
    for p in PREVIEW_PAGES {
        l.find = Some(Find { page: Some(p), section: "" });
        rows(&mut l, p);
    }
    l.a.h
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
    /// What the next row says below its title is a warning.
    warn: bool,
    /// The islands without room on the screen the settings are on, once somebody has asked.
    lost: Option<Vec<Island>>,
    /// Set while only the rows are wanted that have to do with what is looked for.
    find: Option<Find>,
}
struct Find {
    /// Whose name goes above the next row; none once it stands there.
    page: Option<Page>,
    section: &'static str,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &'static str) {
        if let Some(f) = &mut self.find {
            f.section = s;
            return;
        }
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Whether this row has to do with what is looked for. Above the first one of a page goes the name of the page.
    fn wanted(&mut self, title: &str, sub: &str) -> bool {
        let Some(f) = &mut self.find else { return true };
        // Those who read about a setting in English find it in every language.
        let texts = [title, sub, f.section].map(|t| [t, english(t).unwrap_or("")]).concat();
        if !mentions(self.ui.st.draft(Field::Find), &texts) {
            return false;
        }
        if let Some(p) = f.page.take() {
            self.a.cut_top(8.0);
            let r = self.a.cut_top(28.0);
            if !self.dry {
                let (name, c) = (page(p).1, self.ui.c);
                let w = self.ui.p.measure(name, 12.5, 600) + 30.0;
                let r = rect(r.x - 4.0, r.y, w, r.h);
                self.ui.spot(r, name, 9.0, Act::Open(What::Settings(p)));
                self.ui.text(name, r.inset(8.0, 0.0), 12.5, 600, c.dim);
                self.ui.p.icon(g::RIGHT, rect(r.right() - 20.0, r.y, 12.0, r.h), 9.0, c.dim);
            }
        }
        true
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let warn = std::mem::take(&mut self.warn);
        if !self.wanted(title, sub) {
            return None;
        }
        // Away from its page a row says where it belongs. There is a network island and a symbol for the network.
        let sub = self.find.as_ref().filter(|_| sub.is_empty()).map_or(sub, |f| f.section);
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.plate(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, if warn { c.warn } else { c.faint });
        }
        Some(r)
    }
    /// What to say about an island on the screen the settings are on: nothing, or that it has no room there.
    fn room(&mut self, i: Island) -> &'static str {
        let ui = &self.ui;
        self.warn = self.lost.get_or_insert_with(|| crate::layout::no_room(ui.st, ui.p.shared(), ui.ctx)).contains(&i);
        if self.warn {
            tr("Not enough room on this screen")
        } else {
            ""
        }
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let texts = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600) + 26.0);
        let (sum, widest) = texts.fold((0.0, 0.0), |(sum, widest): (f32, f32), w| (sum + w, widest.max(w)));
        // Where equal parts take too much, `segments` shares by need, and the rest is for the words beside it.
        let most = (self.a.w - 2.0 * ROW_PAD) * 0.62;
        let even = widest * items.len() as f32;
        let w = if even <= most { even } else { sum.min(most) };
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 68.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    /// A slider with the number it stands for.
    fn amount(&mut self, title: &str, label: &str, at: f32, slide: Slide) {
        let Some(q) = self.row(title, "", 250.0) else { return };
        self.ui.slider(rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0), at, None, title, slide);
        let color = self.ui.c.text;
        self.ui.right(label, rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        if self.find.is_some() {
            return;
        }
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn calendar_name(of: Calendar) -> &'static str {
    match of {
        Calendar::Off => tr("Off"),
        Calendar::Gregorian => tr("Gregorian calendar"),
        Calendar::Persian => tr("Persian calendar"),
        Calendar::Islamic => tr("Islamic calendar"),
        Calendar::Hebrew => tr("Hebrew calendar"),
        Calendar::Chinese => tr("Chinese lunar calendar"),
        Calendar::Vietnamese => tr("Vietnamese lunar calendar"),
        Calendar::Korean => tr("Korean lunar calendar"),
    }
}

/// A way to show the date is called what it looks like today.
pub fn date_name(st: &State, d: DateShows) -> String {
    if d == DateShows::Off {
        tr("Off").into()
    } else {
        st.bar_date(d)
    }
}

/// The ways of the pill to rest, with their names.
pub fn at_rest() -> [(AtRest, &'static str); 5] {
    [(AtRest::Greeting, tr("Greeting")), (AtRest::Date, tr("Date")), (AtRest::Words, tr("Your own words")), (AtRest::Dot, tr("Only a dot")), (AtRest::Nothing, tr("Nothing"))]
}

/// How much of the limits the bar can show.
pub fn details() -> [(Detail, &'static str); 5] {
    [(Detail::Rings, tr("Only rings")), (Detail::Apart, tr("A ring for each account")), (Detail::Numbers, tr("Numbers")), (Detail::Marks, tr("Symbols too")), (Detail::Names, tr("Names too"))]
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Desktops => tr("Virtual desktops"),
        Island::Pill => "灵动岛",
        Island::Launcher => "应用启动台",
        Island::Apps => "应用图标",
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Gpu => tr("Graphics card"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
    }
}

/// The keys whose settings are on a page.
fn keys_of(p: Page) -> &'static [&'static str] {
    match p {
        Page::General => &["general.language", "general.fusion", "general.replace_taskbar", "games.step_aside", "tools.task_manager", "tools.file_manager", "tools.settings"],
        Page::Look => &[
            "general.size",
            "look.theme",
            "look.glass",
            "look.tint",
            "look.shadows",
            "look.corners",
            "look.border",
            "look.accent",
            "look.font",
            "look.animations",
            "look.style",
            "look.speed",
            "look.marquee",
            "look.saving",
            "look.album_colour",
        ],
        Page::Bar => &[
            "general.launcher_at_edge",
            "bar.icon_size",
            "bar.magnify",
            "bar.growth",
            "bar.hop",
            "bar.round_icons",
            "bar.edge",
            "bar.all_screens",
            "bar.screens",
            "bar.apps_on",
            "bar.floating_panels",
            "bar.hide",
            "bar.edge_glow",
            "bar.line",
            "bar.on_alert",
            "bar.reserve_space",
            "bar.distance",
            "bar.backing",
            "bar.locked",
            "bar.scrolling",
        ],
        Page::Islands => &[
            "general.classic_island",
            "general.island_x",
            "general.island_gap",
            "general.island_line_w",
            "general.island_line_h",
            "general.island_hover_delay_ms",
            "general.island_monitor_tab",
            "general.island_usage_tab",
            "general.island_proc_net",
            "general.island_live_quota",
            "general.show_load",
            "general.show_quota",
            "general.clock",
            "bar.order",
            "bar.left",
            "bar.right",
            "bar.meters",
            "bar.disk",
            "bar.drive",
            "bar.adapter",
            "bar.bits",
            "bar.gpu",
            "bar.card",
            "bar.desktops",
            "bar.tray_arrow",
            "status.seconds",
            "status.date",
            "status.two_lines",
            "status.calendar",
            "status.hidden",
            "status.battery_percent",
            "status.devices",
            "status.keyboard",
            "status.keyboard_pill",
            "pill.at_rest",
            "pill.brightness",
            "pill.changes",
            "pill.music",
            "pill.keys",
            "pill.progress",
            "pill.player",
            "pill.lyrics",
            "home.new_songs",
        ],
        Page::Apps => &[
            "bar.recycle_bin",
            "bar.middle_click_closes",
            "bar.several",
            "bar.wheel",
            "bar.marks",
            "bar.recent",
            "bar.titles",
            "bar.labels",
            "bar.jumps",
            "bar.badges",
            "bar.previews",
            "bar.peek",
            "switcher.place",
            "switcher.by_click",
            "switcher.this_screen",
        ],
        Page::Music => &[
            "general.music_enabled",
            "general.music_global_lyrics",
            "general.music_global_locked",
            "general.music_global_fullscreen",
            "general.music_global_hover_fade",
        ],
        Page::Home => &[
            "general.week",
            "general.calendar",
            "general.second_calendar",
            "home.media",
            "home.timer",
            "home.stash",
            "home.todo",
            "home.notifications",
            "home.calendar",
            "home.focus_minutes",
            "home.break_minutes",
            "home.timers",
            "home.remind_minutes",
            "home.ring",
        ],
        Page::Quick => &["quick.tiles", "quick.percent", "quick.all_screens", "quick.chime", "quick.drives"],
        Page::Search => &[
            "search.engine",
            "search.files",
            "search.everything",
            "search.windows_start",
            "search.start_at",
            "search.start_size",
            "search.pinned",
            "search.recent",
            "search.places",
            "search.all_apps",
            "search.apps_as",
            "search.folders",
            "bar.start_button",
        ],
        Page::Alerts => &[
            "alerts.do_not_disturb",
            "alerts.quiet_shared",
            "alerts.in_pill",
            "alerts.card",
            "alerts.only_ours",
            "alerts.flashing",
            "alerts.screen",
            "alerts.codes",
            "alerts.over_full",
            "alerts.seconds",
            "alerts.agents",
            "alerts.copilot",
            "alerts.opencode",
            "alerts.shots",
            "alerts.downloads",
        ],
        Page::Keys => &["general.win_key", "general.alt_tab", "general.media_keys", "general.clips_key", "general.search_key", "switcher.same_app"],
        Page::Ai => &["ai.t3", "ai.claude", "ai.codex", "ai.ask_claude", "ai.ask_codex", "ai.orca", "ai.number", "ai.both", "ai.count", "ai.detail", "ai.grouped", "ai.warn"],
        Page::Feeds => &["weather.units", "weather.air"],
        Page::Privacy => &["feeds.clipboard", "feeds.skip_secrets", "feeds.forget_days", "feeds.remember"],
        Page::About => &["general.updates"],
    }
}
/// What starts over with a page and what that is called. With About it is everything that is on a page.
pub fn reset(p: Page) -> (&'static str, Vec<&'static str>) {
    match p {
        Page::About => (tr("Reset all settings"), Page::ALL.into_iter().flat_map(keys_of).copied().collect()),
        p => (tr("Reset this page"), keys_of(p).into()),
    }
}

fn rows(l: &mut List, p: Page) {
    match p {
        Page::General => general(l),
        Page::Look => look(l),
        Page::Bar => bar(l),
        Page::Islands => islands(l),
        Page::Apps => apps(l),
        Page::Music => music_page(l),
        Page::Home => home(l),
        Page::Quick => quick(l),
        Page::Search => search(l),
        Page::Alerts => alerts(l),
        Page::Keys => keys(l),
        Page::Ai => ai_native(l),
        Page::Feeds => feeds(l),
        Page::Privacy => privacy(l),
        Page::About => about_native(l),
    }
}

fn general(l: &mut List) {
    l.section("桌面布局");
    layouts(l);
    // The overview mirrors the most useful controls. Search indexes their full pages only.
    if l.find.is_none() {
        l.a.cut_top(6.0);
        let mode = l.ui.st.cfg.general.fusion;
        if mode != FusionLayout::Dock {
            island_controls(l, false);
        }
        if mode != FusionLayout::Top {
            launcher_position(l);
        }
    }
    if l.ui.st.installed {
        startup_row(l);
    } else {
        l.button("LumaDeck  ·  独立体验版", "保留 Windows 任务栏和快捷键。双击 LumaDeck.exe 可重新打开设置。", "退出体验版", Act::Quit);
    }
}

fn startup_row(l: &mut List) {
    let label = "开机自启动";
    let on = l.ui.st.autostart;
    let error = l.ui.st.autostart_error;
    let note = error.unwrap_or("登录 Windows 后自动打开 LumaDeck");
    l.warn = error.is_some();
    // The full overview fits without scrolling. Search should expose only the switch.
    let beside = l.find.is_none() && l.a.w >= 460.0;
    if let Some(mut r) = l.card(label, note, if beside { 184.0 } else { 44.0 }) {
        if beside {
            let quit = r.cut_right(140.0).center(116.0, 32.0);
            l.ui.button(quit, None, "退出 LumaDeck", Kind::Normal, Act::Quit);
        }
        l.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, label, Act::Autostart(!on));
        l.ui.out.spots.last_mut().unwrap().detail = note.into();
    }
    if !beside && l.find.is_none() {
        l.button("LumaDeck", "", "退出", Act::Quit);
    }
}

fn layouts(l: &mut List) {
    let top = if l.ui.st.cfg.general.classic_island { "仅顶部横线" } else { "仅顶部胶囊" };
    if !l.wanted("桌面布局", &format!("上岛下栏 仅灵动岛 {top} 仅 Dock 合并到底部")) {
        return;
    }
    let area = l.a.cut_top(106.0).inset(0.0, 3.0);
    if l.dry {
        return;
    }
    let ui = &mut l.ui;
    let c = ui.c;
    let w = (area.w - 24.0) / 4.0;
    let options = [(FusionLayout::Split, "上岛下栏"), (FusionLayout::Top, top), (FusionLayout::Dock, "仅 Dock"), (FusionLayout::Merged, "合并到底部")];
    for (n, (mode, label)) in options.into_iter().enumerate() {
        let r = rect(area.x + (w + 8.0) * n as f32, area.y, w, area.h);
        let on = ui.st.cfg.general.fusion == mode;
        ui.plate(r, ROW_RADIUS, c.card);
        if on {
            ui.chosen(r, ROW_RADIUS, 0.11);
            ui.p.stroke(r.inset(0.8, 0.8), ROW_RADIUS - 0.8, 1.6, c.accent);
        }
        let ink = if on { c.accent } else { c.dim };
        let screen = rect(r.cx() - 39.0, r.y + 13.0, 78.0, 48.0);
        ui.p.fill(screen, 7.0, c.track);
        ui.p.stroke(screen, 7.0, 1.0, c.line);
        if matches!(mode, FusionLayout::Split | FusionLayout::Top) {
            if ui.st.cfg.general.classic_island {
                ui.p.fill(rect(screen.cx() - 12.0, screen.y + 3.0, 24.0, 2.4), 1.2, ink);
            } else {
                ui.p.fill(rect(screen.cx() - 13.0, screen.y + 5.0, 26.0, 6.0), 3.0, ink);
            }
        }
        if mode != FusionLayout::Top {
            let merged = mode == FusionLayout::Merged;
            let width = if merged { 60.0 } else { 42.0 };
            let dock = rect(screen.cx() - width / 2.0, screen.bottom() - 15.0, width, 11.0);
            ui.p.fill(dock, 5.5, ink.alpha(0.18));
            if merged {
                ui.p.fill(rect(dock.x + 3.0, dock.cy() - 2.5, 16.0, 5.0), 2.5, ink);
            }
            for i in 0..5 {
                ui.p.circle(dock.right() - 6.0 - 7.5 * i as f32, dock.cy(), 2.3, ink);
            }
        }
        ui.center(label, rect(r.x, r.bottom() - 33.0, r.w, 24.0), 13.0, 600, if on { ink } else { c.text });
        let spot = ui.spot(r, label, ROW_RADIUS, Act::Set(Rc::new(move |cfg| cfg.general.fusion = mode)));
        spot.role = Role::Radio(on);
        spot.detail = "桌面布局".into();
    }
}

fn look(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    if uses_line(&cfg.general) {
        l.note("这里调整 Dock 和设置窗口的外观。顶部横线可在「顶部灵动岛」中调整。");
    }
    l.section("界面缩放");
    let size = st.size.unwrap_or(cfg.general.size);
    l.amount(tr("Size"), &format!("{size}%"), (size - General::SIZE_MIN) / (General::SIZE_MAX - General::SIZE_MIN), Slide::Size);
    l.section(tr("Glass"));
    // What would change nothing is not there, and the reason is.
    let own = st.contrast.is_none();
    if !own {
        l.note(tr("A contrast theme is switched on in Windows, so its colours are used here too."));
    } else {
        l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
        if st.look.transparency {
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            if cfg.look.glass == Glass::Live && st.saving() {
                l.note(tr("Power is being saved, so the glass is made from the wallpaper for now."));
            }
        } else {
            l.note(tr("Transparency effects are switched off in Windows, so the glass is solid."));
        }
        if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
            let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
            l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
        }
        l.amount(tr("Shadows"), &percent(cfg.look.shadows), cfg.look.shadows / 100.0, Slide::Shadows);
    }
    l.amount(tr("Round corners"), &percent(cfg.look.corners), cfg.look.corners / 100.0, Slide::Corners);
    if own {
        l.pick(tr("Border"), "", picks!(cfg.look.border, look.border; tr("Off") => Border::Off, tr("Normal") => Border::Normal, tr("Clearer") => Border::Clear));
    }
    l.pick(
        tr("Save power"),
        tr("Calmer, with the wallpaper as glass"),
        picks!(cfg.look.saving, look.saving; tr("Like Windows") => Saving::Windows, tr("Always") => Saving::Always, tr("Never") => Saving::Never),
    );
    if own {
        accent(l);
    }
    let font = Some(cfg.look.font.as_str()).filter(|f| !f.is_empty()).unwrap_or(tr("Like Windows"));
    let wide = l.ui.p.measure(font, 13.0, 600).max(100.0);
    l.select(tr("Typeface"), "", font, wide, Menu::Fonts);
    l.section(tr("Motion"));
    l.pick(tr("Animations"), "", picks!(cfg.look.animations, look.animations; tr("Like Windows") => Animations::Windows, tr("On") => Animations::On, tr("Off") => Animations::Off));
    if !st.moves() {
        if cfg.look.animations == Animations::Windows {
            l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
        }
        return;
    }
    l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
    l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
    l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
}

fn launcher_position(l: &mut List) {
    l.toggle("启动台靠屏幕左侧", "长按启动台拖动，贴近应用时一起居中", l.ui.st.cfg.general.launcher_at_edge, |c| c.general.launcher_at_edge ^= true);
}

fn bar(l: &mut List) {
    let cfg = &l.ui.st.cfg;
    l.section("底部 Dock");
    launcher_position(l);
    l.amount("距工作区底部", &format!("{} px", cfg.bar.distance as u32), cfg.bar.distance / Bar::DISTANCE_MAX, Slide::Distance);
    l.toggle("锁定图标位置", "禁止拖动图标排序", cfg.bar.locked, |c| c.bar.locked ^= true);
    l.section("Dock 状态区");
    l.toggle("时间与日历", "点击日期打开月历，合并布局沿用左侧时钟", cfg.status.shows(Symbol::Clock), |c| c.status.show(Symbol::Clock, !c.status.shows(Symbol::Clock)));
    l.toggle("电池图标", "显示充电状态，未检测到电池时隐藏", cfg.status.shows(Symbol::Battery), |c| c.status.show(Symbol::Battery, !c.status.shows(Symbol::Battery)));
    if cfg.status.shows(Symbol::Battery) {
        let bp = match cfg.status.battery_percent {
            Percentage::Never => Percentage::Never,
            Percentage::Inside => Percentage::Inside,
            Percentage::Always | Percentage::Low => Percentage::Always,
        };
        l.pick(
            "电池电量数值",
            "不显示百分比、嵌在电池图标内，或显示在电池右侧",
            picks!(bp, status.battery_percent; "不显示" => Percentage::Never, "电池内" => Percentage::Inside, "电池外" => Percentage::Always),
        );
    }
    l.toggle("网络状态", "显示连接类型，悬停查看联网状态", cfg.status.shows(Symbol::Network), |c| c.status.show(Symbol::Network, !c.status.shows(Symbol::Network)));
    l.toggle("音量状态", "点击调节音量或静音，滚轮可微调", cfg.status.shows(Symbol::Sound), |c| c.status.show(Symbol::Sound, !c.status.shows(Symbol::Sound)));
    l.section(tr("Icons of the apps"));
    let size = cfg.bar.icon_size;
    l.amount(tr("App icon size"), &format!("{} px", size as u32), (size - Bar::ICON_SIZE_MIN) / (Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN), Slide::IconSize);
    l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
    if cfg.bar.magnify {
        let v = (cfg.bar.growth - Bar::GROWTH_MIN) / (Bar::GROWTH_MAX - Bar::GROWTH_MIN);
        l.amount(tr("How much they grow"), &smooth_core::i18n::percent((cfg.bar.growth * 100.0).round() as u8), v, Slide::Growth);
    }
    if cfg.look.style == MotionStyle::Springy {
        l.toggle(tr("Let icons hop"), tr("On a click, while an app starts and when it wants attention"), cfg.bar.hop, |c| c.bar.hop ^= true);
    }
    l.toggle(tr("Round off square icons"), "", cfg.bar.round_icons, |c| c.bar.round_icons ^= true);
    l.pick(tr("Marks under open apps"), "", picks!(cfg.bar.marks, bar.marks; tr("Dots") => Marks::Dots, tr("Lines") => Marks::Lines, tr("Off") => Marks::None));
}

fn uses_line(g: &General) -> bool {
    g.classic_island && matches!(g.fusion, FusionLayout::Split | FusionLayout::Top)
}

fn island_controls(l: &mut List, full: bool) {
    let g = &l.ui.st.cfg.general;
    if matches!(g.fusion, FusionLayout::Split | FusionLayout::Top) {
        l.pick("顶部样式", "", picks!(g.classic_island, general.classic_island; "悬浮横线" => true, "常显胶囊" => false));
        if uses_line(g) {
            l.note("将鼠标悬停在屏幕顶部的短横线上即可展开面板。点击齿轮可打开设置。");
            if g.fusion == FusionLayout::Split {
                l.note("右键点击右下角状态栏或 Dock 空白处可切换布局或打开设置。");
            }
        } else {
            l.pick("灵动岛位置", "", picks!(g.island_x, general.island_x; "靠左" => -1.0, "居中" => 0.0, "靠右" => 1.0));
        }
        let gap = g.island_gap_px();
        l.amount("顶部距离", &format!("{gap:.0} px"), gap / g.island_gap_max(), Slide::IslandGap);
    }
    if !uses_line(g) {
        if full {
            l.pick(tr("Clock"), "", picks!(g.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
        }
        let label = if g.fusion == FusionLayout::Merged { "在 Dock 上显示 CPU 和内存占用" } else { "灵动岛收起时显示 CPU 和内存占用" };
        l.toggle(label, "", g.show_load, |c| c.general.show_load ^= true);
    }
    let hint = if uses_line(g) {
        "默认显示 Codex 和 Antigravity 额度，可在「AI 用量」中调整来源。"
    } else {
        "显示 Codex 和 Antigravity 的本地额度摘要。悬浮横线展开后可查看完整历史。"
    };
    l.toggle("AI 用量与历史统计", hint, g.show_quota, |c| c.general.show_quota ^= true);
}

fn islands(l: &mut List) {
    if l.ui.st.cfg.general.fusion == FusionLayout::Dock {
        l.note("当前布局仅显示 Dock。先在常规设置中选择包含灵动岛的布局，即可调整显示内容。");
        l.button("桌面布局", "", "打开常规设置", Act::Open(What::Settings(Page::General)));
        return;
    }
    l.section("灵动岛");
    island_controls(l, true);
    if uses_line(&l.ui.st.cfg.general) {
        let g = &l.ui.st.cfg.general;
        l.section("顶部面板功能");
        l.toggle("系统监控标签", "展示 CPU、内存、GPU、磁盘及进程占用排行", g.island_monitor_tab, |c| c.general.island_monitor_tab ^= true);
        l.toggle("AI 用量标签", "展示 Codex / Antigravity 额度与历史 Token/费用统计", g.island_usage_tab, |c| c.general.island_usage_tab ^= true);
        l.toggle("按进程实时网速", "仅在打开监控且切换到「网速」排行时启动采样（可能需要管理员权限）", g.island_proc_net, |c| c.general.island_proc_net ^= true);
        l.button("顶部灵动岛面板", "立即展开系统监控、AI 用量、模型价格与日历计时", "打开面板", Act::Open(What::IslandHub));
    }
}

fn music_page(l: &mut List) {
    let g = &l.ui.st.cfg.general;
    l.section("底部音乐胶囊");
    l.toggle("启用音乐胶囊与桌面歌词", "关闭后音乐功能完全不占内存", g.music_enabled, |c| c.general.music_enabled ^= true);
    l.button("音乐胶囊位置", "拖动胶囊可自由横向调整（无吸附），点此恢复默认左下位置", "恢复默认", Act::MusicResetDockPos);
    l.section("桌面悬浮歌词");
    l.toggle("显示桌面歌词", "窗口最大化隐藏 Dock 时在底部正中显示纯文字渐变歌词", g.music_global_lyrics, |c| c.general.music_global_lyrics ^= true);
    l.toggle("锁定歌词位置（鼠标穿透）", "锁定后悬停右侧小锁或按住 Alt+右键 可随时解锁拖动", g.music_global_locked, |c| c.general.music_global_locked ^= true);
    l.toggle("全屏视频/游戏时显示歌词", "默认关闭，避免打扰全屏观影或游戏", g.music_global_fullscreen, |c| c.general.music_global_fullscreen ^= true);
    l.toggle("鼠标移到锁定歌词上时自动变淡", "减少遮挡底层窗口文字或按钮", g.music_global_hover_fade, |c| c.general.music_global_hover_fade ^= true);
    l.button("桌面歌词位置", "把已拖动过的歌词归位到底部正中", "归位到底部正中", Act::MusicResetGlobalPos);
    l.section("按需高级音乐组件（平时占 0 MB 内存）");
    l.button("3D 光学圆柱歌词大卡片", "按需唤起独立组件，关闭 15 秒后自动释放全部内存", "打开歌词大卡片", Act::MusicOpenPanel);
    l.button("29 款动态光影专注模式", "全屏光影歌词氛围模式，退出后自动释放内存", "打开专注模式", Act::MusicOpenFocus);
    l.button("Melos 高级设置", "调整双语歌词、源优先级、时间偏移与字体", "打开高级设置", Act::MusicOpenSettings);
}

fn ai_native(l: &mut List) {
    let st = l.ui.st;
    l.section("本地额度与历史");
    l.toggle("显示 AI 用量与历史统计", "使用本地数据读取，不会弹窗要求登录账号", st.cfg.general.show_quota, |c| c.general.show_quota ^= true);
    l.button("用量历史与日期筛选", "按今日 / 近 7 天 / 近 30 天 / 日历选日查看 Token 与估算费用", "打开 AI 用量", Act::IslandTab(IslandTab::Stats));
    l.button("模型价格表", "搜索在线模型价格、刷新汇率或添加自定义单价", "打开模型价格", Act::PricingToggleView(true));
    l.section("AI 完成消息提醒");
    let names = [("Codex", "代码任务完成或需要确认时弹出提示"), ("Antigravity", "对话或工具任务结束时弹出提示"), ("DeepSeek", "桌面提醒开关"), ("Gemini", "桌面提醒开关")];
    for (idx, (title, sub)) in names.into_iter().enumerate() {
        l.switch(title, sub, st.ai_reminders[idx], Act::ToggleAiReminder(idx));
    }
}

fn about_native(l: &mut List) {
    let st = l.ui.st;
    l.section("LumaDeck · 纯 Rust 轻量化版本");
    let status = if st.smart_failed {
        "智能沉浸未能正常接管，可点击右侧重试"
    } else if st.smart_dock {
        "智能沉浸运行正常（窗口最大化自动收起 Dock）"
    } else if st.smart_requested {
        "已开启智能沉浸偏好，等待桌面接管"
    } else {
        "智能沉浸未开启（保留原生任务栏）"
    };
    l.warn = st.smart_failed;
    l.switch("智能沉浸模式", status, st.smart_requested, Act::SmartDock);
    if st.smart_failed {
        l.button("沉浸模式恢复", "重试接管桌面任务栏，或立即恢复 Windows 原生任务栏", "重试接管", Act::RetryImmersion);
    }
    l.button("恢复原生任务栏", "随时将底部任务栏恢复为 Windows 默认状态", "立即恢复", Act::RestoreTaskbar);
    l.section("配置备份与迁移");
    l.button("导出个人设置", "备份当前布局、图标固定、外观与托盘设置到文件", "导出…", Act::BackupExport);
    l.button("导入个人设置", "从之前的备份文件恢复设置", "导入…", Act::BackupImport);
    l.section("版本与退出");
    l.row(&format!("LumaDeck v{}", Version::own()), "纯 Rust 原生架构 · 常驻零 WPF/C# 后台进程", 0.0);
    l.button("退出 LumaDeck", "退出后自动恢复 Windows 原生任务栏", "退出程序", Act::Quit);
}

fn apps(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section("Dock 上的应用");
    let clicks = picks!(cfg.bar.several, bar.several; "预览全部" => Several::Show, "循环切换" => Several::Next, "独立图标" => Several::Apart);
    l.pick("同一应用有多个窗口时", "点击 Dock 图标时的操作", clicks);
    if cfg.bar.several == Several::Apart && !cfg.bar.edge.upright() {
        l.toggle(tr("Titles next to the icons"), tr("While there is room for them"), cfg.bar.titles, |c| c.bar.titles ^= true);
    }
    if cfg.bar.several != Several::Apart {
        let which = picks!(cfg.bar.previews, bar.previews; "始终" => Previews::Always, "仅多窗口" => Previews::Several, "关闭" => Previews::Never);
        l.pick("悬停预览", "点击缩略图可切换或还原窗口", which);
    }
    l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
    l.toggle("消息红点", "Dock 收起时提示微信、QQ 和请求任务栏闪烁的应用。全屏时隐藏，不显示消息内容。", cfg.bar.badges, |c| c.bar.badges ^= true);
    for id in &cfg.bar.hidden_apps {
        let k = id.clone();
        l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
    }
}

fn home(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    if uses_line(&cfg.general) || cfg.general.fusion == FusionLayout::Dock {
        l.note("以下设置仅用于常显胶囊和合并到底部的布局。");
    }
    l.section("日历");
    l.toggle("在灵动岛中显示日历", "", cfg.home.calendar, |c| c.home.calendar ^= true);
    let [monday, saturday, sunday] = [0, 5, 6].map(|w| capital(weekday_alone(w)));
    l.pick(tr("First day of the week"), "", picks!(cfg.general.week, general.week; tr("Automatic") => Week::Auto, &monday => Week::Monday, &saturday => Week::Saturday, &sunday => Week::Sunday));
    let widest = Calendar::ALL.iter().map(|of| l.ui.p.measure(calendar_name(*of), 13.0, 600)).fold(0.0, f32::max);
    l.select(tr("Calendar"), "", calendar_name(cfg.general.calendar), widest, Menu::Calendar);
    // The one in use already is no second one.
    let second = Some(cfg.general.second_calendar).filter(|of| *of != cfg.general.calendar).unwrap_or(Calendar::Off);
    l.select(tr("Second calendar"), tr("Such as lunar days, below those of the month"), calendar_name(second), widest, Menu::SecondCalendar);
    l.section("计时与专注");
    l.toggle("在灵动岛中显示计时器", "", cfg.home.timer, |c| c.home.timer ^= true);
    l.pick(tr("Quick timers"), tr("Minutes"), picks!(cfg.home.timers, home.timers; "3 · 10" => [3, 10], "5 · 15" => [5, 15], "10 · 30" => [10, 30], "20 · 60" => [20, 60]));
    l.pick(tr("Focus"), tr("Minutes"), picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
    l.pick(tr("Break after focus"), tr("Starts by itself"), picks!(cfg.home.break_minutes, home.break_minutes; tr("Off") => 0, "5" => 5, "10" => 10, "15" => 15));
}

fn quick(l: &mut List) {
    let st = l.ui.st;
    let there = |t: &Tile, wide| t.wide() == wide && super::quick::useful(st, *t);
    for (wide, title) in [(true, tr("Wide tiles")), (false, tr("Small tiles"))] {
        l.section(title);
        let shown: Vec<Tile> = st.cfg.quick.tiles.iter().copied().filter(|t| there(t, wide)).collect();
        for (i, t) in shown.iter().enumerate() {
            tile(l, *t, Some((i > 0, i + 1 < shown.len())));
        }
        for t in Tile::ALL.iter().filter(|t| there(t, wide) && !shown.contains(t)) {
            tile(l, *t, None);
        }
    }
    l.toggle(tr("Sticks and disks to eject"), tr("A line for each one, only while it is plugged in"), st.cfg.quick.drives, |c| c.quick.drives ^= true);
    l.section(tr("Sliders"));
    l.toggle(tr("Show percentages"), "", st.cfg.quick.percent, |c| c.quick.percent ^= true);
    l.toggle(tr("One brightness slider for all screens"), "", st.cfg.quick.all_screens, |c| c.quick.all_screens ^= true);
    l.toggle(tr("Sound after changing the volume"), "", st.cfg.quick.chime, |c| c.quick.chime ^= true);
}

/// `places`: whether there is another one before and after it, if it is shown.
fn tile(l: &mut List, t: Tile, places: Option<(bool, bool)>) {
    let name = super::quick::tile(t).1;
    let detail = if t == Tile::DarkMode { tr("Of Windows and the apps") } else { "" };
    let Some(r) = l.card(name, detail, 120.0) else { return };
    l.ui.toggle(r, ROW_PAD, ROW_RADIUS, places.is_some(), name, Act::Set(Rc::new(move |c| c.quick.toggle(t))));
    let Some((before, after)) = places else { return };
    let mut a = rect(r.right() - ROW_PAD - 122.0, r.cy() - 16.0, 68.0, 32.0);
    for (there, back, glyph, label) in [(before, true, g::UP, tr("Move up")), (after, false, g::DOWN, tr("Move down"))] {
        let b = a.cut_left(34.0).center(32.0, 32.0);
        if there {
            l.ui.icon_button(b, glyph, label, Act::Set(Rc::new(move |c| c.quick.step(t, back)))).detail = name.into();
        }
    }
}

fn search(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section("启动器");
    l.pick("启动器大小", "", picks!(cfg.search.start_size, search.start_size; tr("Small") => StartSize::Small, tr("Normal") => StartSize::Normal, tr("Large") => StartSize::Large));
    l.toggle(tr("Show pinned apps"), "", cfg.search.pinned, |c| c.search.pinned ^= true);
    l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
    if cfg.search.all_apps {
        l.pick(tr("Arrange all apps"), "", picks!(cfg.search.apps_as, search.apps_as; tr("Grid") => AppsAs::Grid, tr("List") => AppsAs::List));
        if cfg.search.apps_as == AppsAs::List {
            l.toggle(tr("Folders of the Windows menu"), tr("Apps that Windows keeps together stay together"), cfg.search.folders, |c| c.search.folders ^= true);
        }
        for id in &cfg.search.hidden {
            let k = id.clone();
            l.button(&st.app_name(id), tr("Hidden from Start"), tr("Show again"), Act::Set(Rc::new(move |c| c.search.hidden.retain(|x| *x != k))));
        }
    }
}

fn alerts(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(tr("Notifications"));
    l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
    l.toggle(tr("Quiet while the screen is shared"), tr("Or recorded, or shown the same by a projector"), cfg.alerts.quiet_shared, |c| c.alerts.quiet_shared ^= true);
    let places = [(tr("Off"), None), (tr("Pill"), Some(Corner::Off)), ("↖", Some(Corner::TopLeft)), ("↗", Some(Corner::TopRight)), ("↙", Some(Corner::BottomLeft)), ("↘", Some(Corner::BottomRight))];
    let place = cfg.alerts.in_pill.then_some(cfg.alerts.card);
    let set = |p: Option<Corner>| Rc::new(move |c: &mut Config| (c.alerts.in_pill, c.alerts.card) = (p.is_some(), p.unwrap_or(Corner::Off))) as Change;
    l.pick(tr("Show new ones"), tr("In the pill or in a corner of the screen"), &places.map(|(name, p)| (name, p == place, set(p))));
    if cfg.bar.all_screens {
        l.pick(tr("On which screen"), "", picks!(cfg.alerts.screen, alerts.screen; tr("All screens") => TellOn::All, tr("Main screen") => TellOn::Main, tr("The one in use") => TellOn::Used));
    }
    l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
    l.toggle(tr("Over full screen"), tr("New ones and login codes also show over a video or a game"), cfg.alerts.over_full, |c| c.alerts.over_full ^= true);
    l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
    l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
    l.toggle(tr("Downloads"), tr("A file waits in the pill once it is complete, to be opened or dragged away"), cfg.alerts.downloads, |c| c.alerts.downloads ^= true);
    l.section("T3 Code");
    l.pick(
        tr("Agents"),
        if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
        picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
    );
    if st.found.copilot || cfg.alerts.copilot != Agents::Off {
        l.section("GitHub Copilot");
        l.pick(
            tr("Agents"),
            tr("The pill tells, a click opens its window"),
            picks!(cfg.alerts.copilot, alerts.copilot; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
        );
    }
    if st.found.opencode || cfg.alerts.opencode != Agents::Off {
        l.section("OpenCode");
        l.pick(
            tr("Agents"),
            tr("Cannot tell when it asks for permission"),
            picks!(cfg.alerts.opencode, alerts.opencode; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
        );
    }
    l.section(tr("From other programs"));
    for id in &cfg.alerts.muted {
        let k = id.clone();
        l.button(&st.app_name(id), tr("New ones wait quietly in the home panel"), tr("Remove"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
    }
    for id in &cfg.alerts.no_flash {
        let k = id.clone();
        l.button(&st.app_name(id), tr("Ignore when it flashes"), tr("Remove"), Act::Set(Rc::new(move |c| c.alerts.no_flash.retain(|x| *x != k))));
    }
    if st.notes_denied {
        l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
    }
    if cfg.alerts.in_pill {
        l.toggle(tr("Hide the banners of Windows"), tr("Except for calls, alarms and reminders, which have buttons"), cfg.alerts.only_ours, |c| c.alerts.only_ours ^= true);
        l.toggle(tr("When a window or a tray icon flashes"), tr("Some messengers do nothing else when somebody writes"), cfg.alerts.flashing, |c| c.alerts.flashing ^= true);
    }
}

fn keys(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(tr("Taken over from Windows"));
    l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S, Win+X"), cfg.general.win_key, |c| c.general.win_key ^= true);
    l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del or Ctrl+W closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
    if cfg.general.alt_tab {
        l.toggle(tr("Alt and the key above Tab"), tr("Goes through the windows of the app in front"), cfg.switcher.same_app, |c| c.switcher.same_app ^= true);
    }
    l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
    l.toggle("Win+V", if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") }, cfg.general.clips_key, |c| {
        c.general.clips_key ^= true
    });
    if cfg.general.win_key {
        l.toggle("Win+S", tr("Opens this search. Switched off, that of Windows"), cfg.general.search_key, |c| c.general.search_key ^= true);
    }
    l.section(tr("All shortcuts"));
    for (k, t) in [
        ("Win", tr("Start and search")),
        ("Win + 1…9", tr("Open or switch to an app on the bar")),
        ("Win + Shift + 1…9", tr("New window of that app")),
        ("Win + A", tr("Quick settings")),
        ("Win + X", tr("System tools")),
        ("Win + N", tr("Notifications")),
        ("Win + B", tr("Apps in the background")),
        ("Win + V", tr("What you copied")),
        ("Win + Ctrl + V", tr("Sound")),
        ("Alt + Tab", tr("Switch windows")),
        ("Ctrl + ↵", tr("Open a result as administrator")),
        ("Esc", tr("Close")),
    ] {
        if let Some(q) = l.row(t, "", 190.0) {
            let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
            let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
            l.ui.plate(r, 8.0, l.ui.c.track);
            l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
        }
    }
    l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
}

/// How it went when a program was asked for its limits.
fn asked(o: Outcome, who: Who) -> String {
    match o {
        Outcome::None | Outcome::Limits => tr("Starts it for a moment now and then. That costs nothing from the limit"),
        Outcome::Missing if who == Who::Claude => tr("Claude Code was not found on this computer"),
        Outcome::Missing => tr("Codex was not found on this computer"),
        Outcome::Old => tr("Your Claude Code is too old for this. Please update it"),
        Outcome::Silent => return tr("{} did not answer. Smooth will try again").replace("{}", if who == Who::Claude { "Claude Code" } else { "Codex" }),
        Outcome::Nothing => tr("It named no limits. Is it up to date and signed in with a plan?"),
        Outcome::Spent => tr("Stopped until Smooth restarts, as asking was not free"),
    }
    .into()
}
fn ai(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(tr("Where the numbers come from"));
    match st.found.t3 {
        Some(n) => {
            let sub = if cfg.ai.t3 { format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits")) } else { tr("Nothing is read").into() };
            l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
        }
        None => {
            l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
        }
    }
    if cfg.ai.orca || st.found.orca.is_some() {
        let sub = match st.found.orca {
            Some(n) if cfg.ai.orca => format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits")),
            _ => tr("Nothing is read").into(),
        };
        l.toggle("Orca", &sub, cfg.ai.orca, |c| c.ai.orca ^= true);
    }
    let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
        (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
        (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
        (false, _, true) => (Claude::Off, tr("Nothing is read")),
        // It is asked instead of connected.
        (true, ..) if cfg.ai.ask_claude => (Claude::Code, tr("Reads your limits from Claude Code, never your account")),
        _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
    };
    let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
    ways.retain(|w| w.1 != Claude::App || st.found.claude);
    l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
    l.toggle(tr("Ask Claude Code for its limits"), &asked(st.found.asked[Who::Claude as usize], Who::Claude), cfg.ai.claude && cfg.ai.ask_claude, |c| {
        c.ai.ask_claude = !(c.ai.claude && c.ai.ask_claude);
        c.ai.claude |= c.ai.ask_claude;
    });
    l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| {
        c.ai.codex ^= true;
        c.ai.ask_codex &= c.ai.codex;
    });
    l.toggle(tr("Ask Codex for its limits"), &asked(st.found.asked[Who::Codex as usize], Who::Codex), cfg.ai.codex && cfg.ai.ask_codex, |c| {
        c.ai.ask_codex = !(c.ai.codex && c.ai.ask_codex);
        c.ai.codex |= c.ai.ask_codex;
    });
    for (i, s) in cfg.ai.sources.iter().enumerate() {
        let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
        let sub = match st.found.own.get(i) {
            Some(0) => tr("No limits in there").to_string(),
            Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
            None => String::new(),
        };
        let gone = s.clone();
        l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
    }
    l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
    l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
    if !st.accounts.is_empty() {
        l.section(tr("Accounts"));
        for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
            let left = match &p.shown(&cfg.ai, utc(st))[..] {
                [] => p.balance.as_ref().map_or(String::new(), |b| tr("{} left").replace("{}", &b.text())),
                [w] => limit(&cfg.ai, w.used),
                all => all.iter().map(|w| super::bar::percent(cfg.ai.shown(w.used / 100.0))).collect::<Vec<_>>().join(" · "),
            };
            let sub = [&p.maker, &left].into_iter().filter(|s| !s.is_empty() && **s != p.name).cloned().collect::<Vec<_>>().join(smooth_core::i18n::comma());
            let to = |s: Showing| -> Change {
                let id = p.id.clone();
                Rc::new(move |c: &mut Config| {
                    c.ai.accounts.insert(id.clone(), s);
                })
            };
            l.pick(&p.name, &sub, &[(tr("On the bar"), Showing::Bar), (tr("In the panel"), Showing::Panel), (tr("Hidden"), Showing::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
        }
    }
    l.section(tr("On the bar"));
    let all = details();
    let widest = all.iter().map(|d| l.ui.p.measure(d.1, 13.0, 600)).fold(0.0, f32::max);
    let label = all.iter().find(|d| d.0 == cfg.ai.detail).map_or("", |d| d.1);
    l.select(tr("How much to show"), tr("A click always shows everything"), label, widest, Menu::Limits);
    l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
    l.toggle(tr("Session and week together"), tr("Each account has a ring of its own, the session around the week"), cfg.ai.both, |c| c.ai.both ^= true);
    if !cfg.ai.both {
        l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
    }
    l.toggle(tr("Accounts of one service together"), tr("In short lines, for those who have many"), cfg.ai.grouped, |c| c.ai.grouped ^= true);
    let on = cfg.bar.zone(Island::Ai).is_some();
    let sub = l.room(Island::Ai);
    l.switch(tr("Show this island"), sub, on, Act::Set(Rc::new(move |c| c.bar.put(Island::Ai, (!on).then_some(Zone::Middle)))));
    l.section(tr("Notifications"));
    l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
}

fn feeds(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(tr("Weather"));
    match &cfg.weather.town {
        Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
        None => {
            l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
            for t in st.towns.iter().take(6) {
                l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
            }
            if st.towns.is_empty() {
                l.button(tr("Where I am"), tr("Asks Windows once, to about a kilometre"), tr("Choose"), Act::Here);
            }
        }
    }
    l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
    if cfg.weather.town.is_some() {
        l.toggle(tr("Air quality"), tr("With °C by the European index, with °F by the American one"), cfg.weather.air, |c| c.weather.air ^= true);
    }
    l.section(tr("Calendars"));
    for (i, u) in cfg.feeds.calendars.iter().enumerate() {
        l.button(
            &short_url(u),
            tr("Refreshes every half hour"),
            tr("Remove"),
            Act::Set(Rc::new(move |c| {
                if i < c.feeds.calendars.len() {
                    c.feeds.calendars.remove(i);
                }
            })),
        );
    }
    l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://… or C:\\…ics");
    l.note(tr("Holidays come the same way: from the .ics address of a calendar with those of your country."));
    l.section(tr("Accounts"));
    l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
}

fn privacy(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(tr("What stays here"));
    l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
    l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
    l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
    if cfg.feeds.clipboard {
        l.toggle(tr("Leave out keys and tokens"), tr("Text that looks like an access key or a private key is not remembered"), cfg.feeds.skip_secrets, |c| c.feeds.skip_secrets ^= true);
    }
    // Things can also be dragged there while copying is not remembered.
    l.pick(tr("Forget copied things after"), tr("What you keep stays"), picks!(cfg.feeds.forget_days, feeds.forget_days; tr("Never") => 0, tr("1 day") => 1, tr("1 week") => 7, tr("1 month") => 30));
    l.pick(
        tr("How many copied things are remembered"),
        &tr("And up to {} pictures").replace("{}", &Stash::pictures(cfg.feeds.remember).to_string()),
        picks!(cfg.feeds.remember, feeds.remember; "50" => 50, "150" => 150, "500" => 500),
    );
    l.section(tr("What goes online"));
    l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
    l.note(tr("Lyrics come from lrclib.net, also only if you switch them on. It is told the title and the artist of each song, once."));
    l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
    l.button(tr("Settings in a file"), tr("For another PC or to be safe. The addresses of your calendars are in it too"), tr("Save…"), Act::KeepSettings);
    l.button(tr("Settings from a file"), tr("Takes the place of what is set now"), tr("Load…"), Act::LoadSettings);
}

fn about(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    l.section(smooth_core::APP);
    let u = &st.update;
    let title = format!("{} {}", tr("Version"), Version::own());
    let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
    match (&u.stage, u.newer()) {
        (Stage::Fetching(_) | Stage::Ready, _) => drop(l.row(&title, tr("Fetching the new version"), 0.0)),
        (_, Some(r)) => l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("See what is new"), Act::Open(What::Update)),
        (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
        (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
        (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
        (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
    }
    l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
    l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
    l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf", "#ffffff"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 29.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if *hex == "#ffffff" {
            // It would be lost on light glass.
            l.ui.p.ring(r.cx(), r.cy(), 9.6, 1.0, 1.0, c.faint, c.faint);
        }
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

/// Where a calendar comes from, without what is secret in its address.
fn short_url(u: &str) -> String {
    match u.split_once("://") {
        Some((_, rest)) => format!("{}/…", rest.split('/').next().unwrap_or(rest)),
        None => u.rsplit('\\').next().unwrap_or(u).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::edit::TextBox;

    #[test]
    fn luma_layout_cards_switch_and_keep_exit_visible() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        for (index, &layout) in FusionLayout::ALL.iter().enumerate() {
            assert_eq!(st.cfg.general.fusion, layout);
            let frame = easel.draw(&st, screen(1080.0), (W, H), |ui| draw(ui, Page::General));
            let (viewport, height) = frame.body.unwrap();
            assert!(height <= viewport.h, "the default window must fit the overview");
            let out = easel.draw(&st, screen(1080.0), (viewport.w, viewport.h), |ui| body(ui, Page::General));
            let quit = out.spots.iter().find(|s| matches!(s.act, Act::Quit)).unwrap();
            assert!(quit.r.bottom() <= viewport.h);
            let cards: Vec<_> = out.spots.iter().filter(|s| s.detail == "桌面布局").collect();
            assert_eq!(cards.len(), 4);
            for (card, &target) in cards.iter().zip(FusionLayout::ALL) {
                assert_eq!(card.role, Role::Radio(st.cfg.general.fusion == target));
                assert!(card.r.x >= 0.0 && card.r.right() <= viewport.w);
            }
            let next = (index + 1) % cards.len();
            let Act::Set(apply) = &cards[next].act else { panic!("layout card is inactive") };
            apply(&mut st.cfg);
            st.cfg.for_preview();
            assert_eq!(st.cfg.general.fusion, FusionLayout::ALL[next]);
            assert!(!st.cfg.general.replace_taskbar && !st.cfg.reads_notifications());
        }
    }

    #[test]
    fn luma_startup_switch_only_appears_for_installed_copy_and_preserves_exit() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        let ctx = screen(1080.0);
        let draw_general = |st: &State| easel.draw(st, ctx, (W - NAV, H), |ui| body(ui, Page::General));
        assert!(!draw_general(&st).spots.iter().any(|s| matches!(s.act, Act::Autostart(_))));
        st.installed = true;
        st.cfg.general.classic_island = false;
        for on in [false, true] {
            st.autostart = on;
            let frame = easel.draw(&st, ctx, (W, H), |ui| draw(ui, Page::General));
            let (viewport, height) = frame.body.unwrap();
            assert!(height <= viewport.h);
            let out = easel.draw(&st, ctx, (viewport.w, viewport.h), |ui| body(ui, Page::General));
            let toggle = out.spots.iter().find(|s| s.label == "开机自启动").unwrap();
            let quit = out.spots.iter().find(|s| matches!(s.act, Act::Quit)).unwrap();
            assert!(toggle.role == Role::Toggle(on) && matches!(toggle.act, Act::Autostart(target) if target != on));
            assert!(toggle.r.right() <= quit.r.x && quit.r.bottom() <= viewport.h);
        }
        st.autostart_error = Some("无法更改启动项");
        st.drafts.insert(Field::Find, TextBox::new("开机自启动"));
        let search = draw_general(&st);
        assert_eq!(search.spots.iter().filter(|s| matches!(s.act, Act::Autostart(false)) && s.detail == "无法更改启动项").count(), 1);
        assert!(!search.spots.iter().any(|s| matches!(s.act, Act::Quit)));
        st.installed = false;
        assert!(!draw_general(&st).spots.iter().any(|s| matches!(s.act, Act::Autostart(_))));
    }

    #[test]
    fn luma_overview_controls_are_live_and_searchable() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        let out = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
        assert!(st.cfg.general.classic_island);
        assert!(out.spots.iter().any(|s| s.label == "悬浮横线" && s.role == Role::Radio(true)));
        assert!(out.spots.iter().any(|s| s.label == "AI 用量与历史统计" && s.role == Role::Toggle(false)));
        assert!(out.spots.iter().any(|s| s.label == "启动台靠屏幕左侧" && s.role == Role::Toggle(false)));
        let style = out.spots.iter().find(|s| s.label == "常显胶囊").unwrap();
        let Act::Set(apply) = &style.act else { panic!("capsule style is inactive") };
        apply(&mut st.cfg);
        st.cfg.for_preview();
        assert!(!st.cfg.general.classic_island);
        let frame = easel.draw(&st, screen(1080.0), (W, H), |ui| draw(ui, Page::General));
        let (viewport, height) = frame.body.unwrap();
        assert!(height <= viewport.h, "the capsule overview should still fit");
        let out = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::IslandGap)) && s.value == 0.0));
        st.cfg.general.island_gap = st.cfg.general.island_gap_at(0.6);
        for label in ["靠右", "灵动岛收起时显示 CPU 和内存占用", "AI 用量与历史统计", "启动台靠屏幕左侧"] {
            let spot = out.spots.iter().find(|s| s.label == label).unwrap();
            let Act::Set(apply) = &spot.act else { panic!("setting is inactive") };
            apply(&mut st.cfg);
        }
        st.cfg.for_preview();
        let g = &st.cfg.general;
        assert_eq!((g.island_x, g.island_gap), (1.0, 24.0));
        assert!(!g.show_load && g.show_quota && g.launcher_at_edge);
        st.drafts.insert(Field::Find, TextBox::new("Codex"));
        let results = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
        assert_eq!(results.spots.iter().filter(|s| s.label == "AI 用量与历史统计").count(), 1);
        assert!(results.spots.iter().any(|s| matches!(s.act, Act::Open(What::Settings(Page::Islands)))));
    }

    #[test]
    fn luma_launcher_position_is_indexed_once_and_toggles_from_the_dock_page() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.general.fusion = FusionLayout::Top;
        let label = "启动台靠屏幕左侧";
        let overview = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
        assert!(!overview.spots.iter().any(|s| s.label == label));
        assert!(keys_of(Page::Bar).contains(&"general.launcher_at_edge"));
        let dock = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::Bar));
        let spot = dock.spots.iter().find(|s| s.label == label).unwrap();
        let Act::Set(apply) = &spot.act else { panic!("launcher position is inactive") };
        apply(&mut st.cfg);
        st.cfg.general.fusion = FusionLayout::Split;
        st.drafts.insert(Field::Find, TextBox::new("长按启动台"));
        let results = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
        assert_eq!(results.spots.iter().filter(|s| s.label == label).count(), 1);
        assert!(results.spots.iter().any(|s| s.label == label && s.role == Role::Toggle(true)));
        assert!(results.spots.iter().any(|s| matches!(s.act, Act::Open(What::Settings(Page::Bar)))));
    }

    #[test]
    fn luma_classic_line_has_no_capsule_controls_even_in_search() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        for mode in [FusionLayout::Split, FusionLayout::Top, FusionLayout::Merged] {
            st.cfg.general.fusion = mode;
            for page in [Page::General, Page::Islands] {
                let out = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, page));
                assert!(!out.spots.iter().any(|s| s.detail == "灵动岛位置"));
                assert_eq!(out.spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::IslandGap))), mode != FusionLayout::Merged);
                assert_eq!(out.spots.iter().any(|s| s.label.contains("CPU")), mode == FusionLayout::Merged);
                assert_eq!(out.spots.iter().any(|s| s.label == "悬浮横线"), mode != FusionLayout::Merged);
                assert!(out.spots.iter().any(|s| s.label == "AI 用量与历史统计"));
            }
            st.drafts.insert(Field::Find, TextBox::new("灵动岛位置"));
            let out = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::General));
            assert!(out.spots.is_empty());
            st.drafts.remove(&Field::Find);
        }
    }

    #[test]
    fn luma_top_distance_is_a_single_searchable_slider_on_both_pages() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.general.island_gap = 8.0;
        for mode in [FusionLayout::Split, FusionLayout::Top, FusionLayout::Dock, FusionLayout::Merged] {
            st.cfg.general.fusion = mode;
            let top = matches!(mode, FusionLayout::Split | FusionLayout::Top);
            for (line, value) in [(true, 0.5), (false, 0.2)] {
                st.cfg.general.classic_island = line;
                for (page, find) in [(Page::General, false), (Page::Islands, false), (Page::General, true)] {
                    if find {
                        st.drafts.insert(Field::Find, TextBox::new("顶部距离"));
                    }
                    let out = easel.draw(&st, screen(1080.0), (W - NAV, H), |ui| body(ui, page));
                    let sliders: Vec<_> = out.spots.iter().filter(|s| matches!(s.act, Act::Slide(Slide::IslandGap))).collect();
                    assert_eq!(sliders.len(), usize::from(top));
                    if top {
                        assert_eq!(sliders[0].role, Role::Slider);
                        assert_eq!(sliders[0].label, "顶部距离");
                        assert_eq!(sliders[0].value, value);
                    }
                    st.drafts.remove(&Field::Find);
                }
            }
        }
    }

    #[test]
    fn luma_window_choices_and_badges_survive_preview_settings() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.bar.several = Several::Show;
        st.cfg.bar.previews = Previews::Always;
        st.cfg.bar.badges = false;
        st.cfg.for_preview();
        let draw = |st: &State| easel.draw(st, screen(1080.0), (W - NAV, H), |ui| body(ui, Page::Apps));
        let out = draw(&st);
        assert!(out.spots.iter().any(|s| s.label == "预览全部" && s.role == Role::Radio(true)));
        assert!(out.spots.iter().any(|s| s.label == "始终" && s.role == Role::Radio(true)));
        for label in ["仅多窗口", "消息红点", "独立图标"] {
            let spot = out.spots.iter().find(|s| s.label == label).unwrap();
            let Act::Set(apply) = &spot.act else { panic!("setting is inactive") };
            apply(&mut st.cfg);
        }
        st.cfg.for_preview();
        assert_eq!(st.cfg.bar.several, Several::Apart);
        assert_eq!(st.cfg.bar.previews, Previews::Several);
        assert!(st.cfg.bar.badges && !st.cfg.reads_notifications());
        let separate = draw(&st);
        assert!(!separate.spots.iter().any(|s| s.detail == "悬停预览"));
        let show = separate.spots.iter().find(|s| s.label == "预览全部").unwrap();
        let Act::Set(apply) = &show.act else { panic!("grouping is inactive") };
        apply(&mut st.cfg);
        st.cfg.for_preview();
        assert!(draw(&st).spots.iter().any(|s| s.label == "仅多窗口" && s.role == Role::Radio(true)));
        st.drafts.insert(Field::Find, TextBox::new("消息红点"));
        assert!(draw(&st).spots.iter().any(|s| s.label == "消息红点" && s.role == Role::Toggle(true)));
    }

    #[test]
    fn preview_settings_keep_hidden_actions_out_of_navigation_and_search() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(1080.0);
        let nav = easel.draw(&st, ctx, (W, H), |ui| draw(ui, Page::Privacy));
        let pages = nav.spots.into_iter().filter_map(|s| if let Act::Open(What::Settings(p)) = s.act { Some(p) } else { None }).collect::<Vec<_>>();
        assert_eq!(pages, [Page::General, Page::Look, Page::Bar, Page::Islands, Page::Apps, Page::Music, Page::Ai, Page::Home, Page::Search, Page::About]);
        let fallback = easel.draw(&st, ctx, (W - NAV, H), |ui| body(ui, Page::About));
        assert!(fallback.spots.iter().any(|s| matches!(s.act, Act::Quit)));
        assert!(at_rest().iter().all(|(r, _)| *r != AtRest::Weather));
        for query in ["Install Smooth", "Start with Windows", "Replace the taskbar", "Keep space for the bar", "Search the web with", "AI limits", "Notifications"] {
            st.drafts.insert(Field::Find, TextBox::new(query));
            let results = easel.draw(&st, ctx, (W - NAV, H), |ui| body(ui, Page::General));
            assert!(results.spots.is_empty(), "{query}");
        }
        st.drafts.insert(Field::Find, TextBox::new("Theme"));
        let results = easel.draw(&st, ctx, (W - NAV, H), |ui| body(ui, Page::General));
        assert!(results.spots.iter().any(|s| matches!(s.act, Act::Open(What::Settings(Page::Look)))));
    }

    #[test]
    fn every_setting_is_on_one_page_or_stays_when_all_start_over() {
        // What people have put together themselves, or what is not on a page at all.
        let stays = [
            "general.name",
            "general.smart_immersion",
            "general.welcomed",
            "general.music_dock_x",
            "general.music_global_pos",
            "bar.honor_tray_seeded",
            "general.dock_rules",
            "general.input_status",
            "general.desktop_corner",
            "general.recent_items",
            "games.exes",
            "bar.pins",
            "bar.start_pins",
            "bar.hidden_apps",
            "bar.always_show",
            "bar.icons",
            "bar.profiles",
            "bar.tray_pins",
            "bar.tray_order",
            "bar.by_tray",
            "bar.tray_hidden",
            "pill.words",
            "pill.quiet",
            "search.own",
            "search.hidden",
            "alerts.muted",
            "alerts.no_flash",
            "weather.town",
            "feeds.github",
            "feeds.calendars",
            "ai.sources",
            "ai.accounts",
        ];
        let on_pages = reset(Page::About).1;
        let mut all: Vec<&str> = on_pages.iter().chain(&stays).copied().collect();
        all.sort();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "twice: {all:?}");
        let first = serde_json::to_value(Config::default()).unwrap();
        for (section, keys) in first.as_object().unwrap() {
            for key in keys.as_object().unwrap().keys() {
                let name = format!("{section}.{key}");
                assert!(all.contains(&name.as_str()), "{name} is on no page, see keys_of");
            }
        }
        // A key that was renamed would not be reset any more.
        for name in on_pages {
            let (section, key) = name.split_once('.').unwrap();
            assert!(!first[section][key].is_null(), "{name}");
        }
    }
}
