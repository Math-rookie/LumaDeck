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

// The installer and its extracted Inno Setup window can contain the name
// of the Dock. This exception applies to an existing window only, never to
// launching a shortcut or terminating a background process.
fn own_setup(exe: &str) -> bool {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or_default();
    file.eq_ignore_ascii_case("LumaDeck-Setup.exe") || file.eq_ignore_ascii_case("LumaDeck-Setup.tmp")
}

pub(crate) enum WindowCheck {
    Switch(isize, u32, Option<wins::WindowIssue>),
    Close(isize, u32),
}

fn local_panel(w: &What) -> bool {
    matches!(
        w,
        What::IslandHub
            | What::Home
            | What::Quick(Quick::Bluetooth | Quick::Sound | Quick::Levels | Quick::Inputs | Quick::Power)
            | What::Calendar
            | What::Start
            | What::StartFolder(_)
            | What::Windows(_)
            | What::Widget(Island::Apps | Island::Memory | Island::Cpu | Island::Disk | Island::Tray | Island::Status | Island::Network)
            | What::Settings(Page::General | Page::Look | Page::Bar | Page::Islands | Page::Apps | Page::Music | Page::Home | Page::Search | Page::Ai | Page::About)
            | What::Menu(
                Menu::Bar
                    | Menu::App(_)
                    | Menu::One(..)
                    | Menu::StartApp(_)
                    | Menu::StartFolder(_)
                    | Menu::Letters
                    | Menu::Keyboard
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
        (What::Quick(Quick::Levels), Act::MixerSettings) => Some("ms-settings:apps-volume"),
        (What::Quick(Quick::Power), Act::PowerSettings) => Some("ms-settings:powersleep"),
        (What::Widget(Island::Status), Act::NightSettings) => Some("ms-settings:nightlight"),
        (What::Quick(Quick::Inputs | Quick::Sound) | What::Widget(Island::Status), Act::SoundSettings) => Some("ms-settings:sound"),
        (What::Widget(Island::Status), Act::DisplaySettings) => Some("ms-settings:display"),
        _ => None,
    }
}

fn local_field(f: Field) -> bool {
    matches!(
        f,
        Field::Search
            | Field::FolderName
            | Field::Agenda
            | Field::Timer
            | Field::Name
            | Field::Words
            | Field::Filter
            | Field::Find
            | Field::PricingSearch
            | Field::PriceModel
            | Field::PriceIn
            | Field::PriceOut
            | Field::PriceCache
    )
}

fn brings_nothing(a: &Act) -> bool {
    matches!(a, Act::None | Act::Pin(_) | Act::Unpin(_) | Act::StartPin(..) | Act::ResetIcon(_) | Act::HideApp(_) | Act::Set(_) | Act::Only(_))
}

impl App {
    // Input handling also calls these directly, without going through act().
    pub fn run_dialog(&mut self) {}
    pub fn show_desktop(&mut self) {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
        use windows::Win32::UI::Shell::{IShellDispatch4, Shell};
        if self.quick_fixture() {
            let _ = std::fs::write(crate::app::file("shell-action.fixture"), "desktop");
            return;
        }
        unsafe {
            if let Ok(shell) = CoCreateInstance::<_, IShellDispatch4>(&Shell, None, CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER) {
                let _ = shell.ToggleDesktop();
            }
        }
    }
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
        self.st.wins.iter().any(|w| w.hwnd == h && (own_setup(&w.exe) || !desktop_companion(&w.exe) && !desktop_companion(&w.aumid) && self.st.owner.get(&h).is_none_or(|id| self.ordinary_app(id))))
    }

    // Only the most recent user action may leave a tip. A later timer
    // observes the outcome, it never re-activates or closes anything.
    fn clear_window_feedback(&mut self) {
        self.window_check = None;
        self.cancel(Tick::WindowCheck);
        self.cancel(Tick::WindowTip);
        if self.shown.window_tip.take().is_some() {
            self.dirty |= topic::VIEW;
        }
    }

    fn switch_window(&mut self, h: isize, pid: u32, issue: Option<wins::WindowIssue>) {
        self.clear_window_feedback();
        let switched = wins::switch_from_dock(h, pid);
        self.window_check = Some(WindowCheck::Switch(h, pid, issue));
        self.after(Tick::WindowCheck, if switched { 260 } else { 50 });
    }

    fn show_window(&mut self, h: isize) {
        if let Some(pid) = self.st.wins.iter().find(|w| w.hwnd == h).map(|w| w.pid) {
            self.switch_window(h, pid, None);
        }
    }

    pub(crate) fn check_window_action(&mut self) {
        use wins::WindowIssue::*;
        let (h, pid, issue, posted) = match self.window_check.take() {
            Some(WindowCheck::Switch(h, pid, issue)) => (h, pid, issue, false),
            Some(WindowCheck::Close(h, pid)) => (h, pid, None, true),
            None => return,
        };
        let Some(front) = wins::dock_foreground(h, pid) else {
            self.after(Tick::Windows, 40);
            return;
        };
        // A posted message can also be ignored or prompt for confirmation.
        // Never send a second close or bring back a minimized or hidden app.
        let text = if posted {
            if wins::minimized(h) || !wins::stays(h) {
                return;
            }
            "已请求关闭，如需确认请在原窗口操作"
        } else {
            match (front, issue) {
                (_, Some(Busy)) => "窗口暂时未响应，请稍后再试",
                (_, Some(SystemPrompt)) => "请在 Windows 授权窗口中自行选择",
                (false, Some(Denied | NotSent | CloseDisabled)) => "无法直接关闭，请按 Alt + Tab 切到原窗口处理",
                (false, Some(Dialog)) => "请按 Alt + Tab 切到等待确认的对话框",
                (false, None) if wins::hung(h) => "窗口暂时未响应，请稍后再试",
                (false, None) => "未能切换窗口，请按 Alt + Tab",
                (true, Some(Dialog)) => "请先处理当前对话框",
                (true, Some(CloseDisabled)) => "此窗口暂不允许关闭，请在窗口内操作",
                (true, Some(Denied)) => "系统限制了关闭操作，请在原窗口中关闭",
                (true, Some(NotSent)) => "关闭请求未送达，请在原窗口中关闭",
                (true, None) => return,
            }
        };
        if self.game || self.shown.menu.is_some() || self.shown.panel.is_some() && !self.soft {
            return;
        }
        let monitor = self.here();
        let Some(screen) = self.screen(monitor) else { return };
        let from = smooth_core::rect(screen.ctx.w * 0.5, screen.ctx.h - 1.0, 0.0, 1.0);
        self.shown.window_tip = Some(crate::overlay::Panel { what: What::Tip(text.into()), monitor, from });
        self.later(Tick::WindowTip, 3600);
        self.dirty |= topic::VIEW;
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
        self.clear_window_feedback();
        let mut blocked = None;
        let individual = targets.len() == 1;
        for (h, pid) in targets {
            if self.can_close_window(h) {
                if let Some(reason) = wins::close(h, pid) {
                    blocked.get_or_insert((h, pid, reason));
                } else if individual && wins::exists(h) && (wins::class(util::hwnd(h)) == "#32770" || wins::elevated(pid)) {
                    self.window_check = Some(WindowCheck::Close(h, pid));
                    self.after(Tick::WindowCheck, 850);
                }
            }
        }
        // One blocked member must not prevent ordinary closes or cycle focus through a group.
        if let Some((h, pid, reason)) = blocked {
            self.switch_window(h, pid, Some(reason));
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

    pub(crate) fn background_menu(&mut self, uid: u32, at: At) {
        if self.panel() != Some(&What::Widget(Island::Tray)) || self.shown.menu.is_some() || self.shown.panel.as_ref().is_none_or(|p| p.monitor != at.monitor) {
            return;
        }
        let Some(i) = self.st.tray.iter().find(|i| i.uid == uid && i.available()) else {
            return;
        };
        let target = smooth_platform::tray::app_path(i).filter(|p| !self.quick_fixture() && !desktop_companion(p)).and_then(smooth_platform::tray::exit_target);
        self.open_menu(What::Menu(Menu::Background(uid, target)), at.monitor, at.x, at.y);
    }

    pub fn act(&mut self, a: Act, at: At) {
        if matches!(a, Act::CloseWindow(_) | Act::CloseGroup(_)) {
            return self.request_close(a, at);
        }
        // Validate the source before the generic handler discards the current menu.
        if matches!(a, Act::Open(What::Menu(Menu::Power)) | Act::Session(_) | Act::ConfirmSession(..)) {
            return self.power_action(a, at);
        }
        let in_menu = |m: &Menu| at.slot == Slot::Menu && self.shown.menu.as_ref().is_some_and(|p| p.monitor == at.monitor && p.what == What::Menu(m.clone()));
        if let Act::OpenBackground(uid) | Act::ExitBackground(uid) | Act::NativeOverflow(uid) = a {
            let Some(p) = self.shown.menu.as_ref().filter(|p| at.slot == Slot::Menu && at.monitor == p.monitor) else {
                return;
            };
            let What::Menu(Menu::Background(key, exit)) = &p.what else {
                return;
            };
            if uid != *key || self.panel() != Some(&What::Widget(Island::Tray)) {
                return;
            }
            let Some((index, icon)) = self.st.tray.iter().enumerate().find(|(_, i)| i.uid == uid && i.available()) else {
                return self.leave_menu();
            };
            if matches!(a, Act::NativeOverflow(_)) {
                self.close(false);
                if !self.quick_fixture() {
                    smooth_platform::tray::open_overflow();
                }
            } else if matches!(a, Act::ExitBackground(_)) {
                let Some(path) = smooth_platform::tray::app_path(icon).filter(|p| !desktop_companion(p)) else {
                    return;
                };
                let Some(target) = exit else {
                    return;
                };
                let ok = !self.quick_fixture() && smooth_platform::tray::request_exit(path, target);
                self.st.tray_notice = Some(if ok { "已请求退出，请留意应用提示" } else { "无法退出，请在应用内操作" }.into());
                self.after(Tick::TrayNotice, 5000);
                self.dirty |= topic::TRAY;
                self.leave_menu();
                smooth_platform::tray::refresh_accessible();
            } else {
                let act = if smooth_platform::tray::is_accessible(icon) {
                    Act::Tray(index)
                } else if let Some(id) = self.st.tray_app(index) {
                    Act::App(id)
                } else {
                    return self.leave_menu();
                };
                self.leave_menu();
                self.act(act, At { slot: Slot::Pop, ..at });
            }
            return;
        }
        if let Act::Open(What::Menu(Menu::RemoveDisk(d))) = &a {
            if at.slot == Slot::Pop && self.panel() == Some(&What::Widget(Island::Tray)) && self.st.drives.iter().any(|now| now.same(d)) && !self.st.ejecting.contains(&d.number) {
                self.open_menu(What::Menu(Menu::RemoveDisk(d.clone())), at.monitor, at.x, at.y);
            }
            return;
        }
        if let Act::Eject(number) = a {
            let Some(p) = self.shown.menu.as_ref().filter(|p| p.monitor == at.monitor && at.slot == Slot::Menu) else {
                return;
            };
            let What::Menu(Menu::RemoveDisk(d)) = &p.what else {
                return;
            };
            if number != d.number || self.panel() != Some(&What::Widget(Island::Tray)) || self.st.ejecting.contains(&number) || !self.st.drives.iter().any(|now| now.same(d)) {
                return;
            }
            let d = d.clone();
            self.leave_menu();
            self.st.tray_notice = None;
            if self.quick_fixture() {
                self.st.tray_notice = Some("模拟弹出，未操作实际设备".into());
            } else {
                self.st.ejecting.push(number);
                crate::jobs::eject(&self.link, d);
            }
            self.dirty |= topic::TRAY;
            return;
        }
        if let Act::Recent(path) = &a {
            if at.slot == Slot::Menu
                && self.shown.menu.as_ref().is_some_and(|p| p.monitor == at.monitor && matches!(p.what, What::Menu(Menu::App(_) | Menu::One(..))))
                && self.st.cfg.bar.jumps
                && self.st.jumps.iter().flat_map(|g| &g.jumps).any(|j| j.exe.is_empty() && j.args == *path)
            {
                self.leave_menu();
                self.close(true);
                if !self.quick_fixture() && smooth_platform::jumps::can_show_recent() && smooth_platform::jumps::available(path) {
                    util::open(path);
                }
            }
            return;
        }
        if matches!(a, Act::TaskManager) {
            if in_menu(&Menu::Bar) {
                self.leave_menu();
                self.close(true);
                if !self.quick_fixture() {
                    util::open(&util::system("taskmgr.exe"));
                } else {
                    let _ = std::fs::write(crate::app::file("shell-action.fixture"), "manager");
                }
            }
            return;
        }
        if matches!(a, Act::SwitchInput | Act::Keyboard(_)) || matches!(&a,Act::Url(t) if t=="ms-settings:regionlanguage") {
            let from_menu = in_menu(&Menu::Keyboard);
            if !(from_menu || matches!(a, Act::SwitchInput) && at.slot == Slot::Bar(Island::Status)) {
                return;
            }
            let h = if self.before != 0 && (from_menu || self.panel().is_some()) { self.before } else { wins::foreground() };
            if self.panel().is_none() {
                self.leave_menu();
            } else {
                self.close(true);
            }
            if !self.quick_fixture() && self.st.cfg.general.input_status {
                match a {
                    Act::Keyboard(id) if self.st.keyboard.layouts.iter().any(|l| l.id == id) => self.type_with(h, id),
                    Act::SwitchInput => self.ask_keyboard(smooth_platform::keyboard::Ask::Switch(h)),
                    Act::Url(t) => {
                        util::open(&t);
                    }
                    _ => {}
                }
            }
            return;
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
            Act::DismissAi(n) if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|h| h.has_notice(n)) => {
                if self.chat_hint.ai.dismiss(n) {
                    self.dirty |= topic::TRAY;
                    self.aside();
                }
            }
            Act::OpenAi(n) if at.slot == Slot::Note && self.shown.chat_hint.is_some_and(|h| h.has_notice(n)) => {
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
            Act::Open(w @ What::Quick(Quick::Bluetooth | Quick::Sound | Quick::Levels | Quick::Inputs | Quick::Power)) if self.panel() == Some(&What::Widget(Island::Status)) => {
                let anchor = self.shown.panel.as_ref().map(|p| p.from);
                self.open(w, Some(at.monitor), anchor)
            }
            Act::Open(w @ What::Widget(Island::Status)) if matches!(self.panel(), Some(What::Quick(Quick::Bluetooth | Quick::Sound | Quick::Levels | Quick::Inputs | Quick::Power))) => {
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
            Act::TrayMenu(i) | Act::TrayBackup(i) if at.slot == Slot::Bar(Island::Status) && self.st.pinned_indices().contains(&i) => {
                let uid = self.st.tray[i].uid;
                self.open(What::Widget(Island::Tray), Some(at.monitor), Some(at.from));
                if self.st.tray.get(i).is_some_and(|icon| icon.uid == uid) {
                    self.act(a, At { slot: Slot::Pop, ..at });
                }
            }
            Act::TrayMenu(i) | Act::TrayBackup(i) if at.slot == Slot::Pop && self.panel() == Some(&What::Widget(Island::Tray)) => {
                use smooth_platform::tray;
                if let Some(icon) = self.st.tray.get(i).filter(|i| i.available()) {
                    let uid = icon.uid;
                    self.pending_tray = None;
                    if !self.quick_fixture() && matches!(a, Act::TrayMenu(_)) && tray::is_accessible(icon) && tray::request_menu(uid) {
                        self.pending_tray = Some((uid, at));
                        self.after(Tick::TrayReply, 1800);
                    } else {
                        self.background_menu(uid, at);
                    }
                }
            }
            Act::Tray(i) if (at.slot == Slot::Bar(Island::Status) && self.st.pinned_indices().contains(&i)) || (at.slot == Slot::Pop && self.panel() == Some(&What::Widget(Island::Tray))) => {
                use smooth_platform::tray;
                if let Some(icon) = self.st.tray.get(i).filter(|icon| icon.available() && tray::is_accessible(icon)).cloned() {
                    let honor_direct = tray::app_path(&icon)
                        .map(|p| util::file_stem(p).to_ascii_lowercase())
                        .is_some_and(|stem| matches!(stem.as_str(), "pcmanagertray" | "hnofficecentertray"));
                    if honor_direct {
                        if let Some(app_id) = self.st.tray_matched_app(i) {
                            self.close(false);
                            if !self.quick_fixture() {
                                self.app(&app_id, at.monitor);
                            }
                            return;
                        }
                    }
                    let (x, y) = util::cursor();
                    self.close(false);
                    if !self.quick_fixture() {
                        tray::click(&icon, tray::Click::Left, x, y, Default::default());
                    }
                }
            }
            Act::OpenNetworks | Act::NetworkSettings | Act::BluetoothSettings | Act::SoundSettings | Act::DisplaySettings | Act::NightSettings | Act::PowerSettings | Act::MixerSettings
                if at.slot == Slot::Pop =>
            {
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
            Act::Night(on) if at.slot == Slot::Pop && self.panel() == Some(&What::Widget(Island::Status)) && self.st.night == Some(!on) => {
                if self.quick_fixture() {
                    self.st.night = Some(on);
                } else {
                    smooth_platform::night::switch(on);
                    self.st.night = smooth_platform::night::get();
                    if self.st.night != Some(on) {
                        self.close(false);
                        util::open("ms-settings:nightlight");
                    } else {
                        self.after(Tick::Night, 600);
                    }
                }
                self.dirty |= topic::POWER;
            }
            Act::Mode(m) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Power)) && self.st.mode.is_some_and(|v| v != m) => {
                if self.quick_fixture() {
                    self.st.mode = Some(m);
                    self.dirty |= topic::POWER;
                } else {
                    let _ = self.to.power.send(smooth_platform::power::Pick::Mode(m));
                }
            }
            Act::Plan(id) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Power)) && self.st.plans.iter().any(|v| v.id == id && !v.active) => {
                if self.quick_fixture() {
                    for p in &mut self.st.plans {
                        p.active = p.id == id;
                    }
                    self.dirty |= topic::POWER;
                } else {
                    let _ = self.to.power.send(smooth_platform::power::Pick::Plan(id));
                }
            }
            Act::MuteApp(exe, mute) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Levels)) => {
                let fixture = self.quick_fixture();
                if let Some(s) = self.st.sound.sessions.iter_mut().find(|s| s.exe == exe && s.muted != mute) {
                    if fixture {
                        s.muted = mute;
                        self.dirty |= topic::SOUND;
                    } else {
                        let _ = self.to.audio.send(audio::Cmd::SessionMute(exe, mute));
                    }
                }
            }
            Act::Quiet(mute) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Inputs)) && self.st.sound.quiet == Some(!mute) => {
                if self.quick_fixture() {
                    self.st.sound.quiet = Some(mute);
                    self.dirty |= topic::SOUND;
                } else {
                    let _ = self.to.audio.send(audio::Cmd::MuteMicrophones(mute));
                }
            }
            Act::InputDevice(id) if at.slot == Slot::Pop && self.panel() == Some(&What::Quick(Quick::Inputs)) => {
                if !id.is_empty() && id != self.st.sound.input && self.st.sound.inputs.iter().any(|d| d.id == id) {
                    if self.quick_fixture() {
                        self.st.sound.input = id;
                        self.dirty |= topic::SOUND;
                    } else {
                        let _ = self.to.audio.send(audio::Cmd::Input(id));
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
            Act::RetryImmersion => {
                self.close(false);
                self.retry_immersion();
            }
            Act::MusicOpenPanel => {
                let anchor = self.music_anchor_rect();
                self.music.open_panel(&self.link, anchor);
            }
            Act::MusicOpenFocus => {
                self.music.open_focus(&self.link);
            }
            Act::MusicOpenSettings => {
                self.music.open_settings(&self.link);
            }
            Act::MusicResetGlobalPos => {
                self.set(|c| c.general.music_global_pos = None);
            }
            Act::MusicResetDockPos => {
                self.set(|c| c.general.music_dock_x = None);
            }
            Act::IslandTab(tab) => {
                let need_open = self.panel() != Some(&What::IslandHub);
                if self.st.island_tab != tab {
                    self.st.island_tab = tab;
                    if matches!(tab, IslandTab::Usage | IslandTab::Stats) {
                        crate::jobs::reload_usage_history(&self.link);
                    }
                    self.sync_proc_net();
                    self.demand();
                    self.dirty |= topic::VIEW | topic::STATS | topic::LIMITS;
                }
                if need_open {
                    self.open(What::IslandHub, None, None);
                }
            }
            Act::MonitorSort(sort) => {
                if self.st.monitor_sort != sort {
                    self.st.monitor_sort = sort;
                    self.sync_proc_net();
                    self.demand();
                    self.dirty |= topic::STATS | topic::VIEW;
                }
            }
            Act::UsageFilter(filter) => {
                self.st.usage_filter = filter;
                if matches!(filter, smooth_core::ai_history::DateFilter::SingleDay(_)) {
                    self.st.usage_calendar_open = false;
                }
                self.dirty |= topic::LIMITS | topic::VIEW;
            }
            Act::UsagePickMonth(delta) => {
                let m = self.st.usage_calendar_month;
                let (mut y, mut mo) = (m.y, m.m as i32 + delta);
                while mo < 1 {
                    y -= 1;
                    mo += 12;
                }
                while mo > 12 {
                    y += 1;
                    mo -= 12;
                }
                self.st.usage_calendar_month = smooth_core::date::Date::new(y, mo as u8, 1);
                self.dirty |= topic::VIEW;
            }
            Act::UsageToggleCalendar => {
                self.st.usage_calendar_open = !self.st.usage_calendar_open;
                self.dirty |= topic::VIEW;
            }
            Act::PricingRefresh => {
                let today = crate::ai_usage::today_date();
                self.st.pricing_status = "正在刷新在线模型价格表…".into();
                crate::jobs::refresh_pricing(&self.link, format!("{}-{:02}-{:02}", today.y, today.m, today.d));
                crate::jobs::reload_usage_history(&self.link);
                self.dirty |= topic::VIEW;
            }
            Act::PricingToggleView(on) => {
                let need_open = self.panel() != Some(&What::IslandHub);
                self.st.island_tab = IslandTab::Stats;
                self.st.pricing_view = on;
                self.sync_proc_net();
                self.demand();
                self.dirty |= topic::VIEW | topic::LIMITS;
                if need_open {
                    self.open(What::IslandHub, None, None);
                }
            }
            Act::PricingToggleAdd(open) => {
                self.st.pricing_adding = open;
                if open {
                    self.set_field(Some(Field::PriceModel));
                }
                self.dirty |= topic::VIEW;
            }
            Act::PricingSaveManual => {
                let model = self.st.draft(Field::PriceModel).trim().to_string();
                let inp = self.st.draft(Field::PriceIn).trim().parse::<f64>();
                let out = self.st.draft(Field::PriceOut).trim().parse::<f64>();
                let cache = self.st.draft(Field::PriceCache).trim();
                let cache_val = if cache.is_empty() { None } else { cache.parse::<f64>().ok() };
                if let (false, Ok(i_val), Ok(o_val)) = (model.is_empty(), inp, out) {
                    if self.st.pricing.upsert_manual(&model, i_val, o_val, cache_val) {
                        let _ = crate::ai_usage::save_manual_pricing(&self.st.pricing);
                        self.st.pricing_status = format!("已保存自定义价格：{model}");
                        self.st.pricing_adding = false;
                        self.st.drafts.remove(&Field::PriceModel);
                        self.st.drafts.remove(&Field::PriceIn);
                        self.st.drafts.remove(&Field::PriceOut);
                        self.st.drafts.remove(&Field::PriceCache);
                    } else {
                        self.st.pricing_status = "保存失败：请输入有效的模型 ID 和非负数字".into();
                    }
                } else {
                    self.st.pricing_status = "保存失败：请填写模型 ID、输入和输出单价".into();
                }
                self.dirty |= topic::VIEW;
            }
            Act::PricingDeleteManual(model) => {
                if self.st.pricing.remove_manual(&model) {
                    let _ = crate::ai_usage::save_manual_pricing(&self.st.pricing);
                    self.st.pricing_status = format!("已删除自定义价格：{model}");
                    self.dirty |= topic::VIEW;
                }
            }
            Act::PricingEditModel(model) => {
                if let Some(mp) = self.st.pricing.find(&model, None).cloned() {
                    self.st.drafts.insert(Field::PriceModel, TextBox::new(&mp.model));
                    self.st.drafts.insert(Field::PriceIn, TextBox::new(&format!("{:.4}", mp.prices.input * 1_000_000.0)));
                    self.st.drafts.insert(Field::PriceOut, TextBox::new(&format!("{:.4}", mp.prices.output * 1_000_000.0)));
                    let cache_s = mp.prices.cache_read.map_or(String::new(), |v| format!("{:.4}", v * 1_000_000.0));
                    self.st.drafts.insert(Field::PriceCache, TextBox::new(&cache_s));
                    self.st.pricing_adding = true;
                    self.set_field(Some(Field::PriceIn));
                    self.dirty |= topic::VIEW;
                }
            }
            Act::ToggleAiReminder(idx) if idx < 4 => {
                self.st.ai_reminders[idx] = !self.st.ai_reminders[idx];
                let _ = crate::ai_usage::save_ai_reminder_enabled(self.st.ai_reminders);
                self.chat_hint.ai.reload();
                self.dirty |= topic::VIEW;
            }
            Act::BackupExport => {
                crate::jobs::keep_settings(&self.link, self.st.cfg.clone());
            }
            Act::BackupImport => {
                crate::jobs::load_settings(&self.link);
            }
            Act::RestoreTaskbar => {
                self.close(false);
                self.restore_taskbar();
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
                self.show_window(h);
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
    pub(crate) fn open_tray_chat(&mut self, client: &str) {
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
        if w.is_empty() || !w.iter().all(|h| self.ordinary_window(*h)) {
            return;
        }
        let front = w.iter().position(|h| *h == self.st.active);
        let away = front.is_some_and(|i| wins::minimized(w[i]));
        match front.filter(|_| !away) {
            Some(i) if w.len() == 1 && self.st.wins.iter().any(|a| a.hwnd == w[i] && wins::dock_minimizable(a.hwnd, a.pid)) => {
                self.clear_window_feedback();
                self.close(false);
                self.poke(id, Poke::Dip);
                wins::minimize(w[i]);
            }
            Some(_) => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                // The one at the very back comes next, so clicking again goes through all of them.
                self.show_window(*w.last().unwrap());
            }
            None => {
                self.close(false);
                self.poke(id, Poke::Hop(STEP));
                self.show_window(w[0]);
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
        assert!(own_setup(r"C:\Temp\LumaDeck-Setup.exe"));
        assert!(own_setup(r"C:\Temp\LUMADECK-SETUP.tmp"));
        assert!(!own_setup(r"C:\LumaDeck-Setup.exe\LumaDeck.exe"));
        assert!(!own_setup(r"C:\Temp\BrimDeck.exe"));
        assert!(desktop_companion("LumaDeck-Setup.exe")); // launch guard remains in force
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
