//! Quick settings: what the status island grows into.
use super::bar::{battery_color, battery_glyph, device_color, device_glyph, net_glyph, percent, volume_glyph};
use crate::state::*;
use crate::ui::*;
use smooth_core::config::{Island, Theme, Tile};
use smooth_core::i18n::{pair, tr};
use smooth_core::{rect, Rect};
use smooth_platform::drives::Drive;
use smooth_platform::net::{Bluetooth, Wifi};
use smooth_platform::power::Mode;
use smooth_platform::vpn;
use std::rc::Rc;

const W: f32 = 384.0;
const PAD: f32 = 16.0;
const TRAY_COLS: usize = 8;
/// Where Windows has its Bluetooth devices, and pairs new ones.
const DEVICES: &str = "ms-settings:bluetooth";

/// The icons in the quick settings themselves.
fn tray(st: &State) -> Vec<usize> {
    if st.cfg.bar.tray_arrow {
        vec![]
    } else {
        st.tray_icons()
    }
}
/// All that can be pinned, and last those that are hidden.
fn every_tray(st: &State) -> Vec<usize> {
    let hidden = |i: &usize| st.tray[*i].available() && st.cfg.bar.tray_hidden.contains(&st.tray[*i].pin_key);
    st.tray_icons().into_iter().chain((0..st.tray.len()).filter(hidden)).collect()
}

fn tray_label(st: &State, i: usize) -> String {
    let tip = &st.tray[i].tip;
    if tip.is_empty() {
        tr("App in the background").to_string()
    } else {
        tip.replace(['\r', '\n'], " ")
    }
}

pub(super) fn toggle_pin(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_pin(&key)))
}

pub(super) fn toggle_hidden(key: String) -> Act {
    Act::Set(Rc::new(move |cfg| cfg.bar.toggle_tray_hidden(&key)))
}

pub(super) fn tray_icon(ui: &mut Ui, i: usize, q: Rect) {
    let (tip, key) = (tray_label(ui.st, i), ui.st.tray[i].pin_key.clone());
    if ui.st.tray_drag.as_ref().is_some_and(|d| d.key == key) {
        // It hangs on the pointer, and this is where it would go.
        ui.p.fill(q.center(26.0, 26.0), 9.0, ui.c.track);
    } else {
        ui.picture(&IconRef::File(format!("tray:{i}")), q.center(16.0, 16.0));
    }
    let s = ui.spot(q, &tip, 11.0, Act::Tray(i));
    s.alt = Act::TrayMenu(i);
    s.tip = Some(tip);
    s.drag = Some(key);
}
fn tray_rows(ui: &mut Ui, a: &mut Rect, icons: &[usize], cols: usize) {
    for row in icons.chunks(cols) {
        for (i, r) in row.iter().zip(a.cut_top(42.0).columns(cols, 0.0)) {
            tray_icon(ui, *i, r.center(38.0, 38.0));
        }
    }
}
// Only Explorer buttons and shortcuts that have a matched action belong in the flyout.
// Keep the original indices for native callbacks and bitmap lookup, even after filtering.
const TRAY_PITCH: f32 = 44.0;
const TRAY_PAD: f32 = 10.0;
const TRAY_COL_LIMIT: usize = 5;
const TRAY_EMPTY: (f32, f32) = (152.0, 64.0);

struct TrayEntry {
    index: usize,
    app: Option<String>,
}

pub(crate) const TRAY_DRAG_SIZE: f32 = 44.0;

pub(crate) fn tray_drag_icon(ui: &Ui, i: usize) {
    use smooth_core::color::{rgb, Color};
    let Some(item) = ui.st.tray.get(i) else { return };
    let name = friendly_name(&tray_label(ui.st, i));
    let card = ui.p.area().center(34.0, 34.0);
    if ui.c.edge.is_none() {
        let shadow = if ui.c.dark { 0.30 } else { 0.14 };
        for step in (0..4).rev() {
            let spread = step as f32 * 0.65;
            let shade = rgb(0x02091b).alpha(shadow * (4 - step) as f32 / 10.0);
            ui.p.fill(card.inset(-spread, -spread).offset(0.0, 2.0), 10.0 + spread, shade);
        }
    }
    let fill = if ui.c.dark { ui.c.raised } else { ui.c.card };
    ui.plate(card, 10.0, fill);
    ui.p.stroke(card, 10.0, 1.0, if ui.c.edge.is_some() { ui.c.accent } else { ui.c.accent.alpha(0.55) });
    let icon = card.center(20.0, 20.0);
    let fallback = ui.st.tray_matched_app(i).and_then(|id| ui.st.app_icon(&id));
    if let Some(image) = ui.st.icons.borrow().get(&format!("tray:{i}")).and_then(|o| o.clone()).or(fallback) {
        ui.p.image_fit(&image, icon, 1.0);
    } else {
        let _ = item;
        letter(ui.p, &ui.c, &name, icon);
    }
    if ui.st.tray_alert(i) {
        tray_dot(ui, icon.right(), icon.y + 1.0);
    }
    let _ = Color::WHITE;
}

pub(super) fn status_icon(ui: &mut Ui, i: usize, r: Rect, kind: super::bar::StatusPinKind) {
    use super::bar::StatusPinKind;
    let name = friendly_name(&tray_label(ui.st, i));
    let icon = r.center(20., 20.);
    let item = &ui.st.tray[i];
    let key = item.pin_key.clone();
    match kind {
        StatusPinKind::Preview => {
            let q = r.inset(1.5, 3.5);
            ui.chosen(q, 9.5, 0.24);
            ui.p.stroke(q, 9.5, 1.35, ui.c.accent.alpha(0.82));
        }
        StatusPinKind::Leaving => {
            let q = r.inset(1.5, 3.5);
            ui.p.fill(q, 9.5, ui.c.track);
            ui.p.stroke(q, 9.5, 1.0, ui.c.faint.alpha(0.45));
        }
        StatusPinKind::Normal => {}
    }
    let alpha = match kind {
        StatusPinKind::Normal => 1.0,
        StatusPinKind::Preview => 0.88,
        StatusPinKind::Leaving => 0.28,
    };
    let fallback = ui.st.tray_matched_app(i).and_then(|id| ui.st.app_icon(&id));
    let draw = match ui.st.icons.borrow().get(&format!("tray:{i}")).and_then(|o| o.clone()).or(fallback) {
        Some(image) => Drawn::Icon(image, alpha),
        None => Drawn::Letter(name.clone()),
    };
    let badge = (ui.st.tray_alert(i) && kind != StatusPinKind::Leaving).then(|| Badge::Number(String::new()));
    ui.out.sprites.push(Sprite { key: format!("tray_pin:{}", crate::state::tray_order_key(&key)), r: icon, draw, badge, magnify: false });
    let (left, right, _) = tray_actions(&TrayEntry { index: i, app: ui.st.tray_app(i) }, &name, ui.st.tray_alert(i));
    let s = ui.spot(r.inset(0., 3.), &name, 10., left);
    s.alt = right;
    s.drag = Some(key);
    s.tip = Some(format!("{name} · 拖到 ∧ 取消固定"));
}
fn entries(st: &State, ctx: Ctx) -> Vec<TrayEntry> {
    let pins = super::bar::status_pins(st, ctx);
    st.tray_icons()
        .into_iter()
        .filter_map(|index| {
            if pins.contains(&index) {
                return None;
            }
            let app = if smooth_platform::tray::shortcut_path(&st.tray[index]).is_some() { Some(st.tray_app(index).filter(|s| !s.is_empty())?) } else { None };
            Some(TrayEntry { index, app })
        })
        .collect()
}

fn cols_for(n: usize, width: f32) -> usize {
    n.min(((width / TRAY_PITCH).floor() as usize).clamp(1, TRAY_COL_LIMIT)).max(1)
}

fn tray_height(n: usize, width: f32) -> f32 {
    n.div_ceil(cols_for(n, width)) as f32 * TRAY_PITCH
}

fn storage_height(st: &State) -> f32 {
    st.drives.len() as f32 * 44. + if st.tray_notice.is_some() { 32. } else { 0. }
}

pub fn tray_size(st: &State, ctx: Ctx) -> (f32, f32) {
    let n = entries(st, ctx).len();
    let storage = storage_height(st);
    if n == 0 && storage == 0. {
        return TRAY_EMPTY;
    }
    let width = cols_for(if storage > 0. { TRAY_COL_LIMIT } else { n }, ctx.w - 24.0 - 2.0 * TRAY_PAD) as f32 * TRAY_PITCH;
    let rows = ((ctx.h - 100.0 - 2.0 * TRAY_PAD) / TRAY_PITCH).floor().clamp(1.0, 4.0);
    (width + 2.0 * TRAY_PAD, (tray_height(n, width) + storage).min(rows * TRAY_PITCH) + 2.0 * TRAY_PAD)
}

pub(super) fn tray_dot(ui: &Ui, x: f32, y: f32) {
    use smooth_core::color::rgb;
    let radius = if matches!(ui.st.signals.pulse, 2 | 4) { 5.4 } else { 4.3 };
    ui.p.circle(x, y, radius + 1.3, if ui.c.dark { rgb(0x261b22) } else { rgb(0xfff6f6) });
    ui.p.circle(x, y, radius, if ui.c.dark { rgb(0xff5364) } else { rgb(0xe3233b) });
}

pub fn tray_panel(ui: &mut Ui) {
    let a = ui.p.area().inset(TRAY_PAD, TRAY_PAD);
    let n = entries(ui.st, ui.ctx).len();
    let unpin_drop = ui.st.tray_drag.as_ref().is_some_and(|d| d.pinned && d.to == smooth_core::config::TrayDrop::Out);
    if unpin_drop {
        let frame = ui.p.area().inset(3.0, 3.0);
        ui.chosen(frame, 15.0, 0.08);
        ui.p.stroke(frame, 15.0, 1.6, ui.c.accent.alpha(0.85));
    }
    if n == 0 && storage_height(ui.st) == 0. {
        if unpin_drop {
            if let Some(d) = &ui.st.tray_drag {
                let drag_key = crate::state::tray_order_key(&d.key);
                let idx = ui
                    .st
                    .tray
                    .iter()
                    .position(|t| t.available() && t.pin_key == d.key)
                    .or_else(|| ui.st.tray.iter().position(|t| t.available() && crate::state::tray_order_key(&t.pin_key) == drag_key));
                if let Some(i) = idx {
                    let icon = rect(a.cx() - 12.0, a.cy() - 20.0, 24.0, 24.0);
                    if let Some(Some(image)) = ui.st.icons.borrow().get(&format!("tray:{i}")) {
                        ui.p.image_fit(image, icon, 0.9);
                    } else {
                        letter(ui.p, &ui.c, &friendly_name(&tray_label(ui.st, i)), icon);
                    }
                    ui.center("松开以收到托盘", rect(a.x, a.cy() + 8.0, a.w, 18.0), 12.0, 500, ui.c.text);
                    return;
                }
            }
        }
        ui.center("暂无托盘应用", a, 13.0, 400, ui.c.dim);
    } else {
        ui.out.body = Some((a, tray_height(n, a.w) + storage_height(ui.st)));
    }
}

fn friendly_name(raw: &str) -> String {
    let title = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.to_ascii_lowercase().as_str() {
        "" => "后台应用".into(),
        "taskmgr" => "任务管理器".into(),
        "magpie" => "Magpie".into(),
        "clash-verge" => "Clash Verge".into(),
        "wpscloudsvr" => "WPS 云服务".into(),
        "pcmanagertray" | "pcmanager" => "荣耀电脑管家".into(),
        "hnofficecentertray" | "hnofficecenter" => "荣耀超级工作台".into(),
        "controlcentertrayui" => "荣耀控制中心".into(),
        _ => title,
    }
}

fn tray_actions(entry: &TrayEntry, name: &str, alert: bool) -> (Act, Act, String) {
    let (left, right, source) =
        if let Some(id) = &entry.app { (Act::App(id.clone()), Act::TrayMenu(entry.index), "后台快捷入口") } else { (Act::Tray(entry.index), Act::TrayMenu(entry.index), "系统托盘") };
    let suffix = if alert { " · 有提醒" } else { "" };
    (left, right, format!("{name} · {source}{suffix}"))
}

pub fn tray_body(ui: &mut Ui) {
    let mut a = ui.p.area();
    let icons = entries(ui.st, ui.ctx);
    let cols = cols_for(icons.len(), a.w);
    let (from_pos, among_pos) = match &ui.st.tray_drag {
        Some(drag) if !drag.pinned => {
            let from = icons.iter().position(|e| ui.st.tray[e.index].pin_key == drag.key);
            let among = match &drag.to {
                smooth_core::config::TrayDrop::Among(target) => icons.iter().position(|e| ui.st.tray[e.index].pin_key == *target),
                _ => None,
            };
            (from, among)
        }
        _ => (None, None),
    };
    let mut pos = 0;
    for row in icons.chunks(cols) {
        let cells = a.cut_top(TRAY_PITCH);
        for (entry, r) in row.iter().zip(cells.columns(cols, 0.0)) {
            let cur = pos;
            pos += 1;
            let i = entry.index;
            let hit = r.inset(2.0, 2.0);
            let icon = hit.center(24.0, 24.0);
            let item = &ui.st.tray[i];
            let key = item.pin_key.clone();
            let alert = ui.st.tray_alert(i);
            let title = entry.app.as_ref().and_then(|id| ui.st.app(id)).map(|a| a.name.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or(&item.tip);
            let name = friendly_name(title);
            if ui.p.sees(hit) {
                let (paint_entry, alpha, show_alert) = if Some(cur) == among_pos && from_pos.is_some_and(|fp| fp != cur) {
                    ui.chosen(hit, 11.0, 0.24);
                    ui.p.stroke(hit.inset(0.5, 0.5), 10.5, 1.35, ui.c.accent.alpha(0.82));
                    (&icons[from_pos.unwrap()], 0.88, true)
                } else if Some(cur) == from_pos {
                    if let Some(ap) = among_pos.filter(|&ap| ap != cur) {
                        (&icons[ap], 1.0, true)
                    } else {
                        ui.p.fill(hit, 11.0, ui.c.track);
                        ui.p.stroke(hit.inset(0.5, 0.5), 10.5, 1.0, ui.c.faint.alpha(0.45));
                        (entry, 0.26, false)
                    }
                } else {
                    (entry, 1.0, true)
                };
                let pi = paint_entry.index;
                let pitem = &ui.st.tray[pi];
                let ptitle = paint_entry.app.as_ref().and_then(|id| ui.st.app(id)).map(|a| a.name.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or(&pitem.tip);
                let pname = friendly_name(ptitle);
                // Snapshot bitmaps are not filesystem paths.
                let fallback = ui.st.tray_matched_app(pi).and_then(|id| ui.st.app_icon(&id));
                if let Some(image) = ui.st.icons.borrow().get(&format!("tray:{pi}")).and_then(|o| o.clone()).or(fallback) {
                    ui.p.image_fit(&image, icon, alpha);
                } else {
                    letter(ui.p, &ui.c, &pname, icon);
                }
                if show_alert && ui.st.tray_alert(pi) {
                    tray_dot(ui, icon.right(), icon.y + 1.0);
                }
            }
            let (left, right, tip) = tray_actions(entry, &name, alert);
            let spot = ui.spot(hit, &name, 11.0, left);
            spot.alt = right;
            spot.drag = Some(key);
            spot.detail = tip.clone();
            spot.tip = Some(tip);
        }
    }
    for d in &ui.st.drives {
        let r = a.cut_top(44.).inset(1., 3.);
        let mut q = r.inset(7., 0.);
        ui.p.icon(g::USB, q.cut_left(24.), 16., ui.c.text);
        let name = d.name();
        let busy = ui.st.ejecting.contains(&d.number);
        let chip = q.cut_right(if busy { 56. } else { 42. });
        ui.text(&name, q, 12.5, 500, ui.c.text);
        ui.center(if busy { "弹出中" } else { "弹出" }, chip, 12., 600, ui.c.text);
        if !busy {
            let label = format!("安全弹出 {name}");
            ui.spot(r, &label, 10., Act::Open(What::Menu(Menu::RemoveDisk(d.clone())))).tip = Some(label.clone());
        }
    }
    if let Some(msg) = &ui.st.tray_notice {
        ui.center(msg, a.cut_top(32.), 12., 500, ui.c.text);
    }
}

pub(super) const NETWORK_SIZE: (f32, f32) = (304.0, 108.0);

/// The Dock reports the current link. Windows handles network discovery and connection.
pub(super) fn dock_network(ui: &mut Ui) {
    let c = ui.c;
    let mut panel = ui.p.area().inset(14.0, 12.0);
    let (glyph, ink, label) = super::bar::dock_network_status(ui.st, &c);
    let mut status = panel.cut_top(38.0);
    let icon = status.cut_left(32.0).center(30.0, 30.0);
    ui.plate(icon, 10.0, c.card);
    ui.p.icon(glyph, icon, 16.0, ink);
    status.cut_left(10.0);
    ui.text(&label, status, 13.0, 400, c.text);

    let mut buttons = panel.cut_bottom(34.0);
    let primary = buttons.cut_left((buttons.w - 8.0) * 0.5);
    buttons.cut_left(8.0);
    ui.button(primary, Some(g::WIFI[4]), "可用网络", Kind::Primary, Act::OpenNetworks).detail = label;
    ui.button(buttons, Some(g::SETTINGS), "Wi-Fi 设置", Kind::Normal, Act::NetworkSettings);
}

pub(super) const VOLUME_SIZE: (f32, f32) = (368.0, 296.0);
const DETAIL_HEIGHT: f32 = 336.0;

pub(super) fn dock_volume(ui: &mut Ui) {
    let st = ui.st;
    let mut panel = ui.p.area().inset(PAD, PAD);
    let mut tiles = panel.cut_top(60.0);
    let wifi = tiles.cut_left((tiles.w - 8.0) * 0.5);
    tiles.cut_left(8.0);

    // Power is a radio property. An Ethernet or VPN connection must not turn this tile on.
    let n = &st.net;
    let wireless = st.dock_online.filter(|link| link.is_wifi() && link.connected());
    let name = if n.wireless && !n.name.is_empty() {
        &n.name
    } else if wireless.is_some() {
        "已连接"
    } else {
        "已开启"
    };
    let bars = wireless.and_then(|link| link.wifi()).unwrap_or(if n.wireless { n.bars } else { 4 });
    let glyph = g::WIFI[if n.wifi == Some(true) { bars.min(4) as usize } else { 0 }];
    dock_radio(ui, wifi, ("Wi-Fi", glyph), n.wifi.map(|on| (on, Act::Wifi(!on))), name, ("可用网络", Act::OpenNetworks));
    let bt_label = n.devices.iter().filter(|d| d.connected && !d.name.is_empty()).min_by_key(|d| d.battery.unwrap_or(255)).map(|d| match d.battery.filter(|b| *b <= 100) {
        Some(b) => format!("{b}% · {}", d.name),
        None => d.name.clone(),
    });
    let device = bt_label.as_deref().unwrap_or("已开启");
    dock_radio(ui, tiles, ("蓝牙", g::BLUETOOTH), n.bluetooth.map(|on| (on, Act::Bluetooth(!on))), device, ("蓝牙设备", Act::Open(What::Quick(Quick::Bluetooth))));

    panel.cut_top(12.0);
    dock_brightness(ui, panel.cut_top(40.0));
    panel.cut_top(4.0);
    dock_sound(ui, panel.cut_top(40.0));
    panel.cut_top(8.0);

    let mut extra = panel.cut_bottom(52.0);
    panel.cut_bottom(8.0);
    let open = |q| Act::Open(What::Quick(q));
    for (name, icon, action, alt, on) in [
        ("合成器", g::SLIDERS, open(Quick::Levels), Act::None, None),
        ("麦克风", g::MIC, open(Quick::Inputs), Act::SoundSettings, None),
        ("电源", g::LEAF, open(Quick::Power), Act::None, None),
        ("夜间模式", g::NIGHT, st.night.map_or(Act::NightSettings, |v| Act::Night(!v)), Act::NightSettings, st.night),
    ] {
        let card = extra.cut_left(78.0);
        let mut body = card;
        extra.cut_left(8.0);
        if on == Some(true) {
            ui.chosen(body, 12.0, 0.3);
        } else {
            ui.plate(body, 12.0, ui.c.card);
        }
        let ink = if on == Some(true) { ui.c.accent } else { ui.c.text };
        ui.p.icon(icon, body.cut_top(28.0), 16.0, ink);
        ui.center(name, body.cut_top(18.0), 12.0, 500, ink);
        let spot = ui.spot(card, name, 12.0, action);
        spot.alt = alt;
        if let Some(v) = on {
            spot.role = Role::Toggle(v);
        }
    }
    let device = st.sound.devices.iter().find(|d| d.id == st.sound.device);
    let label = device.map(|d| d.name.as_str()).filter(|s| !s.is_empty()).unwrap_or("未检测到输出设备");
    let glyph = if device.is_some_and(|d| d.headphones) { g::HEADPHONES } else { g::SPEAKER };
    ui.plate(panel, 12.0, ui.c.card);
    let output = ui.spot(panel, "声音输出", 12.0, Act::Open(What::Quick(Quick::Sound)));
    output.detail = label.into();
    output.tip = Some(format!("声音输出 · {label}"));
    ui.p.icon(glyph, panel.cut_left(40.0), 16.0, ui.c.text);
    ui.p.icon(g::RIGHT, panel.cut_right(36.0), 11.0, ui.c.dim);
    ui.text("声音输出", panel.cut_left(64.0), 13.0, 600, ui.c.text);
    ui.right(label, panel, 12.0, 400, ui.c.dim);
}

/// Separate hit regions keep a request for details from switching off the radio.
fn dock_radio(ui: &mut Ui, r: Rect, (title, glyph): (&str, char), power: Option<(bool, Act)>, active: &str, (details, open): (&str, Act)) {
    let c = ui.c;
    let status = match power {
        Some((true, _)) => active,
        Some((false, _)) => "已关闭",
        None => "不可用",
    };
    let on = matches!(power, Some((true, _)));
    let ink = if power.is_some() { c.text } else { c.faint };
    if on {
        ui.chosen(r, 14.0, 0.25);
    } else {
        ui.plate(r, 14.0, c.card);
    }
    let mut left = r;
    let arrow = left.cut_right(36.0);
    if let Some((enabled, act)) = power {
        let switch = ui.spot(left, title, 12.0, act);
        switch.role = Role::Toggle(enabled);
        switch.detail = status.into();
        switch.tip = Some(format!("{}{} · {status}", if enabled { "关闭" } else { "开启" }, title));
    }
    ui.p.icon(glyph, left.cut_left(42.0), 18.0, if on { c.accent } else { ink });
    left.cut_right(6.0);
    ui.text(title, rect(left.x, left.cy() - 19.0, left.w, 20.0), 13.5, 600, ink);
    ui.text(status, rect(left.x, left.cy() + 1.0, left.w, 18.0), 11.5, 400, c.dim);
    ui.p.fill(rect(arrow.x, arrow.y + 14.0, 1.0, arrow.h - 28.0), 0.5, c.line);
    ui.p.icon(g::RIGHT, arrow, 11.0, c.text);
    ui.spot(arrow, details, 12.0, open).tip = Some(details.into());
}

fn dock_brightness(ui: &mut Ui, mut row: Rect) {
    let screens = &ui.st.screens;
    let screen = screens.iter().find(|s| s.monitor == ui.ctx.monitor).or_else(|| match screens.as_slice() {
        [only] => Some(only),
        _ => None,
    });
    let Some(screen) = screen else {
        ui.button(row, Some(g::SUN), "显示设置", Kind::Normal, Act::DisplaySettings);
        return;
    };
    ui.p.icon(g::SUN, row.cut_left(40.0), 18.0, ui.c.text);
    dock_slider(ui, row, "亮度", Slide::Brightness(screen.monitor), screen.level, false);
}

fn dock_sound(ui: &mut Ui, mut controls: Rect) {
    let c = ui.c;
    let mute = controls.cut_left(40.0);
    let Some((level, muted)) = ui.st.dock_sound else {
        ui.p.icon(g::MUTE, mute, 18.0, c.faint);
        ui.text("音量不可用", controls, 13.0, 400, c.dim);
        return;
    };
    let value = f32::from(level.min(100)) / 100.0;
    if muted {
        ui.chosen(mute, 12.0, 0.15);
    }
    ui.p.icon(if muted { g::MUTE } else { super::bar::loud(value) }, mute, 18.0, if muted { c.accent } else { c.text });
    let action = if muted { "取消静音" } else { "静音" };
    let target = ui.spot(mute, action, 12.0, Act::Mute);
    target.role = Role::Toggle(muted);
    target.tip = Some(action.into());
    dock_slider(ui, controls, "主音量", Slide::Volume, value, muted);
}

/// Both percentages have the same reserved width, independent of digit count.
fn dock_slider(ui: &mut Ui, mut controls: Rect, title: &str, slide: Slide, value: f32, muted: bool) {
    let c = ui.c;
    controls.cut_left(12.0);
    let label = controls.cut_right(49.0);
    controls.cut_right(6.0);
    let track = controls.center(controls.w, 28.0);
    let value = value.clamp(0.0, 1.0);
    let text = format!("{}%", (value * 100.0).round() as u8);
    ui.center(&text, label, 14.0, 600, if muted { c.dim } else { c.text });
    ui.slider(track, value, None, title, slide).detail = text;
    // Match the travel used by input::slide for a thick slider, including its two rounded ends.
    let x = track.x + track.h * 0.5 + (track.w - track.h) * value;
    ui.p.circle(x, track.cy(), 4.5, c.on_accent);
}

#[cfg(test)]
mod tray_tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use crate::views;

    #[test]
    fn luma_usb_row_is_conditional_and_never_ejects_without_confirmation() {
        let mut st = state();
        let easel = Easel::new();
        let ctx = screen(800.);
        let panel = What::Widget(Island::Tray);
        assert_eq!(tray_size(&st, ctx), TRAY_EMPTY);
        st.drives.push(Drive { identity: "sample".into(), number: 8, disks: vec![smooth_platform::stats::Disk { letter: 'F', ..Default::default() }] });
        assert_eq!(tray_size(&st, ctx), (240., 64.));
        let o = easel.draw(&st, ctx, (220., 44.), |ui| views::body(ui, &panel));
        assert_eq!(o.spots.len(), 1);
        assert!(matches!(&o.spots[0].act,Act::Open(What::Menu(Menu::RemoveDisk(d))) if d.identity=="sample"));
        st.ejecting.push(8);
        let o = easel.draw(&st, ctx, (220., 44.), |ui| views::body(ui, &panel));
        assert!(o.spots.is_empty());
    }
    #[test]
    fn luma_installing_an_app_does_not_add_tray_actions() {
        let mut st = state();
        let ctx = screen(860.0);
        for (name, target) in [("微信", "Weixin.exe"), ("QQ音乐", "QQMusic.exe"), ("QQ", "QQ.exe")] {
            st.apps.push(smooth_platform::apps::App { name: name.into(), id: name.into(), target: target.into(), ..Default::default() });
        }
        assert_eq!(tray_size(&st, ctx), TRAY_EMPTY);
        assert!(entries(&st, ctx).is_empty());
    }

    #[test]
    fn luma_tray_shows_five_icons_per_row_and_keeps_full_names_for_hover() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        let panel = What::Widget(Island::Tray);
        for i in 0..10 {
            let mut icon = smooth_platform::tray::Icon::default();
            icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
            icon.pin_key = format!("example-{i}");
            icon.tip = format!("完整的应用名称 {i}");
            st.tray.push(icon);
            assert_eq!(tray_size(&st, ctx), (20.0 + (i + 1).min(5) as f32 * 44.0, if i < 5 { 64.0 } else { 108.0 }));
        }
        let frame = easel.draw(&st, ctx, tray_size(&st, ctx), |ui| views::draw(ui, &panel));
        assert!(frame.spots.is_empty());
        let (v, h) = frame.body.unwrap();
        assert_eq!((v.w, v.h, h), (220.0, 88.0, 88.0));
        let out = easel.draw(&st, ctx, (v.w, h), |ui| views::body(ui, &panel));
        assert_eq!(out.spots.len(), 10);
        for (i, s) in out.spots.iter().enumerate() {
            assert_eq!((s.r.cx(), s.r.cy()), (22.0 + (i % 5) as f32 * 44.0, 22.0 + (i / 5) as f32 * 44.0));
            assert_eq!(s.tip, Some(format!("完整的应用名称 {i} · 系统托盘")));
        }
        let (open, menu, tip) = tray_actions(&TrayEntry { index: 2, app: Some("chat".into()) }, "微信", true);
        assert!(matches!(open, Act::App(id) if id == "chat"));
        assert!(matches!(menu, Act::TrayMenu(2)));
        assert_eq!(tip, "微信 · 后台快捷入口 · 有提醒");
        assert_eq!(friendly_name("Taskmgr"), "任务管理器");
    }

    #[test]
    fn luma_local_pins_follow_running_alias_and_let_narrow_displays_overflow() {
        use smooth_core::config::TrayDrop;
        let mut st = state();
        let ctx = screen(1080.);
        let key = "running:weixin".to_string();
        let mut icon = smooth_platform::tray::Icon::default();
        icon.uid = 1;
        icon.pin_key = "accessible:微信:0".into();
        icon.tip = "微信".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let mut drag = TrayDrag { key, pinned: false, to: TrayDrop::Pin(None) };
        drag.local_pin(&mut st.cfg.bar);
        st.cfg.for_preview();
        assert_eq!(super::super::bar::status_pins(&st, ctx), [0]);
        assert!(entries(&st, ctx).is_empty());
        let mut narrow = ctx;
        narrow.w = 210.;
        assert_eq!(entries(&st, narrow).len(), 1);
        drag.to = TrayDrop::Out;
        drag.local_pin(&mut st.cfg.bar);
        assert_eq!(entries(&st, ctx).len(), 1);
    }
    #[test]
    fn luma_audio_and_power_pages_use_live_data_and_back_targets() {
        let mut st = state();
        crate::app::setup_quick_fixture(&mut st);
        let ctx = screen(1080.);
        let easel = Easel::new();
        let out = easel.draw(&st, ctx, VOLUME_SIZE, |ui| dock_volume(ui));
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::Bluetooth(_)) && s.detail.contains("80%")));
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::Night(true))));
        for q in [Quick::Levels, Quick::Inputs, Quick::Power] {
            let frame = easel.draw(&st, ctx, size(&st, ctx, q), |ui| draw(ui, q));
            assert!(frame.spots.iter().any(|p| matches!(p.act, Act::Open(What::Widget(Island::Status)))));
            let (area, height) = frame.body.unwrap();
            let rows = easel.draw(&st, ctx, (area.w, height), |ui| body(ui, q));
            let main = |f: fn(&Act) -> bool| frame.spots.iter().any(|p| f(&p.act));
            let row = |f: fn(&Act) -> bool| rows.spots.iter().any(|p| f(&p.act));
            match q {
                Quick::Inputs => {
                    assert!(main(|a| matches!(a, Act::Quiet(true))));
                    assert!(row(|a| matches!(a,Act::InputDevice(id) if id=="input")));
                }
                Quick::Levels => {
                    assert!(row(|a| matches!(a, Act::Slide(Slide::App(_)))));
                    assert!(row(|a| matches!(a, Act::MuteApp(_, true))));
                }
                Quick::Power => {
                    assert!(main(|a| matches!(a, Act::Mode(Mode::Performance))));
                    assert!(row(|a| matches!(a, Act::Plan(1))));
                }
                _ => unreachable!(),
            }
        }
    }
    #[test]
    fn luma_tray_never_changes_taskbar_visibility() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        let panel = What::Widget(Island::Tray);
        let size = tray_size(&st, ctx);
        assert_eq!(size, TRAY_EMPTY);
        for (trial, visible) in [(false, false), (true, false), (true, true)] {
            st.trial_toggle = trial;
            st.native_visible = visible;
            assert_eq!(tray_size(&st, ctx), size);
            let out = easel.draw(&st, ctx, size, |ui| views::draw(ui, &panel));
            assert!(out.body.is_none());
            assert!(out.spots.is_empty());
        }
    }

    #[test]
    fn luma_network_panel_keeps_windows_actions_available_without_status() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        let panel = What::Widget(Island::Network);
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let size = views::size(&st, &sh, ctx, &panel);
        assert_eq!(size, (304.0, 108.0));
        assert_eq!(views::title(&st, &panel), "网络连接");
        assert_ne!(views::topics(&panel) & views::topic::NET, 0);
        for (network, label) in [(None, "网络状态不可用"), (Some(smooth_platform::dock_status::Network::wired_online()), "有线网络 · 已连接互联网")] {
            st.dock_online = network;
            let out = easel.draw(&st, ctx, size, |ui| views::draw(ui, &panel));
            assert!(out.body.is_none());
            let [available, settings] = out.spots.as_slice() else { panic!("unexpected network controls") };
            assert!(matches!(available.act, Act::OpenNetworks));
            assert_eq!(available.label, "可用网络");
            assert_eq!(available.detail, label);
            assert!(matches!(settings.act, Act::NetworkSettings));
            assert_eq!(settings.label, "Wi-Fi 设置");
            assert!(available.r.y == settings.r.y && available.r.right() < settings.r.x);
            assert!(settings.r.right() < size.0 && settings.r.bottom() < size.1);
            assert!(out.spots.iter().all(|s| matches!(s.alt, Act::None)));
        }
    }

    #[test]
    fn luma_quick_settings_keeps_the_volume_row_independent() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        let panel = What::Widget(Island::Status);
        let sh = smooth_compose::Gfx::fonts().unwrap();
        let size = views::size(&st, &sh, ctx, &panel);
        assert_eq!(size, (368.0, 296.0));
        assert_eq!(views::title(&st, &panel), "快捷设置");
        for topic in [views::topic::SOUND, views::topic::NET, views::topic::POWER] {
            assert_ne!(views::topics(&panel) & topic, 0);
        }
        for (level, muted) in [(0, false), (37, false), (64, true), (100, true), (255, false)] {
            st.dock_sound = Some((level, muted));
            let out = easel.draw(&st, ctx, size, |ui| views::draw(ui, &panel));
            assert!(out.body.is_none());
            let toggle = out.spots.iter().find(|s| matches!(s.act, Act::Mute)).unwrap();
            let slider = out.spots.iter().find(|s| matches!(s.act, Act::Slide(Slide::Volume))).unwrap();
            assert_eq!(toggle.role, Role::Toggle(muted));
            assert_eq!(toggle.label, if muted { "取消静音" } else { "静音" });
            assert_eq!(slider.role, Role::Slider);
            assert_eq!(slider.value, f32::from(level.min(100)) / 100.0);
            assert_eq!(slider.detail, format!("{}%", level.min(100)));
            assert!(toggle.r.cy() == slider.r.cy() && toggle.r.right() <= slider.r.x);
            assert!(slider.r.h > 26.0 && slider.r.right() < size.0 && slider.r.bottom() < size.1);
            for spot in &out.spots {
                match spot.act {
                    Act::Open(What::Quick(Quick::Inputs)) => assert!(matches!(spot.alt, Act::SoundSettings)),
                    Act::NightSettings | Act::Night(_) => assert!(matches!(spot.alt, Act::NightSettings)),
                    _ => assert!(matches!(spot.alt, Act::None)),
                }
            }
        }
        st.dock_sound = None;
        let out = easel.draw(&st, ctx, size, |ui| views::draw(ui, &panel));
        let [wifi, bluetooth, display, mix, mic, power, night, sound] = out.spots.as_slice() else { panic!("unavailable controls must not toggle anything") };
        assert!(matches!(mix.act, Act::Open(What::Quick(Quick::Levels))));
        assert!(matches!(mic.act, Act::Open(What::Quick(Quick::Inputs))));
        assert!(matches!(power.act, Act::Open(What::Quick(Quick::Power))));
        assert!(matches!(night.act, Act::NightSettings));
        assert!(matches!(wifi.act, Act::OpenNetworks));
        assert!(matches!(bluetooth.act, Act::Open(What::Quick(Quick::Bluetooth))));
        assert!(matches!(display.act, Act::DisplaySettings));
        assert!(matches!(sound.act, Act::Open(What::Quick(Quick::Sound))));
    }

    #[test]
    fn luma_quick_settings_separates_navigation_from_hardware_controls() {
        use smooth_platform::power::Screen;
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        let panel = What::Widget(Island::Status);
        st.net.wifi = Some(false);
        st.dock_online = Some(smooth_platform::dock_status::Network::wired_online());
        st.net.bluetooth = Some(true);
        st.net.devices.push(Bluetooth { name: "耳机".into(), connected: true, ..Default::default() });
        st.sound.device = "output".into();
        st.sound.devices.push(smooth_platform::audio::Device { id: "output".into(), name: "扬声器".into(), headphones: false });
        st.screens = vec![Screen { monitor: 2, level: 0.1 }, Screen { monitor: ctx.monitor, level: 0.6 }];
        let render = |st: &State| easel.draw(st, ctx, VOLUME_SIZE, |ui| views::draw(ui, &panel));
        let out = render(&st);
        let [wifi, networks, bluetooth, devices, brightness, _, _, _, _, sound] = out.spots.as_slice() else { panic!("unexpected quick settings controls") };
        assert!(matches!(wifi.act, Act::Wifi(true)));
        assert_eq!(wifi.role, Role::Toggle(false));
        assert_eq!(wifi.detail, "已关闭");
        assert!(matches!(bluetooth.act, Act::Bluetooth(false)));
        assert_eq!(bluetooth.role, Role::Toggle(true));
        assert_eq!(bluetooth.detail, "耳机");
        assert!(wifi.r.right() <= networks.r.x && bluetooth.r.right() <= devices.r.x);
        assert!(matches!(networks.act, Act::OpenNetworks) && networks.r.contains(162.0, 46.0));
        assert!(matches!(devices.act, Act::Open(What::Quick(Quick::Bluetooth))) && devices.r.contains(334.0, 46.0));
        assert!(matches!(sound.act, Act::Open(What::Quick(Quick::Sound))) && sound.r.contains(320.0, 200.0));
        assert_eq!(sound.detail, "扬声器");
        assert!(matches!(brightness.act, Act::Slide(Slide::Brightness(id)) if id == ctx.monitor));
        assert_eq!(brightness.detail, "60%");
        st.screens.pop();
        assert!(render(&st).spots.iter().any(|s| matches!(s.act, Act::Slide(Slide::Brightness(2)))));
        st.screens.push(Screen { monitor: 3, level: 0.5 });
        assert!(render(&st).spots.iter().any(|s| matches!(s.act, Act::DisplaySettings)));
    }

    #[test]
    fn luma_device_pages_keep_back_and_settings_available_with_or_without_devices() {
        let easel = Easel::new();
        let mut st = state();
        let ctx = screen(720.0);
        for q in [Quick::Bluetooth, Quick::Sound] {
            let panel = What::Quick(q);
            let render = |st: &State| {
                let size = size(st, ctx, q);
                assert_eq!(size, (368.0, 336.0));
                let frame = easel.draw(st, ctx, size, |ui| views::draw(ui, &panel));
                assert!(frame.spots.iter().any(|s| matches!(s.act, Act::Open(What::Widget(Island::Status))) && s.r.contains(33.0, 34.0)));
                assert!(frame.spots.iter().any(|s| matches!((q, &s.act), (Quick::Bluetooth, Act::BluetoothSettings) | (Quick::Sound, Act::SoundSettings))));
                frame
            };
            assert!(render(&st).body.is_none());
            if q == Quick::Bluetooth {
                st.net.bluetooth = Some(true);
                st.net.devices.push(Bluetooth { container: 7, name: "耳机".into(), audio: true, ..Default::default() });
            } else {
                st.sound.device = "spk".into();
                st.sound.devices.push(smooth_platform::audio::Device { id: "spk".into(), name: "扬声器".into(), headphones: false });
            }
            let (v, h) = render(&st).body.unwrap();
            let rows = easel.draw(&st, ctx, (v.w, h), |ui| views::body(ui, &panel));
            let [s] = rows.spots.as_slice() else { panic!("unexpected device controls") };
            if q == Quick::Bluetooth {
                assert!(matches!(s.act, Act::Device(7, true)));
            } else {
                assert!(matches!(&s.act, Act::Output(id) if id == "spk"));
                assert_eq!(s.role, Role::Radio(true));
            }
        }
    }

    #[test]
    fn luma_tray_scrolls_and_preserves_native_indices_for_both_clicks() {
        let easel = Easel::new();
        let mut st = state();
        st.cfg.for_preview();
        // Simulate an omitted icon and a snapshot that arrived before the painter's bitmap cache.
        let mut icon = smooth_platform::tray::Icon::default();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        for i in 0..28 {
            icon.hidden = i == 0;
            icon.pin_key = format!("trial-{i}");
            icon.tip = format!("示例\r\n{i}");
            st.tray.push(icon.clone());
        }
        let ctx = screen(600.0);
        let panel = What::Widget(Island::Tray);
        let frame = easel.draw(&st, ctx, tray_size(&st, ctx), |ui| views::draw(ui, &panel));
        let (viewport, height) = frame.body.unwrap();
        assert!(height > viewport.h);
        let out = easel.draw(&st, ctx, (viewport.w, height), |ui| views::body(ui, &panel));
        assert_eq!(out.spots.len(), 27);
        for (j, spot) in out.spots.iter().enumerate() {
            assert!(matches!(spot.act, Act::Tray(i) if i == j + 1));
            assert!(matches!(spot.alt, Act::TrayMenu(i) if i == j + 1));
            assert_eq!(spot.label, format!("示例 {}", j + 1));
            assert_eq!(spot.drag, Some(format!("trial-{}", j + 1)));
            assert!(spot.r.x >= 0.0 && spot.r.right() <= viewport.w && spot.r.bottom() <= height);
        }
        assert!(st.wanted.borrow().iter().all(|key| !key.starts_with("tray:")));
        assert_ne!(views::topics(&What::Island(Island::Apps)) & views::topic::TRAY, 0);
    }
}

fn brightness(st: &State, ctx: Ctx) -> Option<&smooth_platform::power::Screen> {
    let all = || st.screens.first().filter(|_| st.cfg.quick.all_screens);
    st.screens.iter().find(|s| s.monitor == ctx.monitor).or_else(all)
}

#[test]
fn brightness_never_controls_a_different_screen() {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
    st.screens.push(smooth_platform::power::Screen { monitor: 2, level: 0.5 });
    assert!(brightness(&st, ctx).is_none());
    st.screens.push(smooth_platform::power::Screen { monitor: 1, level: 0.3 });
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.3);
    // Unless it is there for all of them.
    st.screens.pop();
    st.cfg.quick.all_screens = true;
    assert_eq!(brightness(&st, ctx).unwrap().level, 0.5);
}

#[test]
fn one_click_does_not_cut_the_connection() {
    let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
    let mut st = State::new(Default::default(), look);
    let net = |ssid: &str, connected| Wifi { ssid: ssid.into(), secure: true, known: connected, connected, ..Default::default() };
    let (home, other) = (net("home", true), net("other", false));
    assert!(matches!(click(&st, &home), Some(Act::Network(s)) if s == "home"));
    assert!(matches!(click(&st, &other), Some(Act::Connect(s, true)) if s == "other"));
    st.wifi_open = Some("home".into());
    assert!(opened(&st, &home) && !opened(&st, &other));
    st.net.joining = Some("other".into());
    assert!(click(&st, &other).is_none());

    // A password is hidden until somebody wants to see it, and nothing else ever is.
    assert!(st.masked(Field::WifiPassword) && !st.masked(Field::Search));
    st.wifi_show = true;
    assert!(!st.masked(Field::WifiPassword));

    // One that could not be joined can be forgotten, if there is something to forget.
    (st.net.joining, st.net.failed) = (None, Some("other".into()));
    assert!(!opened(&st, &other));
    let saved = Wifi { known: true, ..other };
    assert!(opened(&st, &saved));
    st.net.joining = Some("other".into());
    assert!(!opened(&st, &saved));
}

/// How tiles look and what they are called.
pub fn tile(t: Tile) -> (char, &'static str) {
    match t {
        Tile::Network => (g::WIFI[4], tr("Network")),
        Tile::Bluetooth => (g::BLUETOOTH, "Bluetooth"),
        Tile::Sound => (g::SPEAKER, tr("Sound")),
        Tile::Power => (g::SPEED, tr("Power")),
        Tile::Vpn => (g::VPN, "VPN"),
        Tile::Quiet => (g::BELL, tr("Do not disturb")),
        Tile::Focus => (g::FOCUS, tr("Focus")),
        Tile::Theme => (g::BRUSH, tr("Theme")),
        Tile::Screenshot => (g::PICTURE, tr("Screenshot")),
        Tile::ColourPicker => (g::PICKER, tr("Colour picker")),
        Tile::NightLight => (g::NIGHT, tr("Night light")),
        Tile::DarkMode => (g::CONTRAST, tr("Dark mode")),
        Tile::Airplane => (g::AIRPLANE, tr("Airplane mode")),
        Tile::Hotspot => (g::HOTSPOT, tr("Hotspot")),
        Tile::BatterySaver => (g::LEAF, tr("Battery saver")),
        Tile::Microphones => (g::MIC_OFF, tr("Mute microphones")),
        Tile::Cast => (g::CAST, tr("Cast")),
        Tile::Project => (g::SCREEN, tr("Project")),
        Tile::Accessibility => (g::ACCESS, tr("Accessibility")),
    }
}
/// Where a right click leads: to the page Windows has for it, or else to the list of tiles.
fn page(t: Tile) -> Act {
    let page = match t {
        Tile::Network => "ms-settings:network",
        Tile::Bluetooth => DEVICES,
        Tile::Sound | Tile::Microphones => "ms-settings:sound",
        Tile::Power => "ms-settings:powersleep",
        Tile::Vpn => vpn::PAGE,
        Tile::NightLight => "ms-settings:nightlight",
        Tile::DarkMode => "ms-settings:personalization-colors",
        Tile::Airplane => "ms-settings:network-airplanemode",
        Tile::Hotspot => smooth_platform::hotspot::PAGE,
        Tile::BatterySaver => "ms-settings:batterysaver",
        Tile::Project => "ms-settings:display",
        Tile::Accessibility => "ms-settings:easeofaccess",
        _ => return Act::Open(What::Settings(Page::Quick)),
    };
    Act::Url(page.into())
}
/// Whether this computer has any use for it.
pub fn useful(st: &State, t: Tile) -> bool {
    t != Tile::BatterySaver || st.battery.is_some()
}
/// Those of one kind that are shown, in their order.
fn tiles(st: &State, wide: bool) -> Vec<Tile> {
    st.cfg.quick.tiles.iter().copied().filter(|t| t.wide() == wide && useful(st, *t)).collect()
}
const WIDE: (usize, f32) = (2, 62.0);
const SMALL: (usize, f32) = (4, 66.0);
/// What so many tiles take up, with the gap below them.
fn tiles_height(n: usize, (cols, h): (usize, f32)) -> f32 {
    match n.div_ceil(cols) {
        0 => 0.0,
        rows => rows as f32 * (h + 8.0) + 4.0,
    }
}
fn small_height(st: &State) -> f32 {
    let h = tiles_height(tiles(st, false).len(), SMALL);
    // The mixer takes their place, and has to fit into it.
    if st.mixer {
        h.max(tiles_height(8, SMALL))
    } else {
        h
    }
}

/// The drives that can be pulled out. With more of them there would be no room for the rest.
fn drives(st: &State) -> &[Drive] {
    let n = if st.cfg.quick.drives { st.drives.len().min(4) } else { 0 };
    &st.drives[..n]
}
fn drives_height(st: &State) -> f32 {
    drives(st).len() as f32 * 54.0
}
/// The icons in the background, and the last row.
fn foot_height(st: &State) -> f32 {
    match tray(st).len().div_ceil(TRAY_COLS) {
        0 => 36.0,
        rows => 28.0 + rows as f32 * 42.0 + 8.0 + 36.0,
    }
}

pub fn size(st: &State, ctx: Ctx, q: Quick) -> (f32, f32) {
    let h = match q {
        Quick::Main => {
            let sliders = 1.0 + brightness(st, ctx).is_some() as u8 as f32;
            PAD * 2.0 + tiles_height(tiles(st, true).len(), WIDE) + sliders * 48.0 + small_height(st) + drives_height(st) + foot_height(st)
        }
        Quick::Wifi => 440.0,
        Quick::Bluetooth | Quick::Sound | Quick::Inputs | Quick::Levels | Quick::Power => return (VOLUME_SIZE.0, DETAIL_HEIGHT.min(ctx.h - 24.0)),
        Quick::Vpn => (PAD * 2.0 + 48.0 + (st.net.vpns.len() as f32 * 48.0).max(150.0) + 46.0).min(440.0),
        Quick::Tray => (PAD * 2.0 + 48.0 + every_tray(st).len().max(1) as f32 * 46.0).min(500.0),
    };
    (W, h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui, q: Quick) {
    let a = ui.p.area().inset(PAD, PAD);
    match q {
        Quick::Main => main(ui, a),
        Quick::Tray => {
            let mut a = a;
            head(ui, &mut a, tr("Show on the bar"), None);
            let n = every_tray(ui.st).len();
            if n == 0 {
                ui.center(tr("No tray icons"), a, 13.0, 400, ui.c.dim);
            } else {
                ui.out.body = Some((a, n as f32 * 46.0));
            }
        }
        Quick::Wifi => wifi(ui, a),
        Quick::Bluetooth => bluetooth(ui, a),
        Quick::Vpn => {
            let mut a = a;
            head(ui, &mut a, "VPN", None);
            ui.button(a.cut_bottom(36.0), Some(g::SETTINGS), tr("Windows settings"), Kind::Normal, page(Tile::Vpn));
            a.cut_bottom(10.0);
            let n = ui.st.net.vpns.len();
            if n == 0 {
                ui.empty(a, g::VPN, tr("No VPN is set up"), "");
            } else {
                ui.out.body = Some((a, n as f32 * 48.0));
            }
        }
        Quick::Sound => sound_outputs(ui, a),
        Quick::Inputs => sound_inputs(ui, a),
        Quick::Levels => {
            let mut a = a;
            device_page(ui, &mut a, "音量合成器", "系统音量合成器", Act::MixerSettings);
            if ui.st.sound.sessions.is_empty() {
                ui.empty(a, g::SLIDERS, "暂无应用音频", "播放声音后可分别调节音量");
            } else {
                ui.out.body = Some((a, session_height(ui.st)));
            }
        }
        Quick::Power => power(ui, a),
    }
}

fn head(ui: &mut Ui, a: &mut Rect, title: &str, switch: Option<(bool, Act)>) {
    let mut h = a.cut_top(36.0);
    a.cut_top(12.0);
    ui.icon_button(h.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Back"), Act::Open(What::Quick(Quick::Main)));
    h.cut_left(8.0);
    if let Some((on, act)) = switch {
        ui.toggle(h.cut_right(46.0), 0.0, 12.0, on, title, act);
    }
    ui.text(title, h, 15.0, 600, ui.c.text);
}

/// A wide tile: the left part switches, the arrow leads further.
#[allow(clippy::too_many_arguments)]
fn wide(ui: &mut Ui, r: Rect, t: Tile, glyph: char, title: &str, sub: &str, on: bool, act: Act, more: Option<Act>) {
    let c = ui.c;
    if on {
        ui.chosen(r, 17.0, 0.24);
    } else {
        ui.plate(r, 17.0, c.card);
    }
    // Some have nothing to switch and only lead further.
    let role = if matches!(act, Act::Open(_) | Act::Url(_)) { Role::Button } else { Role::Toggle(on) };
    let s = ui.spot(r, &pair(title, sub), 17.0, act);
    s.role = role;
    s.alt = page(t);
    let mut a = r.inset(11.0, 0.0);
    let i = a.cut_left(36.0).center(36.0, 36.0);
    ui.p.circle(i.cx(), i.cy(), 18.0, if on { c.accent } else { c.track });
    ui.p.icon(glyph, i, 16.0, if on { c.on_accent } else { c.text });
    a.cut_left(10.0);
    if let Some(m) = more {
        let b = a.cut_right(22.0);
        ui.p.icon(g::RIGHT, b, 11.0, c.dim);
        ui.spot(rect(b.x - 6.0, r.y, r.right() - b.x + 6.0, r.h), &pair(title, tr("more")), 17.0, m);
    }
    ui.text(title, rect(a.x, a.cy() - 18.0, a.w, 18.0), 13.0, 600, c.text);
    ui.text(sub, rect(a.x, a.cy() + 1.0, a.w, 16.0), 11.5, 400, c.dim);
}

fn small(ui: &mut Ui, r: Rect, t: Tile, glyph: char, label: &str, on: Option<bool>, act: Act) {
    let c = ui.c;
    let lit = on == Some(true);
    if lit {
        ui.p.fill(r, 15.0, c.accent);
    } else {
        ui.plate(r, 15.0, c.card);
    }
    ui.p.icon(glyph, rect(r.x, r.y + 9.0, r.w, 24.0), 17.0, if lit { c.on_accent } else { c.text });
    let name = rect(r.x + 2.0, r.bottom() - 25.0, r.w - 4.0, 16.0);
    // The same name as in the settings, or a shorter one where a language has no room for it.
    let short = if label == tr("Do not disturb") && ui.p.measure(label, 10.8, 400) > name.w { tr("Quiet") } else { label };
    // Some languages need a little more room. Smaller letters are a little wider in proportion.
    let size = (10.8 * (name.w - 1.0) / ui.p.measure(short, 10.8, 400)).clamp(9.6, 10.8);
    ui.center(short, name, size, 400, if lit { c.on_accent } else { c.dim });
    let s = ui.spot(r, label, 15.0, act);
    s.alt = page(t);
    if let Some(v) = on {
        s.role = Role::Toggle(v);
    }
}

pub fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::Efficiency => tr("Efficiency"),
        Mode::Balanced => tr("Balanced"),
        Mode::Performance => tr("Performance"),
    }
}

fn wide_tile(ui: &mut Ui, r: Rect, t: Tile) {
    let st = ui.st;
    let n = &st.net;
    let open = |q: Quick| Act::Open(What::Quick(q));
    match t {
        Tile::Network => {
            let name = if n.name.is_empty() { tr("Not connected") } else { &n.name };
            match n.wifi {
                Some(on) if n.wireless || n.name.is_empty() => {
                    wide(ui, r, t, if on { net_glyph(st) } else { g::WIFI[0] }, "Wi-Fi", if on { name } else { tr("Off") }, on, Act::Wifi(!on), Some(open(Quick::Wifi)))
                }
                w => {
                    let act = if w.is_some() { open(Quick::Wifi) } else { page(t) };
                    wide(ui, r, t, net_glyph(st), tr("Network"), name, n.online, act, w.map(|_| open(Quick::Wifi)))
                }
            }
        }
        Tile::Bluetooth => {
            let on = n.bluetooth.unwrap_or(false);
            // Of several the one that needs charging first.
            let device = n.devices.iter().filter(|d| d.connected).min_by_key(|d| d.battery.unwrap_or(u8::MAX));
            let device = device.map(|d| d.battery.map_or(d.name.clone(), |v| format!("{} · {}", smooth_core::i18n::percent(v), d.name)));
            let sub = match &device {
                _ if n.bluetooth.is_none() => tr("Not available"),
                _ if !on => tr("Off"),
                Some(d) => d,
                None => tr("On"),
            };
            wide(ui, r, t, g::BLUETOOTH, "Bluetooth", sub, on, Act::Bluetooth(!on), n.bluetooth.map(|_| open(Quick::Bluetooth)));
        }
        Tile::Sound => {
            let out = st.sound.devices.iter().find(|d| d.id == st.sound.device);
            let glyph = if out.is_some_and(|d| d.headphones) { g::HEADPHONES } else { g::SPEAKER };
            wide(ui, r, t, glyph, tr("Sound"), out.map_or(tr("No output"), |d| &d.name), !st.sound.muted && out.is_some(), Act::Mute, Some(open(Quick::Sound)));
        }
        Tile::Power => {
            let plan = st.mode.map(mode_name).or(st.plans.iter().find(|p| p.active).map(|p| p.name.as_str())).unwrap_or("");
            let saver = st.battery.is_some_and(|b| b.saver) || st.mode == Some(Mode::Efficiency);
            wide(ui, r, t, if saver { g::LEAF } else { g::SPEED }, tr("Power"), plan, saver, open(Quick::Power), Some(open(Quick::Power)));
        }
        Tile::Vpn => {
            let on = n.vpns.iter().find(|v| v.connected);
            let sub = match &n.dialing {
                Some((_, connect)) => under_way(*connect),
                None => on.map_or(tr("Not connected"), |v| &v.name),
            };
            wide(ui, r, t, g::VPN, "VPN", sub, on.is_some(), dial(st), Some(open(Quick::Vpn)));
        }
        _ => {}
    }
}

fn small_tile(ui: &mut Ui, r: Rect, t: Tile) {
    let (st, dark) = (ui.st, ui.c.dark);
    let (mut glyph, mut name) = tile(t);
    let (on, act) = match t {
        Tile::Quiet => (Some(st.cfg.alerts.do_not_disturb), Act::Set(Rc::new(|c| c.alerts.do_not_disturb ^= true))),
        Tile::Focus => {
            let on = st.timer.as_ref().is_some_and(|t| t.focus);
            (Some(on), if on { Act::TimerStop } else { Act::Focus })
        }
        Tile::Theme => {
            name = if dark { tr("Dark") } else { tr("Light") };
            (Some(dark), Act::Set(Rc::new(move |c| c.look.theme = if dark { Theme::Light } else { Theme::Dark })))
        }
        Tile::Screenshot => (None, Act::Url("ms-screenclip:".into())),
        Tile::ColourPicker => (None, Act::ColorPicker),
        Tile::NightLight => (st.night, st.night.map_or(page(t), |on| Act::Night(!on))),
        Tile::DarkMode => (Some(st.all_dark), Act::AllDark(!st.all_dark)),
        Tile::Airplane => (st.net.airplane, st.net.airplane.map_or(page(t), |on| Act::Airplane(!on))),
        Tile::Hotspot => (st.net.hotspot, st.net.hotspot.map_or(page(t), |on| Act::Hotspot(!on))),
        // Windows lets nobody else switch it.
        Tile::BatterySaver => (st.battery.map(|b| b.saver), page(t)),
        Tile::Microphones => {
            let quiet = st.sound.quiet == Some(true);
            (glyph, name) = if quiet { (g::MIC_OFF, tr("Muted")) } else { (g::MIC, tr("Microphone")) };
            (st.sound.quiet, st.sound.quiet.map_or(page(t), |on| Act::Quiet(!on)))
        }
        Tile::Cast => (None, Act::Url("ms-settings-connectabledevices:devicediscovery".into())),
        Tile::Project => (None, Act::Url(smooth_platform::util::system("DisplaySwitch.exe"))),
        Tile::Accessibility => (None, page(t)),
        _ => return,
    };
    small(ui, r, t, glyph, name, on, act);
}

fn small_tiles(ui: &mut Ui, mut a: Rect) {
    for row in tiles(ui.st, false).chunks(SMALL.0) {
        for (t, r) in row.iter().zip(a.cut_top(SMALL.1).columns(SMALL.0, 8.0)) {
            small_tile(ui, r, *t);
        }
        a.cut_top(8.0);
    }
}

/// What a slider is set to, at its end. The filled part may reach into the text, which changes its colour there.
fn level(ui: &mut Ui, r: Rect, v: f32, text: &str) {
    if !ui.st.cfg.quick.percent {
        return;
    }
    let (mut rest, c) = (r, ui.c);
    let full = rest.cut_left(r.h + (r.w - r.h) * v.clamp(0.0, 1.0));
    for (part, ink) in [(full, c.on_accent), (rest, c.text)] {
        ui.p.clip(part);
        ui.right(text, r.inset(14.0, 0.0), 12.5, 600, ink);
        ui.p.unclip();
    }
}

fn main(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let all = tiles(st, true);
    let mut area = a.cut_top(tiles_height(all.len(), WIDE));
    for row in all.chunks(WIDE.0) {
        // One without a neighbour has the row for itself.
        for (t, r) in row.iter().zip(area.cut_top(WIDE.1).columns(row.len(), 8.0)) {
            wide_tile(ui, r, *t);
        }
        area.cut_top(8.0);
    }
    if let Some(s) = brightness(st, ui.ctx) {
        let r = a.cut_top(38.0);
        ui.slider(r, s.level, Some(g::SUN), tr("Brightness"), Slide::Brightness(s.monitor));
        level(ui, r, s.level, &percent(s.level));
        a.cut_top(10.0);
    }
    let mut volume = a.cut_top(38.0);
    let button = volume.cut_right(38.0);
    volume.cut_right(6.0);
    let loud = if st.sound.muted { 0.0 } else { st.sound.volume };
    ui.slider(volume, loud, Some(volume_glyph(st)), tr("Volume"), Slide::Volume).alt = Act::Open(What::Quick(Quick::Sound));
    level(ui, volume, loud, &if st.sound.muted { tr("Muted").to_string() } else { percent(loud) });
    a.cut_top(10.0);

    let label = tr("Volume mixer");
    let toggle = ui.icon_button(button, if st.mixer { g::UP } else { g::DOWN }, label, Act::Mixer);
    toggle.role = Role::Toggle(st.mixer);
    toggle.tip = Some(label.into());

    // Use the tile area so the volume control and the tray stay under the pointer.
    let all = small_height(st);
    let mut area = a.cut_top(all.min((a.h - drives_height(st) - foot_height(st)).max(SMALL.1)));
    if st.mixer {
        ui.text(label, area.cut_top(28.0).inset(4.0, 0.0), 12.5, 600, c.dim);
        area.cut_bottom(12.0);
        ui.out.body = Some((area, session_height(st)));
    } else if area.h < all - 1.0 {
        // A low screen has no room for all of them at once.
        area.cut_bottom(8.0);
        ui.out.body = Some((area, all - 12.0));
    } else {
        small_tiles(ui, area);
    }
    for d in drives(st) {
        drive(ui, a.cut_top(46.0), d);
        a.cut_top(8.0);
    }
    let icons = tray(st);
    if !icons.is_empty() {
        let mut heading = a.cut_top(28.0).inset(4.0, 0.0);
        let label = tr("Pin icons");
        let width = ui.p.measure(label, 13.0, 600) + 40.0;
        ui.button(heading.cut_right(width), Some(g::PIN), label, Kind::Normal, Act::Open(What::Quick(Quick::Tray)));
        ui.text(tr("In the background"), heading, 12.5, 600, c.dim);
        tray_rows(ui, &mut a, &icons, TRAY_COLS);
        a.cut_top(8.0);
    }
    let mut foot = a.cut_top(36.0);
    ui.icon_button(foot.cut_right(36.0), g::POWER, tr("Power"), Act::Open(What::Menu(Menu::Power)));
    ui.icon_button(foot.cut_right(36.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General)));
    ui.icon_button(foot.cut_right(36.0), g::LOCK, tr("Lock"), Act::Session(Session::Lock));
    if let Some(b) = &st.battery {
        ui.p.icon(battery_glyph(b), foot.cut_left(24.0), 18.0, battery_color(b, &c, c.text));
        foot.cut_left(6.0);
        let left = b.minutes.map(|m| format!(" · {}", smooth_core::i18n::span(m as i64 * 60))).unwrap_or_default();
        let text = smooth_core::i18n::percent(b.percent) + &left;
        let w = ui.p.measure(&text, 12.5, 400) + 2.0;
        ui.text(&text, foot.cut_left(w), 12.5, 400, c.dim);
        foot.cut_left(14.0);
    }
    if let Some(m) = st.in_use.microphone.first() {
        ui.p.icon(g::MIC, foot.cut_left(20.0), 14.0, c.warn);
        foot.cut_left(6.0);
        let name = st.app_name(m);
        let whole = tr("{} is listening").replace("{}", &name);
        // Next to the battery there is often only room for the name.
        ui.text(if ui.p.measure(&whole, 12.5, 400) <= foot.w { &whole } else { &name }, foot, 12.5, 400, c.dim);
    }
}

/// A click opens it, the button lets go of it.
fn drive(ui: &mut Ui, r: Rect, d: &Drive) {
    let c = ui.c;
    let (name, going) = (d.name(), ui.st.ejecting.contains(&d.number));
    let free = || d.free().map(|n| tr("{} free").replace("{}", &bytes(n))).unwrap_or_default();
    let sub = if going { tr("Ejecting…").into() } else { free() };
    ui.card(r);
    let mut q = r.inset(14.0, 0.0);
    ui.p.icon(g::USB, q.cut_left(20.0), 16.0, c.text);
    q.cut_left(12.0);
    let label = tr("Eject");
    let b = q.cut_right(ui.p.measure(label, 12.0, 600) + 24.0);
    let b = b.center(b.w, 28.0);
    q.cut_right(8.0);
    ui.text(&name, if sub.is_empty() { q } else { rect(q.x, q.y + 5.0, q.w, 19.0) }, 13.0, 600, c.text);
    ui.text(&sub, rect(q.x, q.y + 23.0, q.w, 16.0), 11.5, 400, c.dim);
    if let Some(first) = d.disks.first().filter(|_| !going) {
        ui.spot(r, &name, 16.0, Act::Url(format!("{}:\\", first.letter))).detail = sub;
        ui.plate(b, 10.0, c.track);
        ui.center(label, b, 12.0, 600, c.text);
        ui.spot(b, &pair(label, name), 10.0, Act::Eject(d.number));
    }
}

/// What the battery is doing, in words.
pub fn battery(b: &smooth_platform::power::Battery) -> String {
    if b.charging {
        tr("Charging").to_string()
    } else if b.plugged {
        tr("Plugged in").to_string()
    } else {
        b.minutes.map_or(tr("On battery").to_string(), |m| tr("{} left").replace("{}", &smooth_core::i18n::span(m as i64 * 60)))
    }
}

fn wifi(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let on = st.net.wifi.unwrap_or(false);
    head(ui, &mut a, "Wi-Fi", st.net.wifi.map(|on| (on, Act::Wifi(!on))));
    let mut foot = a.cut_bottom(36.0);
    if on {
        let refresh = foot.cut_left(132.0);
        foot.cut_left(8.0);
        if st.net.scanning {
            ui.button(refresh, None, tr("Refreshing…"), Kind::Quiet, Act::None).glow = None;
        } else {
            ui.button(refresh, Some(g::REFRESH), tr("Refresh"), Kind::Normal, Act::RefreshWifi);
        }
    }
    ui.button(foot, None, tr("Network settings"), Kind::Normal, Act::Url("ms-settings:network-wifi".into()));
    a.cut_bottom(10.0);
    if !on {
        ui.empty(a, g::WIFI[0], tr("Wi-Fi is off"), "");
    } else if st.net.blocked {
        ui.empty(rect(a.x, a.y, a.w, a.h - 40.0), g::PLACE, tr("Windows hides the network list"), tr("Allow location access for desktop apps"));
        ui.button(rect(a.cx() - 90.0, a.bottom() - 110.0, 180.0, 34.0), None, tr("Open settings"), Kind::Normal, Act::Url("ms-settings:privacy-location".into()));
    } else if st.net.networks.is_empty() {
        ui.empty(a, g::WIFI[4], tr("Looking for networks…"), "");
    } else {
        let more = st.wifi_ask.is_some() as usize + st.net.networks.iter().filter(|w| opened(st, w)).count();
        ui.out.body = Some((a, st.net.networks.len() as f32 * 48.0 + more as f32 * 46.0));
    }
}

/// What a click on a paired device does. Only headphones and speakers can be asked, and one that was asked is left alone
/// until it has answered. Windows knows more about the others.
fn device(st: &State, d: &Bluetooth) -> Option<Act> {
    match st.net.asked(d) {
        Some(a) if !a.failed => None,
        _ if d.audio => Some(Act::Device(d.container, !d.connected)),
        _ => Some(Act::BluetoothSettings),
    }
}

/// Whether there are buttons under a network: when the one in use was clicked, and when a saved one could not be joined.
/// Its password may have changed, and Windows asks for the new one only after the old one is forgotten.
fn opened(st: &State, w: &Wifi) -> bool {
    let is = |n: &Option<String>| n.as_deref() == Some(&w.ssid);
    !is(&st.net.joining) && if w.connected { is(&st.wifi_open) } else { w.known && is(&st.net.failed) }
}

/// What a click on a network does. The one in use is not given up before somebody has seen what the button says,
/// and one that is being joined is left alone.
fn click(st: &State, w: &Wifi) -> Option<Act> {
    match () {
        _ if st.net.joining.as_deref() == Some(&w.ssid) => None,
        _ if w.connected => Some(Act::Network(w.ssid.clone())),
        _ => Some(Act::Connect(w.ssid.clone(), w.secure && !w.known)),
    }
}

/// What a click on the tile does: with a single VPN there is nothing to choose.
fn dial(st: &State) -> Act {
    let all = &st.net.vpns;
    match (all.iter().find(|v| v.connected), all.as_slice()) {
        _ if st.net.dialing.is_some() => Act::Open(What::Quick(Quick::Vpn)),
        (Some(v), _) => Act::Vpn(v.name.clone(), false),
        (_, [v]) => Act::Vpn(v.name.clone(), true),
        (_, []) => page(Tile::Vpn),
        _ => Act::Open(What::Quick(Quick::Vpn)),
    }
}

/// The back and Windows settings buttons stay put while the device list scrolls.
fn device_page(ui: &mut Ui, a: &mut Rect, title: &str, settings: &str, act: Act) -> Rect {
    let mut row = a.cut_top(36.0);
    let back = row.cut_left(34.0).center(32.0, 32.0);
    ui.icon_button(back, g::BACK, "返回快捷设置", Act::Open(What::Widget(Island::Status)));
    row.cut_left(8.0);
    ui.text(title, row, 15.0, 600, ui.c.text);
    a.cut_top(12.0);
    ui.button(a.cut_bottom(36.0), Some(g::SETTINGS), settings, Kind::Normal, act);
    a.cut_bottom(10.0);
    row.cut_right(46.0)
}

fn bluetooth(ui: &mut Ui, mut a: Rect) {
    let n = &ui.st.net;
    let toggle = device_page(ui, &mut a, "蓝牙", "蓝牙和设备设置", Act::BluetoothSettings);
    if let Some(on) = n.bluetooth {
        ui.toggle(toggle, 0.0, 12.0, on, "蓝牙", Act::Bluetooth(!on));
    }
    match n.bluetooth {
        None => ui.empty(a, g::BLUETOOTH, "蓝牙不可用", "请在系统设置中检查蓝牙适配器"),
        Some(false) => ui.empty(a, g::BLUETOOTH, "蓝牙已关闭", "开启后可查看已配对的设备"),
        Some(true) if n.devices.is_empty() => ui.empty(a, g::BLUETOOTH, "暂无已配对的设备", "可在系统设置中添加设备"),
        Some(true) => ui.out.body = Some((a, n.devices.len() as f32 * 48.0)),
    }
}

fn sound_outputs(ui: &mut Ui, mut a: Rect) {
    device_page(ui, &mut a, "声音输出", "声音设置", Act::SoundSettings);
    let devices = &ui.st.sound.devices;
    if devices.is_empty() {
        ui.empty(a, g::SPEAKER, "未检测到输出设备", "请连接扬声器或耳机");
    } else {
        ui.out.body = Some((a, devices.len() as f32 * 44.0));
    }
}

fn sound_inputs(ui: &mut Ui, mut a: Rect) {
    device_page(ui, &mut a, "麦克风", "声音设置", Act::SoundSettings);
    let sound = &ui.st.sound;
    if let Some(quiet) = sound.quiet {
        let r = a.cut_top(44.0);
        let label = if quiet { "取消全部静音" } else { "全部麦克风静音" };
        ui.button(r, Some(if quiet { g::MIC_OFF } else { g::MIC }), label, Kind::Normal, Act::Quiet(!quiet)).role = Role::Toggle(quiet);
        a.cut_top(8.0);
    }
    if sound.inputs.is_empty() {
        ui.empty(a, g::MIC, "未检测到录音设备", "请连接麦克风或检查声音设置");
    } else {
        ui.text("默认输入设备", a.cut_top(26.0), 12.5, 500, ui.c.dim);
        ui.out.body = Some((a, sound.inputs.len() as f32 * 44.0));
    }
}

fn power(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    device_page(ui, &mut a, "电源模式", "电源和电池设置", Act::PowerSettings);
    if let Some(m) = st.mode {
        let items: Vec<_> = [(Mode::Efficiency, "节能"), (Mode::Balanced, "平衡"), (Mode::Performance, "高性能")].into_iter().map(|(v, s)| (s.to_string(), v == m, Act::Mode(v))).collect();
        ui.segments(a.cut_top(42.0), &items);
        a.cut_top(10.0);
    } else {
        ui.text("当前方案未提供模式切换", a.cut_top(32.0), 12.5, 400, ui.c.dim);
    }
    if !st.plans.is_empty() {
        ui.text("电源计划", a.cut_top(28.0), 12.5, 500, ui.c.dim);
        ui.out.body = Some((a, st.plans.len() as f32 * 42.0));
    }
}

fn choice(ui: &mut Ui, r: Rect, label: &str, on: bool, act: Act) {
    let c = ui.c;
    if on {
        ui.chosen(r, 12.0, 0.22);
    } else {
        ui.plate(r, 12.0, c.card);
    }
    let mut a = r.inset(14.0, 0.0);
    if on {
        ui.p.icon(g::CHECK, a.cut_right(20.0), 13.0, c.accent);
    }
    ui.text(label, a, 13.0, if on { 600 } else { 400 }, c.text);
    ui.spot(r, label, 12.0, act).role = Role::Radio(on);
}

pub fn body(ui: &mut Ui, q: Quick) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    match q {
        Quick::Tray => {
            for i in every_tray(st) {
                let r = a.cut_top(46.0).inset(0.0, 2.0);
                let key = st.tray[i].pin_key.clone();
                let label = tray_label(st, i);
                let on = st.cfg.bar.tray_pins.contains(&key);
                let hidden = st.cfg.bar.tray_hidden.contains(&key);
                ui.plate(r, 13.0, c.card);
                let mut row = r.inset(12.0, 0.0);
                if hidden {
                    let label = tr("Show again");
                    let w = ui.p.measure(label, 13.0, 600) + 24.0;
                    ui.button(row.cut_right(w).center(w, 28.0), None, label, Kind::Normal, toggle_hidden(key));
                    row.cut_right(8.0);
                } else {
                    ui.toggle(r, 12.0, 13.0, on, &label, toggle_pin(key.clone()));
                    row.cut_right(50.0);
                    ui.icon_button(row.cut_right(28.0).center(28.0, 28.0), g::HIDE, tr("Hide this icon"), toggle_hidden(key)).tip = Some(tr("Hide this icon").into());
                    row.cut_right(6.0);
                }
                ui.picture(&IconRef::File(format!("tray:{i}")), row.cut_left(22.0).center(16.0, 16.0));
                row.cut_left(10.0);
                ui.text(&label, row, 13.0, 500, if hidden { c.dim } else { c.text });
            }
        }
        Quick::Wifi => {
            for w in &st.net.networks {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let act = click(st, w);
                let joining = act.is_none();
                if let Some(act) = act {
                    ui.spot(r, &w.ssid, 12.0, act).role = Role::Radio(w.connected);
                }
                let mut r = r.inset(12.0, 0.0);
                ui.p.icon(g::WIFI[(w.signal as usize / 25).clamp(1, 4)], r.cut_left(20.0), 16.0, if w.connected { c.accent } else { c.text });
                r.cut_left(12.0);
                if w.secure {
                    ui.p.icon(g::LOCK, r.cut_right(18.0), 11.0, c.faint);
                }
                if joining {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connecting…"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if w.connected {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 600, c.text);
                    ui.text(tr("Connected"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.dim);
                } else if st.net.failed.as_deref() == Some(&w.ssid) {
                    ui.text(&w.ssid, rect(r.x, r.y + 4.0, r.w, 20.0), 13.0, 400, c.text);
                    ui.text(tr("Could not connect"), rect(r.x, r.y + 22.0, r.w, 16.0), 11.5, 400, c.warn);
                } else {
                    ui.text(&w.ssid, r, 13.0, 400, c.text);
                }
                if opened(st, w) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    if st.wifi_forget.as_deref() == Some(&w.ssid) {
                        ui.button(f.cut_right(84.0), None, tr("Forget"), Kind::Primary, Act::Forget(w.ssid.clone()));
                        f.cut_right(8.0);
                        ui.button(f.cut_right(84.0), None, tr("Cancel"), Kind::Normal, Act::AskForget(None));
                        f.cut_right(8.0);
                        f.cut_left(12.0);
                        ui.text(tr("Forget this network?"), f, 13.0, 400, c.text);
                    } else {
                        if w.connected {
                            let half = if w.known { (f.w - 8.0) / 2.0 } else { f.w };
                            ui.button(f.cut_left(half), None, tr("Disconnect"), Kind::Normal, Act::Disconnect);
                            f.cut_left(8.0);
                        }
                        if w.known {
                            ui.button(f, None, tr("Forget"), Kind::Normal, Act::AskForget(Some(w.ssid.clone())));
                        }
                    }
                }
                if st.wifi_ask.as_deref() == Some(&w.ssid) {
                    let mut f = a.cut_top(46.0).inset(0.0, 4.0);
                    ui.button(f.cut_right(90.0), None, tr("Connect"), Kind::Primary, Act::Submit(Field::WifiPassword));
                    f.cut_right(4.0);
                    let eye = f.cut_right(34.0);
                    ui.icon_button(eye, if st.wifi_show { g::HIDE } else { g::SEE }, tr("Show password"), Act::ShowPassword).role = Role::Toggle(st.wifi_show);
                    f.cut_right(4.0);
                    ui.field(f, Field::WifiPassword, tr("Password"), Some(g::KEY), 13.0);
                }
            }
        }
        Quick::Bluetooth => {
            for d in &st.net.devices {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let (sub, col) = match st.net.asked(d) {
                    Some(a) if !a.failed => (if a.connect { "正在连接…" } else { "正在断开…" }, c.dim),
                    Some(a) => (if a.connect { "连接失败" } else { "断开失败" }, c.warn),
                    None => (if d.connected { "已连接" } else { "已配对" }, c.dim),
                };
                line(ui, r, (Tile::Bluetooth, device_glyph(d.kind)), &d.name, (sub, col), d.connected, d.battery, device(st, d));
            }
        }
        Quick::Vpn => {
            for v in &st.net.vpns {
                let r = a.cut_top(48.0).inset(0.0, 2.0);
                let (sub, act) = match &st.net.dialing {
                    Some((name, connect)) if *name == v.name => (under_way(*connect), None),
                    _ => (if v.connected { tr("Connected") } else { tr("Not connected") }, Some(Act::Vpn(v.name.clone(), !v.connected))),
                };
                line(ui, r, (Tile::Vpn, g::VPN), &v.name, (sub, c.dim), v.connected, None, act);
            }
        }
        Quick::Sound => {
            for d in &st.sound.devices {
                let r = a.cut_top(44.0).inset(0.0, 2.0);
                choice(ui, r, &d.name, d.id == st.sound.device, Act::Output(d.id.clone()));
            }
        }
        Quick::Power => {
            for p in &st.plans {
                choice(ui, a.cut_top(42.0).inset(0.0, 2.0), &p.name, p.active, Act::Plan(p.id));
            }
        }
        Quick::Inputs => {
            for d in &st.sound.inputs {
                choice(ui, a.cut_top(44.0).inset(0.0, 2.0), &d.name, d.id == st.sound.input, Act::InputDevice(d.id.clone()));
            }
        }
        Quick::Levels => sessions(ui, a),
        Quick::Main if st.mixer => sessions(ui, a),
        Quick::Main => small_tiles(ui, a),
    }
}

fn under_way(connect: bool) -> &'static str {
    if connect {
        tr("Connecting…")
    } else {
        tr("Disconnecting…")
    }
}
/// Something that can be connected, and how things stand. Without anything to do it is left alone.
#[allow(clippy::too_many_arguments)]
fn line(ui: &mut Ui, r: Rect, (t, glyph): (Tile, char), name: &str, (sub, col): (&str, smooth_core::color::Color), on: bool, battery: Option<u8>, act: Option<Act>) {
    let c = ui.c;
    let mut q = r.inset(12.0, 0.0);
    ui.p.icon(glyph, q.cut_left(20.0), 15.0, if on { c.accent } else { c.dim });
    q.cut_left(12.0);
    match &act {
        Some(Act::Device(_, connect) | Act::Vpn(_, connect)) => {
            let label = match (t, *connect) {
                (Tile::Bluetooth, true) => "连接",
                (Tile::Bluetooth, false) => "断开连接",
                (_, true) => tr("Connect"),
                (_, false) => tr("Disconnect"),
            };
            let b = q.cut_right(ui.p.measure(label, 12.0, 600) + 22.0);
            let b = b.center(b.w, 28.0);
            ui.plate(b, 10.0, c.track);
            ui.center(label, b, 12.0, 600, c.text);
        }
        Some(_) => ui.p.icon(g::RIGHT, q.cut_right(12.0), 11.0, c.faint),
        None => {}
    }
    if let Some(b) = battery {
        q.cut_right(if act.is_some() { 10.0 } else { 0.0 });
        ui.right(&smooth_core::i18n::percent(b), q.cut_right(44.0), 12.5, 600, device_color(b, &c));
    }
    q.cut_right(8.0);
    ui.text(name, rect(q.x, q.y + 4.0, q.w, 20.0), 13.0, 600, c.text);
    ui.text(sub, rect(q.x, q.y + 22.0, q.w, 16.0), 11.5, 400, col);
    if let Some(act) = act {
        let s = ui.spot(r, name, 12.0, act);
        s.detail = sub.into();
        s.alt = if t == Tile::Bluetooth { Act::BluetoothSettings } else { page(t) };
    }
}

fn session_height(st: &State) -> f32 {
    st.sound.sessions.len().max(1) as f32 * 56.0
}

fn sessions(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    if st.sound.sessions.is_empty() {
        ui.text(tr("Nothing is playing"), a.cut_top(40.0).inset(4.0, 0.0), 13.0, 400, c.faint);
    }
    for s in &st.sound.sessions {
        let mut r = a.cut_top(56.0).inset(4.0, 2.0);
        let name = if s.exe.is_empty() { tr("System sounds").to_string() } else { st.app_name(&s.exe) };
        let i = r.cut_left(32.0).center(30.0, 30.0);
        if s.exe.is_empty() {
            ui.p.icon(g::SPEAKER, i, 18.0, c.dim);
        } else {
            ui.picture(&IconRef::App(s.exe.clone()), i);
        }
        ui.spot(i, &format!("{} {name}", if s.muted { tr("Unmute") } else { tr("Mute") }), 9.0, Act::MuteApp(s.exe.clone(), !s.muted)).role = Role::Toggle(s.muted);
        r.cut_left(12.0);
        let mut top = r.cut_top(24.0);
        ui.right(&if s.muted { tr("Muted").to_string() } else { percent(s.volume) }, top.cut_right(64.0), 11.5, 400, c.dim);
        ui.text(&name, top, 12.5, 600, c.text);
        let line = r.cut_top(18.0);
        let v = if s.muted { 0.0 } else { s.volume };
        let b = rect(line.x, line.cy() - 3.0, line.w, 6.0);
        ui.p.fill(b, 3.0, c.track);
        ui.p.fill(rect(b.x, b.y, (b.w * v).max(6.0), 6.0), 3.0, c.accent);
        ui.p.circle(b.x + 6.0 + (b.w - 12.0) * v, b.cy(), 7.0, c.accent.mix(c.text, 0.35));
        let s = ui.spot(line, &name, 0.0, Act::Slide(Slide::App(s.exe.clone())));
        s.role = Role::Slider;
        s.glow = None;
        s.value = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_paired_device_answers_a_click() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let (phones, mouse) = (Bluetooth { container: 1, audio: true, ..Default::default() }, Bluetooth { container: 2, ..Default::default() });
        assert!(matches!(device(&st, &phones), Some(Act::Device(1, true))));
        assert!(matches!(device(&st, &Bluetooth { connected: true, ..phones.clone() }), Some(Act::Device(_, false))));
        assert!(matches!(device(&st, &mouse), Some(Act::BluetoothSettings)));
        let asked = |failed| vec![smooth_platform::net::Asked { device: 1, connect: true, failed }];
        st.net.asked = asked(false);
        assert!(device(&st, &phones).is_none() && device(&st, &mouse).is_some());
        st.net.asked = asked(true);
        assert!(matches!(device(&st, &phones), Some(Act::Device(_, true))));
    }
    #[test]
    fn mixer_keeps_volume_and_tray_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        let ctx = Ctx { apps: 10, monitor: 1, w: 1920.0, h: 1080.0 };
        let closed = size(&st, ctx, Quick::Main);
        st.mixer = true;
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 56.0);
        st.sound.sessions = vec![smooth_platform::audio::Session { exe: String::new(), volume: 0.5, muted: false, playing: true }; 10];
        assert_eq!(size(&st, ctx, Quick::Main), closed);
        assert_eq!(session_height(&st), 560.0);
    }
    #[test]
    fn project_opens_the_windows_chooser_and_offers_display_settings() {
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        st.cfg.quick.tiles = vec![Tile::Project];
        let ctx = screen(1080.0);
        let out = Easel::new().draw(&st, ctx, size(&st, ctx, Quick::Main), |ui| draw(ui, Quick::Main));
        let spot = out.spots.iter().find(|s| s.label == tr("Project")).unwrap();
        assert!(matches!(spot.role, Role::Button));
        assert!(matches!(&spot.act, Act::Url(path) if path == &smooth_platform::util::system("DisplaySwitch.exe")));
        assert!(matches!(&spot.alt, Act::Url(url) if url == "ms-settings:display"));
    }
    #[test]
    fn luma_tray_body_keeps_resting_hit_targets_during_live_swap_preview() {
        use crate::ui::tests::{screen, state, Easel};
        let mut st = state();
        let icon = |key: &str| {
            let mut i = smooth_platform::tray::Icon::default();
            i.pin_key = key.to_owned();
            i.tip = key.to_owned();
            i.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
            i
        };
        st.tray = vec![icon("a"), icon("b"), icon("c")];
        st.tray_drag = Some(TrayDrag {
            key: "a".into(),
            pinned: false,
            to: smooth_core::config::TrayDrop::Among("c".into()),
        });
        let ctx = screen(1080.0);
        let out = Easel::new().draw(&st, ctx, (TRAY_PITCH * 3.0, TRAY_PITCH), tray_body);
        let keys: Vec<_> = out.spots.iter().filter_map(|s| s.drag.as_deref()).collect();
        assert_eq!(keys, vec!["a", "b", "c"]);
    }

    #[test]
    fn every_tile_that_was_chosen_is_there_and_answers() {
        use crate::ui::tests::{screen, state, Easel};
        let easel = Easel::new();
        let mut st = state();
        st.battery = Some(smooth_platform::power::Battery { percent: 78, charging: false, plugged: false, saver: false, minutes: None });
        let ctx = screen(1080.0);
        for n in 0..=Tile::ALL.len() {
            st.cfg.quick.tiles = Tile::ALL[..n].to_vec();
            let (w, h) = size(&st, ctx, Quick::Main);
            let out = easel.draw(&st, ctx, (w, h), |ui| draw(ui, Quick::Main));
            // Whatever is chosen, the last row ends where the panel does.
            assert_eq!(out.spots.iter().map(|s| s.r.bottom()).fold(0.0, f32::max), h - PAD);
            let slider = out.spots.iter().find(|s| matches!(s.act, Act::Slide(Slide::Volume))).unwrap().r;
            let above = out.spots.iter().filter(|s| s.r.bottom() <= slider.y && s.r.w > 100.0).count();
            let below = out.spots.iter().filter(|s| s.r.y >= slider.bottom() && s.r.h == SMALL.1).count();
            let wide = Tile::ALL[..n].iter().filter(|t| t.wide()).count();
            assert_eq!((above, below), (wide, n - wide));
        }
        // On a low screen they are in a list, and the row below stays in reach.
        let ctx = screen(420.0);
        let (w, h) = size(&st, ctx, Quick::Main);
        let out = easel.draw(&st, ctx, (w, h), |ui| draw(ui, Quick::Main));
        assert_eq!(out.spots.last().unwrap().r.bottom(), h - PAD);
        let (area, whole) = out.body.unwrap();
        let list = easel.draw(&st, ctx, (area.w, whole), |ui| body(ui, Quick::Main));
        assert!(area.h < whole && list.spots.last().unwrap().r.bottom() == whole);
    }
}
