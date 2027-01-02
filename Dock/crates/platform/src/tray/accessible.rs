//! Read Explorer's own tray button accessibility tree on a dedicated COM thread.
//! No replacement shell window, callback interception, screen scraping or input simulation.
//! Explorer may omit off-screen controls, notably the overflow before its first opening.
use super::{Access, Click, Event, Icon};
use crate::{image, taskbar, util, wins, Post};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::*;

enum Command {
    Refresh,
    Action(u32, Click),
    Menu(u32, Instant),
    Overflow(Instant),
}

struct Worker {
    tx: SyncSender<Command>,
    stopped: Arc<AtomicBool>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static SERIAL: AtomicU32 = AtomicU32::new(1);
static HAS_OVERFLOW: AtomicBool = AtomicBool::new(false);

pub fn has_overflow() -> bool {
    HAS_OVERFLOW.load(Ordering::Relaxed)
}
pub fn open_overflow() {
    send(Command::Overflow(Instant::now()));
}

fn overflow_button(class: &str, id: &str, name: &str) -> bool {
    class == "systemtray.normalbutton"
        && matches!(id, "systemtrayicon" | "systemtray.chevronicon" | "chevron")
        && matches!(name, "隐藏的图标菜单" | "显示隐藏的图标" | "显示隐藏图标" | "hidden icon menu" | "show hidden icons")
}

// Only a complete process enumeration is evidence that a chat client has
// exited. A missing UIA button (e.g. when Explorer is rebuilding) is not.
struct ChatPresence {
    sampled: Instant,
    wechat: bool,
    qq: bool,
}

impl ChatPresence {
    fn new(sampled: Instant, apps: &HashMap<String, u32>) -> Self {
        Self { sampled, wechat: apps.contains_key("weixin") || apps.contains_key("wechat"), qq: apps.contains_key("qq") || apps.contains_key("qqnt") }
    }

    fn absent_after(&self, client: &str, alert: Instant) -> bool {
        let running = match client {
            "wechat" => self.wechat,
            "qq" => self.qq,
            _ => return false,
        };
        !running && self.sampled.saturating_duration_since(alert) >= Duration::from_secs(1)
    }
}

static PRESENCE: Mutex<Option<ChatPresence>> = Mutex::new(None);

pub fn chat_absent_after(client: &str, alert: Instant) -> bool {
    PRESENCE.lock().is_ok_and(|p| p.as_ref().is_some_and(|sample| sample.absent_after(client, alert)))
}

/// The shell receives only display data. UI Automation interfaces stay in their COM apartment.
pub fn start_accessible(post: Post<Event>) {
    let (tx, rx) = sync_channel(8);
    let stopped = Arc::new(AtomicBool::new(false));
    let Ok(mut slot) = WORKER.lock() else { return };
    if let Some(old) = slot.replace(Worker { tx, stopped: stopped.clone() }) {
        old.stopped.store(true, Ordering::Release);
    }
    let worker = std::thread::Builder::new().name("tray-accessibility".into()).spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            post(Event::Icons(vec![]));
            return;
        }
        if let Ok(reader) = Reader::new() {
            reader.run(rx, &stopped, post);
        } else if !stopped.load(Ordering::Acquire) {
            post(Event::Icons(vec![]));
        }
        CoUninitialize();
    });
    if worker.is_err() {
        slot.take();
    }
}

fn send(command: Command) {
    if let Ok(slot) = WORKER.lock() {
        if let Some(worker) = slot.as_ref() {
            let _ = worker.tx.try_send(command);
        }
    }
}

pub fn request_menu(uid: u32) -> bool {
    WORKER.lock().ok().and_then(|s| s.as_ref().map(|w| w.tx.try_send(Command::Menu(uid, Instant::now())).is_ok())).unwrap_or(false)
}

pub fn refresh_accessible() {
    send(Command::Refresh);
}

pub fn stop_accessible() {
    if let Ok(mut slot) = WORKER.lock() {
        if let Some(worker) = slot.take() {
            worker.stopped.store(true, Ordering::Release);
        }
    }
}

pub(super) fn activate(uid: u32, click: Click) {
    // Invoking the default action once is enough, including on a double-click.
    if matches!(click, Click::Left | Click::Right) {
        send(Command::Action(uid, click));
    }
}

struct Button {
    element: IUIAutomationElement,
    explorer: u32,
    icon: Icon,
}

impl Button {
    fn show_menu(&self) -> bool {
        unsafe {
            self.element.CurrentProcessId().ok() == Some(self.explorer as i32)
                && self.element.CurrentIsEnabled().is_ok_and(|x| x.as_bool())
                && self.element.cast::<IUIAutomationElement3>().and_then(|el| el.ShowContextMenu()).is_ok()
        }
    }
    fn invoke(&self, click: Click) {
        unsafe {
            let el = &self.element;
            if el.CurrentProcessId().ok() != Some(self.explorer as i32) || !el.CurrentIsEnabled().is_ok_and(|b| b.as_bool()) {
                return;
            }
            match click {
                Click::Left => {
                    if let Ok(action) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                        let _ = action.Invoke();
                    } else if let Ok(legacy) = el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId) {
                        let _ = legacy.DoDefaultAction();
                    }
                }
                Click::Right => {
                    if let Ok(menu) = el.cast::<IUIAutomationElement3>() {
                        let _ = menu.ShowContextMenu();
                    }
                }
                _ => {}
            }
        }
    }
}

struct Reader {
    ui: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    modern: IUIAutomationCondition,
    classic: IUIAutomationCondition,
    overflow: std::cell::RefCell<Option<(u32, IUIAutomationElement)>>,
}

fn is_system_tray_button(class: &str, id_marker: &str) -> bool {
    let system = [
        "chevron",
        "overflow",
        "hiddenicons",
        "notificationcenter",
        "clock",
        "datetime",
        "calendar",
        "controlcenter",
        "quicksettings",
        "showdesktop",
        "inputindicator",
        "keyboard",
        "taskview",
        "language",
        "network",
        "volume",
        "battery",
        "powerbutton",
        "microphone",
        "location",
        "windowssecurity",
        "securityhealth",
        "systemsettings",
    ];
    let honor_control_center = class == "systemtray.notifyiconview" && id_marker.contains("controlcentertrayui");
    !honor_control_center && system.iter().any(|word| id_marker.contains(*word))
}

impl Reader {
    fn new() -> Result<Self> {
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(limits) = ui.cast::<IUIAutomation2>() {
                let _ = limits.SetConnectionTimeout(800);
                let _ = limits.SetTransactionTimeout(1000);
                let _ = limits.SetAutoSetFocus(false);
            }
            let cache = ui.CreateCacheRequest()?;
            cache.SetTreeFilter(&ui.RawViewCondition()?)?;
            for prop in [
                UIA_ProcessIdPropertyId,
                UIA_NamePropertyId,
                UIA_ItemStatusPropertyId,
                UIA_LegacyIAccessibleStatePropertyId,
                UIA_ClassNamePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_IsExpandCollapsePatternAvailablePropertyId,
            ] {
                cache.AddProperty(prop)?;
            }
            let notify = ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("SystemTray.NotifyIconView"))?;
            let normal = ui.CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("SystemTray.NormalButton"))?;
            let modern = ui.CreateOrCondition(&notify, &normal)?;
            let classic = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
            Ok(Self { ui, cache, modern, classic, overflow: Default::default() })
        }
    }

    fn run(&self, rx: Receiver<Command>, stopped: &AtomicBool, post: Post<Event>) {
        let mut buttons = vec![];
        let mut sent: Option<Vec<Icon>> = None;
        let mut shortcuts = vec![];
        let mut checked = None;
        loop {
            if stopped.load(Ordering::Acquire) {
                return;
            }
            let sampled = Instant::now();
            let apps = processes();
            if let Ok(mut presence) = PRESENCE.lock() {
                *presence = apps.as_ref().map(|apps| ChatPresence::new(sampled, apps));
            }
            // Reuse this sample for UIA, pruning cached shortcuts and the
            // less frequent registry pass. Retry a failed sample in 2 s.
            let ready = apps.is_some();
            if let Some(apps) = apps {
                self.overflow.borrow_mut().take();
                let next = self.scan(&buttons, &apps);
                HAS_OVERFLOW.store(self.overflow.borrow().is_some(), Ordering::Relaxed);
                if stopped.load(Ordering::Acquire) {
                    return;
                }
                prune_shortcuts(&mut shortcuts, &apps);
                if checked.is_none_or(|t: Instant| t.elapsed() >= Duration::from_secs(6)) {
                    shortcuts = running_shortcuts(&shortcuts, apps);
                    checked = Some(Instant::now());
                }
                let mut model: Vec<_> = next.iter().map(|b| b.icon.clone()).collect();
                merge_shortcuts(&mut model, &shortcuts);
                model.sort_by_key(|icon| match super::chat_kind(icon) {
                    Some("wechat") => 0,
                    Some("qq") => 1,
                    _ => 2,
                });
                if sent.as_ref() != Some(&model) {
                    post(Event::Icons(model.clone()));
                    sent = Some(model);
                }
                buttons = next;
            }
            let chat_active = sent.as_ref().is_some_and(|icons| icons.iter().any(|icon| super::chat_kind(icon).is_some()));
            let wait = if !ready || chat_active { 2 } else { 6 };
            match rx.recv_timeout(Duration::from_secs(wait)) {
                Err(RecvTimeoutError::Disconnected) => return,
                Ok(Command::Refresh) => checked = None,
                Ok(Command::Overflow(started)) if !stopped.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(1) => {
                    if let Some((explorer, el)) = self.overflow.borrow().as_ref() {
                        unsafe {
                            if el.CurrentProcessId().ok() == Some(*explorer as i32)
                                && el.CurrentIsEnabled().is_ok_and(|v| v.as_bool())
                                && el.CurrentName().is_ok_and(|name| {
                                    overflow_button(
                                        &el.CurrentClassName().map(|x| first_line(&x)).unwrap_or_default(),
                                        &el.CurrentAutomationId().map(|x| first_line(&x)).unwrap_or_default(),
                                        &first_line(&name),
                                    )
                                })
                            {
                                if let Ok(invoke) = el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                                    let _ = invoke.Invoke();
                                }
                            }
                        }
                    }
                }
                Ok(Command::Menu(uid, started)) => {
                    let target = buttons.iter().find(|b| b.icon.uid == uid);
                    let opened = ready && !stopped.load(Ordering::Acquire) && started.elapsed() < Duration::from_millis(1000) && target.is_some_and(Button::show_menu);
                    post(Event::MenuResult(uid, opened));
                }
                Ok(Command::Action(uid, click)) if ready && !stopped.load(Ordering::Acquire) => {
                    if let Some(button) = buttons.iter().find(|b| b.icon.uid == uid) {
                        button.invoke(click);
                    }
                }
                _ => {}
            }
        }
    }

    fn scan(&self, old: &[Button], apps: &HashMap<String, u32>) -> Vec<Button> {
        let mut buttons = Vec::new();
        let Some(bar) = taskbar::explorer_bars().into_iter().find(|&h| wins::class(h) == "Shell_TrayWnd") else { return buttons };
        let explorer = wins::pid(bar);
        if explorer == 0 {
            return buttons;
        }
        let mut scan = Scan { explorer, old, buttons: &mut buttons, apps };
        self.modern_buttons(&mut scan, bar);
        unsafe {
            // Older Explorer versions host the accessibility buttons inside a toolbar.
            if scan.buttons.is_empty() {
                if let Ok(tray) = FindWindowExW(Some(bar), None, w!("TrayNotifyWnd"), None) {
                    let pager = FindWindowExW(Some(tray), None, w!("SysPager"), None).unwrap_or(tray);
                    self.toolbar(&mut scan, pager);
                }
            }
            for class in [w!("TopLevelWindowForOverflowXamlIsland"), w!("NotifyIconOverflowWindow")] {
                if let Ok(overflow) = FindWindowW(class, None) {
                    if wins::pid(overflow) == explorer {
                        self.modern_buttons(&mut scan, overflow);
                        self.toolbar(&mut scan, overflow);
                    }
                }
            }
        }
        buttons
    }

    // Hidden XAML taskbars can expose only a shell through the parent HWND.
    // Query existing content bridges directly, without opening or unhiding anything.
    fn modern_buttons(&self, scan: &mut Scan<'_>, host: HWND) {
        use windows::Win32::Foundation::LPARAM;
        unsafe extern "system" fn collect(child: HWND, arg: LPARAM) -> windows::core::BOOL {
            let bridges = unsafe { &mut *(arg.0 as *mut Vec<HWND>) };
            if matches!(wins::class(child).as_str(), "Windows.UI.Composition.DesktopWindowContentBridge" | "Microsoft.UI.Content.DesktopChildSiteBridge") {
                bridges.push(child);
            }
            (bridges.len() < 8).into()
        }
        self.buttons(scan, host, &self.modern);
        let mut bridges: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumChildWindows(Some(host), Some(collect), LPARAM(&mut bridges as *mut _ as isize));
        }
        for bridge in bridges {
            self.buttons(scan, bridge, &self.modern);
        }
    }

    // A NormalButton can also be a chevron, an input indicator or a shell action.
    // Require a positive app match, even if the button advertises Invoke.
    fn app_button(scan: &mut Scan<'_>, el: &IUIAutomationElement, name: &str, kind: Option<&str>) -> bool {
        let id = unsafe { el.CachedAutomationId() }.map(|s| first_line(&s)).unwrap_or_default();
        let class = unsafe { el.CachedClassName() }.map(|s| first_line(&s)).unwrap_or_default();
        let expands = unsafe { el.GetCachedPropertyValue(UIA_IsExpandCollapsePatternAvailablePropertyId) }.ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false);
        if expands || class == "systemtray.accentbutton" {
            return false;
        }
        let marker = normalized(&id);
        if is_system_tray_button(&class, &marker) {
            return false;
        }
        let apps = scan.apps;
        let running = |names: &[&str]| names.iter().any(|n| apps.contains_key(*n));
        match kind {
            Some("wechat") => return running(&["weixin", "wechat"]),
            Some("qq") => return running(&["qq", "qqnt"]),
            _ => {}
        }
        let short = name.split(['(', '（', '[', '【', ':', '：', ',', '，', '|', '·']).next().unwrap_or("").trim();
        let key = normalized(short);
        match key.as_str() {
            "企业微信" | "wecom" => running(&["wxwork"]),
            "飞书" | "lark" | "feishu" => running(&["feishu", "lark"]),
            "钉钉" | "dingtalk" => running(&["dingtalk"]),
            "腾讯会议" | "tencentmeeting" => running(&["wemeetapp"]),
            "百度网盘" => running(&["baidunetdisk"]),
            "微软电脑管家" => running(&["mspcmanager"]),
            "荣耀电脑管家" | "honorpcmanager" => running(&["pcmanagertray", "pcmanager"]),
            "荣耀超级工作台" | "荣耀工作台" | "honorsuperworkstation" | "honorworkstation" => running(&["hnofficecentertray", "hnofficecenter"]),
            "荣耀控制中心" | "honorcontrolcenter" => running(&["controlcentertrayui"]),
            "onedrive" | "microsoftonedrive" => running(&["onedrive"]),
            "microsoftteams" | "teams" => running(&["msteams", "teams"]),
            "googlechrome" => running(&["chrome"]),
            "microsoftedge" => running(&["msedge"]),
            "explorer" | "shellexperiencehost" | "startmenuexperiencehost" | "searchhost" | "runtimebroker" | "dwm" | "securityhealthsystray" | "systemsettings" | "ctfmon" => false,
            _ => apps.contains_key(&key),
        }
    }

    fn toolbar(&self, scan: &mut Scan<'_>, parent: HWND) {
        if let Ok(toolbar) = unsafe { FindWindowExW(Some(parent), None, w!("ToolbarWindow32"), None) } {
            self.buttons(scan, toolbar, &self.classic);
        }
    }

    fn buttons(&self, scan: &mut Scan<'_>, host: HWND, condition: &IUIAutomationCondition) {
        if wins::pid(host) != scan.explorer {
            return;
        }
        unsafe {
            let Ok(root) = self.ui.ElementFromHandle(host) else { return };
            let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, condition, &self.cache) else { return };
            for idx in 0..found.Length().unwrap_or(0).min(128) {
                let Ok(el) = found.GetElement(idx) else { continue };
                if el.CachedProcessId().ok() != Some(scan.explorer as i32) {
                    continue;
                }
                let Ok(name) = el.CachedName() else { continue };
                let name = first_line(&name);
                if name.is_empty() {
                    continue;
                }
                if overflow_button(&el.CachedClassName().map(|x| first_line(&x)).unwrap_or_default(), &el.CachedAutomationId().map(|x| first_line(&x)).unwrap_or_default(), &name) {
                    self.overflow.replace(Some((scan.explorer, el)));
                    continue;
                }
                let kind = chat(&name);
                if !Self::app_button(scan, &el, &name, kind) {
                    continue;
                }
                let attention = kind.is_some() && {
                    let state = el.GetCachedPropertyValue(UIA_LegacyIAccessibleStatePropertyId).ok().and_then(|v| u32::try_from(&v).ok()).unwrap_or(0);
                    let status = el.CachedItemStatus().map(|v| first_line(&v)).unwrap_or_default();
                    signal(state, &name, &status)
                };
                let same = |b: &Button| b.explorer == scan.explorer && self.ui.CompareElements(&el, &b.element).is_ok_and(|v| v.as_bool());
                if scan.buttons.iter().any(same) {
                    continue;
                }
                let previous = scan.old.iter().find(|b| same(b));
                let mut icon = previous.filter(|b| super::chat_kind(&b.icon) == kind).map(|b| b.icon.clone()).unwrap_or_else(|| scan.describe(&name, kind));
                icon.accessible = Some(Access { chat: kind, attention });
                scan.buttons.push(Button { element: el, explorer: scan.explorer, icon });
            }
        }
    }
}

struct Scan<'a> {
    explorer: u32,
    old: &'a [Button],
    buttons: &'a mut Vec<Button>,
    apps: &'a HashMap<String, u32>,
}

// Never retain the raw UIA Name or ItemStatus. Those strings can also carry status
// lines. The public label is a known product name, executable stem or a placeholder.
fn first_line(value: &[u16]) -> String {
    let len = value.iter().take(96).take_while(|&&c| !matches!(c, 0 | 10 | 13)).count();
    String::from_utf16_lossy(&value[..len]).trim().to_ascii_lowercase()
}

const CLIENTS: [(&str, &str); 5] = [("微信", "wechat"), ("wechat", "wechat"), ("weixin", "wechat"), ("腾讯qq", "qq"), ("qq", "qq")];

// A badge is a short count, not an account number. Accept only a complete
// bracketed counter immediately before or after the product's exact name.
fn badge(text: &str) -> Option<(&str, bool)> {
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')] {
        let (value, rest) = if let Some(s) = text.strip_prefix(open) {
            s.split_once(close)?
        } else if let Some(s) = text.strip_suffix(close) {
            let (rest, value) = s.rsplit_once(open)?;
            (value, rest)
        } else {
            continue;
        };
        let n = value.trim();
        let n = n.strip_suffix('+').unwrap_or(n);
        if (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) {
            return Some((rest.trim(), n.parse::<u16>().ok()? > 0));
        }
    }
    None
}

fn chat(name: &str) -> Option<&'static str> {
    if let Some((base, _)) = badge(name) {
        if let Some(kind) = CLIENTS.iter().find_map(|&(label, kind)| (base == label).then_some(kind)) {
            return Some(kind);
        }
    }
    for (prefix, kind) in CLIENTS {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() || rest.starts_with(|c: char| !c.is_alphabetic()) || marker(rest).is_some() {
                return Some(kind);
            }
        }
    }
    None
}

fn signal(state: u32, name: &str, status: &str) -> bool {
    let alert = STATE_SYSTEM_ALERT_LOW | STATE_SYSTEM_ALERT_MEDIUM | STATE_SYSTEM_ALERT_HIGH | STATE_SYSTEM_ANIMATED;
    if state & alert != 0 {
        return true;
    }
    // Only the public marker is retained, never a tooltip, person or count.
    let Some(client) = chat(name) else { return false };
    let is_product = |text: &str| CLIENTS.iter().any(|&(label, kind)| label == text && client == kind);
    let counter = |s: &str| badge(s).and_then(|(base, on)| (base.is_empty() || is_product(base)).then_some(on));
    let tail = CLIENTS.iter().find_map(|&(label, kind)| name.strip_prefix(label).filter(|_| kind == client)).unwrap_or("");
    counter(status).or_else(|| marker(status)).or_else(|| counter(name)).or_else(|| marker(tail)).unwrap_or(false)
}

// Parse only complete status labels. In particular "未读：0" and "0 条未读"
// are clear states, not alerts. Do not search arbitrary prose for keywords.
fn marker(text: &str) -> Option<bool> {
    let flat = text.replace([' ', '\t'], "");
    let trim = |c: char| matches!(c, ':' | '：' | '-' | '·' | ',' | '，' | '(' | ')' | '（' | '）' | '[' | ']' | '【' | '】');
    let s = flat.trim_matches(trim);
    match s {
        "已读" | "无新消息" | "无未读" | "暂无未读" | "无未读消息" | "没有新消息" | "nounread" | "nounreadmessages" | "nonewmessages" | "0" => return Some(false),
        "红点" | "有红点" | "有消息提醒" | "reddot" => return Some(true),
        _ => {}
    }
    let s = s.strip_prefix('有').unwrap_or(s);
    for label in ["未读消息", "新消息", "未读", "unreadmessages", "unreadmessage", "unread", "newmessages", "newmessage"] {
        if s == label {
            return Some(true);
        }
        let Some(count) = s.strip_suffix(label).or_else(|| s.strip_prefix(label)) else { continue };
        let count = count.trim_matches(trim).trim_end_matches(['条', '个', '則']).trim_matches(trim);
        let count = count.strip_suffix('+').unwrap_or(count);
        if (1..=4).contains(&count.len()) && count.bytes().all(|b| b.is_ascii_digit()) {
            return Some(count.parse::<u16>().ok()? > 0);
        }
    }
    None
}

fn normalized(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

// Process names are only a way to find a display icon. They must never be used
// as a click destination, a window handle, or authorization to control an app.
fn processes() -> Option<HashMap<String, u32>> {
    let mut apps = HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut row = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut result = Process32FirstW(snapshot, &mut row);
        while result.is_ok() {
            let exe = util::text(&row.szExeFile);
            let stem = normalized(&util::file_stem(&exe));
            if stem.chars().count() >= 2 {
                apps.entry(stem).or_insert(row.th32ProcessID);
            }
            result = Process32NextW(snapshot, &mut row);
        }
        let _ = windows::Win32::Foundation::CloseHandle(snapshot);
        if apps.is_empty() || result.err()?.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
            return None;
        }
    }
    Some(apps)
}

fn fixed_drive(path: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(root) = path.get(..3) else { return false };
    // Only fixed local volumes, never UNC, device paths or a mapped network drive.
    root.ends_with(":\\") && root.as_bytes()[0].is_ascii_alphabetic() && unsafe { GetDriveTypeW(&HSTRING::from(root)) } == 3
}

fn local_icon(path: &str) -> Option<Arc<image::Pixels>> {
    if !fixed_drive(path) {
        return None;
    }
    unsafe {
        let mut icon = HICON::default();
        if ExtractIconExW(&HSTRING::from(path), 0, Some(&mut icon), None, 1) != 1 || icon.is_invalid() {
            return None;
        }
        let pixels = image::from_hicon(icon);
        let _ = DestroyIcon(icon);
        pixels.filter(|p| p.bgra.chunks_exact(4).any(|px| px[3] > 0)).map(|p| Arc::new(image::trim(p)))
    }
}

fn colorful(p: &image::Pixels) -> bool {
    let (mut visible, mut color) = (0, 0);
    for px in p.bgra.chunks_exact(4).filter(|px| px[3] >= 96) {
        visible += 1;
        if px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2]) >= 40 {
            color += 1;
        }
    }
    color > 0 && color * 20 >= visible
}

fn sibling_app_icon(path: &str) -> Option<Arc<image::Pixels>> {
    let stem = util::file_stem(path).to_ascii_lowercase();
    let candidates: &[&str] = match stem.as_str() {
        "pcmanagertray" => &["PCManager.exe"],
        "hnofficecentertray" => &["HnOfficeCenter.exe", "HnWorkStationLauncher.exe"],
        _ => return None,
    };
    let exe = std::path::Path::new(path);
    for name in candidates {
        let candidate = exe.with_file_name(name);
        if candidate.is_file() {
            if let Some(icon) = local_icon(&candidate.to_string_lossy()) {
                return Some(icon);
            }
        }
    }
    None
}

// Only the local executable identified by the running process. The Shell
// can supply a full-color version at a larger size than ExtractIconExW.
fn display_icon(path: &str, chat: bool) -> Option<Arc<image::Pixels>> {
    let small = local_icon(path).or_else(|| sibling_app_icon(path));
    if !chat || small.as_deref().is_some_and(colorful) || !fixed_drive(path) {
        return small;
    }
    let large = crate::apps::icon(path, 48, false).filter(|p| p.bgra.chunks_exact(4).any(|px| px[3] > 0));
    large.filter(|p| small.is_none() || colorful(p)).map(Arc::new).or(small)
}

impl Scan<'_> {
    fn describe(&mut self, name: &str, kind: Option<&str>) -> Icon {
        let apps = self.apps;
        let short = name.split(['(', '（', '[', '【', ':', '：', ',', '，', '|', '·']).next().unwrap_or("").trim();
        let key = normalized(short);
        // Alias only known product names. Never pass an accessible label to the filesystem.
        let (title, aliases): (&str, &[&str]) = match kind {
            Some("wechat") => ("微信", &["weixin", "wechat"]),
            Some("qq") => ("QQ", &["qq", "qqnt"]),
            _ => match key.as_str() {
                "企业微信" | "wecom" => ("企业微信", &["wxwork"]),
                "飞书" | "lark" | "feishu" => ("飞书", &["feishu", "lark"]),
                "钉钉" | "dingtalk" => ("钉钉", &["dingtalk"]),
                "腾讯会议" | "tencentmeeting" => ("腾讯会议", &["wemeetapp"]),
                "百度网盘" => ("百度网盘", &["baidunetdisk"]),
                "微软电脑管家" => ("微软电脑管家", &["mspcmanager"]),
                "荣耀电脑管家" | "honorpcmanager" => ("荣耀电脑管家", &["pcmanagertray", "pcmanager"]),
                "荣耀超级工作台" | "荣耀工作台" | "honorsuperworkstation" | "honorworkstation" => ("荣耀超级工作台", &["hnofficecentertray", "hnofficecenter"]),
                "荣耀控制中心" | "honorcontrolcenter" => ("荣耀控制中心", &["controlcentertrayui"]),
                "windows安全中心" | "windowssecurity" => ("Windows 安全中心", &["securityhealthsystray"]),
                "onedrive" | "microsoftonedrive" => ("OneDrive", &["onedrive"]),
                "microsoftteams" | "teams" => ("Microsoft Teams", &["msteams", "teams"]),
                "googlechrome" => ("Google Chrome", &["chrome"]),
                "microsoftedge" => ("Microsoft Edge", &["msedge"]),
                _ => ("", &[]),
            },
        };
        let path = aliases.iter().copied().chain([key.as_str(), short.split_whitespace().next().unwrap_or("")]).find_map(|alias| {
            let path = util::process_path(*apps.get(alias)?)?;
            if kind.is_some() {
                // A running client can have been renamed to Weixin.exe.old by
                // its updater. Use the same verified sibling as the fallback.
                if !aliases.contains(&alias) {
                    return None;
                }
                return existing_image_target(&path, alias).map(str::to_owned);
            }
            (normalized(&util::file_stem(&path)) == alias).then_some(path)
        });
        let tip = if !title.is_empty() {
            title.to_owned()
        } else if let Some(path) = &path {
            util::file_stem(path)
        } else {
            format!("后台应用 {}", self.buttons.len() + 1)
        };
        let n = self.buttons.iter().filter(|b| b.icon.tip == tip).count() as u32;
        let pin_key = smooth_core::config::tray_key(&format!("accessible:{}", normalized(&tip)), n);
        let image = path.as_deref().and_then(|p| display_icon(p, kind.is_some()));
        Icon { uid: SERIAL.fetch_add(1, Ordering::Relaxed), tip, pin_key, image, matched_path: path, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_native_overflow_needs_system_class_id_and_exact_label() {
        assert!(overflow_button("systemtray.normalbutton", "systemtrayicon", "隐藏的图标菜单"));
        assert!(overflow_button("systemtray.normalbutton", "systemtrayicon", "show hidden icons"));
        assert!(!overflow_button("systemtray.notifyiconview", "systemtrayicon", "隐藏的图标菜单"));
        assert!(!overflow_button("systemtray.normalbutton", "systemtrayicon", "微信"));
    }

    #[test]
    fn luma_honor_control_center_is_distinct_from_windows_shell_button() {
        assert!(is_system_tray_button("systemtray.normalbutton", "controlcenterbutton"));
        assert!(is_system_tray_button("systemtray.notifyiconview", "controlcenterbutton"));
        assert!(!is_system_tray_button("systemtray.notifyiconview", "notifyicongeneratedaumidcontrolcentertrayuiexe"));
    }
    #[test]
    fn luma_tray_only_recognizes_chat_product_names() {
        assert_eq!(chat("qq音乐"), None);
        assert_eq!(chat("qq浏览器"), None);
        assert_eq!(chat("企业微信"), None);
        assert_eq!(chat("微信输入法"), None);
        assert_eq!(chat("微信 (3)"), Some("wechat"));
        assert_eq!(chat("qq：有新消息"), Some("qq"));
        assert_eq!(first_line(&"WeChat\r\ndiscarded".encode_utf16().collect::<Vec<_>>()), "wechat");
    }

    #[test]
    fn luma_tray_attention_requires_a_flag_or_an_unread_marker() {
        assert!(!signal(0, "qq (12345)", ""));
        assert!(!signal(0, "微信", "0 条未读"));
        assert!(!signal(0, "wechat", "no new messages"));
        assert!(signal(0, "微信", "10 条未读"));
        assert!(signal(0, "qq", "1 unread"));
        assert!(signal(STATE_SYSTEM_ALERT_HIGH, "wechat", ""));
        let icon = Icon { accessible: Some(Access { chat: Some("wechat"), attention: true }), ..Default::default() };
        assert!(icon.available() && super::super::is_accessible(&icon) && super::super::wants_attention(&icon));
        assert_eq!(super::super::chat_kind(&icon), Some("wechat"));
        assert!(!super::super::is_accessible(&Icon::default()));
    }

    #[test]
    fn luma_chat_counter_is_bound_to_the_whole_product_label() {
        for (label, kind) in [("微信（3）", "wechat"), ("[99+] wechat", "wechat"), ("(1)微信", "wechat"), ("qq 【7】", "qq")] {
            assert_eq!(chat(label), Some(kind));
            assert!(signal(0, label, ""), "{label}");
        }
        for label in ["(0)微信", "微信 (000)", "qq (12345)", "微信 [3] 其他", "(1)微信输入法", "qq音乐 (7)", "企业微信 (1)"] {
            assert!(!signal(0, label, ""), "{label}");
        }
    }

    #[test]
    fn luma_chat_only_uses_explicit_public_alert_states() {
        for status in ["未读：2", "1 条新消息", "红点", "99+ unread messages", "new messages: 1", "(1)"] {
            assert!(signal(0, "微信", status), "{status}");
        }
        assert!(signal(0, "微信有未读消息", ""));
        assert!(signal(0, "微信 · 未读 (2)", ""));
        for status in ["0", "0 条未读", "未读：0", "unread: 0", "未读消息 (0)", "已读", "no new messages", "无未读消息"] {
            assert!(!signal(0, "微信 (3)", status), "{status}");
        }
        for status in ["已登录", "在线", "1", "屏蔽新消息", "新消息通知已关闭", "无红点", "已读消息", "未读记录 3"] {
            assert!(!signal(0, "微信", status), "{status}");
        }
    }

    #[test]
    fn luma_native_chat_keeps_actions_and_alert_when_receiving_color_artwork() {
        let pixels = |bgra| Arc::new(image::Pixels { w: 1, h: 1, bgra });
        let green = pixels(vec![30, 200, 6, 255]);
        let gray = pixels(vec![90, 90, 90, 255]);
        let shortcut = Icon { uid: 50, shortcut: Some("fixture".into()), accessible: Some(Access { chat: Some("wechat"), attention: false }), image: Some(green.clone()), ..Default::default() };
        for image in [None, Some(gray.clone())] {
            let mut model = vec![Icon { uid: 4, image, accessible: Some(Access { chat: Some("wechat"), attention: true }), ..Default::default() }];
            merge_shortcuts(&mut model, std::slice::from_ref(&shortcut));
            assert_eq!(model.len(), 1);
            let icon = &model[0];
            assert_eq!(icon.uid, 4);
            assert!(super::super::is_accessible(icon) && super::super::wants_attention(icon));
            assert!(Arc::ptr_eq(icon.image.as_ref().unwrap(), &green));
        }
    }
}

fn same_app(a: &Icon, b: &Icon) -> bool {
    a.tip.eq_ignore_ascii_case(&b.tip) || (super::chat_kind(a).is_some() && super::chat_kind(a) == super::chat_kind(b))
}

fn merge_shortcuts(model: &mut Vec<Icon>, shortcuts: &[Icon]) {
    for extra in shortcuts {
        if let Some(native) = model.iter_mut().find(|icon| same_app(icon, extra)) {
            if native.matched_path.is_none() {
                native.matched_path.clone_from(&extra.shortcut);
            }
            // Keep the native UID, attention state and click target. A shortcut
            // can contribute artwork but must never replace a live UIA button.
            if let Some(candidate) = extra.image.as_deref() {
                let prefer_color = super::chat_kind(native).is_some() && colorful(candidate);
                if native.image.as_deref().is_none_or(|p| prefer_color && !colorful(p)) {
                    native.image = extra.image.clone();
                }
            }
        } else {
            model.push(extra.clone());
        }
    }
}

fn registered_stem(file: &str) -> Option<String> {
    let name = file.trim().trim_matches('"').rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    let stem = name.strip_suffix(".exe")?;
    if stem.len() < 2 || matches!(stem, "explorer" | "rundll32" | "svchost" | "dllhost" | "brimdeck" | "lumadeck" | "lumaisland" | "smoothpreview" | "perchlite" | "taskhostw" | "msiexec") {
        return None;
    }
    Some(stem.into())
}

// After an in-place update Toolhelp still reports Weixin.exe, while the
// running image has been renamed to e.g. Weixin.exe.old. Only recover the
// exact registered sibling, never run a command from the registry or image.
fn image_target<'a>(path: &'a str, stem: &str) -> Option<&'a str> {
    if !path.get(1..3).is_some_and(|d| d == ":\\") {
        return None;
    }
    if registered_stem(path).as_deref() == Some(stem) {
        return Some(path);
    }
    if !matches!(stem, "weixin" | "wechat" | "qq" | "qqnt") {
        return None;
    }
    let (target, suffix) = path.rsplit_once('.')?;
    if !matches!(suffix.to_ascii_lowercase().as_str(), "old" | "bak" | "tmp" | "del") || registered_stem(target).as_deref() != Some(stem) {
        return None;
    }
    Some(target)
}

fn existing_image_target<'a>(path: &'a str, stem: &str) -> Option<&'a str> {
    let target = image_target(path, stem)?;
    (target == path || (fixed_drive(target) && std::path::Path::new(target).is_file())).then_some(target)
}

fn prune_shortcuts(shortcuts: &mut Vec<Icon>, apps: &HashMap<String, u32>) {
    shortcuts.retain(|i| i.pin_key.strip_prefix("running:").is_some_and(|k| apps.contains_key(k)));
}

/// Windows 11 builds the native overflow tree lazily. Use only the intersection
/// of registered icon executables and applications that are running right now.
/// Shell UI only activates an existing window or a matching Start-menu app.
fn running_shortcuts(previous: &[Icon], mut apps: HashMap<String, u32>) -> Vec<Icon> {
    use windows::Win32::System::Registry::HKEY_CURRENT_USER;
    const NOTIFY: &str = r"Control Panel\NotifyIconSettings";
    if taskbar::explorer_bars().is_empty() {
        return previous.to_vec();
    }
    let keys = util::reg_keys(HKEY_CURRENT_USER, NOTIFY);
    if keys.is_empty() {
        // A transient registry failure does not invalidate a still-running
        // program. Stopped processes were already pruned from this slice.
        return previous.to_vec();
    }
    let mut out = Vec::new();
    for k in keys.into_iter().take(1024) {
        let Some(registered) = util::reg_text(HKEY_CURRENT_USER, &format!(r"{NOTIFY}\{k}"), "ExecutablePath") else { continue };
        let Some(stem) = registered_stem(&registered) else { continue };
        let key = normalized(&stem);
        let Some(&pid) = apps.get(&key) else { continue };
        let Some(image) = util::process_path(pid) else { continue };
        let Some(target) = existing_image_target(&image, &stem) else { continue };
        let path = target.to_owned();
        // Known-folder identifiers are used in place of the system drive or program folders.
        if registered.contains(":\\") && !registered.trim_matches('"').eq_ignore_ascii_case(&path) {
            continue;
        }
        apps.remove(&key);
        if let Some(old) = previous.iter().find(|o| o.shortcut.as_ref() == Some(&path)) {
            out.push(old.clone());
            continue;
        }
        let (label, chat) = match stem.as_str() {
            "weixin" | "wechat" => ("微信", Some("wechat")),
            "qq" | "qqnt" => ("QQ", Some("qq")),
            "wxwork" => ("企业微信", None),
            "feishu" => ("飞书", None),
            "dingtalk" => ("钉钉", None),
            "baidunetdisk" => ("百度网盘", None),
            "securityhealthsystray" => ("Windows 安全中心", None),
            "onedrive" => ("OneDrive", None),
            "wemeetapp" => ("腾讯会议", None),
            "mspcmanager" => ("微软电脑管家", None),
            "pcmanagertray" | "pcmanager" => ("荣耀电脑管家", None),
            "hnofficecentertray" | "hnofficecenter" => ("荣耀超级工作台", None),
            "controlcentertrayui" => ("荣耀控制中心", None),
            _ => ("", None),
        };
        let tip = if label.is_empty() { util::file_stem(&path) } else { label.to_string() };
        let icon = Icon {
            uid: SERIAL.fetch_add(1, Ordering::Relaxed),
            pin_key: format!("running:{key}"),
            tip,
            image: display_icon(&path, chat.is_some()),
            shortcut: Some(path),
            accessible: Some(Access { chat, attention: false }),
            ..Default::default()
        };
        out.push(icon);
    }
    out.sort_by(|a, b| a.tip.cmp(&b.tip));
    out
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;
    #[test]
    fn luma_chat_exit_requires_a_complete_sample_after_the_latest_alert() {
        let now = Instant::now();
        let apps = HashMap::from([("qqnt".to_string(), 4)]);
        let snapshot = ChatPresence::new(now + Duration::from_secs(1), &apps);
        assert!(snapshot.absent_after("wechat", now));
        assert!(!snapshot.absent_after("qq", now));
        assert!(!snapshot.absent_after("unknown", now));
        assert!(!snapshot.absent_after("wechat", now + Duration::from_millis(1)));
        assert!(!snapshot.absent_after("wechat", now + Duration::from_secs(2)));
    }

    #[test]
    fn luma_shortcut_cache_drops_stopped_clients_before_registry_refresh() {
        let mut icons = ["weixin", "qq", "other"].map(|key| Icon { pin_key: format!("running:{key}"), ..Default::default() }).to_vec();
        let apps = HashMap::from([("weixin".to_owned(), 8), ("other".to_owned(), 9)]);
        prune_shortcuts(&mut icons, &apps);
        assert_eq!(icons.len(), 2);
        assert_eq!(icons[0].pin_key, "running:weixin");
        assert_eq!(icons[1].pin_key, "running:other");
    }

    #[test]
    fn luma_chat_update_only_matches_the_registered_sibling() {
        assert_eq!(image_target(r"D:\App\Weixin.exe.old", "weixin"), Some(r"D:\App\Weixin.exe"));
        assert_eq!(image_target(r"D:\App\QQ.exe.BAK", "qq"), Some(r"D:\App\QQ.exe"));
        assert_eq!(image_target(r"D:\App\Weixin.exe", "weixin"), Some(r"D:\App\Weixin.exe"));
        for path in [r"D:\Weixin.exe.exe", r"D:\WeixinHelper.exe.old", r"D:\Weixin.exe.tmp.old", r"D:\Weixin.exe /old", r"\\share\Weixin.exe.old"] {
            assert!(image_target(path, "weixin").is_none());
        }
        assert!(image_target(r"D:\App\Other.exe.old", "other").is_none());
    }

    #[test]
    fn luma_running_must_be_a_program_not_a_command() {
        assert_eq!(registered_stem(r"{ROOT}\Tencent\Weixin.exe").as_deref(), Some("weixin"));
        for x in [r"D:\abc.exe /switch", "BrimDeck.exe", "rundll32.exe", "Explorer.exe", "app.lnk", ""] {
            assert!(registered_stem(x).is_none());
        }
        let i = Icon { shortcut: Some("x".into()), accessible: Some(Access { chat: Some("wechat"), attention: false }), ..Default::default() };
        assert!(i.available() && !super::super::is_accessible(&i));
    }
}
