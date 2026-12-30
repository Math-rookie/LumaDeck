//! Verify the inventory, never invoke a tray button. Output counts and chat availability only.
use smooth_platform::{apps, image::Pixels, tray, util};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;

// Report only aggregate counts. Avoid logging any paths, window names or button strings.
fn chat_processes() {
    let (mut wechat, mut qq, mut renamed) = (0, 0, 0);
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut row = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(s, &mut row).is_ok();
        while ok {
            let name = util::text(&row.szExeFile).to_ascii_lowercase();
            let count = match name.as_str() {
                "weixin.exe" | "wechat.exe" => Some(&mut wechat),
                "qq.exe" | "qqnt.exe" => Some(&mut qq),
                _ => None,
            };
            if let Some(count) = count {
                *count += 1;
                if let Some(path) = util::process_path(row.th32ProcessID) {
                    if !path.to_ascii_lowercase().ends_with(&name) {
                        renamed += 1;
                    }
                }
            }
            ok = Process32NextW(s, &mut row).is_ok();
        }
        let _ = CloseHandle(s);
    }
    println!("wechat_processes={wechat} qq_processes={qq} renamed_chat_images={renamed}");
}

fn colors(pixels: Option<&Pixels>) -> (usize, usize) {
    let (mut visible, mut colorful) = (0, 0);
    if let Some(p) = pixels {
        for px in p.bgra.chunks_exact(4).filter(|px| px[3] >= 96) {
            visible += 1;
            if px[0].max(px[1]).max(px[2]) - px[0].min(px[1]).min(px[2]) >= 40 {
                colorful += 1;
            }
        }
    }
    (visible, colorful)
}

fn main() {
    chat_processes();
    let (tx, rx) = mpsc::sync_channel(1);
    tray::start_accessible(Arc::new(move |event| {
        if let tray::Event::Icons(rows) = event {
            let _ = tx.try_send(rows);
        }
    }));
    let data = rx.recv_timeout(Duration::from_secs(18));
    tray::stop_accessible();
    let Ok(rows) = data else { std::process::exit(2) };
    let installed = apps::installed();
    if let Some(a) = installed.iter().find(|a| a.name == "微信" || a.name.eq_ignore_ascii_case("wechat")) {
        let (visible, color) = colors(apps::icon(&a.id, 48, false).as_ref());
        println!(
            "wechat_start_app shared={} regular_id={} regular_exe={} start_pixels={} colored={}",
            a.shared,
            !a.id.is_empty() && !a.id.contains(':'),
            a.target.to_ascii_lowercase().ends_with("weixin.exe") || a.target.to_ascii_lowercase().ends_with("wechat.exe"),
            visible,
            color
        );
    }
    let matched = |icon: &tray::Icon| tray::shortcut_path(icon).is_some_and(|path| installed.iter().any(|a| !a.shared && !a.id.is_empty() && a.target.eq_ignore_ascii_case(path)));
    println!(
        "inventory={} native={} shortcuts={} installed_match={} with_images={}",
        rows.len(),
        rows.iter().filter(|i| tray::is_accessible(i)).count(),
        rows.iter().filter(|i| tray::shortcut_path(i).is_some()).count(),
        rows.iter().filter(|i| matched(i)).count(),
        rows.iter().filter(|i| i.image.is_some()).count()
    );
    for client in ["wechat", "qq"] {
        let icon = rows.iter().find(|i| tray::chat_kind(i) == Some(client));
        let (visible, colorful) = colors(icon.and_then(|i| i.image.as_deref()));
        let signal = match icon {
            Some(i) if tray::wants_attention(i) => "native_alert",
            Some(i) if tray::is_accessible(i) => "native_no_alert",
            Some(_) => "shortcut",
            None => "absent",
        };
        println!(
            "{client} present={} native={} shortcut_matched={} available={} visible_pixels={visible} color_pixels={colorful} colorful={} signal={signal}",
            icon.is_some(),
            icon.is_some_and(tray::is_accessible),
            icon.is_some_and(matched),
            icon.is_some_and(tray::Icon::available),
            colorful > 0 && colorful * 20 >= visible
        );
    }
}
