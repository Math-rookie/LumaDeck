//! Only the portable instance lock and bounded wait. No watchdog.
use smooth_platform::util;
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

#[link(name = "user32")]
extern "system" {
    fn GetThreadDesktop(dwThreadId: u32) -> isize;
    fn GetUserObjectInformationW(hObj: isize, nIndex: i32, pvInfo: *mut u16, nLength: u32, lpnLengthNeeded: *mut u32) -> i32;
}

fn desktop_name() -> String {
    const UOI_NAME: i32 = 2;
    unsafe {
        let desk = GetThreadDesktop(GetCurrentThreadId());
        if desk == 0 {
            return "default".into();
        }
        let mut buf = [0u16; 128];
        let mut needed = 0u32;
        if GetUserObjectInformationW(desk, UOI_NAME, buf.as_mut_ptr(), (buf.len() * 2) as u32, &mut needed) == 0 {
            return "default".into();
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let name = String::from_utf16_lossy(&buf[..len]).trim().to_ascii_lowercase();
        if name.is_empty() {
            "default".into()
        } else {
            name
        }
    }
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Each data folder has its own instance.
fn name() -> HSTRING {
    HSTRING::from(format!("Local\\LumaDeck-{:016x}", hash(&util::data_dir().to_string_lossy().to_lowercase())))
}

/// Prevent installed, portable, trial and dev copies from sharing one taskbar on the same desktop.
fn desktop_mutex_name(desktop: &str) -> HSTRING {
    HSTRING::from(format!("Local\\LumaDeck-Desktop-{:016x}", hash(&desktop.to_ascii_lowercase())))
}

/// `true` when this is the only instance using this data folder and Win32 desktop.
pub fn alone() -> bool {
    unsafe {
        let Ok(folder) = CreateMutexW(None, false, &name()) else { return false };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(folder);
            return false;
        }
        let desk_name = desktop_mutex_name(&desktop_name());
        let Ok(desktop) = CreateMutexW(None, false, &desk_name) else {
            let _ = CloseHandle(folder);
            return false;
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(desktop);
            let _ = CloseHandle(folder);
            return false;
        }
        true
    }
}

/// Wait until LumaGuard has released the work-area lock after restoring the taskbar.
pub fn wait_work_area_free(time: Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        unsafe {
            match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\LumaDeck-WorkArea")) {
                Ok(h) => {
                    let _ = CloseHandle(h);
                }
                Err(_) => return true,
            }
        }
        if start.elapsed() >= time {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let gone = WaitForSingleObject(p, time.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(p);
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luma_guard_desktop_mutex_separates_desktops_and_unifies_editions() {
        assert_eq!(desktop_mutex_name("Default"), desktop_mutex_name("default"));
        assert_ne!(desktop_mutex_name("Default"), desktop_mutex_name("LumaDeckPrivate123"));
    }
}
