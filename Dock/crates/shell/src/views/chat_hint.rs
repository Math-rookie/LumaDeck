//! Only the client and its pending flag reach this view.
use crate::chat_hint::Hint;
use crate::state::{Act, State};
use crate::ui::Ui;
use smooth_compose::Bitmap;
use smooth_core::color::{rgb, Color};
use smooth_core::{rect, Rect};
use smooth_platform::tray;
use std::rc::Rc;

/// Prefer the installed client's own artwork. A tray cache key is never a file path.
fn picture(st: &State, client: &str) -> Option<Rc<Bitmap>> {
    let visible = |image: &Rc<Bitmap>| image.bgra.chunks_exact(4).any(|px| px[3] > 32);
    if let Some(image) = st.chat_app(client).and_then(|app| st.icon(&app.id)).filter(visible) {
        return Some(image);
    }
    let icons = st.icons.borrow();
    st.tray.iter().enumerate().filter(|(_, item)| tray::chat_kind(item) == Some(client)).find_map(|(i, _)| icons.get(&format!("tray:{i}"))?.clone().filter(visible))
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

pub fn draw(ui: &mut Ui, hint: Hint) {
    let a = ui.p.area();
    let both = hint.wechat && hint.qq;
    let wechat = if hint.wechat { picture(ui.st, "wechat") } else { None };
    let qq = if hint.qq { picture(ui.st, "qq") } else { None };
    // Windows can return the same generic file icon for both clients.
    let duplicate = matches!((&wechat, &qq), (Some(w), Some(q)) if Rc::ptr_eq(w, q) || w.bgra == q.bgra);
    for (show, client, name, image) in [(hint.wechat, "wechat", "微信", wechat), (hint.qq, "qq", "QQ", qq)] {
        if !show {
            continue;
        }
        let right = both && client == "qq";
        let width = if both { a.w * 0.5 } else { a.w };
        let hit = ui.fixed(rect(if right { a.cx() } else { a.x }, a.y, width, a.h), a);
        let x = if right { a.right() - 32.0 } else { a.x + 8.0 };
        let icon = ui.fixed(rect(x, a.cy() - 12.0, 24.0, 24.0), a);
        if let Some(image) = image.filter(|_| !duplicate) {
            ui.p.image_fit(&image, icon, 1.0);
        } else {
            fallback(ui, icon, client);
        }
        if hint.expanded && !both {
            let title = ui.fixed(rect(a.x + 38.0, a.y, 32.0, a.h), a);
            let message = ui.fixed(rect(a.x + 76.0, a.y, 60.0, a.h), a);
            ui.center(name, title, 14.0, 600, ui.c.text);
            ui.text("有新消息", message, 13.0, 400, ui.c.text.mix(ui.c.dim, 0.4));
        } else {
            let dot = ui.fixed(rect(x + 22.4, icon.y + 1.75, 0.0, 0.0), a);
            ui.p.circle(dot.x, dot.y, 4.75, if ui.c.dark { rgb(0x243557) } else { rgb(0xe0ecff) });
            ui.p.circle(dot.x, dot.y, 3.75, rgb(0xff5367));
        }
        ui.spot(hit, name, 20.0, Act::OpenChat(client));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};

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
                let hint = Hint { wechat: client == "wechat", qq: client == "qq", expanded };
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
        let hint = Hint { wechat: true, qq: true, expanded: false };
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
}
