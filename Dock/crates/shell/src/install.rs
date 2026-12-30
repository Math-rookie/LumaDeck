//! Portable build: only report startup errors.
use windows::core::{w, Error, HSTRING};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

pub fn failed(e: &Error) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), w!("LumaDeck"), MB_OK | MB_ICONERROR);
    }
}
