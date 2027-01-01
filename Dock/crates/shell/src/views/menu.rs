//! Right-click menus.
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::config::{AtRest, Bar, Calendar, Config, DateShows, Detail, Engine};
use smooth_core::i18n::tr;
use smooth_core::removal::{self, Remove};
use smooth_core::start::Tile;
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};
use smooth_platform::stats::{may_end, Process};
use smooth_platform::util;

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// And one below it that says more.
const NOTE: char = '\u{1}';
const NOTE_H: f32 = 22.0;
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
pub fn ending(st: &State, p: &Process) -> String {
    tr("End {}?").replace("{}", &st.app_name(&p.exe))
}
/// What can be done with a program from a list of the hungriest: nothing with most of what belongs to Windows.
pub fn program(p: &Process) -> Option<Act> {
    p.exe.contains('\\').then(|| Act::Open(What::Menu(Menu::Program(p.clone()))))
}
fn items(st: &State, ctx: Ctx, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true });
    let says = |glyph, label| Some(Item { glyph, label, act: Act::None, bad: false });
    match m {
        Menu::App(id) | Menu::One(id, _) => {
            let windows = st.windows_on(id, ctx.monitor).len();
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::App(id.clone()))];
            if windows > 1 {
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if st.pins().iter().any(|p| p == id) { i(g::UNPIN, "从 Dock 取消固定", Act::Unpin(id.clone())) } else { i(g::PIN, "固定到 Dock", Act::Pin(id.clone())) });
            v.push(i(g::HIDE, "在 Dock 中隐藏", Act::HideApp(id.clone())));
            if st.cfg.bar.jumps {
                let recent: Vec<_> = st.jumps.iter().flat_map(|g| &g.jumps).filter(|j| j.exe.is_empty() && !j.label.is_empty()).take(5).collect();
                if !recent.is_empty() {
                    v.extend([None, says(NOTE, "最近使用".into())]);
                    for j in recent {
                        v.push(i(g::FOLDER, &j.label, Act::Recent(j.args.clone())));
                    }
                }
            }
            if !st.close_targets.is_empty() {
                let label = if st.close_targets.len() == 1 { "关闭窗口" } else { "关闭所有窗口" };
                v.push(None);
                v.push(i(g::CLOSE, label, Act::CloseGroup(st.close_targets.clone())));
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Launch(id.clone()))];
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            let start = st.start_pins();
            if let Some(f) = st.start_folder().filter(|f| f.apps.contains(id)) {
                v.push(i(g::BACK, tr("Move out of folder"), Act::MoveOut(f.id, id.clone())));
            } else if let Some(next) = start.neighbour(id) {
                // What dragging does, for the keyboard.
                v.extend(start.folders().take(4).map(|f| i(g::FOLDER, &tr("Move to {}").replacen("{}", &f.name, 1), Act::Group(id.clone(), Tile::Folder(f.id)))));
                v.push(i(g::ADD, &tr("New folder with {}").replacen("{}", &st.app_name(next), 1), Act::Group(id.clone(), Tile::App(next.into()))));
            }
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if st.cfg.search.all_apps && !start.contains(id) {
                let (k, hidden) = (id.clone(), st.cfg.search.hidden.contains(id));
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| if hidden { c.search.hidden.retain(|x| *x != k) } else { c.search.hidden.push(k.clone()) }));
                v.push(if hidden { i(g::APPS, tr("Show again"), act) } else { i(g::HIDE, tr("Hide from Start"), act) });
            }
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Letters => vec![],
        Menu::StartFolder(id) => {
            vec![i(g::FOLDER, tr("Open folder"), Act::StartTile(smooth_core::start::Tile::Folder(*id))), i(g::EDIT, tr("Rename"), Act::EditFolder(*id)), i(g::APPS, tr("Ungroup"), Act::Ungroup(*id))]
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::Program(p) => {
            let mut v = vec![i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.exe.clone()))];
            if may_end(p) {
                v.extend([None, bad(g::STOP, tr("End task"), Act::Open(What::Menu(Menu::End(p.clone()))))]);
            }
            v
        }
        Menu::Reset(p) => {
            let (what, keys) = super::settings::reset(*p);
            let does = Act::Set(std::rc::Rc::new(move |c| *c = c.reset(&keys)));
            vec![says(QUESTION, what.into()), says(NOTE, tr("What you pinned, hid or named stays").into()), None, bad(g::RESTART, tr("Reset"), does), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::End(p) => {
            let lost = says(NOTE, tr("What is not saved in it is lost").into());
            vec![says(QUESTION, ending(st, p)), lost, None, bad(g::STOP, tr("End task"), Act::EndProgram(p.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::File(path) => {
            let mut v = vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))];
            // The search finds files that are on no list.
            if st.recent.iter().any(|r| r.1.eq_ignore_ascii_case(path)) {
                v.extend([None, i(g::CLOSE, tr("Remove from the list"), Act::Unlist(path.clone()))]);
            }
            v
        }
        Menu::Bar => {
            let mut rows = vec![
                i(g::SETTINGS, "LumaDeck 设置", Act::Open(What::Settings(Page::General))),
                i(g::APPS, "应用启动台", Act::Open(What::Start)),
                i(g::HOME, "LumaDeck 主页", Act::Open(What::Home)),
                i(g::SPEED, "任务管理器", Act::TaskManager),
                None,
                i(if st.smart_requested { g::CHECK } else { NONE }, if st.smart_failed { "智能沉浸模式（重试）" } else { "智能沉浸模式" }, Act::SmartDock),
                None,
            ];
            if st.trial_toggle {
                rows.push(i(g::BAR, if st.native_visible { "收起 Windows 任务栏" } else { "临时显示 Windows 任务栏" }, Act::ShowTaskbar));
            }
            rows.push(i(g::CLOSE, "退出 LumaDeck", Act::Quit));
            rows
        }
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Calendar => {
            let line = |of: Calendar| {
                i(if st.cfg.general.calendar == of { g::CHECK } else { NONE }, super::settings::calendar_name(of), Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.calendar = of)))
            };
            Calendar::MAIN.map(line).into()
        }
        Menu::SecondCalendar => {
            let line = |of: Calendar| {
                i(
                    if st.cfg.general.second_calendar == of { g::CHECK } else { NONE },
                    super::settings::calendar_name(of),
                    Act::Set(std::rc::Rc::new(move |c: &mut Config| c.general.second_calendar = of)),
                )
            };
            Calendar::ALL.iter().filter(|of| **of != st.cfg.general.calendar).map(|of| line(*of)).collect()
        }
        Menu::Fonts => {
            let now = st.cfg.look.font.as_str();
            let line = |font: &str, label: &str| {
                let chosen = font.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut Config| c.look.font = chosen.clone()));
                i(if now.eq_ignore_ascii_case(font) { g::CHECK } else { NONE }, label, act)
            };
            // The one in use comes first, even if it is not installed any more.
            let used = Some(now).filter(|n| !n.is_empty()).map(|n| line(n, n));
            let others = st.fonts.iter().filter(|f| !f.eq_ignore_ascii_case(now)).map(|f| line(f, f));
            [line("", tr("Like Windows"))].into_iter().chain(used).chain([None]).chain(others).collect()
        }
        Menu::Engine => {
            let now = st.cfg.search.engine;
            let line = |e: Engine, label: &str| i(if now == e { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c: &mut Config| c.search.engine = e)));
            Engine::KNOWN.iter().map(|k| line(k.0, k.1)).chain([None, line(Engine::Own, tr("Another one"))]).collect()
        }
        Menu::System => {
            let tools = ["Installed apps", "Power options", "Event Viewer", "About this PC", "Device Manager", "Network connections", "Disk Management", "Computer Management"];
            let mut v: Vec<_> = tools.into_iter().filter_map(search::tool).map(|(glyph, label, act)| i(glyph, label, act)).collect();
            v.extend([
                i(g::CODE, tr("Terminal"), Act::Terminal(false)),
                i(g::SHIELD, tr("Terminal (Admin)"), Act::Terminal(true)),
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url(util::system("taskmgr.exe"))),
                i(g::SETTINGS, tr("Windows settings"), Act::Url("ms-settings:".into())),
                i(g::FOLDER, tr("File Explorer"), Act::Url(util::files())),
                i(g::SEARCH, tr("Search"), Act::Open(What::Start)),
                i(g::WINDOW, tr("Run"), Act::RunDialog),
                None,
                i(g::POWER, tr("Shut down or sign out"), Act::Open(What::Menu(Menu::Power))),
                i(g::HIDE, tr("Show desktop"), Act::ShowDesktop),
            ]);
            v
        }
        Menu::Screens => {
            let now = st.only().map(|d| &d.key);
            let line = |key: Option<&String>, label: &str| i(if now == key { g::CHECK } else { NONE }, label, Act::Only(key.cloned()));
            [line(None, tr("All screens"))].into_iter().chain(st.choice().iter().map(|d| line(Some(&d.key), &d.name))).collect()
        }
        Menu::Date => {
            let line = |d: DateShows| {
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.status.date = d));
                i(if st.cfg.status.date == d { g::CHECK } else { NONE }, &super::settings::date_name(st, d), act)
            };
            DateShows::ALL.iter().map(|d| line(*d)).collect()
        }
        Menu::RemoveDisk(d) => {
            if st.drives.iter().any(|now| now.same(d)) && !st.ejecting.contains(&d.number) {
                vec![says(QUESTION, format!("安全弹出 {}？", d.name())), i(g::USB, "确认弹出", Act::Eject(d.number)), i(g::CLOSE, "取消", Act::None)]
            } else {
                vec![says(QUESTION, "设备已变化，请重新选择".into()), i(g::CLOSE, "关闭", Act::None)]
            }
        }
        Menu::Keyboard => {
            let now = &st.keyboard;
            let mut v: Vec<_> = now.layouts.iter().map(|l| i(if l.id == now.id { g::CHECK } else { NONE }, &l.name, Act::Keyboard(l.id))).collect();
            if now.id & 0x3ff == 4 {
                v.push(i(g::CHECK, "切换中英文", Act::SwitchInput));
            }
            v.extend([None, i(g::SETTINGS, "语言和键盘设置", Act::Url("ms-settings:regionlanguage".into()))]);
            v
        }
        Menu::AtRest => {
            let now = st.cfg.pill.at_rest;
            let line = |(which, label): (AtRest, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.pill.at_rest = which)));
            super::settings::at_rest().map(line).into()
        }
        Menu::Desktops => {
            let desks = &st.desks;
            let mut v: Vec<_> = (0..desks.all.len()).map(|n| i(if n == desks.shown { g::CHECK } else { NONE }, &super::bar::desk_name(st, n), Act::Desktop(n))).collect();
            v.extend([None, i(g::ADD, tr("New desktop"), Act::NewDesktop)]);
            if desks.all.len() > 1 {
                v.push(i(g::CLOSE, tr("Close desktop"), Act::CloseDesktop));
            }
            v.extend([i(g::TASK_VIEW, tr("Task View"), Act::TaskView), None, i(g::ISLANDS, tr("What is on the bar"), Act::Open(What::Settings(Page::Islands)))]);
            v
        }
        Menu::Drive => {
            let bar = &st.cfg.bar;
            let line = |to: String, label: &str, now| i(if now { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.drive = to.clone())));
            let shown = bar.drives(&st.stats.disks, |d| d.letter);
            let all = bar.drive == Bar::ALL_DRIVES;
            let mut v: Vec<_> = st.stats.disks.iter().map(|d| line(d.letter.into(), &d.name(), !all && shown.contains(d))).collect();
            v.push(line(Bar::ALL_DRIVES.into(), tr("All together"), all));
            v
        }
        Menu::RecycleBin => {
            vec![i(g::FOLDER, tr("Open"), Act::Url(super::bar::BIN.into())), None, bad(g::DELETE, tr("Empty Recycle Bin"), Act::EmptyRecycleBin)]
        }
        Menu::Adapter => {
            let now = &st.cfg.bar.adapter;
            let line = |id: &str, label: &str| {
                let to = id.to_string();
                i(if now == id { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.adapter = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.adapters.iter().map(|a| line(&a.id, &a.name))).collect()
        }
        Menu::Card => {
            let now = &st.cfg.bar.card;
            let line = |to: &str, label: &str| {
                let to = to.to_string();
                i(if *now == to { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.bar.card = to.clone())))
            };
            std::iter::once(line("", tr("Automatic"))).chain(st.cards().iter().map(|c| line(c, c))).collect()
        }
        Menu::Limits => {
            let now = st.cfg.ai.detail;
            let line = |(which, label): (Detail, &str)| i(if now == which { g::CHECK } else { NONE }, label, Act::Set(std::rc::Rc::new(move |c| c.ai.detail = which)));
            super::settings::details().map(line).into()
        }
        Menu::Power => {
            let mut v = vec![i(g::LOCK, "锁定", Act::Session(Session::Lock)), i(g::MOON, "睡眠", Act::Session(Session::Sleep))];
            if st.can_hibernate {
                v.push(i(g::HIBERNATE, "休眠", Act::Session(Session::Hibernate)));
            }
            v.extend([None, i(g::RESTART, "重启", Act::Session(Session::Restart)), i(g::POWER, "关机", Act::Session(Session::ShutDown))]);
            v
        }
        Menu::ConfirmPower(action, opened) => {
            let (glyph, title, confirm) = match action {
                Session::Restart => (g::RESTART, "要重启电脑吗？", "确认重启"),
                Session::ShutDown => (g::POWER, "要关闭电脑吗？", "确认关机"),
                _ => return vec![i(g::CLOSE, "取消", Act::None)],
            };
            vec![says(QUESTION, title.into()), says(NOTE, "请先保存正在编辑的文件。".into()), None, i(g::CLOSE, "取消", Act::None), bad(glyph, confirm, Act::ConfirmSession(*action, *opened))]
        }
        Menu::PowerError => vec![says(QUESTION, "Windows 未能执行该操作".into()), i(g::CLOSE, "关闭", Act::None)],
        Menu::Background(uid, target) => {
            let Some((index, icon)) = st.tray.iter().enumerate().find(|(_, i)| i.uid == *uid && i.available()) else {
                return vec![says(QUESTION, "应用已离开托盘".into()), i(g::CLOSE, "关闭", Act::None)];
            };
            let mut lines = vec![says(QUESTION, icon.tip.clone())];
            if !icon.pin_key.is_empty() {
                let key = icon.pin_key.clone();
                let pinned = st.cfg.bar.tray_pins.iter().any(|p| tray_order_key(p) == tray_order_key(&key));
                let drag = TrayDrag { key, pinned, to: if pinned { smooth_core::config::TrayDrop::Out } else { smooth_core::config::TrayDrop::Pin(None) } };
                lines.push(i(g::PIN, if pinned { "取消固定到状态栏" } else { "固定到状态栏" }, Act::Set(std::rc::Rc::new(move |cfg| drag.local_pin(&mut cfg.bar)))));
            }
            if smooth_platform::tray::is_accessible(icon) || st.tray_app(index).is_some() {
                lines.push(i(g::WINDOW, "打开应用", Act::OpenBackground(*uid)));
            }
            if smooth_platform::tray::has_overflow() {
                lines.push(i(g::UP, "打开 Windows 托盘", Act::NativeOverflow(*uid)));
            }
            if let Some(target) = target {
                lines.push(i(g::CLOSE, if target.explicit() { "退出应用" } else { "请求退出应用" }, Act::ExitBackground(*uid)));
                if !target.explicit() {
                    lines.push(says(NOTE, "应用可能按自身设置收回托盘".into()));
                }
            } else {
                lines.push(says(NOTE, "请在应用内选择退出".into()));
            }
            lines
        }
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone())), i(g::HIDE, tr("Hide this icon"), super::quick::toggle_hidden(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Sender(id, flash) => {
            let mut v = vec![i(if st.cfg.alerts.muted.contains(id) { g::CHECK } else { g::MUTE }, &tr("Keep {} quiet").replace("{}", &st.app_name(id)), Act::Hush(id.clone(), false))];
            if *flash {
                v.push(i(g::HIDE, tr("Ignore when it flashes"), Act::Hush(id.clone(), true)));
            }
            v
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.color().is_some() => v.extend(x.color().into_iter().flat_map(|c| [c.css_rgb(), c.css_hsl()]).map(|t| i(g::COPY, &t, Act::Copy(t.clone())))),
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))]);
                    if st.reads == Some(true) {
                        v.push(i(g::TEXT, tr("Copy the text in it"), Act::Words(p.clone())));
                    }
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

/// The letters stand in rows, so that they are close to each other.
const LETTER: f32 = 38.0;
const LETTERS: usize = 7;

fn letters(ui: &mut Ui) {
    let mut a = ui.p.area().inset(7.0, 7.0);
    let all = crate::views::start::letters(ui.st);
    for row in all.chunks(LETTERS) {
        let mut line = a.cut_top(LETTER);
        for (l, _) in row {
            let (r, l) = (line.cut_left(LETTER), l.to_string());
            ui.spot(r.inset(1.0, 1.0), &l, 11.0, Act::Letter(l.chars().next().unwrap_or_default()));
            ui.center(&l, r, 14.0, 600, ui.c.text);
        }
    }
}

/// So much of a list without end is seen at once. The half row says that there is more.
const SEEN: f32 = 10.5 * ROW;
fn scrolls(m: &Menu) -> bool {
    *m == Menu::Fonts
}
/// The languages are read down one column after the other, so that all of them are seen at once.
fn columns(m: &Menu) -> usize {
    match m {
        Menu::Language => 3,
        _ => 1,
    }
}
fn tall(i: &Option<Item>, row: f32) -> f32 {
    match i {
        None => GAP,
        Some(i) if i.glyph == NOTE => NOTE_H,
        Some(_) => row,
    }
}
fn height(items: &[Option<Item>], row: f32) -> f32 {
    items.iter().map(|i| tall(i, row)).sum()
}
/// Less where a long menu would not fit above the bar otherwise.
fn row_height(ctx: Ctx, items: &[Option<Item>]) -> f32 {
    let rows = items.iter().flatten().count().max(1);
    let room = ctx.h - 90.0 - (items.len() - rows) as f32 * GAP;
    (room / rows as f32).floor().clamp(20.0, ROW)
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    if *m == Menu::Letters {
        let n = crate::views::start::letters(st).len().max(1);
        return (n.min(LETTERS) as f32 * LETTER + 14.0, n.div_ceil(LETTERS) as f32 * LETTER + 14.0);
    }
    let v = items(st, ctx, m);
    let w = v.iter().flatten().map(|i| match i.glyph {
        QUESTION => sh.measure(&i.label, 13.0, 600, None).0 - 28.0,
        NOTE => sh.measure(&i.label, 12.0, 400, None).0 - 28.0,
        _ => sh.measure(&i.label, 13.0, 400, None).0,
    });
    let cols = columns(m);
    let w = w.fold(if cols > 1 { 0.0 } else { 120.0 }, f32::max).min(if matches!(m, Menu::App(_)) { 400.0 } else { 320.0 });
    let first = &v[..v.len().div_ceil(cols)];
    let h = if scrolls(m) { height(&v, ROW).min(SEEN) } else { height(first, row_height(ctx, first)) };
    ((w.ceil() + 54.0) * cols as f32 + 14.0, h + 14.0)
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    if *m == Menu::Letters {
        return letters(ui);
    }
    let mut a = ui.p.area().inset(7.0, 7.0);
    let mut items = items(ui.st, ui.ctx, m);
    if scrolls(m) {
        ui.out.body = Some((a, height(&items, ROW)));
        return;
    }
    let (n, w) = (items.len().div_ceil(columns(m)), a.w / columns(m) as f32);
    let row = row_height(ui.ctx, &items[..n]);
    while !items.is_empty() {
        let rest = items.split_off(n.min(items.len()));
        rows(ui, a.cut_left(w), std::mem::replace(&mut items, rest), row);
    }
}
/// The rows of a menu that scrolls.
pub fn body(ui: &mut Ui, m: &Menu) {
    rows(ui, ui.p.area(), items(ui.st, ui.ctx, m), ROW);
}
fn rows(ui: &mut Ui, mut a: Rect, items: Vec<Option<Item>>, row: f32) {
    let c = ui.c;
    for i in items {
        let r = a.cut_top(tall(&i, row));
        let Some(i) = i else {
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        if i.glyph == NOTE {
            ui.text(&i.label, rect(r.x + 11.0, r.y - 5.0, r.w - 22.0, 18.0), 12.0, 400, c.dim);
            continue;
        }
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        ui.spot(r, &i.label, 11.0, i.act);
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn with_windows() -> State {
        use smooth_platform::wins::Win;
        let mut st = crate::ui::tests::state();
        for (hwnd, id, pid) in [(1, "Notes", 8), (2, "Notes", 8), (3, "Other", 8), (4, "Notes", 0), (5, "Notes", 9)] {
            st.owner.insert(hwnd, id.into());
            st.wins.push(Win { hwnd, pid, title: "Untitled".into(), exe: id.into(), aumid: String::new(), minimized: hwnd == 1, monitor: 0 });
        }
        st.away.push(5);
        st
    }

    #[test]
    fn luma_tray_backup_never_offers_a_force_quit_or_targets_a_replacement() {
        let mut st = with_windows();
        let ctx = crate::ui::tests::screen(1080.);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.uid = 87;
        icon.tip = "Fixture".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let m = Menu::Background(87, None);
        let labels = |st: &State| items(st, ctx, &m).into_iter().flatten().map(|i| i.label).collect::<Vec<_>>();
        assert_eq!(labels(&st), ["Fixture", "请在应用内选择退出"]);
        st.tray[0].uid = 88;
        assert_eq!(labels(&st), ["应用已离开托盘", "关闭"]);
    }
    #[test]
    fn luma_removal_requires_current_device_and_recent_items_never_run_commands() {
        let mut st = with_windows();
        let ctx = crate::ui::tests::screen(1080.);
        let d = smooth_platform::drives::Drive { identity: "original".into(), number: 7, disks: vec![] };
        st.drives.push(d.clone());
        let m = Menu::RemoveDisk(d);
        assert!(items(&st, ctx, &m).iter().flatten().any(|i| matches!(i.act, Act::Eject(7))));
        st.drives[0].identity = "replaced".into();
        assert!(!items(&st, ctx, &m).iter().flatten().any(|i| matches!(i.act, Act::Eject(_))));
        let m = Menu::App("Notes".into());
        let mut docs = smooth_core::jumps::documents(vec![r"C:\A\Report.pdf".into(), r"C:\B\Report.pdf".into()]);
        docs.push(smooth_core::jumps::Jump { label: "Other".into(), exe: "program.exe".into(), args: "/exit".into() });
        st.jumps = vec![smooth_core::jumps::Group { title: "recent".into(), jumps: docs }];
        st.cfg.bar.jumps = true;
        let rows = items(&st, ctx, &m);
        let recent: Vec<_> = rows.iter().flatten().filter(|i| matches!(i.act, Act::Recent(_))).collect();
        assert_eq!(recent.len(), 2);
        assert_ne!(recent[0].label, recent[1].label);
        st.cfg.bar.jumps = false;
        assert!(!items(&st, ctx, &m).iter().flatten().any(|i| matches!(i.act, Act::Recent(_))));
        assert!(items(&st, ctx, &Menu::Bar).iter().flatten().any(|i| matches!(i.act, Act::TaskManager)));
    }

    #[test]
    fn luma_close_menu_matches_the_icon_scope_and_has_a_separate_last_row() {
        let mut st = with_windows();
        let ctx = crate::ui::tests::screen(1080.0);
        for (m, label, expected) in
            [(Menu::App("Notes".into()), "关闭所有窗口", vec![(1, 8), (2, 8)]), (Menu::One("Notes".into(), 1), "关闭窗口", vec![(1, 8)]), (Menu::App("Other".into()), "关闭窗口", vec![(3, 8)])]
        {
            st.close_targets = st.menu_close_targets(&m, ctx.monitor);
            let rows = items(&st, ctx, &m);
            assert!(rows[rows.len() - 2].is_none());
            let last = rows.last().unwrap().as_ref().unwrap();
            assert_eq!(last.label, label);
            assert!(matches!(&last.act, Act::CloseGroup(targets) if *targets == expected));
        }
        for m in [Menu::App("Not running".into()), Menu::One("Notes".into(), 3), Menu::One("Notes".into(), 5), Menu::Bar] {
            st.close_targets = st.menu_close_targets(&m, ctx.monitor);
            assert!(st.close_targets.is_empty());
            assert!(items(&st, ctx, &m).iter().flatten().all(|item| !matches!(item.act, Act::CloseGroup(_))));
        }
    }

    #[test]
    fn luma_close_menu_never_retargets_a_reused_handle_or_late_window() {
        let mut st = with_windows();
        let m = Menu::App("Notes".into());
        st.close_targets = st.menu_close_targets(&m, 0);
        st.wins[0].pid = 7;
        st.wins[1].title = "Renamed".into();
        st.away.clear();
        assert_eq!(st.remaining_close_targets(&m, 0), [(2, 8)]);
        st.owner.insert(2, "Other".into());
        assert!(st.remaining_close_targets(&m, 0).is_empty());
    }

    #[test]
    fn luma_power_menu_actions_and_confirmation_labels() {
        let mut st = crate::ui::tests::state();
        let ctx = crate::ui::tests::screen(1080.0);
        for hibernate in [false, true] {
            st.can_hibernate = hibernate;
            let v = items(&st, ctx, &Menu::Power);
            let labels: Vec<_> = v.iter().flatten().map(|i| i.label.as_str()).collect();
            if hibernate {
                assert_eq!(labels, ["锁定", "睡眠", "休眠", "重启", "关机"]);
            } else {
                assert_eq!(labels, ["锁定", "睡眠", "重启", "关机"]);
            }
            for (action, title) in [(Session::Restart, "确认重启"), (Session::ShutDown, "确认关机")] {
                let time = std::time::Instant::now();
                let question = items(&st, ctx, &Menu::ConfirmPower(action, time));
                let mut choices = question.iter().flatten().filter(|i| !matches!(i.glyph, QUESTION | NOTE));
                let cancel = choices.next().unwrap();
                assert!(cancel.label == "取消" && matches!(cancel.act, Act::None));
                let accept = choices.next().unwrap();
                assert!(accept.bad && accept.label == title && matches!(accept.act, Act::ConfirmSession(a, t) if a == action && t == time));
                assert!(choices.next().is_none());
            }
        }
    }

    #[test]
    fn luma_bar_menu_only_offers_safe_local_actions() {
        let st = crate::ui::tests::state();
        let rows = items(&st, crate::ui::tests::screen(1080.0), &Menu::Bar);
        let home = rows.iter().flatten().find(|item| matches!(item.act, Act::Open(What::Home))).unwrap();
        assert_eq!(home.label, "LumaDeck 主页");
        assert_eq!(home.glyph, g::HOME);
        let actions: Vec<_> = rows.into_iter().map(|row| row.map(|item| item.act)).collect();
        assert!(matches!(
            &actions[..],
            [Some(Act::Open(What::Settings(Page::General))), Some(Act::Open(What::Start)), Some(Act::Open(What::Home)), Some(Act::TaskManager), None, Some(Act::SmartDock), None, Some(Act::Quit)]
        ));
    }
    #[test]
    fn luma_smart_dock_checkmark_is_session_only() {
        let mut st = crate::ui::tests::state();
        for on in [false, true, false] {
            st.smart_requested = on;
            let rows = items(&st, crate::ui::tests::screen(1080.0), &Menu::Bar);
            let smart = rows.iter().flatten().find(|item| matches!(item.act, Act::SmartDock)).unwrap();
            assert_eq!(smart.label, "智能沉浸模式");
            assert_eq!(smart.glyph == g::CHECK, on);
        }
    }
    #[test]
    fn luma_taskbar_recovery_only_in_trial_context_menu() {
        let mut st = crate::ui::tests::state();
        st.trial_toggle = true;
        for visible in [true, false] {
            st.native_visible = visible;
            let options = items(&st, crate::ui::tests::screen(1080.0), &Menu::Bar);
            let item = options.iter().flatten().find(|x| matches!(x.act, Act::ShowTaskbar)).unwrap();
            assert_eq!(item.label.starts_with("收起"), visible);
        }
    }
    #[test]
    fn luma_bar_menu_has_no_layout_or_power_shortcuts_in_any_layout() {
        use smooth_core::config::FusionLayout::*;
        let mut st = crate::ui::tests::state();
        for layout in [Split, Top, Dock, Merged] {
            st.cfg.general.fusion = layout;
            for classic in [true, false] {
                st.cfg.general.classic_island = classic;
                let choices = items(&st, crate::ui::tests::screen(1080.0), &Menu::Bar);
                let labels: Vec<_> = choices.iter().flatten().map(|i| i.label.as_str()).collect();
                assert_eq!(labels, ["LumaDeck 设置", "应用启动台", "LumaDeck 主页", "任务管理器", "智能沉浸模式", "退出 LumaDeck"]);
            }
        }
    }
    #[test]
    fn the_typeface_in_use_comes_first_and_only_once() {
        let mut st = crate::ui::tests::state();
        st.fonts = ["Arial", "Consolas", "Georgia"].map(String::from).into();
        let mut list = |font: &str| {
            st.cfg.look.font = font.into();
            let all = items(&st, crate::ui::tests::screen(1080.0), &Menu::Fonts);
            let chosen: Vec<_> = all.iter().flatten().filter(|i| i.glyph == g::CHECK).map(|i| i.label.clone()).collect();
            (chosen, all.into_iter().flatten().skip(1).map(|i| i.label).collect::<Vec<_>>())
        };
        assert_eq!(list(""), (vec!["Like Windows".into()], vec!["Arial".into(), "Consolas".into(), "Georgia".into()]));
        assert_eq!(list("georgia"), (vec!["georgia".into()], vec!["georgia".into(), "Arial".into(), "Consolas".into()]));
        assert_eq!(list("Gone").1.len(), 4, "one that is not there any more can be seen and left");
    }
}
