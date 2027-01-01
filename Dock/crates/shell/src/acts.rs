//! Dispatch only supported local actions, including explicit requests to switch or close Dock windows.
use crate::app::{App, Tick};
use crate::overlay::{floats, grows_from, Slot};
use crate::state::*;
use crate::surface::{Poke, STEP};
use crate::views::topic;
use smooth_core::config::{Island, Several, Tools};
use smooth_core::edit::TextBox;
use smooth_core::i18n::tr;
use smooth_core::start::{StartPins, Tile};
use smooth_core::store::OwnEvent;
use smooth_core::{quickadd, Rect};
use smooth_platform::{apps, audio, net, util, wins};
use std::time::Duration;

/// Where an action was started.
#[derive(Clone, Copy)]
pub struct At {
    pub monitor: isize,
    pub slot: Slot,
    pub from: Rect,
    pub x: f32,
    pub y: f32,
}

/// A legacy keyboard path calls this directly. No URI, shell command or tool handler in the preview.
pub fn launch(_tools: &Tools, _target: &str) {}

/// Also check resolved shortcut targets. A dock that is already running often has no ordinary window.
pub(crate) fn desktop_companion(name: &str) -> bool {
    let name = name.to_ascii_lowercase().replace([' ', '-', '_'], "");
    let stem = name.rsplit(['\\', '/']).next().unwrap_or_default().trim_end_matches(".exe");
    name.contains("lumaisland") || name.contains("lumadeck") || name.contains("brimdeck") || name.contains("perchlite") || matches!(stem, "smooth" | "smoothpreview" | "smoothlite" | "smoothtrial")
}

fn local_panel(w: &What) -> bool {
    matches!(
        w,
        What::Home
            | What::Quick(Quick::Bluetooth | Quick::Sound)
            | What::Calendar
            | What::Start
            | What::StartFolder(_)
            | What::Windows(_)
            | What::Widget(Island::Apps | Island::Memory | Island::Cpu | Island::Disk | Island::Tray | Island::Status | Island::Network)
            | What::Settings(Page::General | Page::Look | Page::Bar | Page::Islands | Page::Apps | Page::Home | Page::Search)
            | What::Menu(
                Menu::Bar
                    | Menu::App(_)
                    | Menu::One(..)
                    | Menu::StartApp(_)
                    | Menu::StartFolder(_)
                    | Menu::Letters
                    | Menu::Language
                    | Menu::Calendar
                    | Menu::SecondCalendar
                    | Menu::Fonts
                    | Menu::Drive
                    | Menu::Date
                    | Menu::AtRest
                    | Menu::Screens
                    | Menu::Reset(_)
            )
    )
}

// Actions from a stale row must never select a different endpoint or radio.
fn quick_command(panel: &What, n: &net::Net, action: &Act) -> Option<net::Cmd> {
    match (panel, action) {
        (What::Widget(Island::Status), Act::Wifi(on)) if n.wifi == Some(!on) => Some(net::Cmd::WifiPower(*on)),
        (What::Widget(Island::Status) | What::Quick(Quick::Bluetooth), Act::Bluetooth(on)) if n.bluetooth == Some(!on) => Some(net::Cmd::BluetoothPower(*on)),
        (What::Quick(Quick::Bluetooth), Act::Device(id, connect)) if n.bluetooth == Some(true) => {
            let d = n.devices.iter().find(|d| d.container == *id && d.audio && d.connected != *connect)?;
            n.asked(d).is_none_or(|a| a.failed).then_some(net::Cmd::Ask(*id, *connect))
        }
        _ => None,
    }
}

fn quick_destination(panel: &What, action: &Act) -> Option<&'static str> {
    match (panel, action) {
        (What::Widget(Island::Network | Island::Status), Act::OpenNetworks) => Some("ms-availablenetworks:"),
        (What::Widget(Island::Network | Island::Status), Act::NetworkSettings) => Some("ms-settings:network-wifi"),
        (What::Quick(Quick::Bluetooth) | What::Widget(Island::Status), Act::BluetoothSettings) => Some("ms-settings:bluetooth"),
        (What::Quick(Quick::Sound) | What::Widget(Island::Status), Act::SoundSettings) => Some("ms-settings:sound"),
        (What::Widget(Island::Status), Act::DisplaySettings) => Some("ms-settings:display"),
        _ => None,
    }
}

fn local_field(f: Field) -> bool {
    matches!(f, Field::Search | Field::FolderName | Field::Agenda | Field::Timer | Field::Name | Field::Words | Field::Filter | Field::Find)
}

fn brings_nothing(a: &Act) -> bool {
    matches!(a, Act::None | Act::Pin(_) | Act::Unpin(_) | Act::StartPin(..) | Act::ResetIcon(_) | Act::HideApp(_) | Act::Set(_) | Act::Only(_))
}

impl App {
    // Input handling also calls these directly, without going through act().
    pub fn run_dialog(&mut self) {}
    pub fn show_desktop(&mut self) {}
    pub fn next_desk(&mut self, _by: isize) {}
    pub fn open_files(&mut self, _id: String, _files: Vec<String>) {}
    pub fn copy(&self, _t: &str) -> bool {
        false
    }
    pub fn chose(&mut self, _h: &Hit) {}
    pub fn picked(&mut self, _p: Option<(smooth_core::color::Color, i32, i32, bool)>) {}
    pub fn show(&mut self, _id: &str) {}
    pub fn bring_any(&mut self, _id: &str) {}

    fn ordinary_app(&self, id: &str) -> bool {
        !id.is_empty() && !desktop_companion(id) && !desktop_companion(&self.st.app_name(id)) && !self.st.app(id).is_some_and(|a| desktop_companion(&a.target))
    }

    fn ordinary_window(&self, h: isize) -> bool {
        self.st.wins.iter().any(|w| w.hwnd == h && !desktop_companion(&w.exe) && !desktop_companion(&w.aumid) && self.st.owner.get(&h).is_none_or(|id| self.ordinary_app(id)))
    }

    fn can_close_window(&self, h: isize) -> bool {
        self.own_settings_window(h) || self.ordinary_window(h)
    }

    // Resolve only the visible preview or its app menu. A window opened after the menu
    // appeared must never be included, even if it reused a handle from another process.
    fn request_close(&mut self, a: Act, at: At) {
        let targets = match (a, at.slot) {
            (Act::CloseGroup(snapshot), Slot::Menu) if snapshot == self.st.close_targets => {
                let Some(panel) = self.shown.menu.as_ref().filter(|p| p.monitor == at.monitor) else { return };
                let What::Menu(m) = &panel.what else { return };
                self.st.remaining_close_targets(m, at.monitor)
            }
            (Act::CloseWindow(h), Slot::Pop) => {
                let Some(panel) = self.shown.panel.as_ref().filter(|p| p.monitor == at.monitor) else { return };
                let What::Windows(id) = &panel.what else { return };
                let Some(w) = self.st.windows_on(id, at.monitor).into_iter().find(|w| w.hwnd == h) else { return };
                vec![(w.hwnd, w.pid)]
            }
            _ => return,
        };
        // Give back focus only to an unrelated window. The target handles its own
        // confirmation dialogs, cancellation or minimize-to-tray preference.
        if targets.iter().any(|(h, _)| *h == self.before) {
            self.before = 0;
        }
        self.leave_menu();
        self.close(true);
        for (h, pid) in targets {
            if self.can_close_window(h) {
                wins::close(h, pid);
            }
        }
        self.after(Tick::Windows, 150);
    }

    pub(crate) fn apply_autostart(&mut self, on: bool) {
        if !self.st.installed {
            return;
        }
        match crate::startup::registration(Some(on)) {
            Ok(current) => {
                self.st.autostart = current;
                self.st.autostart_error = None;
            }
            Err(message) => {
                // Show the actual state even if Windows rejected a change.
                self.st.refresh_autostart();
                self.st.autostart_error = Some(message);
            }
        }
        self.dirty |= topic::VIEW;
    }

    pub fn act(&mut self, a: Act, at: At) {
        if matches!(a, Act::CloseWindow(_) | Act::CloseGroup(_)) {
            return self.request_close(a, at);
        }
        // Validate the source before the generic handler discards the current menu.
        if matches!(a, Act::Open(What::Menu(Menu::Power)) | Act::Session(_) | Act::ConfirmSession(..)) {
            return self.power_action(a, at);
        }
        // A menu is gone once something was chosen from it.
        let chosen = at.slot == Slot::Menu;
        if chosen {
            self.close_menu();
        }
        let a = match a {
            Act::Open(What::Quick(Quick::Main)) => Act::Open(What::Settings(Page::General)),
            Act::Toggle(What::Quick(Quick::Main)) => Act::Toggle(What::Settings(Page::General)),
            Act::Open(What::Menu(Menu::System)) => Act::Open(What::Menu(Menu::Bar)),
            other => other,
        };
        let done = chosen && brings_nothing(&a);
        match a {
            Act::None | Act::Slide(_) => {}
            Act::OpenAi(n) if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|h| h.ai == Some(n)) => {
                if !self.chat_hint.ai.dismiss(n) {
                    return;
                }
                self.dirty |= topic::TRAY;
                if let Some(target) = n.target.filter(|target| {
                    !n.preview
                        && !self.quick_fixture()
                        && Some(*target) == n.event.target(&self.st)
                        && self.screen(at.monitor).is_some_and(|s| s.m.primary && !s.edge_blocked())
                        && target.live()
                        && self.ordinary_window(target.hwnd)
                }) {
                    wins::activate(target.hwnd);
                    self.after(Tick::Windows, 150);
                }
                self.aside();
            }
            Act::MoreFlashes if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|hint| hint.more > 0) => {
                self.chat_hint.next_page();
                self.dirty |= topic::APPS;
            }
            Act::OpenFlash(flash) if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|hint| hint.windows.contains(&Some(flash))) => {
                if !self.st.attention.contains(&flash) || !flash.live() {
                    return;
                }
                if self.quick_fixture() {
                    if self.chat_hint.flash_fixture(flash) {
                        self.st.attention.retain(|&f| f != flash);
                        self.dirty |= topic::APPS;
                    }
                } else if self.screen(at.monitor).is_some_and(|s| s.m.primary && !s.edge_blocked()) && self.ordinary_window(flash.hwnd) {
                    // Only a click can raise a window. Do not launch an executable
                    // or clear the dot until the foreground actually changes.
                    wins::activate(flash.hwnd);
                    self.after(Tick::Windows, 150);
                }
            }
            Act::OpenChat(client) if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|h| h.contains(client)) => {
                if self.chat_hint.click_fixture(client) {
                    self.dirty |= topic::TRAY;
                } else if self.can_open_chat(at.monitor, client) {
                    // Never toggle a foreground client to minimized, and never launch from a title.
                    if let Some(h) = self.st.wins.iter().find(|w| crate::chat::kind(&w.exe) == Some(client) && wins::exists(w.hwnd) && self.ordinary_window(w.hwnd)).map(|w| w.hwnd) {
                        self.close(false);
                        wins::activate(h);
                    } else {
                        self.open_tray_chat(client);
                    }
                    // The normal foreground reconciliation confirms receipt. A failed activation
                    // must not discard a message, or extinguish the other client's badge.
                    self.after(Tick::Look, 150);
                }
            }
            Act::Open(w) | Act::Toggle(w) if !local_panel(&w) => self.leave_menu(),
            Act::Open(What::Menu(m)) => {
                let mut point = (at.x, at.y);
                // A menu of the bar has nothing to do with the panel that is open next to it.
                if let Slot::Bar(i) = at.slot {
                    if self.panel().is_some_and(|p| grows_from(&self.st, p) != Some(i)) {
                        let was = self.screen(at.monitor).and_then(|s| s.island(i));
                        // The keyboard goes back to the same window, only later.
                        let before = self.before;
                        self.close(false);
                        self.before = before;
                        if let Some((was, is)) = was.zip(self.screen(at.monitor).and_then(|s| s.resting_island(&self.st, i))) {
                            point = crate::layout::follow_island(self.st.cfg.bar.edge, point, was, is);
                        }
                    }
                }
                let mut targets = self.st.menu_close_targets(&m, at.monitor);
                targets.retain(|&(h, _)| self.can_close_window(h));
                self.st.close_targets = targets;
                self.open_menu(What::Menu(m), at.monitor, point.0, point.1)
            }
            Act::Open(w @ What::Quick(Quick::Bluetooth | Quick::Sound)) if self.panel() == Some(&What::Widget(Island::Status)) => {
                let anchor = self.shown.panel.as_ref().map(|p| p.from);
                self.open(w, Some(at.monitor), anchor)
            }
            Act::Open(w @ What::Widget(Island::Status)) if matches!(self.panel(), Some(What::Quick(Quick::Bluetooth | Quick::Sound))) => {
                let anchor = self.shown.panel.as_ref().map(|p| p.from);
                self.open(w, Some(at.monitor), anchor)
            }
            Act::Open(w) => {
                let from = matches!(w, What::Windows(_)).then_some(at.from);
                self.open(w, Some(at.monitor), from)
            }
            Act::Toggle(w) => {
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    let from = (floats(&self.st, &w) || matches!(w, What::Widget(Island::Apps | Island::Tray))).then_some(at.from);
                    self.open(w, Some(at.monitor), from)
                }
            }
            Act::Close => self.close(true),
            Act::Tray(i) | Act::TrayMenu(i) if self.panel() == Some(&What::Widget(Island::Tray)) => {
                use smooth_platform::tray;
                if let Some(icon) = self.st.tray.get(i).filter(|icon| icon.available() && tray::is_accessible(icon)).cloned() {
                    let button = if matches!(a, Act::TrayMenu(_)) { tray::Click::Right } else { tray::Click::Left };
                    let (x, y) = util::cursor();
                    self.close(false);
                    tray::click(&icon, button, x, y, Default::default());
                }
            }
            Act::OpenNetworks | Act::NetworkSettings | Act::BluetoothSettings | Act::SoundSettings | Act::DisplaySettings if at.slot == Slot::Pop => {
                if let Some(uri) = self.panel().and_then(|p| quick_destination(p, &a)) {
                    if !self.quick_fixture() {
                        self.close(false);
                        if !util::open(uri) && matches!(a, Act::OpenNetworks) {
                            util::open("ms-settings:network-wifi");
                        }
                    }
                }
            }
            Act::Wifi(_) | Act::Bluetooth(_) | Act::Device(_, _) if at.slot == Slot::Pop => {
                if let Some(cmd) = self.panel().and_then(|p| quick_command(p, &self.st.net, &a)) {
                    let toggle = matches!(cmd, net::Cmd::WifiPower(_) | net::Cmd::BluetoothPower(_));
                    if self.quick_fixture() {
                        match cmd {
                            net::Cmd::WifiPower(on) => self.st.net.wifi = Some(on),
                            net::Cmd::BluetoothPower(on) => self.st.net.bluetooth = Some(on),
                            net::Cmd::Ask(id, on) => {
                                if let Some(d) = self.st.net.devices.iter_mut().find(|d| d.container == id) {
                                    d.connected = on;
                                }
                            }
                            _ => {}
                        }
                        self.dirty |= topic::NET;
                    } else if self.to.net.send(cmd).is_ok() && toggle {
                        // Ignore old worker snapshots until this radio request is acknowledged.
                        self.switched = self.switched.wrapping_add(1);
                    }
                }
            }
            Act::Output(id) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Sound)) => {
                if !id.is_empty() && id != self.st.sound.device && self.st.sound.devices.iter().any(|d| d.id == id) {
                    if self.quick_fixture() {
                        self.st.sound.device = id;
                        self.dirty |= topic::SOUND;
                    } else {
                        let _ = self.to.audio.send(audio::Cmd::Device(id));
                    }
                }
            }
            Act::Mute if self.panel() == Some(&What::Widget(Island::Status)) && self.st.dock_sound.is_some() => {
                self.toggle_dock_mute();
            }
            Act::SmartDock if chosen => {
                self.close(false);
                self.set_immersion(!self.st.smart_requested);
            }
            Act::ShowTaskbar if chosen && self.st.trial_toggle => {
                self.close(false);
                self.toggle_trial_bar();
            }

            Act::App(id)
                if (at.slot == Slot::Bar(Island::Apps) || (at.slot == Slot::Pop && matches!(self.panel(), Some(What::Widget(Island::Apps | Island::Tray)))))
                    && self.st.cfg.bar.several == Several::Show
                    && self.windows_of(&id, at.monitor).len() > 1 =>
            {
                let w = What::Windows(id);
                // Those that pointing has brought stay with the first click.
                if self.is_open(&w, at.monitor) && !self.soft {
                    self.close(true)
                } else {
                    self.open(w, Some(at.monitor), Some(at.from))
                }
            }
            Act::App(id) => self.app(&id, at.monitor),
            Act::One(id, w) => self.turn_to(&self.st.icon_of(&id, w), &[w]),
            Act::Windows(id) => self.open(What::Windows(id), Some(at.monitor), Some(at.from)),
            Act::Launch(id) | Act::NewWindow(id) | Act::StartTile(Tile::App(id)) => self.launch_app(id),
            Act::Pin(id) => {
                let mut v = self.st.pins().to_vec();
                if !v.contains(&id) {
                    v.push(id.clone());
                }
                let profile = self.st.profile(&id).cloned();
                self.set(|c| {
                    c.bar.pins = Some(v);
                    c.bar.hidden_apps.retain(|h| *h != id);
                    c.bar.profiles.extend(profile.map(|p| (id, p)));
                });
            }
            Act::Unpin(id) => {
                let mut v = self.st.pins().to_vec();
                v.retain(|p| *p != id);
                self.set(|c| c.bar.pins = Some(v));
            }
            Act::StartPin(id, on) => {
                self.arrange(|p| p.set_pin(&id, on));
            }
            Act::StartTile(Tile::Folder(id)) => self.show_folder(Some(id)),
            Act::EditFolder(id) => {
                self.show_folder(Some(id));
                let Some(f) = self.st.start_folder() else { return };
                let mut name = TextBox::new(&f.name);
                name.select_all();
                self.st.drafts.insert(Field::FolderName, name);
                self.set_field(Some(Field::FolderName));
            }
            Act::AppFolder(name) => {
                if !self.st.open_folders.remove(&name) {
                    self.st.open_folders.insert(name);
                }
                self.dirty |= topic::VIEW;
            }
            Act::Letter(l) => self.go_to_letter(at.monitor, l, false),
            Act::Ungroup(id) => self.arrange(|p| p.ungroup(id)),
            Act::Group(app, with) => self.arrange(|p| {
                p.group(&Tile::App(app), &with, tr("New folder"));
            }),
            Act::MoveOut(id, app) => self.arrange(|p| {
                p.move_out(id, &app);
            }),
            Act::HideApp(id) => {
                let profile = self.st.profile(&id).cloned();
                self.set(|c| {
                    c.bar.hidden_apps.push(id.clone());
                    c.bar.profiles.extend(profile.map(|p| (id, p)));
                });
            }
            Act::ResetIcon(id) => self.set(|c| {
                c.bar.icons.remove(&id);
            }),
            Act::Window(h) if self.own_settings_window(h) => {
                self.close(false);
                self.activate_settings(h);
            }
            Act::Window(h) if self.ordinary_window(h) => {
                self.close(false);
                wins::activate(h);
            }
            Act::Timer(s) => self.timer(Timer::new(s, false)),
            Act::Focus => self.timer(Timer::new(self.st.cfg.home.focus_minutes * 60, true)),
            Act::Stopwatch => self.timer(Timer::up(Duration::ZERO)),
            Act::TimerPause => {
                if let Some(t) = &mut self.st.timer {
                    if t.paused.is_some() {
                        t.go_on();
                    } else {
                        t.paused = Some(t.left());
                    }
                }
                self.timer_changed();
            }
            Act::TimerStop => {
                self.st.timer = None;
                self.timer_changed();
            }
            Act::Snooze => {
                if let Some(Toast { to: To::Timer(focus), .. }) = self.st.toast {
                    self.dismiss(0);
                    self.timer(Timer::new(5 * 60, focus));
                }
            }
            Act::NoteDismiss(0) | Act::NoteOpen(0) => self.dismiss(0),
            Act::Only(key) => {
                self.st.only = key;
                self.dirty |= topic::VIEW;
            }
            Act::Day(d) => {
                self.st.day = d;
                self.dirty |= topic::VIEW;
            }
            Act::Month => {
                self.set_field(None);
                self.st.month ^= true;
                self.dirty |= topic::VIEW;
            }
            Act::EventDelete(i) => {
                if i < self.st.own.len() {
                    self.st.own.remove(i);
                }
                self.events_changed();
            }
            Act::Field(f) if local_field(f) => self.set_field(Some(f)),
            Act::Submit(f) => self.submit(f),
            Act::Result(i) => {
                if let Some(h) = self.st.results.get(i).cloned() {
                    self.act(h.act, at);
                }
            }
            Act::Set(f) => self.set(|c| f(c)),
            Act::Autostart(on) if self.st.installed && matches!(self.panel(), Some(What::Settings(_))) => {
                self.apply_autostart(on);
            }
            Act::Quit => self.quit(),
            // Omitted actions have no system fallback, even if invoked via search or a context menu.
            _ => self.leave_menu(),
        }
        if done {
            self.leave_menu();
        }
    }

    pub fn windows_of(&self, id: &str, monitor: isize) -> Vec<isize> {
        self.st.windows_on(id, monitor).iter().map(|w| w.hwnd).collect()
    }
    /// A click on an app: start it, bring it forward, put it away, or go to its next window.
    fn app(&mut self, id: &str, monitor: isize) {
        let w = self.windows_of(id, monitor);
        if w.is_empty() {
            if let Some(client) = self.st.chat_client(id) {
                return self.open_tray_chat(client);
            }
            return self.launch_app(id.to_string());
        }
        self.turn_to(id, &w);
    }
    fn open_tray_chat(&mut self, client: &str) {
        // Prefer the running client's genuine tray action. A fallback
        // shortcut is only an identity hint, never a command to run.
        use smooth_platform::tray;
        if let Some(icon) = self.st.tray.iter().find(|i| i.available() && tray::chat_kind(i) == Some(client) && tray::is_accessible(i)).cloned() {
            let (x, y) = util::cursor();
            self.close(false);
            tray::click(&icon, tray::Click::Left, x, y, Default::default());
            return;
        }
        if let Some(app) = self.st.chat_app(client) {
            return self.launch_app(app.id.clone());
        }
        self.leave_menu();
    }
    /// The same for some windows, front to back, and the picture they share.
    fn turn_to(&mut self, id: &str, w: &[isize]) {
        // Switching to this instance's own settings must not launch a new
        // companion or navigate away from the page the user was editing.
        if w.len() == 1 && self.own_settings_window(w[0]) {
            let h = w[0];
            let minimize = wins::foreground() == h && !wins::minimized(h);
            self.close(false);
            if minimize {
                self.poke(id, Poke::Dip);
                wins::minimize(h);
            } else {
                self.poke(id, Poke::Hop(STEP));
                self.activate_settings(h);
            }
            return;
        }
        if w.is_empty() || !self.ordinary_app(id) || !w.iter().all(|h| self.ordinary_window(*h)) {
            return;
        }
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| wins::minimized(w[i]));
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 => {
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                // The one at the very back comes next, so clicking again goes through all of them.
                wins::activate(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                wins::activate(w[0]);
            }
        }
    }
    /// The windows of whoever said something, on whatever screen they are.
    pub fn windows_behind(&self, id: &str) -> Vec<isize> {
        // A program that is not in the app list goes by its path, but its messages have the name it gives itself.
        let of = |mine: &dyn Fn(&str) -> bool| self.st.wins.iter().filter(|w| mine(&w.aumid) || self.st.owner.get(&w.hwnd).is_some_and(|o| mine(o))).map(|w| w.hwnd).collect::<Vec<_>>();
        let all = of(&|o| o == id);
        if all.is_empty() {
            // A browser does not say which of its profiles it was.
            return of(&|o| smooth_core::tasks::is_profile(o, id));
        }
        all
    }
    fn launch_app(&mut self, id: String) {
        if !self.ordinary_app(&id) {
            self.leave_menu();
            return;
        }
        self.expect();
        self.close(false);
        self.starts(&id);
        util::thread("launch", move || {
            apps::launch(&id, false);
        });
    }
    fn timer(&mut self, t: Timer) {
        self.st.timer = Some(t);
        self.timer_changed();
        if self.panel() == Some(&What::Start) {
            self.close(true);
        }
    }
    fn dismiss(&mut self, id: u32) {
        if let Some(Toast { to: To::Timer(_), .. }) = self.st.toast.take_if(|t| t.note.id == id) {
            audio::ring(false);
        }
        self.dirty |= topic::NOTES;
    }
    fn events_changed(&mut self) {
        self.unsaved.own = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::AGENDA;
    }

    /// Change what is pinned in Start. From the first change on it has pins of its own.
    pub fn arrange(&mut self, f: impl FnOnce(&mut StartPins)) {
        let mut pins = self.st.start_pins();
        f(&mut pins);
        self.set(|c| c.bar.start_pins = Some(pins));
        if self.st.start_folder.is_some() && self.st.start_folder().is_none() {
            self.show_folder(None);
        }
    }
    pub fn show_folder(&mut self, id: Option<u32>) {
        self.show_focus(None);
        self.set_field(id.is_none().then_some(Field::Search));
        self.st.start_folder = id;
        self.shown.tip = None;
        self.cancel(Tick::Tip);
        self.dirty |= topic::VIEW;
    }

    /// Enter in a field, or the button next to it.
    pub fn submit(&mut self, f: Field) {
        let text = self.st.draft(f).trim().to_string();
        let clear = |a: &mut App| {
            a.st.drafts.insert(f, TextBox::default());
            a.dirty |= topic::EDIT;
        };
        match f {
            Field::FolderName | Field::Name | Field::Words => self.set_field(None),
            Field::Agenda => {
                let Some(e) = quickadd::parse(&text, self.st.today(), self.st.day) else { return };
                self.st.own.push(OwnEvent { title: e.title, start: e.day.at(e.minutes.unwrap_or(0)) });
                self.events_changed();
                self.written = Some(self.st.own.len() - 1);
                clear(self);
            }
            Field::Timer => {
                if let Some(s) = quickadd::duration(&text) {
                    clear(self);
                    self.set_field(None);
                    self.timer(Timer::new(s, false));
                }
            }
            _ => {}
        }
    }
    /// Fields that hold a setting take effect when they are left.
    pub fn commit_field(&mut self) {
        let Some(f) = self.st.field else { return };
        let t = self.st.draft(f).trim().to_string();
        match f {
            Field::FolderName => {
                if let Some(id) = self.st.start_folder().map(|f| f.id) {
                    self.arrange(|p| p.rename(id, &t));
                }
            }
            Field::Name => self.set(|c| c.general.name = t),
            Field::Words => self.set(|c| c.pill.words = t),
            _ => {}
        }
    }

    pub fn tidy(&mut self) {
        let old = self.st.now - 90 * 86400;
        self.st.own.retain(|e| e.start > old);
    }
}

#[cfg(test)]
mod preview {
    use super::*;

    #[test]
    fn excludes_companions_by_name_and_path() {
        for name in [r"C:\Apps\BrimDeck.exe", "Perch Lite", "PERCH-LITE.exe", "Smooth.exe", "LumaDeck.exe", "LumaIsland.exe"] {
            assert!(desktop_companion(name));
        }
        assert!(!desktop_companion(r"C:\Windows\notepad.exe"));
    }

    #[test]
    fn luma_quick_commands_are_specific_to_the_visible_control() {
        let main = What::Widget(Island::Status);
        let bt = What::Quick(Quick::Bluetooth);
        let sound = What::Quick(Quick::Sound);
        let mut n = net::Net::default();
        assert!(quick_command(&main, &n, &Act::Wifi(true)).is_none());
        n.wifi = Some(false);
        n.bluetooth = Some(true);
        assert!(matches!(quick_command(&main, &n, &Act::Wifi(true)), Some(net::Cmd::WifiPower(true))));
        assert!(quick_command(&bt, &n, &Act::Wifi(true)).is_none());
        assert!(quick_command(&main, &n, &Act::Wifi(false)).is_none());
        assert!(matches!(quick_command(&main, &n, &Act::Bluetooth(false)), Some(net::Cmd::BluetoothPower(false))));
        assert!(quick_command(&sound, &n, &Act::Bluetooth(false)).is_none());
        n.devices.push(net::Bluetooth { container: 7, audio: true, ..Default::default() });
        let connect = Act::Device(7, true);
        assert!(matches!(quick_command(&bt, &n, &connect), Some(net::Cmd::Ask(7, true))));
        assert!(quick_command(&main, &n, &connect).is_none());
        assert!(quick_command(&bt, &n, &Act::Device(9, true)).is_none());
        n.devices[0].connected = true;
        assert!(quick_command(&bt, &n, &connect).is_none());
        n.devices[0].audio = false;
        assert!(quick_command(&bt, &n, &Act::Device(7, false)).is_none());
        assert_eq!(quick_destination(&main, &Act::OpenNetworks), Some("ms-availablenetworks:"));
        assert_eq!(quick_destination(&bt, &Act::BluetoothSettings), Some("ms-settings:bluetooth"));
        assert_eq!(quick_destination(&sound, &Act::SoundSettings), Some("ms-settings:sound"));
        assert_eq!(quick_destination(&main, &Act::DisplaySettings), Some("ms-settings:display"));
        assert!(quick_destination(&main, &Act::Url("elsewhere".into())).is_none());
    }

    #[test]
    fn limits_panels_and_fields_to_local_features() {
        assert!(local_panel(&What::Calendar));
        assert!(local_panel(&What::Widget(Island::Tray)));
        assert!(local_panel(&What::Widget(Island::Status)));
        assert!(local_panel(&What::Widget(Island::Network)));
        assert!(local_panel(&What::Settings(Page::General)));
        assert!(local_panel(&What::Quick(Quick::Bluetooth)));
        assert!(local_panel(&What::Quick(Quick::Sound)));
        assert!(local_field(Field::Timer));
        for w in [What::Clips, What::Shot, What::Update, What::Quick(Quick::Wifi), What::Menu(Menu::Power), What::Settings(Page::Ai)] {
            assert!(!local_panel(&w));
        }
        for f in [Field::Github, Field::Calendar, Field::WifiPassword, Field::Limits] {
            assert!(!local_field(f));
        }
    }
}
