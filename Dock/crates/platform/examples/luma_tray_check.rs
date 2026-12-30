//! Class and pattern counts only. No names, help text, labels, values or raw IDs in output.
//! Each subtree is reported separately, so a bridge can overlap its parent.
use smooth_platform::{taskbar, wins};
use std::collections::BTreeMap;
use windows::core::{w, Interface, Result, BOOL};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, FindWindowW};

#[derive(Default)]
struct Counts {
    total: usize,
    invoke: usize,
    legacy: usize,
    expand: usize,
    offscreen: usize,
}

// Never print the AutomationId itself, including when it contains a filename or a GUID.
fn category(node: &IUIAutomationElement) -> &'static str {
    let Ok(id) = (unsafe { node.CachedAutomationId() }) else { return "unavailable" };
    let id = String::from_utf16_lossy(&id).to_ascii_lowercase();
    match id.as_str() {
        "" => "empty",
        "systemtrayicon" | "notifyicon" | "notifyiconview" | "notificationareaicon" => "notification-icon",
        "notificationchevron" | "chevron" | "overflowbutton" | "hiddensystemtrayicons" | "showhiddenicons" => "overflow-arrow",
        "controlcenterbutton" | "systemtraycontrolcenter" | "quicksettingsbutton" | "controlcenter" => "quick-settings",
        "notificationcenterbutton" | "notificationcenter" | "clockbutton" | "clock" | "datetimebutton" => "clock-or-center",
        "showdesktopbutton" | "showdesktop" => "show-desktop",
        "inputindicatorbutton" | "inputindicator" | "languageindicator" | "touchkeyboard" => "input",
        "volume" | "network" | "power" | "battery" | "microphone" | "location" | "windowssecurity" => "system",
        _ if id.bytes().all(|c| c.is_ascii_digit()) => "numeric",
        _ if id.contains(".exe") => "exe-like",
        _ if id.trim_matches(['{', '}']).len() == 36 && id.trim_matches(['{', '}']).bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') => "guid-like",
        _ => "other",
    }
}

fn report(ui: &IUIAutomation, host: HWND, explorer: u32) -> Result<()> {
    unsafe {
        let raw = ui.RawViewCondition()?;
        let cache = ui.CreateCacheRequest()?;
        cache.SetTreeFilter(&raw)?;
        for property in [
            UIA_ClassNamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_ProcessIdPropertyId,
            UIA_IsInvokePatternAvailablePropertyId,
            UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
            UIA_IsExpandCollapsePatternAvailablePropertyId,
            UIA_IsOffscreenPropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        let root = ui.ElementFromHandle(host)?;
        let nodes = root.FindAllBuildCache(TreeScope_Subtree, &raw, &cache)?;
        let mut classes = BTreeMap::<String, Counts>::new();
        for index in 0..nodes.Length()?.min(4096) {
            let Ok(node) = nodes.GetElement(index) else { continue };
            if node.CachedProcessId().ok() != Some(explorer as i32) {
                continue;
            }
            let class = node.CachedClassName().map(|v| String::from_utf16_lossy(&v)).unwrap_or_default();
            let key = if class.is_empty() {
                "(empty)".to_string()
            } else if class.len() <= 120 && class.bytes().all(|b| b.is_ascii_alphanumeric() || b"._#:~-".contains(&b)) {
                class
            } else {
                "(other)".to_string()
            };
            let flag = |prop| node.GetCachedPropertyValue(prop).ok().and_then(|v| bool::try_from(&v).ok()).unwrap_or(false) as usize;
            let key = if key.starts_with("SystemTray.") { format!("{key} kind={}", category(&node)) } else { key };
            let c = classes.entry(key).or_default();
            c.total += 1;
            c.invoke += flag(UIA_IsInvokePatternAvailablePropertyId);
            c.legacy += flag(UIA_IsLegacyIAccessiblePatternAvailablePropertyId);
            c.expand += flag(UIA_IsExpandCollapsePatternAvailablePropertyId);
            c.offscreen += flag(UIA_IsOffscreenPropertyId);
        }
        println!("classes={}", classes.len());
        for (class, c) in classes {
            println!("{class} count={} invoke={} legacy={} expand={} offscreen={}", c.total, c.invoke, c.legacy, c.expand, c.offscreen);
        }
        Ok(())
    }
}

fn inspect(ui: &IUIAutomation, host: HWND, explorer: u32, area: &str) {
    unsafe extern "system" fn collect(child: HWND, arg: LPARAM) -> BOOL {
        let items = unsafe { &mut *(arg.0 as *mut Vec<HWND>) };
        if matches!(wins::class(child).as_str(), "Windows.UI.Composition.DesktopWindowContentBridge" | "Microsoft.UI.Content.DesktopChildSiteBridge" | "TrayNotifyWnd" | "ToolbarWindow32") {
            items.push(child);
        }
        (items.len() < 12).into()
    }
    let mut items = vec![host];
    unsafe {
        let _ = EnumChildWindows(Some(host), Some(collect), LPARAM(&mut items as *mut _ as isize));
    }
    for window in items {
        if wins::pid(window) == explorer && explorer != 0 {
            println!("[{area}/{}]", wins::class(window));
            if report(ui, window, explorer).is_err() {
                println!("uia_failed=true");
            }
        }
    }
}

fn diagnostic() -> Result<()> {
    let ui: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
    if let Ok(limits) = ui.cast::<IUIAutomation2>() {
        unsafe {
            let _ = limits.SetConnectionTimeout(800);
            let _ = limits.SetTransactionTimeout(1200);
        }
    }
    let Some(bar) = taskbar::explorer_bars().into_iter().find(|&h| wins::class(h) == "Shell_TrayWnd") else {
        println!("primary=false");
        return Ok(());
    };
    let explorer = wins::pid(bar);
    inspect(&ui, bar, explorer, "primary");
    let mut overflow = 0;
    for class in [w!("TopLevelWindowForOverflowXamlIsland"), w!("NotifyIconOverflowWindow")] {
        if let Ok(host) = unsafe { FindWindowW(class, None) } {
            if wins::pid(host) == explorer {
                inspect(&ui, host, explorer, "overflow");
                overflow += 1;
            }
        }
    }
    println!("overflow_hosts={overflow}");
    Ok(())
}

fn main() {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            std::process::exit(2);
        }
        let status = diagnostic();
        CoUninitialize();
        if status.is_err() {
            std::process::exit(3);
        }
    }
}
