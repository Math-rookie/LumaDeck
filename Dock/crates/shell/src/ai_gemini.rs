//! Google Gemini for Windows (Electron). No generic browser, page title,
//! transcript, notification text, clipboard, renderer IPC or user input.
//! UIA does exact button matching; only the number of hits crosses back.
use super::ai::{generation, Provider, Status};
use smooth_platform::{util, wins};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn gemini(path: &str, local: &str) -> bool {
    let Some(rest) = path.get(local.len()..) else { return false };
    if local.is_empty() || !path[..local.len()].eq_ignore_ascii_case(local) {
        return false;
    }
    let lower = rest.to_ascii_lowercase();
    let Some(version) = lower.strip_prefix(r"\google\gemini\app-").and_then(|s| s.strip_suffix(r"\gemini.exe")) else { return false };
    version.split('.').all(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
}

// Enum only the calling desktop's Chromium top levels. Decline ambiguous
// windows, tool palettes, cloaked desktops, and an unrelated Gemini.exe.
fn main_window(local: &str) -> Option<(HWND, u32)> {
    let mut found = None;
    let mut after = None;
    unsafe {
        for _ in 0..256 {
            let Ok(hwnd) = FindWindowExW(None, after, w!("Chrome_WidgetWin_1"), None) else { return found };
            after = Some(hwnd);
            let style = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
            if !IsWindowVisible(hwnd).as_bool() || style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) || GetWindow(hwnd, GW_OWNER).is_ok_and(|h| !h.is_invalid()) {
                continue;
            }
            let pid = wins::pid(hwnd);
            if !util::process_path(pid).is_some_and(|path| gemini(&path, local)) {
                continue;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4).is_err() || cloaked != 0 {
                continue;
            }
            if found.is_some() {
                return None;
            }
            found = Some((hwnd, pid));
        }
    }
    None
}

// The input switches from "Send message" to "Stop response". A normal
// regenerate menu, update retry or microphone prompt isn't a task failure
// or approval. Never fall back to a substring, generic Stop or generic Retry.
const STOP: &[&str] = &["Stop response", "Stop generating response", "停止回答", "停止生成回答", "停止回复"];
const SEND: &[&str] = &["Send message", "Submit prompt", "发送消息", "提交提示"];
const GOOD: &[&str] = &["Good response", "答得好"];
const BAD: &[&str] = &["Bad response", "答得不好"];
const ONCE: &[&str] = &["Allow once", "允许一次"];
const DENY: &[&str] = &["Don't allow", "Don’t allow", "不允许"];
const RETRY: &[&str] = &["Retry failed task", "Retry task", "Retry sending message", "重试失败的任务", "重试任务", "重新发送消息"];

struct Reader {
    ui: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    stop: IUIAutomationCondition,
    send: IUIAutomationCondition,
    good: IUIAutomationCondition,
    bad: IUIAutomationCondition,
    once: IUIAutomationCondition,
    deny: IUIAutomationCondition,
    retry: IUIAutomationCondition,
}

impl Reader {
    fn new() -> Result<Self> {
        unsafe {
            let ui: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let limits = ui.cast::<IUIAutomation2>()?;
            limits.SetAutoSetFocus(false)?;
            limits.SetConnectionTimeout(600)?;
            limits.SetTransactionTimeout(800)?;
            let cache = ui.CreateCacheRequest()?;
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            cache.SetTreeScope(TreeScope_Element)?;
            // Do not request Name, Text, Value, HelpText or any other string.
            let button = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
            let active = ui.CreatePropertyCondition(UIA_IsEnabledPropertyId, &VARIANT::from(true))?;
            let buttons = |labels: &[&str], enabled: bool| -> Result<IUIAutomationCondition> {
                let matches = labels.iter().map(|&label| ui.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(label)).map(Some)).collect::<Result<Vec<_>>>()?;
                let filtered = ui.CreateAndCondition(&button, &ui.CreateOrConditionFromNativeArray(&matches)?)?;
                if enabled {
                    ui.CreateAndCondition(&filtered, &active)
                } else {
                    Ok(filtered)
                }
            };
            Ok(Self {
                stop: buttons(STOP, true)?,
                send: buttons(SEND, false)?,
                good: buttons(GOOD, false)?,
                bad: buttons(BAD, false)?,
                once: buttons(ONCE, true)?,
                deny: buttons(DENY, true)?,
                retry: buttons(RETRY, true)?,
                ui,
                cache,
            })
        }
    }

    fn sample(&self, window: (HWND, u32), tracking: bool) -> Result<Buttons> {
        unsafe {
            let root = self.ui.ElementFromHandle(window.0)?;
            let count = |filter: &IUIAutomationCondition| root.FindAllBuildCache(TreeScope_Descendants, filter, &self.cache)?.Length();
            if root.CurrentProcessId()? as u32 != window.1 {
                return Ok(Buttons::default());
            }
            let running = count(&self.stop)? == 1;
            // Most samples end here, without scanning for any other buttons.
            if !tracking && !running {
                return Ok(Buttons::default());
            }
            let approval = count(&self.once)? == 1 && count(&self.deny)? == 1;
            if tracking && (running || approval) {
                return Ok(Buttons { running, approval, ..Buttons::default() });
            }
            let buttons = Buttons { running, approval, send: count(&self.send)? == 1, good: count(&self.good)?, bad: count(&self.bad)?, retries: count(&self.retry)? };
            // Reject a mixed sample across a start/stop transition.
            if count(&self.stop)? != running as i32 {
                return Ok(Buttons::default());
            }
            Ok(buttons)
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Buttons {
    running: bool,
    approval: bool,
    send: bool,
    good: i32,
    bad: i32,
    retries: i32,
}

#[derive(Default)]
struct Turn {
    initial: Option<Buttons>,
    waiting: bool,
    pending: Option<Status>,
}

impl Turn {
    fn update(&mut self, b: Buttons) -> Option<Status> {
        let Some(before) = self.initial else {
            if b.running && b.good == b.bad && !b.send {
                self.initial = Some(b);
            }
            return None;
        };
        if b.approval {
            self.pending = None;
            return (!std::mem::replace(&mut self.waiting, true)).then_some(Status::Approval);
        }
        if b.running {
            self.pending = None;
            return std::mem::take(&mut self.waiting).then_some(Status::Clear);
        }
        // Require the same result twice. Existing ratings, history switches,
        // cancellation, navigation and disappearing controls aren't success.
        let next = if b.send && b.good == before.good + 1 && b.bad == before.bad + 1 && b.retries == before.retries {
            Status::Completed
        } else if b.send && b.good == before.good && b.bad == before.bad && b.retries == before.retries + 1 {
            Status::Failed
        } else {
            Status::Clear
        };
        if next != Status::Clear && self.pending.replace(next) != Some(next) {
            return None;
        }
        let waiting = self.waiting;
        *self = Self::default();
        (next != Status::Clear || waiting).then_some(next)
    }
}

pub(crate) fn watch(send: impl Fn(Status) + Send + 'static) {
    let Ok(local) = std::env::var("LOCALAPPDATA") else { return };
    let _ = std::thread::Builder::new().name("gemini-buttons".into()).spawn(move || loop {
        if let Some(epoch) = generation(Provider::Gemini) {
            if let Some(window) = main_window(&local) {
                // No UIA objects or loaded provider while Gemini is absent.
                if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
                    if let Ok(reader) = Reader::new() {
                        let mut turn = Turn::default();
                        let mut last = Instant::now();
                        while generation(Provider::Gemini) == Some(epoch) && main_window(&local) == Some(window) {
                            let Ok(buttons) = reader.sample(window, turn.initial.is_some()) else { break };
                            if generation(Provider::Gemini) != Some(epoch) || wins::pid(window.0) != window.1 || last.elapsed() > Duration::from_secs(10) {
                                break;
                            }
                            last = Instant::now();
                            if let Some(status) = turn.update(buttons) {
                                send(status);
                            }
                            std::thread::sleep(Duration::from_millis(if turn.initial.is_some() { 1400 } else { 2400 }));
                        }
                    }
                    unsafe { CoUninitialize() };
                }
            }
        }
        std::thread::sleep(Duration::from_secs(5));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUN: Buttons = Buttons { running: true, approval: false, send: false, good: 3, bad: 3, retries: 1 };
    const IDLE: Buttons = Buttons { running: false, send: true, ..RUN };
    const COMPLETE: Buttons = Buttons { good: 4, bad: 4, ..IDLE };

    #[test]
    fn luma_gemini_requires_new_stable_controls() {
        let mut turn = Turn::default();
        for b in [IDLE, COMPLETE, RUN, IDLE, COMPLETE, RUN, Buttons::default(), COMPLETE, RUN, Buttons { bad: 3, ..COMPLETE }, RUN, Buttons { good: 6, bad: 6, ..IDLE }, RUN, COMPLETE] {
            assert_eq!(turn.update(b), None);
        }
        assert_eq!(turn.update(COMPLETE), Some(Status::Completed));
        assert_eq!(turn.update(COMPLETE), None);
    }

    #[test]
    fn luma_gemini_permission_resumes_and_fails_once() {
        let mut turn = Turn::default();
        let approval = Buttons { approval: true, ..RUN };
        let failed = Buttons { retries: 2, ..IDLE };
        assert_eq!(turn.update(RUN), None);
        assert_eq!(turn.update(approval), Some(Status::Approval));
        assert_eq!(turn.update(approval), None);
        assert_eq!(turn.update(RUN), Some(Status::Clear));
        assert_eq!(turn.update(failed), None);
        assert_eq!(turn.update(failed), Some(Status::Failed));
        assert_eq!(turn.update(failed), None);
    }

    #[test]
    fn luma_gemini_rejects_ambiguous_processes_and_buttons() {
        let local = r"C:\Local";
        assert!(gemini(r"C:\Local\Google\Gemini\app-1.29.3\Gemini.exe", local));
        assert!(!gemini(r"D:\Local\Google\Gemini\app-1.29.3\Gemini.exe", local));
        assert!(!gemini(r"C:\Local\Google\Gemini\app-1\temp\Gemini.exe", local));
        assert!(!gemini(r"C:\Local\Google\Gemini\app-1.29.3\GeminiConnector.exe", local));
        for label in ["Retry", "Try again", "重试", "Reload", "Retry response"] {
            assert!(!RETRY.contains(&label));
        }
    }
}
