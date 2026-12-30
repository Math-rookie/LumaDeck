//! Opt-in registration for the installed copy, under the current user only.
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE,
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("LumaDeck");
const CONFLICT: &str = "同名启动项已被占用，未作更改";
const READ_ERROR: &str = "无法读取启动项，请检查当前用户权限";
const WRITE_ERROR: &str = "无法更改启动项，请检查当前用户权限";
const INVALID_PATH: &str = "无法确定 LumaDeck 的安装路径";
type Result<T> = std::result::Result<T, &'static str>;

fn command(exe: &Path) -> Result<Vec<u8>> {
    let path = exe.to_str().ok_or(INVALID_PATH)?;
    if !exe.is_absolute() || path.contains(['"', '\0']) || !exe.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("LumaDeck.exe")) {
        return Err(INVALID_PATH);
    }
    let line = format!("\"{path}\" --startup");
    if line.encode_utf16().count() > 260 {
        return Err("安装路径过长，无法设置开机自启动");
    }
    Ok(line.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())
}

// Require the exact command including the terminating NUL. A different installation,
// extra arguments, an unexpected value type or a truncated value do not belong to us.
fn registered(value: Option<(REG_VALUE_TYPE, &[u8])>, ours: &[u8]) -> Result<bool> {
    match value {
        None => Ok(false),
        Some((REG_SZ, bytes)) if bytes == ours => Ok(true),
        Some(_) => Err(CONFLICT),
    }
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(change: Option<bool>) -> Result<Option<Self>> {
        let mut key = HKEY::default();
        let access = if change.is_some() { KEY_QUERY_VALUE | KEY_SET_VALUE } else { KEY_QUERY_VALUE };
        let result = unsafe {
            if change == Some(true) {
                RegCreateKeyExW(HKEY_CURRENT_USER, RUN, None, PCWSTR::null(), REG_OPTION_NON_VOLATILE, access, None, &mut key, None)
            } else {
                RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut key)
            }
        };
        match result {
            ERROR_SUCCESS => Ok(Some(Self(key))),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND if change != Some(true) => Ok(None),
            _ if change.is_some() => Err(WRITE_ERROR),
            _ => Err(READ_ERROR),
        }
    }

    fn read(&self, ours: &[u8]) -> Result<bool> {
        let mut bytes = vec![0u8; ours.len()];
        let mut len = bytes.len() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        match unsafe { RegQueryValueExW(self.0, NAME, None, Some(&mut kind), Some(bytes.as_mut_ptr()), Some(&mut len)) } {
            ERROR_FILE_NOT_FOUND => registered(None, ours),
            ERROR_MORE_DATA => Err(CONFLICT),
            ERROR_SUCCESS => registered(Some((kind, &bytes[..len as usize])), ours),
            _ => Err(READ_ERROR),
        }
    }
}

/// A delayed login command is ignored if the setting was turned off in the meantime.
pub fn enabled() -> bool {
    registration(None) == Ok(true)
}

/// None is read-only. Never base an edit on the cached state of the switch.
pub fn registration(change: Option<bool>) -> Result<bool> {
    if cfg!(test) || !crate::installed() {
        return Err("仅安装版支持开机自启动");
    }
    let ours = command(&std::env::current_exe().map_err(|_| INVALID_PATH)?)?;
    let Some(key) = Key::open(change)? else { return Ok(false) };
    let current = key.read(&ours)?;
    let Some(on) = change.filter(|&on| on != current) else { return Ok(current) };
    let result = unsafe {
        if on {
            RegSetValueExW(key.0, NAME, None, REG_SZ, Some(&ours))
        } else {
            RegDeleteValueW(key.0, NAME)
        }
    };
    if result != ERROR_SUCCESS || key.read(&ours)? != on {
        return Err(WRITE_ERROR);
    }
    Ok(on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::REG_EXPAND_SZ;

    #[test]
    fn luma_startup_command_quotes_the_installed_image_and_terminates_utf16() {
        let data = command(Path::new(r"C:\用户\My Apps\LumaDeck.exe")).unwrap();
        let words: Vec<u16> = data.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        assert_eq!(String::from_utf16(&words).unwrap(), "\"C:\\用户\\My Apps\\LumaDeck.exe\" --startup\0");
        for exe in ["LumaDeck.exe", r"C:\Apps\smooth.exe", r"C:\Apps\LumaDeck.exe.old"] {
            assert!(command(Path::new(exe)).is_err());
        }
    }

    #[test]
    fn luma_startup_rejects_foreign_or_malformed_values_even_with_the_same_name() {
        let ours = command(Path::new(r"C:\Apps\LumaDeck.exe")).unwrap();
        let other = command(Path::new(r"C:\Else\LumaDeck.exe")).unwrap();
        assert_eq!(registered(None, &ours), Ok(false));
        assert_eq!(registered(Some((REG_SZ, &ours)), &ours), Ok(true));
        assert_eq!(registered(Some((REG_SZ, &other)), &ours), Err(CONFLICT));
        assert_eq!(registered(Some((REG_EXPAND_SZ, &ours)), &ours), Err(CONFLICT));
        assert_eq!(registered(Some((REG_SZ, &ours[..ours.len() - 2])), &ours), Err(CONFLICT));
        let mut extra = ours.clone();
        extra.extend([0, 0]);
        assert_eq!(registered(Some((REG_SZ, &extra)), &ours), Err(CONFLICT));
    }
}
