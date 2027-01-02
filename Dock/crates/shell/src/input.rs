//! The mouse and the keyboard.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::drop::Load;
use crate::layout::GAP;
use crate::overlay::{in_the_middle, Panel, Side, Slot};
use crate::state::*;
use crate::surface::{DragIcon, Place, Poke, Pull};
use crate::ui::Role;
use crate::uia::Ask;
use crate::views::topic;
use crate::win::{self, Button, Ev, Touch};
use smooth_compose::reading::starts_rtl;
use smooth_core::config::{Bar, General, Island, TrayDrop, Wheel};
use smooth_core::edit::{Move, TextBox};
use smooth_core::finger::{self, Finger, Lift, Step, Under};
use smooth_core::i18n::tr;
use smooth_core::layout::{drop_at, drop_index, move_item, Item, Seat};
use smooth_core::start::{Drag, Target, Tile};
use smooth_core::{rect, Rect};
use smooth_platform::{keys, power, util, wins};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Titles can change while the mouse is down, and two windows may have the same one.
#[derive(Debug, PartialEq)]
pub enum PressTarget {
    App(String),
    One(String, isize),
    Window(isize, Option<u32>),
    Flash(crate::chat_hint::Flash),
    Ai(crate::ai::Notice),
    Close(isize, Option<u32>),
    CloseGroup(Vec<(isize, u32)>),
    Label(String),
    Recent(String),
    RemoveDisk(u32, String),
}

fn press_target(act: &Act, label: &str, windows: &[wins::Win]) -> PressTarget {
    let pid = |h| windows.iter().find(|w| w.hwnd == h).map(|w| w.pid);
    match act {
        Act::App(id) => PressTarget::App(id.clone()),
        Act::One(id, hwnd) => PressTarget::One(id.clone(), *hwnd),
        Act::Window(hwnd) => PressTarget::Window(*hwnd, pid(*hwnd)),
        Act::OpenFlash(flash) => PressTarget::Flash(*flash),
        Act::OpenAi(n) => PressTarget::Ai(*n),
        Act::CloseWindow(hwnd) => PressTarget::Close(*hwnd, pid(*hwnd)),
        Act::CloseGroup(targets) => PressTarget::CloseGroup(targets.clone()),
        Act::Recent(path) => PressTarget::Recent(path.clone()),
        Act::Open(What::Menu(Menu::RemoveDisk(d))) => PressTarget::RemoveDisk(d.number, d.identity.clone()),
        _ => PressTarget::Label(label.into()),
    }
}

/// What the held mouse button is doing. Screens are given by their input window.
pub enum Grab {
    None,
    /// Pressed on a place; it counts when released on the same one.
    Press {
        win: isize,
        slot: Slot,
        place: Place,
        target: PressTarget,
        button: Button,
        /// Whether Shift was held.
        shift: bool,
        x: f32,
        y: f32,
        drag: Option<String>,
        pin: Option<Tile>,
        /// Only the launcher's grid button can start a two-position drag.
        launcher_since: Option<Instant>,
    },
    /// The slider and its box, and whether it is one of the thick ones.
    Slide(Slide, Rect, bool),
    Text(Field, Slot),
    /// A list by the mark at its edge, and how far down the mark.
    Scroll(Slot, f32),
    /// An app being moved along the bar, by its picture.
    App(String, isize),
    /// A launcher follows the mouse without rearranging the app row.
    Launcher {
        win: isize,
        grip: f32,
    },
    /// An exchange inside our tray popup. It never drags a Windows icon.
    Tray(isize),
    /// A tile of Start, and its picture once it moves.
    Start {
        win: isize,
        slot: Slot,
        icon: Option<DragIcon>,
    },
    /// Pressed on an island where it has no button.
    Rim(Island, f32, f32),
    /// An island being moved, and how far from its middle it is held.
    Island(Island, f32),
    /// Pressed beside the switcher, which is gone. Whoever lies there is not to get the release alone.
    Beside,
    DesktopCorner(isize),
    /// The settings, taken where there is nothing to click: where the pointer was, and how far from the middle they were.
    Sheet((f32, f32), (f32, f32)),
}

/// Where something from another program can go when it rests on something of the bar.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reach {
    Tray(u32),
    Window(isize),
    /// First something has to be chosen there: one of the windows of an app, or an app that had no room on the bar.
    Panel(What),
    Desktop,
}
fn reach(st: &State, monitor: isize, slot: Slot, act: &Act) -> Option<Reach> {
    match (slot, act) {
        (Slot::Bar(_) | Slot::Pop, Act::App(id)) => match st.windows_on(id, monitor)[..] {
            [] => {
                let client = st.chat_client(id)?;
                st.tray.iter().find(|i| i.available() && smooth_platform::tray::chat_kind(i) == Some(client)).map(|i| Reach::Tray(i.uid))
            }
            [w] => Some(Reach::Window(w.hwnd)),
            _ => Some(Reach::Panel(What::Windows(id.clone()))),
        },
        (Slot::Bar(_), Act::Toggle(w @ What::Widget(Island::Apps))) => Some(Reach::Panel(w.clone())),
        (Slot::Bar(_), Act::ShowDesktop) => Some(Reach::Desktop),
        (Slot::Pop, Act::Window(w)) | (Slot::Bar(_) | Slot::Pop, Act::One(_, w)) => Some(Reach::Window(*w)),
        _ => None,
    }
}

/// A finger, and what it came down on.
pub struct Touching {
    win: isize,
    finger: Finger,
    /// Where it came down, in pixels of the desktop.
    from: (i32, i32),
    on: Option<(Slot, Option<Place>)>,
    /// What it came down on is shown pressed.
    felt: bool,
}
/// How long what a finger has called stays without another touch: the bar from the edge, a panel that takes no keyboard.
pub const RESTS: Duration = Duration::from_secs(4);

/// Pointer travel that turns a click into a drag.
const APP_DRAG: f32 = 5.0;
const LAUNCHER_HOLD: Duration = Duration::from_millis(300);

fn launcher_drag(held: Duration, dx: f32) -> bool {
    held >= LAUNCHER_HOLD && dx.abs() > APP_DRAG
}
/// How long an app rests on another one before the folder of the two shows.
const GROUP_DELAY: u64 = 220;
const ISLAND_DRAG: f32 = 9.0;
/// How long the pill shows the volume or the brightness.
const LEVEL: Duration = Duration::from_millis(1500);

impl App {
    pub(crate) fn index(&self, win: isize) -> Option<usize> {
        self.screens.iter().position(|s| s.input == win)
    }

    pub fn input(&mut self, e: Ev) {
        match e {
            // The pointer has not moved then, only what is under it.
            Ev::Move(..) | Ev::Leave(_) if self.finger.is_some() => {}
            Ev::Move(h, x, y) => {
                self.touched = None;
                self.moved(h, x, y)
            }
            Ev::Leave(h) => {
                if self.st.smart_dock {
                    if self.revealed.is_some() {
                        self.after(Tick::Look, 220);
                    } else if !self.index(h).is_some_and(|n| self.at_edge(&self.screens[n])) {
                        // A changing input region can post a leave while the pointer is
                        // still at the edge. Check its position again at the deadline.
                        self.cancel(Tick::Reveal);
                    }
                }
                // On an inactive fixture desktop Windows immediately reports a leave.
                // The fixture sends explicit moves outside to dismiss hover previews.
                if matches!(self.grab, Grab::None) && !self.run.hands_off && !self.quick_fixture() && !self.dropping {
                    if let Some(n) = self.index(h) {
                        self.point(n, None);
                    }
                }
            }
            Ev::Press(h, b, x, y) => self.press(h, b, x, y),
            Ev::Release(h, b, x, y) => self.release(h, b, x, y),
            // Letting go ourselves also reports this, perhaps after the next press.
            Ev::Lost if !win::captured() => self.let_go(),
            Ev::Wheel(h, d, x, y) => self.wheel(h, d, x, y),
            Ev::Touch(h, t, x, y) => self.touch(h, t, x, y),
            // Somebody else may use it as well.
            Ev::Keyboard(h, at) if self.keyboard == Some(h) => self.make_room(h, at),
            Ev::Key(k) => self.key_down(k),
            Ev::Char(c) => self.typed(c),
            Ev::Ime(ime) => self.ime(ime),
            _ => {}
        }
    }

    // The mouse.

    /// The pointer moved on screen `n`; if the bar is away, see whether it is being called.
    fn at_the_edge(&mut self, n: usize) {
        // What is full screen has the edge to itself: a video has buttons there, and in a game the
        // pointer goes anywhere without being seen.
        if self.screens[n].side == Side::Here || self.waiting(Tick::Reveal) || self.covered.contains(&self.screens[n].m.id) {
            return;
        }
        // While the bar is away, a panel in the middle of the screen hears the pointer too.
        if !self.at_edge(&self.screens[n]) {
            return;
        }
        if self.st.cfg.bar.edge_glow && !self.st.smart_dock {
            let at = self.screens[n].along(self.last);
            self.screens[n].touched(self.motion, at);
        }
        self.after(Tick::Reveal, if self.st.smart_dock { crate::immersion::DWELL_MS } else { 30 });
    }
    fn moved(&mut self, h: isize, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let pos = (sx, sy);
        self.last = pos;
        if self.switch_cursor.is_some() && pointer_moved(&mut self.switch_cursor, pos) && matches!(self.hover, Some((_, Slot::Sheet, _))) {
            // Re-evaluate hover if a synthetic move already cached the spot under the still cursor.
            self.hover = None;
        }
        self.at_the_edge(n);
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let along = |p: (f32, f32)| self.screens[n].edge.turn(p).0;
        let at = along((x, y));
        match &self.grab {
            Grab::None => {
                self.point(n, Some((x, y)));
            }
            Grab::Press { win, slot, place, x: px, y: py, pin: Some(pin), button: Button::Left, .. } => {
                if *win == h && (x - px).hypot(y - py) > APP_DRAG {
                    let (slot, place, pin) = (*slot, *place, pin.clone());
                    self.hide_tip();
                    self.feel(n, slot, place, None);
                    let icon = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.drag_icon(cx, &pin)).and_then(Result::ok);
                    self.point(n, None);
                    self.st.pin_drag = Drag::new(&self.st.start_pins(), self.st.start_folder, &pin);
                    self.grab = Grab::Start { win: h, slot, icon };
                    self.dirty |= topic::SEARCH;
                    self.drag_pin(n, x, y);
                }
            }
            Grab::Press { win, slot, place, x: px, y: py, drag: Some(key), button: Button::Left, .. }
                if *slot == Slot::Bar(Island::Status) || (*slot == Slot::Pop && matches!(place, Place::Body(_)) && self.panel() == Some(&What::Widget(Island::Tray))) =>
            {
                if *win == h && (x - px).hypot(y - py) > APP_DRAG && !key.is_empty() {
                    let (slot, place, key) = (*slot, *place, key.clone());
                    let pinned = slot == Slot::Bar(Island::Status);
                    self.hide_tip();
                    if pinned {
                        self.squeeze(n, slot, false);
                    }
                    self.feel(n, slot, place, None);
                    self.point(n, None);
                    let icon_idx = self.st.tray.iter().position(|i| i.available() && i.pin_key == key);
                    self.st.tray_drag = Some(TrayDrag { key, pinned, to: TrayDrop::Keep });
                    self.grab = Grab::Tray(h);
                    if let Some(idx) = icon_idx {
                        self.screens[n].start_tray_drag(&self.st, self.motion, idx, x, y);
                    }
                    self.dirty |= topic::TRAY;
                    self.drag_tray(n, x, y);
                }
            }
            Grab::Press { win, slot, place, x: px, launcher_since: Some(since), .. } => {
                if *win == h && launcher_drag(since.elapsed(), x - px) && self.screens[n].side == Side::Here && !self.st.cfg.bar.locked {
                    let Some(r) = self.screens[n].island(Island::Launcher) else { return };
                    let (slot, place, grip) = (*slot, *place, px - r.cx());
                    self.hide_tip();
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                    self.point(n, None);
                    if self.panel().is_some() {
                        self.close(false);
                    }
                    self.grab = Grab::Launcher { win: h, grip };
                    self.drag_launcher(n, x - grip);
                }
            }
            Grab::Press { slot, place, x: px, y: py, drag, button, .. } => {
                let far = (x - px).hypot(y - py);
                if *button != Button::Left {
                    return;
                }
                match (slot, drag.clone()) {
                    (Slot::Bar(Island::Apps), Some(key)) if far > APP_DRAG && !self.st.cfg.bar.locked => {
                        let place = *place;
                        self.hide_tip();
                        self.feel(n, Slot::Bar(Island::Apps), place, None);
                        self.grab = Grab::App(key, h);
                        self.drag_app(n, at);
                    }
                    (Slot::Bar(i), None) if far > ISLAND_DRAG && self.can_drag(n, *i) => {
                        let (i, place, from) = (*i, *place, along((*px, *py)));
                        self.squeeze(n, Slot::Bar(i), false);
                        self.feel(n, Slot::Bar(i), place, None);
                        self.take_island(n, i, from, at);
                    }
                    _ => {}
                }
            }
            Grab::Slide(s, r, thick) => {
                let (s, r, thick) = (s.clone(), *r, *thick);
                self.slide(&s, r, thick, x);
            }
            Grab::Text(f, slot) => {
                let (f, slot) = (*f, *slot);
                self.place_caret(n, slot, f, x, true);
            }
            Grab::Scroll(slot, d) => {
                let (slot, d) = (*slot, *d);
                self.scroll_to(n, slot, y - d);
            }
            Grab::App(..) => self.drag_app(n, at),
            Grab::Launcher { win, grip } => {
                if *win == h {
                    self.drag_launcher(n, x - grip);
                }
            }
            Grab::Tray(_) => self.drag_tray(n, x, y),
            Grab::Start { .. } => self.drag_pin(n, x, y),
            Grab::Rim(i, px, py) => {
                if (x - px).hypot(y - py) > ISLAND_DRAG && self.can_drag(n, *i) {
                    self.take_island(n, *i, along((*px, *py)), at);
                }
            }
            Grab::Island(i, grip) => self.drag_island(n, *i, at - grip),
            Grab::Beside | Grab::DesktopCorner(_) => {}
            Grab::Sheet(from, was) => {
                let by = (was.0 + x - from.0, was.1 + y - from.1);
                self.st.settings_at = self.screens[n].move_settings(&self.st, self.motion, by);
            }
        }
    }

    pub fn holding_tray(&self) -> bool {
        matches!(self.grab, Grab::Tray(_) | Grab::Press { slot: Slot::Bar(Island::Status), drag: Some(_), .. })
            || matches!(self.grab, Grab::Press { slot: Slot::Pop, place: Place::Body(_), drag: Some(_), .. }) && self.panel() == Some(&What::Widget(Island::Tray))
    }

    // Hit test resting geometry so moving previews never overwrite the intended drop target.
    fn drag_tray(&mut self, n: usize, x: f32, y: f32) {
        self.screens[n].move_tray_drag(x, y);
        let Some((d_key, d_pinned, was_pin, old_to)) = self.st.tray_drag.as_ref().map(|d| (d.key.clone(), d.pinned, matches!(d.to, TrayDrop::Pin(_)), d.to.clone())) else {
            return;
        };
        let screen = &self.screens[n];
        let hit = screen.hit(&self.st, x, y);
        let popup = self.panel() == Some(&What::Widget(Island::Tray));
        let to = match hit {
            Some((Slot::Pop, _)) if popup && d_pinned => TrayDrop::Out,
            Some((Slot::Pop, Some(place @ Place::Body(_)))) if popup => {
                screen.spot(Slot::Pop, place).and_then(|(s, _)| s.drag.clone()).filter(|k| !k.is_empty() && k != &d_key).map_or(TrayDrop::Keep, TrayDrop::Among)
            }
            Some((slot @ Slot::Bar(Island::Status), p)) => {
                let sr = screen.surface(slot).map(|s| s.rect);
                let spot = p.and_then(|p| screen.spot(slot, p)).map(|s| s.0);
                if d_pinned
                    && (spot.is_some_and(|s| matches!(s.act, Act::Toggle(What::Widget(Island::Tray))))
                        || sr.is_some_and(|r| crate::views::bar::status_over_chevron(r, x, self.st.rtl)))
                {
                    TrayDrop::Out
                } else if let Some(sr) = sr {
                    let limit = crate::views::bar::status_pin_limit(&self.st, screen.ctx);
                    let drag_key = tray_order_key(&d_key);
                    let others: Vec<String> = crate::views::bar::status_pins(&self.st, screen.ctx)
                        .into_iter()
                        .filter(|&i| tray_order_key(&self.st.tray[i].pin_key) != drag_key)
                        .map(|i| self.st.tray[i].pin_key.clone())
                        .collect();
                    if !d_pinned && others.len() >= limit {
                        TrayDrop::Keep
                    } else {
                        let expanding = !d_pinned && !was_pin;
                        let slot_idx = crate::views::bar::status_drop_slot(sr, x, others.len() + 1, expanding, self.st.rtl);
                        TrayDrop::Pin(others.get(slot_idx).cloned())
                    }
                } else {
                    TrayDrop::Keep
                }
            }
            _ => TrayDrop::Keep,
        };
        if old_to != to {
            if let Some(d) = self.st.tray_drag.as_mut() {
                d.to = to;
            }
            self.dirty |= topic::TRAY;
        }
    }

    pub fn check_tray(&mut self) {
        if let Some(d) = &self.st.tray_drag {
            if (!d.pinned && self.panel() != Some(&What::Widget(Island::Tray))) || !self.st.tray.iter().any(|i| i.available() && i.pin_key == d.key) {
                win::capture(None);
                self.let_go();
            }
        }
    }
    pub fn haul(&mut self) {
        let Some((h, expected, pid)) = self.file_hover.clone() else {
            return;
        };
        let Some((target, owner, r, monitor)) = self.file_target(h, self.pointer()) else {
            return;
        };
        if target != expected || pid != owner {
            return;
        }
        match target {
            Reach::Window(window) if wins::pid(util::hwnd(window)) == pid && wins::foreground() != window => {
                if self.soft {
                    self.close(false);
                }
                wins::activate(window);
            }
            Reach::Panel(what) if self.panel().is_none() || self.soft => {
                self.cancel(Tick::Unhover);
                self.open_soft(what, monitor, r);
            }
            Reach::Tray(uid) if !self.quick_fixture() => {
                if let Some(client) = self.st.tray.iter().find(|i| i.uid == uid && i.available()).and_then(smooth_platform::tray::chat_kind) {
                    self.open_tray_chat(client);
                }
            }
            _ => {}
        }
    }

    fn file_target(&self, h: isize, at: (i32, i32)) -> Option<(Reach, u32, Rect, isize)> {
        let screen = &self.screens[self.index(h)?];
        if screen.edge_blocked() || self.shown.menu.is_some() || self.game {
            return None;
        }
        let (x, y) = screen.desktop_point(at.0, at.1);
        let (slot, p) = screen.hit(&self.st, x, y)?;
        if !(slot == Slot::Bar(Island::Apps) || slot == Slot::Pop && matches!(self.panel(), Some(What::Windows(_) | What::Widget(Island::Apps)))) {
            return None;
        }
        let (s, r) = screen.spot(slot, p?)?;
        let target = reach(&self.st, screen.m.id, slot, &s.act)?;
        let pid = if let Reach::Window(h) = target { self.st.wins.iter().find(|w| w.hwnd == h && w.pid != 0)?.pid } else { 0 };
        Some((target, pid, r, screen.m.id))
    }

    fn modal_allows(&self, slot: Slot) -> bool {
        if self.shown.menu.is_some() {
            slot == Slot::Menu
        } else {
            self.st.start_folder.is_none() || slot == Slot::Sheet
        }
    }

    /// The pointer is at a point of screen `n`, or has left it.
    pub fn point(&mut self, n: usize, at: Option<(f32, f32)>) {
        let win = self.screens[n].input;
        let hit = at.and_then(|(x, y)| self.screens[n].hit(&self.st, x, y)).filter(|(s, _)| self.modal_allows(*s)).map(|(s, p)| (win, s, p));
        self.pointer = at.map(|(x, y)| (win, x, y));
        let edge = hit.zip(at).filter(|((_, s, _), (x, y))| self.screens[n].edge(*s, *x, *y).is_some()).map(|(h, _)| (h.0, h.1));
        if edge != self.edge {
            for ((w, slot), on) in [(self.edge, false), (edge, true)].into_iter().filter_map(|(e, on)| Some((e?, on))) {
                if let Some(k) = self.index(w) {
                    let _ = self.screens[k].with(&self.st, self.motion, slot, |cx, s| s.page.hold(cx, on));
                }
            }
            self.edge = edge;
        }
        let over_apps = matches!(hit, Some((_, Slot::Bar(Island::Apps), _)));
        if hit == self.hover {
            if let (true, Some(at)) = (over_apps, at) {
                self.screens[n].lens_to(at);
            }
            return;
        }
        let was = std::mem::replace(&mut self.hover, hit);
        self.media_keys();
        // Another surface than before: that one loses its highlight.
        if let Some((w, slot, _)) = was.filter(|w| hit.is_none_or(|h| (h.0, h.1) != (w.0, w.1))) {
            if let Some(k) = self.index(w) {
                let _ = self.screens[k].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, None));
                if let Slot::Bar(i) = slot {
                    self.screens[k].lift(i, false, self.motion);
                }
                if slot == Slot::Bar(Island::Apps) {
                    self.screens[k].magnify(None, self.motion);
                }
            }
        }
        if let Some((_, slot, place)) = hit {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
            if let (Slot::Bar(i), true) = (slot, was.is_none_or(|w| (w.0, w.1) != (win, slot))) {
                self.screens[n].lift(i, true, self.motion);
            }
            if over_apps && !matches!(was, Some((w, Slot::Bar(Island::Apps), _)) if w == win) {
                self.screens[n].magnify(at, self.motion);
            }
        }
        let spot = hit.and_then(|(_, s, p)| self.screens[n].spot(s, p?)).map(|(s, _)| s.clone());
        let over_strip = self.st.cfg.general.classic_island
            && matches!(self.st.cfg.general.fusion, smooth_core::config::FusionLayout::Split | smooth_core::config::FusionLayout::Top)
            && matches!(hit, Some((_, Slot::Bar(Island::Pill), _)));
        if over_strip && self.panel() != Some(&What::IslandHub) {
            let delay = self.st.cfg.general.island_hover_delay_ms.clamp(20, 600) as u64;
            if !self.waiting(Tick::IslandHover) {
                self.after(Tick::IslandHover, delay);
            }
        } else if !over_strip {
            self.cancel(Tick::IslandHover);
        }
        win::text_cursor(spot.as_ref().is_some_and(|s| s.role == Role::Field));
        if matches!(self.panel(), Some(What::Windows(_))) {
            // The corner button and its card share one hover target.
            let preview = spot.as_ref().filter(|_| matches!(hit, Some((_, Slot::Pop, _))));
            let over = preview.and_then(|s| window_of(&s.act));
            let hot = preview.is_some_and(|s| matches!(s.act, Act::CloseWindow(_)));
            if (self.st.pointed, self.st.preview_close_hot) != (over, hot) {
                self.st.pointed = over;
                self.st.preview_close_hot = hot;
                self.dirty |= topic::VIEW;
            }
        }
        // Pointing chooses in the switcher only after the cursor has moved.
        if self.panel() == Some(&What::Switcher) && self.switch_cursor.is_none() {
            let over = spot.as_ref().and_then(|s| window_of(&s.act));
            if std::mem::replace(&mut self.st.pointed, over) != over {
                self.dirty |= topic::VIEW;
            }
            let chosen = over.filter(|_| !self.st.cfg.switcher.by_click);
            if let Some(i) = self.st.switch.iter().position(|x| Some(*x) == chosen).filter(|i| *i != self.st.selected) {
                self.st.selected = i;
                self.dirty |= topic::VIEW;
            }
        }
        self.previews(hit, spot.map(|s| (s.act, s.tip)));
    }

    // The thumbnail panel is local. There is no Aero Peek that would hide other windows.
    pub fn looks_at(&self, _h: isize) -> bool {
        false
    }
    pub fn peek_now(&mut self) {
        self.end_peek();
    }
    pub fn end_peek(&mut self) {
        self.cancel(Tick::Peek);
        self.peeked = None;
    }

    /// Tooltips, and pictures of an app's windows when pointing at it.
    fn previews(&mut self, hit: Option<(isize, Slot, Option<Place>)>, spot: Option<(Act, Option<String>)>) {
        self.hide_tip();
        // Whoever has just called the bar is still looking for something, not pointing at it.
        let calling = self.revealed.is_some() && self.screens.iter().any(|s| self.at_edge(s));
        let windows = match &spot {
            Some((Act::App(id), _)) => {
                hit.filter(|h| h.1 == Slot::Bar(Island::Apps)).and_then(|h| self.index(h.0)).map(|n| self.screens[n].m.id).filter(|&mon| self.st.previewed(id, mon)).map(|mon| (id, mon))
            }
            _ => None,
        };
        // The pictures of its windows are what one points at an app for.
        let rest = if calling { 1000 } else { [450, 250][windows.is_some() as usize] };
        if self.soft {
            let over_it = matches!(hit, Some((_, s, _)) if s == Slot::Pop || matches!(s, Slot::Bar(i) if self.panel().and_then(crate::overlay::panel_owner) == Some(i)));
            match (windows, self.panel()) {
                (Some((a, mon)), Some(What::Windows(b))) if a == b && self.shown.panel.as_ref().is_some_and(|p| p.monitor == mon) => self.cancel(Tick::Unhover),
                // A diagonal path to a thumbnail can briefly cross the next Dock icon.
                (Some(_), Some(What::Windows(_))) => {
                    self.cancel(Tick::Unhover);
                    self.after(Tick::Tip, 180);
                }
                _ if over_it => self.cancel(Tick::Unhover),
                // The gap between the icon and the floating panel is not part of either input region.
                _ if matches!(self.panel(), Some(What::Windows(_))) => self.after(Tick::Unhover, 450),
                _ => self.after(Tick::Unhover, 260),
            }
            if windows.is_none() && spot.as_ref().is_some_and(|s| s.1.is_some()) {
                self.after(Tick::Tip, rest);
            }
        } else if windows.is_some() && self.shown.panel.is_none() || windows.is_none() && spot.is_some_and(|s| s.1.is_some()) {
            self.after(Tick::Tip, rest);
        }
    }
    pub(crate) fn hide_tip(&mut self) {
        self.cancel(Tick::Tip);
        if self.shown.tip.take().is_some() {
            self.dirty |= topic::VIEW;
        }
    }
    /// What a bubble says can change while it is there, such as the speed an icon tells about. Returns whether it did.
    pub fn renew_tip(&mut self) -> bool {
        let Some(What::Tip(old)) = self.shown.tip.as_ref().map(|p| &p.what) else { return false };
        let now = self.hover.and_then(|(win, slot, place)| self.screens[self.index(win)?].spot(slot, place?)).and_then(|(s, r)| Some((s.tip.clone()?, r)));
        if now.as_ref().is_some_and(|(t, _)| t == old) {
            return false;
        }
        let tip = self.shown.tip.take();
        self.shown.tip = tip.zip(now).map(|(p, (t, from))| Panel { what: What::Tip(t), from, ..p });
        true
    }
    /// The pointer has rested on something long enough.
    pub fn show_tip(&mut self) {
        let Some((win, slot, Some(place))) = self.hover else { return };
        let Some(n) = self.index(win) else { return };
        if !matches!(self.grab, Grab::None) || self.shown.menu.is_some() {
            return;
        }
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        let mon = self.screens[n].m.id;
        if let (Act::App(id), Slot::Bar(Island::Apps)) = (&s.act, slot) {
            if self.st.previewed(id, mon) {
                if self.soft || self.shown.panel.is_none() {
                    self.cancel(Tick::Unhover);
                    self.open_soft(What::Windows(id.clone()), mon, r);
                }
                return;
            }
        }
        // An open panel says more than the bubble of an island, which would lie on top of it. One that has grown out of its
        // island is in the place of that, and what is in it still has something to say.
        let own = self.panel().and_then(|w| crate::overlay::grows_from(&self.st, w));
        if matches!(slot, Slot::Bar(i) if own != Some(i)) && !self.soft && self.shown.panel.is_some() {
            return;
        }
        if let Some(t) = s.tip.filter(|t| !t.is_empty()) {
            // One inside it leaves it open, or nobody could reach its buttons.
            if self.soft && slot != Slot::Pop {
                self.close(false);
            }
            self.shown.tip = Some(Panel { what: What::Tip(t), monitor: mon, from: r });
            self.dirty |= topic::VIEW;
        }
    }

    fn press(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        self.dropping = false;
        if matches!(self.grab, Grab::Launcher { .. } | Grab::Start { .. }) || self.holding_tray() {
            // Any other button means "never mind".
            win::capture(None);
            return self.let_go();
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        self.point(n, Some((x, y)));
        self.hide_tip();
        self.end_peek();
        self.show_focus(None);
        let hit = self.screens[n].hit(&self.st, x, y);
        if button == Button::Left && self.shown.menu.is_none() && self.panel().is_none() && self.screens[n].at_desktop_corner(&self.st, sx, sy) {
            win::capture(Some(h));
            self.grab = Grab::DesktopCorner(h);
            return;
        }
        if let Some(menu) = self.shown.menu.as_ref().filter(|_| !matches!(hit, Some((Slot::Menu, _)))) {
            let open = match &menu.what {
                What::Menu(Menu::App(id)) => Some(id.as_str()),
                _ => None,
            };
            let requested = match (button, hit) {
                (Button::Right, Some((slot @ Slot::Bar(Island::Apps), Some(place)))) => self.screens[n].spot(slot, place).and_then(|(spot, _)| match &spot.alt {
                    Act::Open(What::Menu(Menu::App(id))) => Some(id.as_str()),
                    _ => None,
                }),
                _ => None,
            };
            // Keep the keyboard until the release replaces the menu.
            if !smooth_core::tasks::switch_menu(open, requested) {
                return self.leave_menu();
            }
        }
        if beside(self.panel(), hit) {
            self.end_switch(true);
            win::capture(Some(h));
            self.grab = Grab::Beside;
            return;
        }
        let opened = self.opened.take().filter(|_| button == Button::Left && !self.soft && self.panel().is_some());
        let spot = hit.and_then(|(slot, place)| self.screens[n].spot(slot, place?));
        // Compare the two input events, even when no intervening mouse-move
        // was delivered or a queued press has outlived the cursor position.
        if opened.is_some_and(|(from, when)| clicked_again(from, (sx, sy), when.elapsed(), spot.is_none())) {
            return self.close(true);
        }
        // Dismiss only the top layer. The click must not launch an app behind the folder.
        if self.shown.menu.is_none() && self.st.start_folder.is_some() && !matches!(hit, Some((Slot::Sheet, _))) {
            return self.show_folder(None);
        }
        let Some((slot, place)) = hit else {
            // Between the islands of a bar in one piece. Next to a panel this is outside, as anywhere else.
            if self.screens[n].on_band(&self.st, x, y) {
                if button == Button::Right {
                    self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
                } else if !self.panel().is_some_and(in_the_middle) {
                    self.close(true);
                }
            }
            return;
        };
        if let Some(d) = self.screens[n].edge(slot, x, y).filter(|_| button == Button::Left) {
            win::capture(Some(h));
            self.grab = Grab::Scroll(slot, d);
            return self.scroll_to(n, slot, y - d);
        }
        let Some((spot, r)) = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(s, r)| (s.clone(), r)) else {
            if slot == Slot::Sheet && button == Button::Left && matches!(self.screens[n].surface(Slot::Sheet).map(|s| &s.what), Some(What::Settings(_))) {
                self.resume_tray_input(h);
                self.set_field(None);
                if wins::foreground() != h {
                    self.keep_open(h);
                }
                win::capture(Some(h));
                self.grab = Grab::Sheet((x, y), self.st.settings_at);
                return;
            }
            // On an empty part of the bar the right button still means the bar's menu.
            if self.is_island(n, slot) && button == Button::Right {
                self.open_menu(What::Menu(Menu::Bar), self.screens[n].m.id, x, y);
            } else {
                self.set_field(self.home_field().filter(|f| *f != Field::Find));
                if let (Slot::Bar(i), Button::Left, true) = (slot, button, self.is_island(n, slot)) {
                    win::capture(Some(h));
                    self.grab = Grab::Rim(i, x, y);
                }
            }
            return;
        };
        let place = place.unwrap();
        if self.st.field == Some(Field::FolderName) && !matches!(spot.act, Act::Field(Field::FolderName)) {
            self.set_field(None);
        }
        // Using a panel that opened by itself makes it stay, and gives it the keyboard.
        if self.soft && button == Button::Left && matches!(spot.act, Act::Field(_)) {
            self.keep_open(h);
        }
        // Back from another window to one of ours that stayed open.
        if slot == Slot::Sheet && matches!(self.panel(), Some(What::Settings(_) | What::Welcome(_))) && wins::foreground() != h {
            self.keep_open(h);
        }
        win::capture(Some(h));
        self.grab = match (&spot.act, button) {
            (Act::Slide(s), Button::Left) => {
                let thick = spot.r.h > 26.0;
                self.slide(s, r, thick, x);
                Grab::Slide(s.clone(), r, thick)
            }
            (Act::Field(f), Button::Left) => {
                self.set_field(Some(*f));
                self.place_caret(n, slot, *f, x, win::held(VK_SHIFT));
                Grab::Text(*f, slot)
            }
            _ => {
                if button == Button::Left && matches!(slot, Slot::Bar(_)) {
                    self.squeeze(n, slot, true);
                }
                self.feel(n, slot, place, Some((x, y)));
                let drag = spot.drag.clone();
                let pin = match &spot.act {
                    Act::StartTile(tile) => Some(tile.clone()),
                    _ => None,
                };
                let launcher_since = (button == Button::Left && slot == Slot::Bar(Island::Launcher) && matches!(spot.act, Act::Toggle(What::Start))).then(Instant::now);
                Grab::Press { win: h, slot, place, target: press_target(&spot.act, &spot.label, &self.st.wins), button, shift: win::held(VK_SHIFT), x, y, drag, pin, launcher_since }
            }
        };
    }
    /// What was pressed gives way and lights up at that point; `None` when it is let go.
    fn feel(&mut self, n: usize, slot: Slot, place: Place, at: Option<(f32, f32)>) {
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            s.page.press(cx, place, at.map(|(x, y)| (x - s.rect.x, y - s.rect.y)))?;
            match s.page.spot(place).and_then(|p| p.pic.as_ref()) {
                Some(key) => s.page.poke(cx, key, if at.is_some() { Poke::Down } else { Poke::Up }),
                None => Ok(()),
            }
        });
    }
    /// A panel that has grown out of an island takes its place, but is not the bar.
    fn is_island(&self, n: usize, slot: Slot) -> bool {
        matches!(slot, Slot::Bar(_)) && matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(_)))
    }
    /// The glass gives way a little under the finger.
    fn squeeze(&mut self, n: usize, slot: Slot, down: bool) {
        let on = if down { self.motion.feedback() } else { self.motion.bounce() };
        let island = matches!(self.screens[n].surface(slot).map(|s| &s.what), Some(What::Island(i)) if !matches!(i, Island::Apps | Island::Status));
        // Letting go always counts, whatever the island has become since.
        if !down || island && !self.motion.reduced {
            let _ = self.screens[n].with(&self.st, self.motion, slot, |_, s| s.glass.press(down, on));
        }
    }

    fn release(&mut self, h: isize, button: Button, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        // A fast drag can arrive as a press and a release without an intervening move.
        if matches!(self.grab, Grab::Start { .. } | Grab::Press { launcher_since: Some(_), .. } | Grab::Press { pin: Some(_), button: Button::Left, .. }) || self.holding_tray() {
            self.moved(h, sx, sy);
        }
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let monitor = self.screens[n].m.id;
        let grab = std::mem::replace(&mut self.grab, Grab::None);
        win::capture(None);
        match grab {
            Grab::DesktopCorner(win) => {
                if win == h && button == Button::Left && self.screens[n].at_desktop_corner(&self.st, sx, sy) {
                    self.show_desktop();
                }
            }
            Grab::Press { win, slot, place, target, button: b, shift, pin, drag, .. } if win == h && b == button => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
                let hit = self.screens[n].hit(&self.st, x, y);
                let Some((spot, from)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
                // The page may have changed in the meantime; then this is a different button.
                if hit != Some((slot, Some(place))) || press_target(&spot.act, &spot.label, &self.st.wins) != target || spot.drag != drag {
                    return;
                }
                if pin.is_some() && !matches!(&spot.act, Act::StartTile(t) if Some(t) == pin.as_ref()) {
                    return;
                }
                let at = At { monitor, slot, from, x, y };
                match button {
                    Button::Left => {
                        let opens = matches!(spot.act, Act::Toggle(_));
                        self.act(spot.act.app().filter(|_| shift).cloned().map_or(spot.act, Act::NewWindow), at);
                        self.opened = opens.then(|| ((sx, sy), Instant::now()));
                    }
                    Button::Right => {
                        // The menu is about this one, so the card next to the results should be too.
                        if let Act::Result(i) = spot.act {
                            self.st.selected = i;
                            self.dirty |= topic::SEARCH;
                        }
                        let act = match (&spot.alt, slot) {
                            (Act::TrayMenu(index), Slot::Pop | Slot::Bar(Island::Status)) if shift => Act::TrayBackup(*index),
                            (Act::None, _) if self.is_island(n, slot) => Act::Open(What::Menu(Menu::Bar)),
                            _ => spot.alt,
                        };
                        self.act(act, at);
                    }
                    Button::Middle => {
                        if let Some(action) = middle_action(self.panel(), slot, spot.act) {
                            self.act(action, at);
                        }
                    }
                }
            }
            Grab::Press { slot, place, .. } => {
                self.squeeze(n, slot, false);
                self.feel(n, slot, place, None);
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::App(id, _) => self.drop_app(n, &id),
            Grab::Launcher { win, grip } => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
                if win == h && button == Button::Left && !self.st.cfg.bar.locked {
                    let s = &self.screens[n];
                    if let (Some(r), Some(status)) = (s.island(Island::Launcher), s.island(Island::Status)) {
                        let stops = crate::layout::LauncherStops::new(r.w, s.island(Island::Apps), status);
                        let edge = stops.nearest_edge(x - grip, self.st.cfg.general.launcher_at_edge);
                        self.set(|cfg| cfg.general.launcher_at_edge = edge);
                    }
                }
            }
            Grab::Tray(win) => {
                for s in &mut self.screens {
                    s.end_tray_drag();
                }
                self.dirty |= topic::TRAY;
                if let Some(d) = self.st.tray_drag.take().filter(|d| win == h && button == Button::Left && (d.pinned || self.panel() == Some(&What::Widget(Island::Tray)))) {
                    if !self.st.tray.iter().any(|i| i.available() && i.pin_key == d.key) {
                        return;
                    }
                    if matches!(d.to, TrayDrop::Pin(_) | TrayDrop::Out) {
                        let mut preview_bar = self.st.cfg.bar.clone();
                        d.local_pin(&mut preview_bar);
                        if preview_bar.tray_pins != self.st.cfg.bar.tray_pins {
                            self.set(|cfg| d.local_pin(&mut cfg.bar));
                            self.dirty |= topic::VIEW;
                        }
                    } else if let TrayDrop::Among(target) = d.to {
                        if let Some(order) = self.st.swapped_tray_order(&d.key, &target) {
                            self.set(|cfg| cfg.bar.tray_order = order);
                        }
                    }
                }
            }
            Grab::Start { win, .. } => {
                self.cancel(Tick::StartGroup);
                self.dirty |= topic::SEARCH;
                if let Some(d) = self.st.pin_drag.take().filter(|d| win == h && button == Button::Left && d.folder == self.st.start_folder && self.panel() == Some(&What::Start)) {
                    let mut pins = self.st.start_pins();
                    if d.finish(&mut pins, tr("New folder")) {
                        self.arrange(|p| *p = pins);
                    }
                }
            }
            Grab::Island(..) => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            _ => {}
        }
        // What was pressed may have taken the bar off this screen.
        if let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) {
            self.point(n, Some((x, y)));
        }
    }
    /// The button was released where we could not see it.
    pub fn let_go(&mut self) {
        match std::mem::replace(&mut self.grab, Grab::None) {
            Grab::None => {}
            Grab::Press { win, slot, place, .. } => {
                if let Some(n) = self.index(win) {
                    self.squeeze(n, slot, false);
                    self.feel(n, slot, place, None);
                }
            }
            Grab::Slide(s, ..) => self.slide_end(&s),
            Grab::App(id, win) => {
                if let Some(n) = self.index(win) {
                    self.drop_app(n, &id);
                }
            }
            Grab::Tray(_) => {
                for s in &mut self.screens {
                    s.end_tray_drag();
                }
                self.st.tray_drag = None;
                self.dirty |= topic::TRAY;
            }
            Grab::Start { win, .. } => {
                self.cancel(Tick::StartGroup);
                self.st.pin_drag = None;
                self.dirty |= topic::SEARCH;
                if let Some(n) = self.index(win) {
                    self.point(n, None);
                }
            }
            Grab::Island(..) | Grab::Launcher { .. } => {
                self.shown.held = None;
                self.dirty |= topic::VIEW;
            }
            Grab::Text(..) | Grab::Sheet(..) | Grab::Scroll(..) | Grab::Rim(..) | Grab::Beside | Grab::DesktopCorner(_) => {}
        }
    }

    /// Whether that slider fills up from the right. A song runs from left to right in every language.
    fn leftward(&self, s: &Slide) -> bool {
        self.st.rtl && !matches!(s, Slide::Seek)
    }
    fn slide(&mut self, s: &Slide, r: Rect, thick: bool, x: f32) {
        let x = if self.leftward(s) { r.x + r.right() - x } else { x };
        let v = if thick { (x - r.x - r.h / 2.0) / (r.w - r.h) } else { (x - r.x) / r.w };
        self.slide_to(s, v.clamp(0.0, 1.0));
    }
    fn set_dock_volume(&mut self, level: u8) {
        if self.quick_fixture() {
            self.st.dock_sound = Some((level, level == 0));
            self.dirty |= topic::SOUND;
        } else {
            self.dock_status.volume(level);
        }
    }
    pub fn slide_to(&mut self, s: &Slide, v: f32) {
        match s {
            // Mouse, touch, keyboard and accessibility go through this same gate.
            Slide::Volume => {
                if self.panel() == Some(&What::Widget(Island::Status)) && self.st.dock_sound.is_some() && v.is_finite() {
                    self.set_dock_volume((v.clamp(0.0, 1.0) * 100.0).round() as u8);
                }
            }
            Slide::Brightness(monitor) => {
                if self.panel() != Some(&What::Widget(Island::Status)) || !v.is_finite() || (*monitor != self.st.monitor && self.st.screens.len() != 1) {
                    return;
                }
                let fixture = self.quick_fixture();
                let Some(screen) = self.st.screens.iter_mut().find(|s| s.monitor == *monitor) else { return };
                let level = v.clamp(0.0, 1.0);
                // Keep the thumb under the pointer while the display driver catches up.
                if fixture || self.to.light.send(power::Cmd::Set(*monitor, level)).is_ok() {
                    screen.level = level;
                    self.dirty |= topic::SOUND;
                }
            }
            Slide::App(exe) if v.is_finite() && self.panel() == Some(&What::Quick(Quick::Levels)) => {
                let fixture = self.quick_fixture();
                if let Some(s) = self.st.sound.sessions.iter_mut().find(|s| &s.exe == exe) {
                    let x = v.clamp(0., 1.);
                    if fixture || self.to.audio.send(smooth_platform::audio::Cmd::Session(exe.clone(), x)).is_ok() {
                        s.volume = x;
                        s.muted = false;
                        self.dirty |= topic::SOUND;
                    }
                }
            }
            Slide::App(_) | Slide::Seek => {}
            Slide::Distance => self.set(|c| c.bar.distance = (Bar::DISTANCE_MAX * v).round()),
            Slide::IslandGap => self.set(|c| c.general.island_gap = c.general.island_gap_at(v)),
            // The slider itself would be another one in the middle of being dragged.
            Slide::Size => {
                self.st.size = Some(General::size_at(v));
                self.dirty |= topic::VIEW;
            }
            Slide::Tint => self.set(|c| c.look.tint = 0.3 + 0.65 * v),
            Slide::Growth => self.set(|c| c.bar.growth = ((Bar::GROWTH_MIN + (Bar::GROWTH_MAX - Bar::GROWTH_MIN) * v) * 20.0).round() / 20.0),
            Slide::Recent => self.set(|c| c.bar.recent = (Bar::RECENT_MAX as f32 * v).round() as u8),
            Slide::Shadows => self.set(|c| c.look.shadows = (v * 20.0).round() * 5.0),
            Slide::Corners => self.set(|c| c.look.corners = (v * 20.0).round() * 5.0),
            Slide::IconSize => self.set(|c| c.bar.icon_size = (Bar::ICON_SIZE_MIN + (Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN) * v).round()),
        }
    }
    fn slide_end(&mut self, s: &Slide) {
        if matches!(s, Slide::Brightness(_)) {
            self.refresh_brightness();
        }
        if matches!(s, Slide::Distance | Slide::IslandGap | Slide::Size) {
            self.later(Tick::Settled, 300);
        }
    }

    fn drag_pin(&mut self, n: usize, x: f32, y: f32) {
        let Grab::Start { win, slot, icon } = &self.grab else { return };
        let screen = &self.screens[n];
        if screen.input != *win {
            return;
        }
        let Some(s) = screen.surface(*slot) else { return };
        if let Some(icon) = icon {
            icon.move_to(x - s.rect.x, y - s.rect.y, screen.scale);
        }
        let cell = s.page.pin_cell(x - s.rect.x, y - s.rect.y);
        let outside = self.st.start_folder.is_some() && !s.rect.contains(x, y) && screen.hit(&self.st, x, y).is_some_and(|(slot, _)| screen.surface(slot).is_some_and(|s| s.what == What::Start));
        let Some(d) = &mut self.st.pin_drag else { return };
        let old = (d.gap, d.target);
        d.aim(cell, outside);
        if old == (d.gap, d.target) {
            return;
        }
        let target = d.target;
        if let Some(icon) = icon.as_ref().filter(|_| matches!(old.1, Target::Group(_)) != matches!(target, Target::Group(_))) {
            icon.grouping(matches!(target, Target::Group(_)), self.motion);
        }
        self.cancel(Tick::StartGroup);
        if matches!(target, Target::Wait(_)) {
            self.after(Tick::StartGroup, GROUP_DELAY);
        }
        self.dirty |= topic::SEARCH;
    }

    pub fn arm_start_group(&mut self) {
        let Grab::Start { icon, .. } = &self.grab else { return };
        let Some(d) = self.st.pin_drag.as_mut().filter(|d| matches!(d.target, Target::Wait(_))) else { return };
        d.arm();
        if let Some(icon) = icon {
            icon.grouping(true, self.motion);
        }
        self.dirty |= topic::SEARCH;
    }

    /// `x`: where along the bar the pointer is, also for the two after this.
    fn drag_app(&mut self, n: usize, x: f32) {
        let Grab::App(key, _) = &self.grab else { return };
        let key = key.clone();
        let (scale, edge) = (self.screens[n].scale, self.screens[n].edge);
        let Some(s) = self.screens[n].surface(Slot::Bar(Island::Apps)) else { return };
        let start = edge.turn((s.rect.x, s.rect.y)).0;
        // In the order of the icons, which can be from right to left.
        let way = if crate::layout::mirrored(&self.st) { -1.0 } else { 1.0 };
        let all: Vec<_> = s.page.out.spots.iter().filter_map(|p| Some((p, p.drag.as_ref()?, p.act.app()?))).collect();
        let Some(from) = all.iter().position(|c| *c.1 == key) else { return };
        let centres: Vec<(String, f32)> = all.iter().map(|(p, _, id)| (id.to_string(), way * (edge.turn(p.r.center_point()).0 + start))).collect();
        // Not over the Start button or another island.
        let at = way * (way * x).clamp(centres[0].1, centres[centres.len() - 1].1) - start;
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.carry(edge, &key, at, scale));
        // The others make room.
        let to = drop_index(&centres.iter().map(|c| c.1).collect::<Vec<_>>(), from, way * x);
        // The windows of an app stay together.
        if centres[to].0 != centres[from].0 {
            let place = |st: &State, k: &str| st.order.iter().position(|o| o == k);
            if let (Some(a), Some(b)) = (place(&self.st, &centres[from].0), place(&self.st, &centres[to].0)) {
                move_item(&mut self.st.order, a, b);
                self.windows();
            }
        }
    }
    fn drop_app(&mut self, n: usize, _id: &str) {
        let _ = self.screens[n].with(&self.st, self.motion, Slot::Bar(Island::Apps), |_, s| s.page.held = None);
        self.dirty |= topic::APPS;
        let pins: Vec<String> = self.st.order.iter().filter(|o| self.st.pins().contains(o)).cloned().collect();
        if pins != self.st.pins() {
            self.set(|c| c.bar.pins = Some(pins));
        }
    }
    fn drag_launcher(&mut self, n: usize, center: f32) {
        self.shown.held = Some((self.screens[n].m.id, Island::Launcher, center));
        self.dirty |= topic::VIEW;
    }
    /// Can this island be dragged now? The settings may stay open meanwhile: they are what says that it can.
    fn can_drag(&self, n: usize, i: Island) -> bool {
        !i.fixed() && !self.st.cfg.bar.locked && self.screens[n].side == Side::Here && self.is_island(n, Slot::Bar(i)) && (self.soft || self.panel().is_none_or(in_the_middle))
    }
    /// Take an island that was pressed at `px`; it stays under the pointer the way it was taken.
    fn take_island(&mut self, n: usize, i: Island, px: f32, x: f32) {
        let Some(r) = self.screens[n].island(i) else { return };
        let grip = px - self.screens[n].seat(r).middle();
        self.hide_tip();
        // On an upright bar it is carried in short.
        self.st.keys = None;
        if self.soft {
            self.close(false);
        }
        self.grab = Grab::Island(i, grip);
        self.drag_island(n, i, x - grip);
    }
    /// The island is held with its middle at `x`, and the others make room where it would go.
    fn drag_island(&mut self, n: usize, i: Island, x: f32) {
        self.shown.held = Some((self.screens[n].m.id, i, x));
        self.dirty |= topic::VIEW;
        let (s, bar) = (&self.screens[n], &self.st.cfg.bar);
        let item = |i: Island, r: Rect| match i {
            Island::Pill if s.edge.upright() => Item { kind: i, w: crate::views::bar::pill_slot(&self.st, &self.gfx.shared) },
            _ => Item { kind: i, w: s.edge.turn((r.w, r.h)).0 },
        };
        let Some(held) = s.island(i).map(|r| item(i, r)) else { return };
        // What has found no room on this screen keeps its place next to the others.
        let rows = Bar::ZONES.map(|z| s.bar.iter().filter(|b| bar.zone(b.0) == Some(z)).map(|b| item(b.0, b.1.rect)).collect::<Vec<_>>());
        let Some(now) = rows.iter().enumerate().find_map(|(z, r)| Some((z, r.iter().position(|k| k.kind == i)?))) else { return };
        let others = rows.map(|r| r.into_iter().filter(|k| k.kind != i).collect::<Vec<_>>());
        let whole = s.edge.turn((s.ctx.w, s.ctx.h)).0;
        // From where the bar begins.
        let x = if crate::layout::mirrored(&self.st) { whole - x } else { x };
        let to = drop_at([&others[0], &others[1], &others[2]], held, x, now, whole, GAP, bar.distance);
        if to != now {
            let after = to.1.checked_sub(1).map(|k| others[to.0][k].kind);
            self.set(|c| c.bar.move_to(i, Bar::ZONES[to.0], after));
        }
    }

    fn scroll_to(&mut self, n: usize, slot: Slot, y: f32) {
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let what = s.what.clone();
            s.page.drag(cx, &what, y - s.rect.y)
        });
        self.rests();
    }
    /// A list was moved, and nothing else has changed.
    fn rests(&mut self) {
        if crate::uia::listening() {
            self.later(Tick::Rested, 100);
        }
    }
    fn wheel(&mut self, h: isize, turn: win::Wheel, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let (x, y) = self.screens[n].desktop_point(sx, sy);
        let Some((slot, place)) = self.screens[n].hit(&self.st, x, y) else { return };
        if !self.modal_allows(slot) {
            return;
        }
        // Only an explicit gesture on the speaker or its volume slider controls playback.
        let sound = match slot {
            Slot::Bar(Island::Status) => self.screens[n].surface(slot).is_some_and(|s| s.page.out.speaker.zip(s.local(x, y)).is_some_and(|(r, (x, y))| r.contains(x, y))),
            Slot::Pop => place.and_then(|p| self.screens[n].spot(slot, p)).is_some_and(|(s, _)| matches!(s.act, Act::Slide(Slide::Volume))),
            _ => false,
        };
        if sound {
            if let Some((level, _)) = self.st.dock_sound {
                self.volume_turn = self.volume_turn.saturating_add(turn.delta);
                let steps = self.volume_turn / 120;
                if steps != 0 {
                    self.volume_turn %= 120;
                    self.set_dock_volume((level as i32 + steps * 2).clamp(0, 100) as u8);
                }
            }
            return;
        }
        // A panel may expand within a bar slot. Keep its list and calendar scrolling normally.
        if self.screens[n].surface(slot).is_some_and(|s| matches!(s.what, What::Island(_))) {
            let app = place.and_then(|p| self.screens[n].spot(slot, p)).and_then(|(s, _)| s.act.app());
            if let Some(id) = app.filter(|_| self.st.cfg.bar.wheel == Wheel::Windows) {
                return self.wheel_over(id.clone(), self.screens[n].m.id, turn.delta);
            }
            return;
        }
        let leaves = self.screens[n].surface(slot).filter(|s| s.page.out.leaves.zip(s.local(x, y)).is_some_and(|(r, (x, y))| r.contains(x, y)));
        if let Some(whole) = leaves.map(|s| s.what == What::Calendar || self.st.month) {
            self.turned += turn.delta;
            let steps = self.turned / 120;
            if steps != 0 {
                self.turned -= steps * 120;
                self.st.day = self.st.leaf(-steps as i64, whole);
                self.dirty |= topic::VIEW;
            }
            return;
        }
        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let (what, at) = (s.what.clone(), s.local(x, y));
            s.page.scroll(cx, &what, at, turn)
        });
        self.rests();
        self.hover = None;
        if matches!(self.grab, Grab::Start { .. }) {
            self.drag_pin(n, x, y);
        } else if matches!(self.grab, Grab::Tray(_)) {
            self.drag_tray(n, x, y);
        } else {
            self.point(n, Some((x, y)));
        }
    }
    /// The wheel over an app of the bar.
    fn wheel_over(&mut self, id: String, monitor: isize, delta: i32) {
        let notch = 120;
        self.turned += delta;
        let steps = self.turned / notch;
        self.turned -= steps * notch;
        let all = self.windows_of(&id, monitor);
        if steps == 0 || all.is_empty() {
            return;
        }
        // A window takes a moment to come forward, and a touchpad does not wait for it.
        let last = self.flipped.map(|(h, t)| (h, t.elapsed().as_millis()));
        if last.is_some_and(|l| l.1 < 120) {
            return;
        }
        let now = last.filter(|l| l.1 < 600).map_or(self.st.active, |l| l.0);
        let mut row = all.clone();
        row.sort_by_key(|w| self.st.opened.iter().position(|o| o == w));
        // An app that is not in use comes forward with the window used last.
        let to = smooth_core::tasks::beside(&row, now, steps > 0).unwrap_or(all[0]);
        if to != now {
            self.flipped = Some((to, Instant::now()));
            self.act(Act::Window(to), self.keyboard());
        }
    }
    /// Scroll Start to the apps with a letter. `keys`: the keyboard goes along.
    pub fn go_to_letter(&mut self, monitor: isize, l: char, keys: bool) {
        let Some(y) = crate::views::start::letters(&self.st).into_iter().find(|x| x.0 == l).map(|x| x.1) else { return };
        let Some(n) = self.screens.iter().position(|s| s.m.id == monitor) else { return };
        let is_start = |s: &Slot| self.screens[n].surface(*s).is_some_and(|s| s.what == What::Start);
        let Some(slot) = [Slot::Sheet, Slot::Pop, Slot::Bar(Island::Pill)].into_iter().find(is_start) else { return };
        let first = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.jump(cx, &What::Start, y));
        if let (Some(Ok(Some(p))), true) = (first, keys) {
            self.focus_on(n, slot, p);
        }
    }
    pub fn volume_shown(&mut self) {
        self.st.hush();
        self.st.volume_until = Some(Instant::now() + LEVEL);
        self.st.louder = None;
        self.dirty |= topic::SOUND | topic::PILL;
    }
    pub fn brightness_shown(&mut self, percent: u8) {
        self.st.hush();
        self.st.light = Some((percent as f32 / 100.0, Instant::now() + LEVEL));
        self.dirty |= topic::PILL;
    }

    // Text.

    /// The field that has the caret when nothing else does.
    fn home_field(&self) -> Option<Field> {
        match self.panel()? {
            What::Start if self.st.start_folder.is_some() => None,
            What::Start => Some(Field::Search),
            What::Settings(_) => Some(Field::Find),
            _ => None,
        }
    }
    fn composing(&self) -> bool {
        self.st.field.and_then(|f| self.st.drafts.get(&f)).is_some_and(TextBox::composing)
    }
    fn cancel_ime(&mut self) {
        if let Some(f) = self.st.field {
            if let Some(t) = self.st.drafts.get_mut(&f) {
                if t.preedit.take().is_some() {
                    self.dirty |= topic::EDIT;
                }
            }
        }
        if let Some((n, _)) = self.front() {
            win::cancel_ime(self.screens[n].input);
        }
    }
    pub fn set_field(&mut self, f: Option<Field>) {
        if self.st.field == f {
            return;
        }
        self.cancel_ime();
        self.commit_field();
        self.st.field = f;
        if let Some(f) = f {
            self.st.drafts.entry(f).or_default();
        } else if let Some(h) = self.keyboard.take() {
            let _ = win::keyboard(h, false);
            self.make_room(h, None);
        }
        self.dirty |= topic::EDIT;
    }
    fn place_caret(&mut self, n: usize, slot: Slot, f: Field, x: f32, select: bool) {
        if self.composing() {
            self.cancel_ime();
        }
        let Some((r, size)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(f).map(|(r, q)| (r.offset(s.rect.x, 0.0), q))) else { return };
        let sh = self.gfx.shared.clone();
        let masked = self.st.masked(f);
        let Some(t) = self.st.drafts.get_mut(&f) else { return };
        let shown = if masked { "•".repeat(t.len()) } else { t.text.clone() };
        let rtl = starts_rtl(&shown);
        // The text ends at the right edge in a mirrored layout, whichever way it is read itself.
        let left = if self.st.rtl { r.right() - sh.typed(&shown, size, 400, rtl) } else { r.x };
        t.place(sh.char_at(&shown, size, 400, x - left, rtl), select);
        self.dirty |= topic::EDIT;
    }
    /// Whether what is in a field is read from right to left. An empty one waits for the language of the interface.
    fn reads_left(&self, f: Field) -> bool {
        let text = self.st.drafts.get(&f).map_or("", |t| &t.text);
        !self.st.masked(f) && if text.is_empty() { self.st.rtl } else { starts_rtl(text) }
    }
    /// Typing into a field; `true` when it changed the text.
    fn edit_key(&mut self, f: Field, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let k = if self.reads_left(f) { turned(k) } else { k };
        let t = self.st.drafts.entry(f).or_default();
        let before = t.text.clone();
        match k {
            VK_LEFT => t.go(if ctrl { Move::WordLeft } else { Move::Left }, shift),
            VK_RIGHT => t.go(if ctrl { Move::WordRight } else { Move::Right }, shift),
            VK_HOME => t.go(Move::Start, shift),
            VK_END => t.go(Move::End, shift),
            VK_BACK => t.delete(if ctrl { Move::WordLeft } else { Move::Left }),
            VK_DELETE => t.delete(if ctrl { Move::WordRight } else { Move::Right }),
            VK_A if ctrl => t.select_all(),
            _ => return false,
        }
        self.dirty |= topic::EDIT;
        self.st.drafts[&f].text != before
    }
    pub fn ime(&mut self, ime: win::Ime) {
        if self.shown.menu.is_some() {
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        match ime {
            win::Ime::Preedit(s, cursor) => {
                self.st.drafts.entry(f).or_default().set_preedit(&s, cursor);
                self.dirty |= topic::EDIT;
            }
            win::Ime::Commit(s) => {
                let changed = !s.is_empty();
                self.st.drafts.entry(f).or_default().commit_preedit(&s);
                self.dirty |= topic::EDIT;
                if changed {
                    self.edited(f);
                }
            }
            win::Ime::End => {
                if let Some(t) = self.st.drafts.get_mut(&f) {
                    if t.preedit.take().is_some() {
                        self.dirty |= topic::EDIT;
                    }
                }
            }
        }
    }
    pub fn typed(&mut self, c: char) {
        if self.key_used || c.is_control() || win::held(VK_CONTROL) && !win::held(VK_MENU) {
            return;
        }
        if let Some(m) = &self.shown.menu {
            let (letters, monitor) = (m.what == What::Menu(Menu::Letters), m.monitor);
            let l = c.to_uppercase().next().unwrap_or(c);
            if letters && crate::views::start::letters(&self.st).iter().any(|x| x.0 == l) {
                self.close_menu();
                self.go_to_letter(monitor, l, true);
            } else if !letters {
                self.menu_letter(l);
            }
            return;
        }
        if self.st.field.is_none() {
            self.set_field(self.home_field());
        }
        let Some(f) = self.st.field else { return };
        self.show_focus(None);
        self.st.drafts.entry(f).or_default().insert(c.encode_utf8(&mut [0; 4]));
        self.dirty |= topic::EDIT;
        self.edited(f);
    }
    /// The text of a field is different now.
    pub fn edited(&mut self, f: Field) {
        if f == Field::Search {
            (self.st.results, self.st.selected) = (crate::search::results(&self.st, self.st.draft(f)), 0);
            self.dirty |= topic::SEARCH;
        }
    }

    // The keyboard.

    fn key_down(&mut self, k: u16) {
        let k = VIRTUAL_KEY(k);
        self.key_used = false;
        if matches!(self.grab, Grab::Launcher { .. } | Grab::Start { .. }) || self.holding_tray() {
            self.key_used = true;
            if k == VK_ESCAPE {
                win::capture(None);
                self.let_go();
            }
            return;
        }
        if self.composing() {
            return;
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if self.shown.panel.is_none() && self.shown.menu.is_none() {
            return;
        }
        let menu = self.shown.menu.is_some();
        let letters = self.shown.menu.as_ref().is_some_and(|m| m.what == What::Menu(Menu::Letters));
        let searching = self.panel() == Some(&What::Start) && !self.st.draft(Field::Search).trim().is_empty();
        match k {
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if ctrl && !menu && self.move_tile(k) => return,
            VK_ESCAPE if menu => return self.leave_menu(),
            VK_ESCAPE if self.st.start_folder.is_some() => {
                if self.st.field == Some(Field::FolderName) {
                    self.st.drafts.remove(&Field::FolderName);
                    return self.set_field(None);
                }
                return self.show_folder(None);
            }
            VK_ESCAPE => {
                match self.st.field {
                    Some(f) if !self.st.draft(f).is_empty() && matches!(f, Field::Search | Field::Filter | Field::Clips | Field::Find) => {
                        self.st.drafts.insert(f, TextBox::default());
                        self.dirty |= topic::EDIT;
                        self.edited(f);
                    }
                    _ => self.close(true),
                }
                return;
            }
            VK_TAB => return self.step(if shift { -1 } else { 1 }),
            VK_LEFT | VK_RIGHT if searching && !menu && !ctrl && !shift && self.search_side(k) => return,
            // The letters stand in rows, other menus are read down.
            VK_UP | VK_DOWN if menu && !letters => return self.step(if k == VK_UP { -1 } else { 1 }),
            VK_UP | VK_DOWN if searching && self.focus.is_none() => {
                let n = self.st.results.len().min(crate::views::start::ROWS);
                if n > 0 {
                    self.st.selected = (self.st.selected + if k == VK_UP { n - 1 } else { 1 }) % n;
                    self.dirty |= topic::SEARCH;
                }
                return;
            }
            // A fresh menu has no focused row. Never submit the underlying launcher search.
            VK_RETURN | VK_SPACE if menu && self.focus.is_none() => return,
            VK_RETURN if self.focus.is_none() => {
                if searching {
                    let hit = self.st.results.get(self.st.selected).cloned();
                    if let Some(h) = hit {
                        self.act(h.act, self.keyboard());
                    }
                } else if let Some(f) = self.st.field {
                    self.submit(f);
                } else if let Some(What::Welcome(n)) = self.panel() {
                    let next = if *n < 2 { Act::Open(What::Welcome(n + 1)) } else { Act::Close };
                    self.act(next, self.keyboard());
                }
                return;
            }
            VK_RETURN | VK_SPACE if self.focus.is_some() => {
                self.key_used = true;
                return self.press_focus(false);
            }
            VK_APPS | VK_F10 if (k == VK_APPS || shift) && !menu => return self.press_focus(true),
            _ => {}
        }
        if let (Some(f), None) = (self.st.field, self.focus) {
            if self.edit_key(f, k, ctrl, shift) {
                self.edited(f);
            }
            if !matches!(k, VK_UP | VK_DOWN) {
                return;
            }
        }
        match k {
            VK_LEFT | VK_RIGHT if self.nudge(if k == VK_LEFT { -0.05 } else { 0.05 }) => {}
            VK_LEFT => self.go(-1.0, 0.0),
            VK_RIGHT => self.go(1.0, 0.0),
            VK_UP => self.go(0.0, -1.0),
            VK_DOWN => self.go(0.0, 1.0),
            _ => {}
        }
    }
    /// The arrow that means the same in a row that begins at the right.
    pub fn ahead(&self, k: VIRTUAL_KEY) -> VIRTUAL_KEY {
        if self.st.rtl {
            turned(k)
        } else {
            k
        }
    }
    /// Ctrl and an arrow move the pin that has the focus.
    fn move_tile(&mut self, k: VIRTUAL_KEY) -> bool {
        let k = self.ahead(k);
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(Act::StartTile(tile)) = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.act.clone()) else { return false };
        let folder = self.st.start_folder;
        let row = crate::views::start::cols(&self.st, folder.is_some()) as isize;
        let by = match k {
            VK_LEFT => -1,
            VK_RIGHT => 1,
            VK_UP => -row,
            _ => row,
        };
        self.arrange(|p| {
            p.shift(folder, &tile, by);
        });
        // The pins come first in the list, so the focus goes with it.
        let at = self.st.start_pins().tiles(folder).and_then(|t| t.iter().position(|t| *t == tile));
        self.focus = at.map(|i| (w, slot, Place::Body(i)));
        true
    }
    /// From the search field to the buttons of the selected result, and back. `false`: the arrow belongs to the text.
    fn search_side(&mut self, k: VIRTUAL_KEY) -> bool {
        // In the field the text says which way is on.
        let leftward = if self.focus.is_none() { self.reads_left(Field::Search) } else { self.st.rtl };
        let on = (k == VK_RIGHT) != leftward;
        let Some((n, slot)) = self.front() else { return false };
        let Some(s) = self.screens[n].surface(slot) else { return false };
        let order = s.page.order();
        let open = order.iter().position(|p| s.page.spot(*p).is_some_and(|spot| opens_result(&spot.act, spot.role, self.st.selected)));
        let Some(open) = open else { return false };
        let focus = self.focus.filter(|f| f.1 == slot).and_then(|f| order.iter().position(|p| *p == f.2));
        if on {
            if focus.is_none() && !self.st.drafts.get(&Field::Search).is_some_and(at_end) {
                return false;
            }
            if focus.is_none_or(|i| i < open) {
                self.focus_on(n, slot, order[open]);
            }
        } else if focus.is_some_and(|i| i >= open) {
            self.show_focus(None);
            self.set_field(Some(Field::Search));
        } else {
            return false;
        }
        true
    }
    /// An action started from the keyboard happens on the open panel.
    pub fn keyboard(&self) -> At {
        let monitor = self.shown.panel.as_ref().map_or(self.st.monitor, |p| p.monitor);
        let r = self.screens.iter().find(|s| s.m.id == monitor).map(|s| s.anchor(&self.st)).unwrap_or_default();
        At { monitor, slot: Slot::Pop, from: r, x: r.cx(), y: r.y }
    }
    /// The surface that has the keyboard.
    pub fn front(&self) -> Option<(usize, Slot)> {
        let p = self.shown.menu.as_ref().or(self.shown.panel.as_ref())?;
        let n = self.screens.iter().position(|s| s.m.id == p.monitor)?;
        let slot = [Slot::Menu, Slot::Sheet, Slot::Pop].into_iter().find(|s| self.screens[n].surface(*s).is_some());
        Some((n, slot.or_else(|| crate::overlay::grows_from(&self.st, &p.what).map(Slot::Bar))?))
    }
    /// Move the focus along the reading order.
    fn step(&mut self, by: isize) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all = s.page.order();
        if all.is_empty() {
            return;
        }
        let now = self.focus.filter(|f| f.1 == slot).and_then(|f| all.iter().position(|p| *p == f.2));
        let next = match now {
            Some(i) => (i as isize + by).rem_euclid(all.len() as isize) as usize,
            None if by < 0 => all.len() - 1,
            // From a field to what comes after it.
            None => {
                let field = self.st.field.and_then(|f| all.iter().position(|p| matches!(s.page.spot(*p).map(|s| &s.act), Some(Act::Field(g)) if *g == f)));
                field.map_or(0, |i| (i + 1) % all.len())
            }
        };
        self.focus_on(n, slot, all[next]);
    }
    /// Move the focus to the nearest place in a direction.
    fn go(&mut self, dx: f32, dy: f32) {
        let Some((n, slot)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(slot) else { return };
        let all: Vec<(Place, Rect)> = s.page.order().into_iter().filter_map(|p| Some((p, s.page.place(p)?))).collect();
        let here = match self.focus.filter(|f| f.1 == slot).and_then(|f| s.page.place(f.2)) {
            Some(r) => r,
            None => match self.st.field.and_then(|f| s.page.edit(f)) {
                Some((r, _)) => r,
                None => return self.step(1),
            },
        };
        let best = all
            .into_iter()
            .filter_map(|(p, r)| {
                let (ox, oy) = (r.cx() - here.cx(), r.cy() - here.cy());
                let (along, across) = if dx != 0.0 { (ox * dx, (oy.abs() - (r.h + here.h) / 2.0).max(0.0)) } else { (oy * dy, (ox.abs() - (r.w + here.w) / 2.0).max(0.0)) };
                let edge = if dx != 0.0 { along - (r.w + here.w) / 2.0 } else { along - (r.h + here.h) / 2.0 };
                (edge > -4.0 && along > 1.0).then(|| (p, edge.max(0.0) + across * 3.0 + if dx != 0.0 { oy.abs() } else { ox.abs() } * 0.2))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((p, _)) = best {
            self.focus_on(n, slot, p);
        }
    }
    /// To the next entry of the menu that begins with a letter.
    fn menu_letter(&mut self, l: char) {
        let Some((n, Slot::Menu)) = self.front() else { return };
        let Some(s) = self.screens[n].surface(Slot::Menu) else { return };
        let order = s.page.order();
        let from = self.focus.filter(|f| f.1 == Slot::Menu).and_then(|f| order.iter().position(|p| *p == f.2)).map_or(0, |i| i + 1);
        let begins = |p: &&Place| s.page.spot(**p).is_some_and(|s| s.label.chars().next().is_some_and(|c| c.to_uppercase().next() == Some(l)));
        if let Some(p) = order[from..].iter().chain(&order[..from]).find(begins).copied() {
            self.focus_on(n, Slot::Menu, p);
        }
    }
    fn focus_on(&mut self, n: usize, slot: Slot, p: Place) {
        let act = self.screens[n].spot(slot, p).map(|s| s.0.act.clone());
        if let Some(Act::Field(f)) = act {
            // A field shows its own caret.
            self.show_focus(None);
            self.set_field(Some(f));
            return;
        }
        if self.st.field.is_some() && self.st.field != self.home_field() {
            self.set_field(None);
        }
        self.show_focus(Some((self.screens[n].input, slot, p)));
    }
    pub fn show_focus(&mut self, f: Option<(isize, Slot, Place)>) {
        if f.is_none() && self.focus.is_none() {
            return;
        }
        if let Some((w, slot, _)) = self.focus.filter(|o| f.is_none_or(|n| (n.0, n.1) != (o.0, o.1))) {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), None));
            }
        }
        self.focus = f;
        if let Some((w, slot, p)) = f {
            if let Some(n) = self.index(w) {
                let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.focus(cx, &s.what.clone(), Some(p)));
                self.focus_name = self.screens[n].spot(slot, p).map(|s| s.0.label.clone()).unwrap_or_default();
            }
        }
        crate::uia::focused(self);
    }
    /// Where something opens that nobody has pointed at: below its button, or beside the middle of one on an upright bar.
    fn below(&self, slot: Slot, r: Rect) -> (f32, f32) {
        if matches!(slot, Slot::Bar(_)) && self.st.cfg.bar.edge.upright() {
            r.center_point()
        } else {
            (if self.st.rtl { r.right() } else { r.x }, r.bottom())
        }
    }
    fn press_focus(&mut self, menu: bool) {
        let Some((w, slot, p)) = self.focus else { return };
        let Some(n) = self.index(w) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, p).map(|(s, r)| (s.clone(), r)) else { return };
        // Shift+F10 opens the normal menu, never the Shift+right click action (End task).
        let act = if menu { s.alt } else { s.act };
        if let Act::Letter(l) = act {
            self.close_menu();
            return self.go_to_letter(self.screens[n].m.id, l, true);
        }
        let (x, y) = if matches!(act, Act::Tray(_) | Act::TrayMenu(_)) { r.center_point() } else { self.below(slot, r) };
        self.act(act, At { monitor: self.screens[n].m.id, slot, from: r, x, y });
    }
    /// Arrow keys on a slider change it.
    fn nudge(&mut self, by: f32) -> bool {
        let Some((w, slot, p)) = self.focus else { return false };
        let Some(n) = self.index(w) else { return false };
        let Some((Act::Slide(s), v)) = self.screens[n].spot(slot, p).map(|(s, _)| (s.act.clone(), s.value)) else { return false };
        let by = if s == Slide::IslandGap { by.signum() / self.st.cfg.general.island_gap_max() } else { by };
        self.slide_to(&s, (v + if self.leftward(&s) { -by } else { by }).clamp(0.0, 1.0));
        self.slide_end(&s);
        true
    }
    /// After repainting: places have new numbers or are gone, and pages may be new.
    pub fn check_focus(&mut self) {
        // A list changed under its chrome: a place kept by number would be another control.
        let swapped: Vec<(isize, Slot)> = self.screens.iter_mut().flat_map(|s| s.swapped().into_iter().map(move |slot| (s.input, slot))).collect();
        if let Some((w, slot, p)) = self.focus.filter(|f| swapped.contains(&(f.0, f.1))) {
            // The tab that was pressed is still there, and the keyboard goes on from it.
            let name = self.index(w).and_then(|n| self.screens[n].spot(slot, p)).map(|s| s.0.label.as_str());
            if name != Some(self.focus_name.as_str()) {
                self.show_focus(None);
            }
        }
        if self.hover.is_some_and(|h| swapped.contains(&(h.0, h.1))) {
            self.hover = None;
        }
        if matches!(self.panel(), Some(What::Windows(_))) || (self.panel() == Some(&What::Switcher) && self.switch_cursor.is_none()) {
            // Once a window has closed, there is another one at the same place.
            let over = self.hover.and_then(|(w, s, p)| window_of(&self.screens[self.index(w)?].spot(s, p?)?.0.act));
            if over != self.st.pointed {
                self.hover = None;
            }
        }
        if std::mem::take(&mut self.focus_tray) && matches!(self.panel(), Some(What::Quick(Quick::Main) | What::Widget(Island::Tray))) && self.shown.menu.is_none() {
            if let Some((n, slot)) = self.front() {
                let p = self.screens[n].surface(slot).and_then(|s| first_tray(s.page.order().into_iter().filter_map(|p| Some((p, &s.page.spot(p)?.act)))));
                if let Some(p) = p {
                    self.focus_on(n, slot, p);
                }
            }
        } else if let Some((w, slot, p)) = self.focus {
            let there = self.index(w).is_some_and(|n| self.screens[n].spot(slot, p).is_some());
            self.show_focus(there.then_some((w, slot, p)));
        }
        if let (Some((w, x, y)), Grab::None) = (self.pointer, &self.grab) {
            if let Some(n) = self.index(w) {
                let over = self.hover;
                let hit = self.screens[n].hit(&self.st, x, y).map(|(s, p)| (w, s, p));
                if hit == over {
                    if let Some((_, slot, place)) = over {
                        let _ = self.screens[n].with(&self.st, self.motion, slot, |cx, s| s.page.hover(cx, place));
                    }
                } else {
                    self.point(n, Some((x, y)));
                }
            }
        }
        if self.st.field.is_some() {
            if let Some((n, slot)) = self.front() {
                let s = &self.screens[n];
                if let Some(r) = s.surface(slot).and_then(|f| Some(f.page.caret()?.offset(f.rect.x, f.rect.y))) {
                    let r = crate::surface::px(r, s.scale);
                    win::caret(s.input, r.x as i32 - s.input_bounds.0, r.y as i32 - s.input_bounds.1, r.h as i32);
                }
            }
        }
    }

    // No global keyboard actions, even if a key message reaches us.
    // The local window's Ev::Key continues through key_down above.
    pub fn key(&mut self, _k: keys::Key) {}
    pub fn open_switcher(&mut self) {}
    fn end_switch(&mut self, back: bool) {
        if self.panel() == Some(&What::Switcher) {
            self.close(back);
        } else {
            self.clear_switch();
        }
    }
    pub fn clear_switch(&mut self) {
        self.cancel(Tick::Switcher);
        keys::SWITCHING.store(false, Relaxed);
        self.st.switch.clear();
        self.st.pointed = None;
        self.switch_all.clear();
    }
    /// A window that is gone leaves the switcher too.
    pub fn unlist(&mut self, h: isize) {
        if !self.switch_all.contains(&h) {
            return;
        }
        self.switch_all.retain(|x| *x != h);
        self.st.selected = smooth_core::tasks::leave(&mut self.st.switch, self.st.selected, h);
        self.dirty |= topic::VIEW;
        if self.switch_all.is_empty() {
            self.end_switch(true);
        }
    }
    /// Put a panel that opened by itself under the user's control.
    fn keep_open(&mut self, h: isize) {
        self.soft = false;
        self.cancel(Tick::Unhover);
        if !self.run.hands_off {
            let front = wins::foreground();
            if !self.screens.iter().any(|s| s.input == front) {
                self.before = front;
            }
            win::focus(h);
        }
    }

    // A finger on a touch screen.

    /// It does what the mouse does, but is only there while it presses: nothing lights up before, no preview opens because
    /// it was lifted there, and moving it scrolls.
    fn touch(&mut self, h: isize, t: Touch, sx: i32, sy: i32) {
        let Some(n) = self.index(h) else { return };
        let (at, now) = (self.screens[n].desktop_point(sx, sy), Instant::now());
        if t != Touch::Lost {
            self.touched = Some(((sx, sy), now));
        }
        if t == Touch::Down {
            self.finger_lost();
            // The mouse is busy.
            if !matches!(self.grab, Grab::None) {
                return;
            }
            self.last = (sx, sy);
            self.at_the_edge(n);
            self.point(n, None);
            let on = self.screens[n].hit(&self.st, at.0, at.1);
            let spot = on.and_then(|(s, p)| self.screens[n].spot(s, p?)).map(|(s, _)| (matches!(s.act, Act::Slide(_)), s.take.is_some()));
            let under = match (on, spot) {
                (Some((slot, _)), _) if self.pull(n, slot, at, Pull::Stop) => Under::Moving,
                (_, Some((true, _))) => Under::Slider,
                // Windows only drags out of our windows what a mouse holds.
                (Some((slot, _)), Some((_, false)) | None) if self.is_island(n, slot) => [Under::Bar, Under::Column][self.screens[n].edge.upright() as usize],
                _ => Under::Page,
            };
            self.finger = Some(Touching { win: h, finger: Finger::down(under, at, now), from: (sx, sy), on, felt: false });
            if under != Under::Moving {
                self.finger_feels(Some(at));
                self.later(Tick::Hold, finger::HOLD.as_millis() as u64);
            }
            return;
        }
        let Some(f) = self.finger.as_mut().filter(|f| f.win == h) else { return };
        let (from, on) = (f.from, f.on);
        let start = self.screens[n].desktop_point(from.0, from.1);
        match t {
            Touch::Down => {}
            Touch::Lost => self.finger_lost(),
            Touch::Move => {
                let step = f.finger.moved(at, now);
                if !f.finger.resting() {
                    self.cancel(Tick::Hold);
                    self.finger_feels(None);
                }
                match step {
                    Step::Nothing => {}
                    Step::Take => {
                        self.press(h, Button::Left, from.0, from.1);
                        self.moved(h, sx, sy);
                    }
                    Step::Follow => self.moved(h, sx, sy),
                    Step::Scroll(by) => _ = on.is_some_and(|(slot, _)| self.pull(n, slot, start, Pull::By(by))),
                }
            }
            Touch::Up => {
                let lift = f.finger.lift(now);
                self.cancel(Tick::Hold);
                self.finger_feels(None);
                self.finger = None;
                match lift {
                    Lift::Nothing => {}
                    Lift::Tap => {
                        let field = on.and_then(|(s, p)| self.screens[n].spot(s, p?)).is_some_and(|(s, _)| matches!(s.act, Act::Field(_)));
                        self.click(h, Button::Left, from);
                        if field && self.st.field.is_some() && !self.run.hands_off && win::keyboard(h, true).is_ok() {
                            self.keyboard = Some(h);
                        }
                    }
                    Lift::Drop => {
                        self.release(h, Button::Left, sx, sy);
                        self.gone(h);
                    }
                    Lift::Push(speed) => _ = on.is_some_and(|(slot, _)| self.pull(n, slot, start, Pull::Push(speed))),
                }
            }
        }
    }
    /// The finger has not moved for a while: what the right button would do, if that is anything.
    pub fn finger_held(&mut self) {
        let Some((win, from, on)) = self.finger.as_ref().filter(|f| f.finger.resting()).map(|f| (f.win, f.from, f.on)) else { return };
        let Some(n) = self.index(win) else { return };
        let menu = match on {
            Some((slot, place)) => self.is_island(n, slot) || place.and_then(|p| self.screens[n].spot(slot, p)).is_some_and(|(s, _)| !matches!(s.alt, Act::None)),
            None => {
                let (x, y) = self.screens[n].desktop_point(from.0, from.1);
                self.screens[n].on_band(&self.st, x, y)
            }
        };
        if menu {
            self.finger_feels(None);
            if let Some(f) = &mut self.finger {
                f.finger.spend();
            }
            self.click(win, Button::Right, from);
        }
    }
    fn finger_lost(&mut self) {
        let Some(f) = &self.finger else { return };
        let (win, dragging) = (f.win, f.finger.dragging());
        self.cancel(Tick::Hold);
        self.finger_feels(None);
        self.finger = None;
        if dragging {
            win::capture(None);
            self.let_go();
            self.gone(win);
        }
    }
    /// What is under the finger gives way at once, before it is known what the finger wants.
    fn finger_feels(&mut self, at: Option<(f32, f32)>) {
        let Some(f) = self.finger.as_mut().filter(|f| f.felt != at.is_some()) else { return };
        f.felt = at.is_some();
        let (win, Some((slot, Some(place)))) = (f.win, f.on) else { return };
        if let Some(n) = self.index(win) {
            self.feel(n, slot, place, at);
        }
    }
    fn click(&mut self, h: isize, button: Button, (x, y): (i32, i32)) {
        self.press(h, button, x, y);
        self.release(h, button, x, y);
        self.gone(h);
    }
    /// Nobody is pointing any more.
    fn gone(&mut self, h: isize) {
        if let Some(n) = self.index(h) {
            self.point(n, None);
        }
        // What leaves with the pointer has none to wait for.
        if self.soft {
            self.later(Tick::Unhover, RESTS.as_millis() as u64);
        }
    }
    /// Returns whether there is a list, or with `Stop` whether one was still moving.
    fn pull(&mut self, n: usize, slot: Slot, (x, y): (f32, f32), does: Pull) -> bool {
        let done = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let (what, at) = (s.what.clone(), s.local(x, y));
            s.page.finger(cx, &what, at, does)
        });
        self.rests();
        matches!(done, Some(Ok(true)))
    }
    /// The keyboard on the screen covers a part of it, or nothing any more.
    fn make_room(&mut self, h: isize, keyboard: Option<(i32, i32, i32, i32)>) {
        if let Some(n) = self.index(h) {
            self.screens[n].make_room(keyboard);
            self.dirty |= topic::VIEW;
        }
    }

    // OLE drags do not deliver ordinary pointer moves to the window under
    // them. Reuse the existing edge dwell and one cancellable hover deadline.
    pub fn dragged(&mut self, h: isize, load: Load, at: Option<(i32, i32)>) {
        let target = at.filter(|_| load == Load::Files).and_then(|p| {
            let n = self.index(h)?;
            self.last = p;
            self.at_the_edge(n);
            let (w, pid, _, _) = self.file_target(h, p)?;
            Some((h, w, pid))
        });
        if target != self.file_hover {
            self.cancel(Tick::Haul);
            if target.is_some() {
                self.cancel(Tick::Unhover);
                self.after(Tick::Haul, 450);
            } else if self.soft {
                self.later(Tick::Unhover, 500);
            }
            self.file_hover = target;
        }
    }
    pub fn dropped(&mut self, _h: isize, _load: Load, _at: (i32, i32), _files: Vec<String>, _pictures: Vec<Vec<u8>>, _text: Option<String>) {}
    /// Asked for by a screen reader.
    pub fn asked(&mut self, h: isize, id: usize, what: Ask) {
        let Some((slot, place)) = crate::uia::decode(id) else { return };
        if !self.modal_allows(slot) {
            return;
        }
        let Some(n) = self.index(h) else { return };
        let Some((s, r)) = self.screens[n].spot(slot, place).map(|(s, r)| (s.clone(), r)) else { return };
        match (what, &s.act) {
            (Ask::Focus, _) => self.focus_on(n, slot, place),
            (Ask::Value(v), Act::Slide(x)) => {
                self.slide_to(x, v);
                self.slide_end(x);
            }
            (Ask::Text(t), Act::Field(f)) => {
                self.set_field(Some(*f));
                self.st.drafts.insert(*f, TextBox::new(&t));
                self.dirty |= topic::EDIT;
                self.edited(*f);
            }
            _ => {
                let (x, y) = self.below(slot, r);
                self.act(s.act, At { monitor: self.screens[n].m.id, slot, from: r, x, y })
            }
        }
    }

    /// Beside the pointer, far enough for its shadow not to change the colour being picked.
    pub fn cursor_tip(&mut self, text: String, x: i32, y: i32) {
        let id = util::monitor_at(x, y);
        let Some(s) = self.screens.iter().find(|s| s.m.id == id) else { return };
        let (ux, uy) = s.point(x - s.m.x, y - s.m.y);
        let from = if s.edge.upright() {
            // It goes to the side anyway, away from the bar.
            let p = s.seat(rect(ux, uy, 0.0, 0.0));
            s.edge.place((s.ctx.w, s.ctx.h), Seat { off: p.off + if p.off + 180.0 > s.ctx.w { -170.0 } else { 31.0 }, ..p })
        } else {
            let side = if ux + 180.0 > s.ctx.w { -90.0 } else { 90.0 };
            rect(ux + side - 20.0, uy + 10.0, 40.0, 20.0)
        };
        self.shown.picker = Some(Panel { what: What::Tip(text), monitor: id, from });
        self.dirty |= topic::VIEW;
    }
}

/// What moving the pointer means for the window that is shown whole.
#[derive(Debug, PartialEq)]
enum Peek {
    Wait,
    Switch,
    Keep,
    Gap,
    End,
}

fn peek_change(current: Option<isize>, target: Option<isize>, inside: bool) -> Peek {
    match (current, target, inside) {
        (None, Some(_), _) => Peek::Wait,
        (Some(_), None, true) => Peek::Gap,
        (Some(_), None, false) => Peek::End,
        (Some(a), Some(b), _) if a != b => Peek::Switch,
        _ => Peek::Keep,
    }
}

fn turned(k: VIRTUAL_KEY) -> VIRTUAL_KEY {
    match k {
        VK_LEFT => VK_RIGHT,
        VK_RIGHT => VK_LEFT,
        k => k,
    }
}
fn at_end(t: &TextBox) -> bool {
    t.anchor == t.caret && t.caret == t.len()
}

/// The result and the button that opens it have the same action, but different roles.
fn opens_result(act: &Act, role: Role, selected: usize) -> bool {
    role == Role::Button && matches!(act, Act::Result(i) if *i == selected)
}

/// A click beside the switcher only closes it, on the bar too.
fn beside(open: Option<&What>, hit: Option<(Slot, Option<Place>)>) -> bool {
    open == Some(&What::Switcher) && !matches!(hit, Some((Slot::Sheet, _)))
}

// Keep the Dock icon's existing shortcut. Only a preview represents one closeable window.
fn middle_action(panel: Option<&What>, slot: Slot, act: Act) -> Option<Act> {
    match act {
        Act::Window(h) | Act::CloseWindow(h) if slot == Slot::Pop && matches!(panel, Some(What::Windows(_))) => Some(Act::CloseWindow(h)),
        Act::App(id) | Act::One(id, _) => Some(Act::NewWindow(id)),
        _ => None,
    }
}

/// The window a button is about.
fn window_of(act: &Act) -> Option<isize> {
    match act {
        Act::Window(h) | Act::CloseWindow(h) => Some(*h),
        _ => None,
    }
}

fn first_tray<'a>(mut spots: impl Iterator<Item = (Place, &'a Act)>) -> Option<Place> {
    spots.find_map(|(p, a)| (matches!(a, Act::Tray(_)) || matches!((p, a), (Place::Body(_), Act::App(_)))).then_some(p))
}

/// What a key for a panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Open,
    Close,
    /// What is open is on another screen than the pointer.
    Move,
}
/// `open`: the panel that is open and its screen. `any`: the key closes every panel, not only its own.
fn answer(open: Option<(&What, isize)>, key: &What, here: isize, any: bool) -> Answer {
    match open {
        Some((w, _)) if !any && w != key => Answer::Open,
        Some((_, screen)) if screen == here => Answer::Close,
        Some(_) => Answer::Move,
        None => Answer::Open,
    }
}

/// Whether a click is meant for the button that opened the panel, which may have grown over it: at once whatever is there now,
/// later only where there is nothing to click.
fn clicked_again(from: (i32, i32), at: (i32, i32), since: Duration, empty: bool) -> bool {
    !pointer_moved(&mut Some(from), at) && (empty || since < Duration::from_millis(500))
}

fn pointer_moved(origin: &mut Option<(i32, i32)>, at: (i32, i32)) -> bool {
    match *origin {
        Some(start) if (at.0 - start.0).abs().max((at.1 - start.1).abs()) <= 4 => false,
        Some(_) => {
            *origin = None;
            true
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_launcher_drag_requires_time_and_horizontal_motion() {
        assert!(!launcher_drag(Duration::from_millis(299), 200.0));
        assert!(!launcher_drag(Duration::from_secs(1), 5.0));
        assert!(launcher_drag(Duration::from_millis(300), -6.0));
        assert!(launcher_drag(Duration::from_millis(450), 6.0));
    }

    #[test]
    fn luma_presses_follow_the_same_window_even_if_its_title_changes() {
        let press_target = |act: &Act, label: &str| press_target(act, label, &[]);
        let first = press_target(&Act::Window(10), "Untitled");
        assert_eq!(first, press_target(&Act::Window(10), "Saved"));
        assert_ne!(first, press_target(&Act::Window(11), "Untitled"));
        assert_ne!(first, press_target(&Act::CloseWindow(10), "Untitled"));
        assert_ne!(press_target(&Act::One("app".into(), 1), "Tab"), press_target(&Act::One("app".into(), 2), "Tab"));
        assert_ne!(press_target(&Act::App("a".into()), "App"), press_target(&Act::App("b".into()), "App"));
    }

    #[test]
    fn luma_close_requires_same_windows_and_same_processes_on_release() {
        let group = |pid| press_target(&Act::CloseGroup(vec![(10, 1), (11, pid)]), "关闭所有窗口", &[]);
        assert_ne!(group(2), group(3));
        let win = |pid| wins::Win { hwnd: 10, title: "".into(), exe: "".into(), aumid: "".into(), pid, minimized: false, monitor: 1 };
        for act in [Act::Window(10), Act::CloseWindow(10)] {
            assert_ne!(press_target(&act, "", &[win(1)]), press_target(&act, "", &[win(2)]));
        }
    }

    #[test]
    fn luma_middle_click_closes_only_the_pointed_preview() {
        let panel = What::Windows("test".into());
        for act in [Act::Window(12), Act::CloseWindow(12)] {
            assert!(matches!(middle_action(Some(&panel), Slot::Pop, act), Some(Act::CloseWindow(12))));
        }
        assert!(middle_action(Some(&What::Switcher), Slot::Pop, Act::Window(12)).is_none());
        assert!(middle_action(Some(&panel), Slot::Menu, Act::Window(12)).is_none());
        assert!(matches!(middle_action(None, Slot::Bar(Island::Apps), Act::One("test".into(), 12)), Some(Act::NewWindow(_))));
    }

    #[test]
    fn a_whole_window_shows_after_a_rest_and_changes_at_once() {
        assert_eq!(peek_change(None, Some(1), true), Peek::Wait);
        assert_eq!(peek_change(Some(1), Some(1), true), Peek::Keep);
        assert_eq!(peek_change(Some(1), None, true), Peek::Gap);
        assert_eq!(peek_change(Some(1), Some(2), true), Peek::Switch);
        assert_eq!(peek_change(Some(2), None, false), Peek::End);
        assert_eq!(peek_change(None, None, true), Peek::Keep);
        assert_eq!(peek_change(None, None, false), Peek::Keep);
    }
    #[test]
    fn right_enters_the_selected_results_actions_only_after_editing() {
        let mut t = TextBox::new("докер");
        assert!(at_end(&t));
        t.go(Move::Left, false);
        assert!(!at_end(&t));
        t.go(Move::End, true);
        assert!(!at_end(&t));
        assert!(!opens_result(&Act::Result(1), Role::Radio(true), 1));
        assert!(!opens_result(&Act::Result(0), Role::Button, 1));
        assert!(opens_result(&Act::Result(1), Role::Button, 1));
    }

    #[test]
    fn a_second_click_closes_what_has_grown_over_the_button() {
        let (at, soon, later) = ((500, 300), Duration::from_millis(200), Duration::from_secs(3));
        assert!(clicked_again(at, (502, 299), soon, false) && clicked_again(at, at, later, true));
        assert!(!clicked_again(at, at, later, false), "by now it is meant for what is there");
        assert!(!clicked_again(at, (540, 300), soon, true));
    }

    #[test]
    fn a_dragged_file_brings_one_window_forward_or_offers_all() {
        let look = util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        (st.main, st.bars) = (1, vec![1, 2]);
        let (bar, app) = (Slot::Bar(Island::Apps), Act::App("a".into()));
        assert_eq!(reach(&st, 1, bar, &app), None, "nothing is started");
        for hwnd in [1, 2] {
            st.owner.insert(hwnd, "a".into());
            st.wins.push(wins::Win { hwnd, title: String::new(), aumid: String::new(), exe: String::new(), pid: 1, minimized: false, monitor: hwnd });
        }
        assert_eq!(reach(&st, 1, bar, &app), Some(Reach::Panel(What::Windows("a".into()))));
        assert_eq!(reach(&st, 1, Slot::Pop, &Act::Window(2)), Some(Reach::Window(2)));
        assert_eq!(reach(&st, 1, Slot::Pop, &Act::CloseWindow(2)), None);
        st.cfg.bar.apps_on = smooth_core::config::AppsOn::Own;
        assert_eq!(reach(&st, 1, bar, &app), Some(Reach::Window(1)));
        // Those without room on the bar come out, and the desktop.
        let more = What::Widget(Island::Apps);
        assert_eq!(reach(&st, 1, bar, &Act::Toggle(more.clone())), Some(Reach::Panel(more)));
        assert_eq!(reach(&st, 1, Slot::Pop, &app), Some(Reach::Window(1)));
        assert_eq!(reach(&st, 1, Slot::Bar(Island::Status), &Act::ShowDesktop), Some(Reach::Desktop));
    }

    #[test]
    fn luma_tray_focus_accepts_an_app_shortcut_in_the_scroll_body() {
        let launch = Act::App("chat".into());
        let spots = [(Place::Chrome(0), &launch), (Place::Body(0), &Act::None), (Place::Body(1), &launch), (Place::Body(2), &Act::Tray(4))];
        assert_eq!(first_tray(spots.into_iter()), Some(Place::Body(1)));
    }

    #[test]
    fn win_b_skips_controls_and_hidden_icons() {
        let controls = [(Place::Chrome(0), &Act::Wifi(true))];
        assert_eq!(first_tray(controls.into_iter()), None);
        let icons = [(Place::Chrome(1), &Act::Tray(3)), (Place::Chrome(2), &Act::Tray(6))];
        assert_eq!(first_tray(controls.into_iter().chain(icons)), Some(Place::Chrome(1)));
    }

    #[test]
    fn a_key_opens_its_panel_where_the_pointer_is() {
        let (start, home, clips) = (What::Start, What::Home, What::Clips);
        assert_eq!(answer(None, &start, 1, true), Answer::Open);
        assert_eq!(answer(Some((&start, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&start, 1)), &start, 2, true), Answer::Move);
        // The Windows key closes whatever is open, but only on its own screen.
        assert_eq!(answer(Some((&home, 1)), &start, 1, true), Answer::Close);
        assert_eq!(answer(Some((&home, 1)), &start, 2, true), Answer::Move);
        assert_eq!(answer(Some((&start, 1)), &clips, 1, false), Answer::Open);
        assert_eq!(answer(Some((&clips, 1)), &clips, 2, false), Answer::Move);
    }

    #[test]
    fn a_click_beside_the_switcher_closes_it() {
        let switcher = Some(&What::Switcher);
        assert!(beside(switcher, None) && beside(switcher, Some((Slot::Bar(Island::Apps), Some(Place::Chrome(0))))));
        assert!(!beside(switcher, Some((Slot::Sheet, None))), "between two windows of the list");
        assert!(!beside(None, None) && !beside(Some(&What::Start), None));
    }
    #[test]
    fn switcher_ignores_still_cursor_until_it_moves() {
        let mut origin = Some((500, 300));
        assert!(!pointer_moved(&mut origin, (500, 300)));
        assert!(!pointer_moved(&mut origin, (504, 297)));
        assert_eq!(origin, Some((500, 300)));
        assert!(pointer_moved(&mut origin, (505, 300)));
        assert_eq!(origin, None);
        assert!(pointer_moved(&mut origin, (500, 300)));
    }
}
