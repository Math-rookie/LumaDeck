//! Show application identities, never a window title or notification body.
use crate::chat_hint::Hint;
use crate::state::{Act, State};
use crate::ui::{g, Ui};
use smooth_compose::Bitmap;
use smooth_core::color::{rgb, Color};
use smooth_core::{rect, Rect};
use smooth_platform::tray;
use std::rc::Rc;

fn visible(image: &Rc<Bitmap>) -> bool {
    image.bgra.chunks_exact(4).any(|px| px[3] > 32)
}

/// Prefer the installed client's own artwork. A tray cache key is never a file path.
fn picture(st: &State, client: &str) -> Option<Rc<Bitmap>> {
    if let Some(image) = st.chat_app(client).and_then(|app| st.icon(&app.id)).filter(visible) {
        return Some(image);
    }
    let icons = st.icons.borrow();
    st.tray.iter().enumerate().filter(|(_, item)| tray::chat_kind(item) == Some(client)).find_map(|(i, _)| icons.get(&format!("tray:{i}"))?.clone().filter(visible))
}

fn application(st: &State, hwnd: isize) -> (String, Option<Rc<Bitmap>>) {
    let Some(id) = st.owner.get(&hwnd).filter(|id| !id.is_empty()) else { return ("应用".into(), None) };
    let name = st.app_name(id);
    let name = name.trim();
    // An executable path or an invalid display name must not leak through the accessible label either.
    let label = if name.is_empty() || name.contains(['\\', '/']) || name.chars().any(char::is_control) { "应用" } else { name };
    (label.to_owned(), st.app_icon(id).filter(visible))
}

/// Keep the two clients recognizable even on the first frame while icons load.
fn fallback(ui: &Ui, r: Rect, client: &str) {
    let p = &ui.p;
    let at = |x, y, w, h| rect(r.x + x, r.y + y, w, h);
    let white = Color::WHITE;
    if client == "wechat" {
        let green = rgb(0x07bc5c);
        p.fill_gradient(r, 6.0, &[(0.0, rgb(0x21dc79)), (1.0, rgb(0x05b454))], false);
        p.fill(at(2.5, 4.6, 14.0, 11.4), 5.7, white);
        p.contours(&[vec![(5.5, 14.0), (4.8, 17.4), (8.5, 15.4)]], r, white);
        p.fill(at(9.0, 8.7, 13.4, 11.1), 5.6, green);
        p.fill(at(9.8, 9.5, 11.8, 9.6), 4.8, white);
        p.contours(&[vec![(16.9, 18.3), (19.8, 20.0), (19.2, 17.3)]], r, white);
        for (x, y) in [(7.0, 8.9), (11.8, 8.9), (13.6, 13.2), (17.6, 13.2)] {
            p.circle(r.x + x, r.y + y, 0.85, green);
        }
    } else {
        let black = rgb(0x15161c);
        let gold = rgb(0xffb422);
        p.fill(r, 6.0, white);
        p.fill(at(6.3, 2.6, 11.4, 15.5), 5.7, black);
        for x in [5.4, 12.4] {
            p.fill(at(x, 18.4, 6.2, 2.9), 1.5, gold);
        }
        p.fill(at(4.4, 10.2, 15.2, 10.0), 5.0, black);
        p.fill(at(7.0, 10.5, 10.0, 9.0), 4.5, white);
        for x in [9.1, 12.8] {
            p.fill(at(x, 6.0, 2.1, 3.2), 1.1, white);
            p.circle(r.x + x + 1.1, r.y + 7.8, 0.59, black);
        }
        p.fill(at(8.1, 9.4, 7.8, 1.9), 1.0, gold);
        p.fill(at(5.7, 11.4, 12.6, 2.4), 1.2, rgb(0xf32c37));
        p.fill(at(7.0, 12.5, 2.0, 4.0), 0.7, rgb(0xf32c37));
    }
}

// Neighbouring icons are 37 DIPs apart. Split the touch targets exactly halfway between their centres.
fn target(ui: &Ui, index: usize, count: usize) -> Rect {
    let a = ui.p.area();
    let edge = |i: usize| a.x + 1.5 + 37.0 * i as f32;
    let left = if index == 0 { a.x } else { edge(index) };
    let right = if index + 1 == count { a.right() } else { edge(index + 1) };
    ui.fixed(rect(left, a.y, right - left, a.h), a)
}

fn item(ui: &mut Ui, index: usize, count: usize, expanded: bool, name: &str, image: Option<Rc<Bitmap>>, act: Act) {
    let a = ui.p.area();
    let x = a.x + 8.0 + 37.0 * index as f32;
    let icon = ui.fixed(rect(x, a.cy() - 12.0, 24.0, 24.0), a);
    if let Some(image) = image {
        ui.p.image_fit(&image, icon, 1.0);
    } else if let Act::OpenChat(client) = &act {
        fallback(ui, icon, client);
    } else {
        ui.p.icon(g::WINDOW, icon, 19.0, ui.c.text);
    }
    if expanded && count == 1 {
        // DirectWrite ellipsizes long application names within the reserved column.
        let title = ui.fixed(rect(a.x + 38.0, a.y, a.w - 112.0, a.h), a);
        let message = ui.fixed(rect(a.right() - 68.0, a.y, 60.0, a.h), a);
        let chat = matches!(act, Act::OpenChat(_));
        if chat {
            ui.center(name, title, 14.0, 600, ui.c.text);
        } else {
            ui.text(name, title, 14.0, 600, ui.c.text);
        }
        ui.text(if chat { "有新消息" } else { "需要关注" }, message, 13.0, 400, ui.c.text.mix(ui.c.dim, 0.4));
    } else {
        let dot = ui.fixed(rect(x + 22.4, icon.y + 1.75, 0.0, 0.0), a);
        ui.p.circle(dot.x, dot.y, 4.75, if ui.c.dark { rgb(0x243557) } else { rgb(0xe0ecff) });
        ui.p.circle(dot.x, dot.y, 3.75, rgb(0xff5367));
    }
    ui.spot(target(ui, index, count), name, 20.0, act);
}

fn ai_item(ui: &mut Ui, n: crate::ai::Notice) {
    use crate::ai::Status;
    let (glyph, tint) = match n.event.status {
        Status::Completed => ("✓", if ui.c.dark { rgb(0x62e5b7) } else { rgb(0x067756) }),
        Status::Approval => ("?", if ui.c.dark { rgb(0xffca66) } else { rgb(0x945400) }),
        Status::Failed => ("!", if ui.c.dark { rgb(0xff8995) } else { rgb(0xb51f35) }),
        Status::Clear => return,
    };
    let a = ui.p.area();
    let icon = ui.fixed(rect(a.x + 8.0, a.cy() - 12.0, 24.0, 24.0), a);
    let name = n.event.provider.name();
    let message = n.event.status.label();
    let image = n.target.and_then(|w| ui.st.owner.get(&w.hwnd)).and_then(|id| ui.st.app_icon(id)).filter(visible);
    if let Some(image) = image {
        ui.p.image_fit(&image, icon, 1.0);
    } else {
        ui.p.circle(icon.cx(), icon.cy(), 11.0, tint);
        let (mark, size) = if n.preview { ("测试", 10.0) } else { (glyph, 15.0) };
        ui.center(mark, icon, size, 700, if ui.c.dark { rgb(0x152330) } else { Color::WHITE });
    }
    let title = ui.fixed(rect(a.x + 40.0, a.y, a.w - 122.0, a.h), a);
    let state = ui.fixed(rect(a.right() - 76.0, a.cy() - 12.0, 66.0, 24.0), a);
    ui.text(name, title, 14.0, 600, ui.c.text);
    ui.p.fill(state, 12.0, tint.alpha(0.12));
    ui.center(message, state, 13.0, 600, tint);
    let prefix = if n.preview { "测试 · " } else { "" };
    ui.spot(a, &format!("{prefix}{name} · {message}"), 20.0, Act::OpenAi(n)).alt = Act::DismissAi(n);
}
pub fn draw(ui: &mut Ui, hint: Hint) {
    if let Some(n) = hint.ai {
        return ai_item(ui, n);
    }

    let count = hint.count();
    let mut index = 0;
    for n in hint.badges.into_iter().flatten() {
        let failed = n.event.status == crate::ai::Status::Failed;
        let tint = if failed { rgb(0xff5367) } else { rgb(0xffc349) };
        let a = ui.p.area();
        let x = a.x + 8. + 37. * index as f32;
        let icon = ui.fixed(rect(x, a.cy() - 12., 24., 24.), a);
        let name = n.event.provider.name();
        if let Some(im) = n.target.and_then(|w| ui.st.owner.get(&w.hwnd)).and_then(|id| ui.st.app_icon(id)).filter(visible) {
            ui.p.image_fit(&im, icon, 1.);
        } else {
            ui.p.circle(icon.cx(), icon.cy(), 11.5, tint);
            ui.center(&name[..1], icon, 13., 700, rgb(0x192337));
        }
        ui.p.circle(icon.right() - 1.5, icon.y + 2., 5., if ui.c.dark { rgb(0x162136) } else { Color::WHITE });
        ui.p.circle(icon.right() - 1.5, icon.y + 2., 4., tint);
        let label = format!("{name} · {} · 右键清除", n.event.status.label());
        let s = ui.spot(target(ui, index, count), &label, 19., Act::OpenAi(n));
        s.alt = Act::DismissAi(n);
        s.tip = Some(label);
        index += 1;
    }
    let wechat = if hint.wechat { picture(ui.st, "wechat") } else { None };
    let qq = if hint.qq { picture(ui.st, "qq") } else { None };
    // Windows can return the same generic file icon for both clients.
    let duplicate = matches!((&wechat, &qq), (Some(w), Some(q)) if Rc::ptr_eq(w, q) || w.bgra == q.bgra);
    for (show, client, name, image) in [(hint.wechat, "wechat", "微信", wechat), (hint.qq, "qq", "QQ", qq)] {
        if !show {
            continue;
        }
        item(ui, index, count, hint.expanded, name, image.filter(|_| !duplicate), Act::OpenChat(client));
        index += 1;
    }
    for flash in hint.windows.into_iter().flatten() {
        let (name, image) = application(ui.st, flash.hwnd);
        item(ui, index, count, hint.expanded, &name, image, Act::OpenFlash(flash));
        index += 1;
    }
    if hint.more > 0 {
        let hit = target(ui, index, count);
        let label = format!("+{}", hint.more);
        ui.center(&label, hit, if hint.more < 100 { 13.0 } else { 11.0 }, 600, ui.c.text);
        ui.spot(hit, &label, 20.0, Act::MoreFlashes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_hint::Flash;
    use crate::ui::tests::{screen, state, Easel};

    #[test]
    fn luma_ai_two_compact_notices_get_independent_actions() {
        let mut h = Hint::default();
        for i in 0..2 {
            h.badges[i] = Some(crate::ai::Notice { event: crate::ai::Event::decode(i, i as isize + 1).unwrap(), target: None, serial: i as u32, preview: false });
        }
        assert_eq!(h.size(), (77., 40.));
        let st = state();
        let out = Easel::new().draw(&st, screen(1080.), h.size(), |ui| draw(ui, h));
        assert_eq!(out.spots.len(), 2);
        for (i, s) in out.spots.iter().enumerate() {
            assert!(matches!(s.act,Act::OpenAi(n) if Some(n)==h.badges[i]));
            assert!(matches!(s.alt,Act::DismissAi(n) if Some(n)==h.badges[i]));
        }
    }
    #[test]
    fn luma_ai_all_clients_render_only_source_and_state() {
        let mut st = state();
        let easel = Easel::new();
        for provider in 0..4 {
            for status in 0..3 {
                let event = crate::ai::Event::decode(provider, status).unwrap();
                for preview in [false, true] {
                    let n = crate::ai::Notice { event, target: None, serial: 1, preview };
                    let hint = Hint { ai: Some(n), expanded: true, ..Default::default() };
                    for rtl in [false, true] {
                        st.rtl = rtl;
                        let out = easel.draw(&st, screen(1080.0), hint.size(), |ui| draw(ui, hint));
                        assert_eq!(out.spots.len(), 1);
                        let spot = &out.spots[0];
                        assert_eq!(hint.size(), (270.0, 40.0));
                        let prefix = if preview { "测试 · " } else { "" };
                        assert_eq!(spot.label, format!("{prefix}{} · {}", event.provider.name(), event.status.label()));
                        assert!(matches!(spot.act,Act::OpenAi(v) if v==n));
                        assert!(spot.tip.is_none() && spot.detail.is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn luma_chat_hint_reuses_the_correct_app_icon_and_skips_empty_frames() {
        let mut st = state();
        let id = "Tencent.Weixin";
        st.apps.push(smooth_platform::apps::App { id: id.into(), name: "微信".into(), target: r"C:\Apps\Weixin.exe".into(), ..Default::default() });
        let image = Bitmap::new(1, 1, vec![0, 203, 91, 255]);
        st.icons.borrow_mut().insert(id.into(), Some(image.clone()));
        assert!(Rc::ptr_eq(&picture(&st, "wechat").unwrap(), &image));
        assert!(picture(&st, "qq").is_none());
        st.icons.borrow_mut().insert(id.into(), Some(Bitmap::new(1, 1, vec![0; 4])));
        assert!(picture(&st, "wechat").is_none());
    }

    #[test]
    fn luma_chat_hint_single_has_one_action_and_no_hover_text() {
        let st = state();
        let easel = Easel::new();
        for (client, name) in [("wechat", "微信"), ("qq", "QQ")] {
            for expanded in [false, true] {
                let hint = Hint { wechat: client == "wechat", qq: client == "qq", expanded, ..Default::default() };
                let dim = hint.size();
                assert_eq!(dim, (if expanded { 144.0 } else { 40.0 }, 40.0));
                let out = easel.draw(&st, screen(1080.0), dim, |ui| draw(ui, hint));
                assert_eq!(out.spots.len(), 1);
                let s = &out.spots[0];
                assert_eq!(s.r, rect(0.0, 0.0, dim.0, dim.1));
                assert_eq!(s.label, name);
                assert!(matches!(s.act, Act::OpenChat(key) if key == client));
                assert!(matches!(s.alt, Act::None) && s.tip.is_none() && s.detail.is_empty() && s.drag.is_none());
            }
        }
        assert!(st.wanted.borrow().is_empty());
    }

    #[test]
    fn luma_chat_hint_pair_hits_only_the_corresponding_client() {
        let mut st = state();
        let easel = Easel::new();
        let hint = Hint { wechat: true, qq: true, ..Default::default() };
        assert_eq!(hint.size(), (77.0, 40.0));
        for rtl in [false, true] {
            st.rtl = rtl;
            let out = easel.draw(&st, screen(1080.0), hint.size(), |ui| draw(ui, hint));
            assert_eq!(out.spots.len(), 2);
            for (x, client) in [(20.0, "wechat"), (38.4, "wechat"), (38.5, "qq"), (57.0, "qq")] {
                let mut hits = out.spots.iter().filter(|s| s.r.contains(x, 20.0));
                let s = hits.next().unwrap();
                assert!(matches!(s.act, Act::OpenChat(key) if key == client));
                assert!(hits.next().is_none() && matches!(s.alt, Act::None) && s.tip.is_none());
            }
        }
    }

    #[test]
    fn luma_chat_hint_flash_uses_only_application_identity() {
        let mut st = state();
        let easel = Easel::new();
        let flash = Flash { hwnd: 42, pid: 73 };
        let path = r"C:\Private\Apps\Editor.exe";
        let name = "An application with a very long display name";
        st.wins.push(smooth_platform::wins::Win { hwnd: flash.hwnd, pid: flash.pid, exe: path.into(), title: "Private document".into(), aumid: String::new(), minimized: true, monitor: 0 });
        st.owner.insert(flash.hwnd, path.into());
        st.names.insert(path.into(), name.into());
        let image = Bitmap::new(1, 1, vec![10, 20, 30, 255]);
        st.icons.borrow_mut().insert(path.into(), Some(image.clone()));
        assert!(Rc::ptr_eq(&application(&st, flash.hwnd).1.unwrap(), &image));
        for expanded in [true, false] {
            let hint = Hint { windows: [Some(flash), None, None, None], expanded, ..Default::default() };
            assert_eq!(hint.size(), (if expanded { 200.0 } else { 40.0 }, 40.0));
            let out = easel.draw(&st, screen(1080.0), hint.size(), |ui| {
                ui.p.shared().cut();
                draw(ui, hint);
                assert_eq!(ui.p.shared().cut().iter().any(|s| s == name), expanded);
            });
            assert_eq!(out.spots.len(), 1);
            let s = &out.spots[0];
            assert_eq!(s.r, rect(0.0, 0.0, hint.size().0, 40.0));
            assert_eq!(s.label, name);
            assert!(matches!(s.act, Act::OpenFlash(f) if f == flash));
            assert!(s.tip.is_none() && s.detail.is_empty() && s.drag.is_none() && matches!(s.alt, Act::None));
        }
        st.icons.borrow_mut().insert(path.into(), Some(Bitmap::new(1, 1, vec![0; 4])));
        for invalid in [path, "//server/private/app", " ", "unsafe\nlabel"] {
            st.names.insert(path.into(), invalid.into());
            let (label, icon) = application(&st, flash.hwnd);
            assert_eq!(label, "应用");
            assert!(icon.is_none());
        }
        st.owner.clear();
        assert_eq!(application(&st, flash.hwnd).0, "应用");
    }

    #[test]
    fn luma_chat_hint_mixed_targets_and_overflow_do_not_overlap() {
        let mut st = state();
        let easel = Easel::new();
        let flashes = [11, 12, 13, 14].map(|hwnd| Flash { hwnd, pid: 71 });
        let hint = Hint { ai: None, badges: [None; 4], wechat: true, qq: true, windows: flashes.map(Some), more: 3, expanded: false };
        assert_eq!(hint.size(), (262.0, 40.0));
        for rtl in [false, true] {
            st.rtl = rtl;
            let out = easel.draw(&st, screen(1080.0), hint.size(), |ui| draw(ui, hint));
            assert_eq!(out.spots.len(), 7);
            for (i, spot) in out.spots.iter().enumerate() {
                assert!(spot.r.contains(20.0 + 37.0 * i as f32, 20.0));
                assert!(spot.tip.is_none() && spot.detail.is_empty() && matches!(spot.alt, Act::None));
                match i {
                    0 => assert!(matches!(spot.act, Act::OpenChat("wechat"))),
                    1 => assert!(matches!(spot.act, Act::OpenChat("qq"))),
                    2..=5 => assert!(matches!(spot.act, Act::OpenFlash(f) if f == flashes[i - 2])),
                    _ => {
                        assert!(matches!(spot.act, Act::MoreFlashes));
                        assert_eq!(spot.label, "+3");
                    }
                }
            }
            for half in 0..524 {
                assert_eq!(out.spots.iter().filter(|s| s.r.contains(half as f32 * 0.5, 20.0)).count(), 1);
            }
        }
    }
}
