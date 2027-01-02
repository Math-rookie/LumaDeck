//! Where the islands of one screen go.
use crate::state::{State, What};
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
#[cfg(test)]
use smooth_core::config::AtRest;
use smooth_core::config::FusionLayout;
use smooth_core::config::{Corner, Edge, Island, Zone};
use smooth_core::layout::{fit_apps, make_room, Placed, Seat};
use smooth_core::{rect, Rect};

pub const GAP: f32 = 8.0;
/// How far panels stay from the edges of the screen at least.
const MARGIN: f32 = 8.0;
pub const SIDE_INSET: f32 = MARGIN + GAP;
/// How deep the strip is that is kept free for the bar.
pub fn strip(st: &State) -> f32 {
    st.cfg.bar.distance + bar::PILL_H + 4.0
}

/// Are there apps the bar of a screen has no room for?
pub fn more_apps(st: &State, sh: &Shared, mut ctx: Ctx) -> bool {
    islands(st, sh, &mut ctx, None);
    st.tasks_on(ctx.monitor).len() > ctx.apps
}
/// How far the islands move towards the edge to lie in the middle of the strip, when that is one piece of glass.
pub fn sink(st: &State) -> f32 {
    ((st.cfg.bar.distance - 4.0) / 2.0).round()
}

/// Whether the islands go from right to left, as the taskbar of Windows does in such a language. An upright bar stays on the
/// side where the user has put it.
pub fn mirrored(st: &State) -> bool {
    st.rtl && !st.cfg.bar.edge.upright()
}

/// Both stops are launcher centres in monitor-local DIPs. Derive them from the
/// current row, so adding a window or changing DPI never invalidates a saved choice.
#[derive(Clone, Copy, Debug)]
pub struct LauncherStops {
    edge: f32,
    attached: f32,
}

impl LauncherStops {
    pub fn new(width: f32, apps: Option<Rect>, status: Rect) -> Self {
        let half = width * 0.5;
        let edge = MARGIN + half;
        // With no application icons the launcher can occupy the vacant centre.
        let mid = (status.right() + MARGIN) * 0.5;
        let attached = apps.map_or(mid.min(status.x - GAP - half), |a| a.x - GAP - half);
        Self { edge, attached: attached.max(edge) }
    }
    pub fn center(self, at_edge: bool) -> f32 {
        if at_edge {
            self.edge
        } else {
            self.attached
        }
    }
    pub fn drag(self, center: f32) -> f32 {
        center.clamp(self.edge, self.attached)
    }
    pub fn nearest_edge(self, center: f32, previous: bool) -> bool {
        if self.attached == self.edge {
            return previous;
        }
        center < (self.edge + self.attached) * 0.5
    }
}

/// A top indicator and three independent Dock capsules. ctx is the usable work area, already inset for the shell and BrimDeck.
/// A grown top surface is attached to its original anchor, even near the sides.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let g = &st.cfg.general;
    let available = (ctx.w - MARGIN * 2.0).max(1.0);
    let mut out = Vec::with_capacity(4);
    ctx.apps = 0;
    if !st.classic_open && matches!(g.fusion, FusionLayout::Split | FusionLayout::Top) {
        let (width, height) = match grown {
            Some((Island::Pill, size)) => size,
            _ => bar::size(st, sh, *ctx, Island::Pill),
        };
        let w = width.min(available);
        let x = MARGIN + (available - w) * (1.0 + g.island_x.clamp(-1.0, 1.0)) * 0.5;
        let top = g.island_gap_px().min((ctx.h - height - MARGIN).max(0.0));
        out.push((Island::Pill, rect(x.round(), top, w, height.min((ctx.h - top).max(1.0)))));
    }
    if g.fusion != FusionLayout::Top {
        let bottom = ctx.h - st.cfg.bar.distance;
        let (lw, lh) = bar::size(st, sh, *ctx, Island::Launcher);
        let (sw, shgt) = bar::size(st, sh, *ctx, Island::Status);
        let status = rect(ctx.w - MARGIN - sw, (bottom - shgt).max(0.0), sw, shgt);

        // Centre either the entire pair or just the apps. While dragging, keep
        // using the committed anchor until release so the target doesn't move.
        let count = st.tasks_on(ctx.monitor).len();
        let apps = if count != 0 {
            let base = bar::dock_base(st, *ctx);
            let (prefix, side) = if g.launcher_at_edge { (0.0, lw.max(sw)) } else { (lw + GAP, sw) };
            // Keep the status area clear even if the row needs an overflow button.
            let budget = (ctx.w - 2.0 * (SIDE_INSET + side) - prefix).max(0.0);
            ctx.apps = fit_apps(count, bar::SLOT, base, budget - bar::titles(st, *ctx).1);
            let (w, h) = bar::size(st, sh, *ctx, Island::Apps);
            // Keep fractional positions until the two edges are rounded in surface::px.
            Some(rect((ctx.w - w + prefix) * 0.5, (bottom - h).max(0.0), w, h))
        } else {
            None
        };
        let cx = LauncherStops::new(lw, apps, status).center(g.launcher_at_edge);
        out.push((Island::Launcher, rect(cx - lw * 0.5, (bottom - lh).max(0.0), lw, lh)));
        if let Some(r) = apps {
            out.push((Island::Apps, r));
        }
        out.push((Island::Status, status));
    }
    out
}

/// How far from the edge a floating panel starts. Keeps the whole row clear, even when a notification makes the pill taller.
fn inset(st: &State, monitor: isize) -> f32 {
    let pill = if st.cfg.bar.edge.upright() { bar::PILL_H } else { bar::pill_height(st, monitor) };
    st.cfg.bar.distance + pill + if st.cfg.bar.magnify { 16.0 } else { 10.0 }
}
/// How tall a panel of an island can be.
pub fn room(st: &State, ctx: Ctx) -> f32 {
    // Beside an upright bar it has all of the height.
    let over_the_bar = st.cfg.bar.floating_panels && !st.cfg.bar.edge.upright();
    ctx.h - if over_the_bar { inset(st, ctx.monitor) + MARGIN } else { 24.0 }
}
/// The same island expands in place or anchors the floating widget.
pub fn widget_owner(what: &What) -> Option<Island> {
    match what {
        What::Weather => Some(Island::Status),
        What::Calendar => None,
        // More apps belongs to the overflow button. Keep the app icons available.
        What::Widget(i) if !matches!(i, Island::Apps | Island::Tray | Island::Status | Island::Network) => Some(*i),
        _ => None,
    }
}
/// Opening one panel closes the one before, which can move its island.
pub fn anchored(what: &What, from: Rect, places: &[(Island, Rect)]) -> Rect {
    let Some(island) = widget_owner(what) else { return from };
    places.iter().find(|p| p.0 == island).map_or(from, |p| p.1)
}

/// Islands that are switched on and find no room on a screen.
pub fn no_room(st: &State, sh: &Shared, mut ctx: Ctx) -> Vec<Island> {
    let there = islands(st, sh, &mut ctx, None);
    let empty = |i: Island| i == Island::Tray && st.cfg.bar.edge.turn(bar::size(st, sh, ctx, i)).0 == 0.0;
    st.islands_on(ctx.monitor).filter(|i| !empty(*i) && !there.iter().any(|t| t.0 == *i)).collect()
}
/// Where along the bar a pill of that length goes when it comes out without the others: into the middle, or to its end.
pub fn alone(st: &State, ctx: Ctx, len: f32) -> f32 {
    let whole = st.cfg.bar.edge.turn((ctx.w, ctx.h)).0;
    let far = (whole - st.cfg.bar.distance - len).floor();
    match st.cfg.bar.zone(Island::Pill) {
        Some(Zone::Left) => {
            if mirrored(st) {
                far
            } else {
                st.cfg.bar.distance
            }
        }
        Some(Zone::Right) => {
            if mirrored(st) {
                st.cfg.bar.distance
            } else {
                far
            }
        }
        _ => ((whole - len) / 2.0).round(),
    }
}
/// Keep an open panel where it is although its row has become wider or narrower.
pub fn hold(st: &State, ctx: Ctx, places: &mut Vec<(Island, Rect)>, i: Island, x: f32) {
    let zone = |k: Island| st.cfg.bar.zone(k);
    // From where the row begins, and back again.
    let from = |x: f32, w: f32| if mirrored(st) { ctx.w - x - w } else { x };
    let Some(dx) = places.iter().find(|p| p.0 == i).map(|p| from(x, p.1.w) - from(p.1.x, p.1.w)).filter(|dx| *dx != 0.0) else { return };
    let row: Vec<_> = places.iter().map(|(k, r)| Placed { kind: *k, x: from(r.x, r.w) + if zone(*k) == zone(i) { dx } else { 0.0 }, w: r.w }).collect();
    let Some(panel) = row.iter().find(|p| p.kind == i) else { return };
    let row = make_room(&row, *panel, ctx.w, GAP, st.cfg.bar.distance);
    places.retain_mut(|(k, r)| row.iter().find(|p| p.kind == *k).map(|p| r.x = from(p.x, r.w)).is_some());
}

/// As close to that place as the edges of the screen allow.
fn within(ctx: Ctx, r: Rect) -> Rect {
    let near = |at: f32, room: f32| at.clamp(MARGIN, (room - MARGIN).max(MARGIN));
    rect(near(r.x, ctx.w - r.w), near(r.y, ctx.h - r.h), r.w, r.h)
}
/// Keep the dropdown attached to the button, including after the second click.
pub fn launcher_power(st: &State, ctx: Ctx, button: Rect, size: (f32, f32)) -> Rect {
    let x = if st.rtl { button.x } else { button.right() - size.0 };
    let below = button.bottom() + 6.0;
    let above = button.y - 6.0 - size.1;
    let y = if below + size.1 > ctx.h - strip(st) - MARGIN && above >= MARGIN { above } else { below };
    within(ctx, rect(x, y, size.0, size.1))
}

pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    if !st.cfg.bar.edge.upright() && from.cy() < ctx.h * 0.5 {
        return above(st, ctx, from, size, GAP);
    }
    let (edge, inset) = (st.cfg.bar.edge, inset(st, ctx.monitor));
    let ((width, height), (len, deep)) = (edge.turn((ctx.w, ctx.h)), edge.turn(size));
    let len = len.min((width - 2.0 * MARGIN).max(1.0));
    let deep = deep.min((height - inset - MARGIN).max(1.0));
    let at = (edge.turn(from.center_point()).0 - len / 2.0).clamp(MARGIN, (width - len - MARGIN).max(MARGIN));
    edge.place((ctx.w, ctx.h), Seat { at, len, off: inset, deep })
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let (edge, screen) = (st.cfg.bar.edge, (ctx.w, ctx.h));
    // Only a horizontal bar can have a second, top anchor. The upper half
    // of a vertical bar still needs its previews to open to the side.
    if !edge.upright() && from.cy() < ctx.h * 0.5 {
        let w = s.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
        let h = s.1.min((ctx.h - 2.0 * MARGIN).max(1.0));
        return within(ctx, rect(from.cx() - w / 2.0, from.bottom() + gap, w, h));
    }
    let (from, (len, deep)) = (edge.seat(screen, from), edge.turn(s));
    let off = from.far().max(st.cfg.bar.distance + bar::PILL_H - 3.0) + gap;
    within(ctx, edge.place(screen, Seat { at: from.middle() - len / 2.0, len, off, deep }))
}
/// A menu at a point: beside the pointer, where one reads on, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let (edge, screen) = (st.cfg.bar.edge, (ctx.w, ctx.h));
    let gap = st.cfg.general.island_gap_px();
    if y <= gap + bar::PILL_H && matches!(st.cfg.general.fusion, FusionLayout::Split | FusionLayout::Top) {
        return within(ctx, rect(x - s.0 * 0.5, gap + bar::PILL_H + GAP, s.0, s.1));
    }
    let point = edge.seat(screen, rect(x, y, 0.0, 0.0));
    if point.off < strip(st) {
        return above(st, ctx, edge.place(screen, Seat { off: strip(st), ..point }), s, 4.0);
    }
    within(ctx, rect(if st.rtl { x - s.0 } else { x }, if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y }, s.0, s.1))
}
/// The same place on an island that slides back because the panel next to it closes.
pub fn follow_island(edge: Edge, at: (f32, f32), was: Rect, is: Rect) -> (f32, f32) {
    let ((x, y), (was, is), (len, _)) = (edge.turn(at), (edge.turn((was.x, was.y)).0, edge.turn((is.x, is.y)).0), edge.turn((is.w, is.h)));
    edge.turn((is + (x - was).clamp(0.0, len), y))
}
/// The gap follows the visible status capsule, or the usable bottom edge
/// while the Dock is withdrawn. Keep both edges in DIPs until surface::px.
pub fn reminder(ctx: Ctx, status: Option<Rect>, visible: bool, (w, h): (f32, f32)) -> Rect {
    const REMINDER_GAP: f32 = 6.0;
    let right = status.map_or(ctx.w - MARGIN, |r| r.right());
    let bottom = status.filter(|_| visible).map_or(ctx.h, |r| r.y) - REMINDER_GAP;
    rect(right - w, bottom - h, w, h)
}

/// A corner of the screen, clear of the bar.
pub fn corner(st: &State, ctx: Ctx, c: Corner, s: (f32, f32)) -> Rect {
    let left = matches!(c, Corner::TopLeft | Corner::BottomLeft);
    let top = matches!(c, Corner::TopLeft | Corner::TopRight);
    let far = |edge: Edge| if st.cfg.bar.edge == edge { strip(st) + MARGIN } else { MARGIN };
    let x = if left { far(Edge::Left) } else { ctx.w - s.0 - far(Edge::Right) };
    rect(x, if top { far(Edge::Top) } else { ctx.h - s.1 - far(Edge::Bottom) }, s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}
/// The same, moved away from the middle, but never off the screen. Also returns how far that was possible.
pub fn aside(ctx: Ctx, s: (f32, f32), by: (f32, f32)) -> (Rect, (f32, f32)) {
    let m = middle(ctx, s);
    let within = |at: f32, room: f32| at.clamp(MARGIN, (room - MARGIN).max(MARGIN)).round();
    let (x, y) = (within(m.x + by.0, ctx.w - m.w), within(m.y + by.1, ctx.h - m.h));
    (rect(x, y, m.w, m.h), (x - m.x, y - m.y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    use smooth_core::config::DiskShows;
    use smooth_platform::power::Battery;
    use smooth_platform::stats::{Disk, Stats};
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    /// All of it, and not at the very edge.
    fn on_screen(ctx: Ctx, r: Rect) -> bool {
        r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() <= ctx.h - MARGIN
    }
    fn apart(a: Rect, b: Rect) -> bool {
        a.x >= b.right() || b.x >= a.right() || a.y >= b.bottom() || b.y >= a.bottom()
    }
    #[test]
    fn luma_classic_never_leaves_a_second_top_hit_area() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1008.0);
        st.cfg.for_preview();
        st.classic_open = true;
        st.tasks = vec![smooth_core::tasks::Task { id: "a".into(), ..Default::default() }];
        let v = islands(&st, &sh, &mut ctx, None);
        let expected = [Island::Launcher, Island::Apps, Island::Status];
        assert_eq!(v.iter().map(|e| e.0).collect::<Vec<_>>(), expected);
        assert_eq!(st.islands_on(0).collect::<Vec<_>>(), expected);
        st.cfg.general.fusion = FusionLayout::Top;
        assert!(islands(&st, &sh, &mut ctx, None).is_empty());
        st.classic_open = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None)[0].0, Island::Pill);
    }
    #[test]
    fn luma_dynamic_dock_and_top_line_share_the_physical_horizontal_center() {
        let sh = shared();
        for (physical, scale) in [(3840, 2.0), (2256, 1.75), (1920, 1.25), (2881, 2.0)] {
            let (mut ctx, mut st) = screen(physical as f32 / scale, 1080.0);
            st.cfg.for_preview();
            st.cfg.general.fusion = FusionLayout::Split;
            st.classic_open = true;
            for count in [1, 8, 9, 10, 51] {
                st.tasks = (0..count).map(|i| smooth_core::tasks::Task { id: format!("{i}"), ..Default::default() }).collect();
                for at_edge in [false, true, false] {
                    st.cfg.general.launcher_at_edge = at_edge;
                    let v = islands(&st, &sh, &mut ctx, None);
                    let pixels = |i| crate::surface::px(v.iter().find(|x| x.0 == i).unwrap().1, scale);
                    let apps = pixels(Island::Apps);
                    let left = pixels(Island::Launcher);
                    let start = if at_edge { apps.x } else { left.x };
                    assert!((start + apps.right() - physical as f32).abs() <= 1.0, "{physical} {count} {v:?}");
                    if at_edge {
                        assert!((left.x - 8.0 * scale).abs() <= 0.5);
                    } else {
                        assert!((apps.x - left.right() - 8.0 * scale).abs() <= 1.0);
                        assert!((apps.cx() - physical as f32 * 0.5 - 24.0 * scale).abs() <= 0.5);
                    }
                }
            }
        }
    }
    #[test]
    fn luma_reminders_align_to_status_with_six_dip_gap() {
        let sh = shared();
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let (mut ctx, mut st) = screen(2241.0 / scale, 1501.0 / scale);
            st.cfg.for_preview();
            for mode in [FusionLayout::Split, FusionLayout::Merged, FusionLayout::Dock, FusionLayout::Top] {
                st.cfg.general.fusion = mode;
                for distance in [0.0, 3.0, 17.0] {
                    st.cfg.bar.distance = distance;
                    let bar = islands(&st, &sh, &mut ctx, None);
                    let status = bar.iter().find(|p| p.0 == Island::Status).map(|p| p.1);
                    assert_eq!(status.is_some(), mode != FusionLayout::Top);
                    for visible in [true, false] {
                        let expected = if visible && status.is_some() { ctx.h - distance - 40.0 } else { ctx.h };
                        for w in [40.0, 77.0, 144.0, 200.0, 262.0, 270.0] {
                            let r = reminder(ctx, status, visible, (w, 40.0));
                            assert!((expected - r.bottom() - 6.0).abs() < 0.001);
                            assert!((ctx.w - 8.0 - r.right()).abs() < 0.001);
                            let px = crate::surface::px(r, scale);
                            assert!(((expected * scale).round() - px.bottom() - 6.0 * scale).abs() <= 1.0);
                            if let Some(s) = status {
                                assert_eq!(px.right(), crate::surface::px(s, scale).right());
                            }
                        }
                    }
                }
            }
            let moved = rect(640.0, 565.0, 203.0, 40.0);
            let r = reminder(ctx, Some(moved), true, (270.0, 40.0));
            assert_eq!((r.right(), r.bottom()), (843.0, 559.0));
        }
    }
    #[test]
    fn luma_three_capsules_keep_status_at_right_and_do_not_overlap() {
        let sh = shared();
        for width in [320.0, 400.0, 480.0, 540.0, 640.0, 720.0, 960.0, 1280.0, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(width, 1008.0);
            st.cfg.for_preview();
            st.battery = Some(Battery { percent: 97, charging: false, plugged: true, saver: false, minutes: None });
            st.dock_sound = Some((35, false));
            st.dock_online = Some(smooth_platform::dock_status::Network::wired_online());
            for mode in [FusionLayout::Split, FusionLayout::Merged, FusionLayout::Dock] {
                st.cfg.general.fusion = mode;
                let mut right = None;
                for count in [0, 4, 48] {
                    st.tasks = (0..count).map(|i| smooth_core::tasks::Task { id: format!("{i}"), ..Default::default() }).collect();
                    let v = islands(&st, &sh, &mut ctx, None);
                    let left = v.iter().find(|x| x.0 == Island::Launcher).unwrap().1;
                    let status = v.iter().find(|x| x.0 == Island::Status).unwrap().1;
                    assert_eq!(status.right(), width - MARGIN);
                    assert!(left.x >= MARGIN && left.right() + GAP <= status.x);
                    assert_eq!(left.bottom(), status.bottom());
                    assert_eq!(*right.get_or_insert(status.x), status.x);
                    st.cfg.general.launcher_at_edge = true;
                    let detached = islands(&st, &sh, &mut ctx, None);
                    st.cfg.general.launcher_at_edge = false;
                    let edge = detached.iter().find(|x| x.0 == Island::Launcher).unwrap().1;
                    assert_eq!(edge.x, MARGIN);
                    for (i, r) in &v {
                        if !matches!(i, Island::Launcher | Island::Apps) {
                            assert_eq!(detached.iter().find(|x| x.0 == *i).unwrap().1, *r);
                        }
                    }
                    if count == 0 {
                        assert!(!v.iter().any(|x| x.0 == Island::Apps));
                        assert!(!detached.iter().any(|x| x.0 == Island::Apps));
                        assert_eq!(left.cx(), width * 0.5);
                        assert_eq!(ctx.apps, 0);
                        continue;
                    }
                    let apps = v.iter().find(|x| x.0 == Island::Apps).unwrap().1;
                    assert_eq!(left.right() + GAP, apps.x);
                    assert!(apps.right() + GAP <= status.x, "{v:?}");
                    assert_eq!(apps.bottom(), status.bottom());
                    assert_eq!(left.x + apps.right(), width, "{v:?}");
                    let solo = detached.iter().find(|x| x.0 == Island::Apps).unwrap().1;
                    assert_eq!(solo.cx(), width * 0.5);
                    assert!(edge.right() + GAP <= solo.x && solo.right() + GAP <= status.x, "{detached:?}");
                    if count == 48 && width < 2560.0 {
                        assert!(ctx.apps < count);
                    }
                }
            }
        }
    }
    #[test]
    fn luma_launcher_drag_clamps_and_snaps_using_the_current_app_row() {
        let status = rect(1654.0, 1008.0, 258.0, 40.0);
        let row = rect(766.0, 1008.0, 388.0, 40.0);
        let stops = LauncherStops::new(40.0, Some(row), status);
        assert_eq!(stops.drag(-300.0), 28.0);
        assert_eq!(stops.drag(769.0), 738.0);
        assert_eq!(stops.drag(320.0), 320.0);
        assert!(stops.nearest_edge(382.9, false));
        assert!(!stops.nearest_edge(383.0, true));
        assert_eq!(LauncherStops::new(40.0, None, status).center(false), 960.0);
        let tight = LauncherStops::new(40.0, Some(rect(56.0, 900.0, 52.0, 40.0)), status);
        for edge in [true, false] {
            assert_eq!(tight.nearest_edge(28.0, edge), edge);
        }
    }

    #[test]
    fn luma_four_layouts_share_one_work_area() {
        use FusionLayout::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1008.0);
        st.cfg.for_preview();
        st.tasks = vec![smooth_core::tasks::Task { id: "a".into(), ..Default::default() }];
        let mut left_w = 0.0;
        for layout in [Split, Top, Dock, Merged] {
            st.cfg.general.fusion = layout;
            let v = islands(&st, &sh, &mut ctx, None);
            let top = v.iter().find(|e| e.0 == Island::Pill).map(|e| e.1);
            let dock = v.iter().find(|e| e.0 == Island::Apps).map(|e| e.1);
            assert_eq!(top.is_some(), matches!(layout, Split | Top));
            assert_eq!(dock.is_some(), layout != Top);
            assert_eq!(st.islands_on(ctx.monitor).count(), v.len());
            assert!(st.islands_on(ctx.monitor).all(|i| v.iter().any(|e| e.0 == i)));
            if let Some(t) = top {
                assert_eq!(t.y, 0.0);
                assert!(t.bottom() < ctx.h * 0.25);
            }
            if let Some(d) = dock {
                assert!(d.y > ctx.h * 0.75 && d.bottom() == ctx.h);
                assert_eq!(d.w, bar::dock_base(&st, ctx) + bar::SLOT);
                let left = v.iter().find(|x| x.0 == Island::Launcher).unwrap().1;
                assert_eq!(left.x + d.right(), ctx.w);
                if layout == Merged {
                    assert!(left.w > left_w + 100.0);
                } else {
                    left_w = left.w;
                }
            }
        }
        st.cfg.general.fusion = Split;
        st.cfg.general.island_gap = 8.0;
        for pos in [-1.0, 0.0, 1.0] {
            st.cfg.general.island_x = pos;
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (430.0, 388.0))));
            assert!(apart(v[0].1, v[1].1) && on_screen(ctx, v[0].1));
            assert_eq!(v[0].1.y, 8.0);
            assert!(above(&st, ctx, v[0].1, (200.0, 100.0), 8.0).y >= v[0].1.bottom());
        }
    }
    #[test]
    fn the_pill_can_rest_in_other_ways() {
        use smooth_core::config::AtRest;
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let width = |st: &State| bar::size(st, &sh, ctx, Island::Pill).0;
        let greeting = width(&st);
        // Without words of one's own it still greets, and long ones end somewhere.
        st.cfg.pill.at_rest = AtRest::Words;
        assert_eq!(width(&st), greeting);
        st.cfg.pill.words = "Hi".into();
        assert!(width(&st) < greeting);
        st.cfg.pill.words = "word ".repeat(200);
        assert!(width(&st) < 400.0);
        // Until there is a forecast, the date.
        st.cfg.pill.at_rest = AtRest::Date;
        let date = width(&st);
        st.cfg.pill.at_rest = AtRest::Weather;
        assert_eq!(width(&st), date);
        st.cfg.pill.at_rest = AtRest::Dot;
        assert_eq!(width(&st), bar::PILL_H);

        st.cfg.pill.at_rest = AtRest::Nothing;
        let mut shown = |st: &State, grown| islands(st, &sh, &mut ctx, grown).iter().any(|i| i.0 == Island::Pill);
        assert!(!shown(&st, None));
        assert!(!shown(&st, Some((Island::Status, (384.0, 500.0)))));
        assert!(shown(&st, Some((Island::Pill, (456.0, 700.0)))));
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        assert!(shown(&st, None));
    }
    #[test]
    fn from_right_to_left_the_bar_begins_on_the_right() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.arrange(smooth_core::config::Layout::Windows);
        let pill = Some((Island::Pill, (456.0, 700.0)));
        for edge in Edge::ALL.iter().copied() {
            st.cfg.bar.edge = edge;
            for grown in [None, pill] {
                st.rtl = false;
                let there = islands(&st, &sh, &mut ctx, grown);
                let alone_there = alone(&st, ctx, 100.0);
                st.rtl = true;
                let here = islands(&st, &sh, &mut ctx, grown);
                assert_eq!(here.len(), there.len());
                for ((i, a), (k, b)) in here.iter().zip(&there) {
                    // An upright bar stays where it is.
                    let b = if edge.upright() { *b } else { b.mirror(ctx.w) };
                    assert!(i == k && (a.x - b.x).abs() < 0.01 && (a.y, a.w, a.h) == (b.y, b.w, b.h), "{edge:?} {i:?}: {a:?} {b:?}");
                }
                let end = if edge.upright() { alone_there } else { ctx.w - alone_there - 100.0 };
                assert!((alone(&st, ctx, 100.0) - end).abs() <= 1.0, "{edge:?}");
            }
        }
        // A panel that is open stays although its row changes.
        st.cfg.bar.edge = Edge::Bottom;
        let mut places = islands(&st, &sh, &mut ctx, pill);
        let at = |all: &[(Island, Rect)]| all.iter().find(|p| p.0 == Island::Pill).unwrap().1.x;
        let x = at(&places) - 30.0;
        hold(&st, ctx, &mut places, Island::Pill, x);
        assert!((at(&places) - x).abs() < 0.01);
        assert!(places.iter().all(|a| places.iter().all(|b| a.0 == b.0 || apart(a.1, b.1))));
        // A menu opens to the left of the pointer, and still fits.
        assert_eq!(super::at(&st, ctx, 900.0, 400.0, (200.0, 300.0)), rect(700.0, 400.0, 200.0, 300.0));
        assert!(on_screen(ctx, super::at(&st, ctx, 60.0, 400.0, (200.0, 300.0))));
    }
    #[test]
    fn a_card_in_a_corner_is_clear_of_the_bar() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        for edge in Edge::ALL.iter().copied() {
            st.cfg.bar.edge = edge;
            for c in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
                let r = corner(&st, ctx, c, (360.0, 90.0));
                assert!(on_screen(ctx, r) && edge.seat((ctx.w, ctx.h), r).off >= strip(&st) + MARGIN, "{edge:?} {c:?} {r:?}");
            }
        }
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        // A program can give the same number to all of its icons, one window each: one pin shows them all.
        let one = bar::size(&st, &sh, ctx, Island::Tray).0;
        st.tray.push(st.tray[0].clone());
        assert!(bar::size(&st, &sh, ctx, Island::Tray).0 > one);
        st.tray.pop();
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
        // The arrow has the rest: what has no room and what is not pinned, but nothing that is hidden.
        st.cfg.bar.tray_arrow = true;
        st.cfg.bar.toggle_tray_pin("app:chat:2");
        let others = bar::other_tray(&st, ctx);
        assert!(!others.contains(&0) && others.contains(&1) && others.contains(&29));
        st.cfg.bar.tray_pins.clear();
        assert_eq!(bar::other_tray(&st, ctx).len(), 30);
        assert!(bar::size(&st, &sh, ctx, Island::Tray).0 > 0.0);
        for i in 1..=30 {
            st.cfg.bar.toggle_tray_hidden(&format!("app:chat:{i}"));
        }
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_every_edge() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for (edge, distance) in Edge::ALL.iter().flat_map(|e| [(*e, 0.0), (*e, 8.0), (*e, 24.0)]) {
                (st.cfg.bar.edge, st.cfg.bar.distance) = (edge, distance);
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(on_screen(ctx, r), "{r:?} on {w}x{h}");
                        let seat = |r: Rect| edge.seat((w, h), r);
                        assert!(row.iter().all(|(_, island)| seat(r).off >= seat(*island).far() + 9.99), "{edge:?}: {r:?} {row:?}");
                        // Next to its island, as far as the ends of the screen allow.
                        let (panel, island) = (seat(r), seat(*from));
                        let end = edge.turn((w, h)).0 - MARGIN;
                        assert!((panel.middle() - island.middle()).abs() < 0.01 || panel.at == MARGIN || (panel.end() - end).abs() < 0.01, "{edge:?}: {r:?} {from:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.put(Island::ShowDesktop, Some(Zone::Right));
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Without room to stand apart it follows the others.
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    /// Start and the apps on the left, what tells something on the right, the pill in between.
    fn spread(st: &mut State) {
        st.cfg.bar.order = vec![Island::Pill];
        st.cfg.bar.left = vec![Island::Apps];
        st.cfg.bar.right = vec![Island::Disk, Island::Memory, Island::Cpu, Island::Status, Island::ShowDesktop];
        st.tasks = (0..12).map(|i| smooth_core::tasks::Task { id: i.to_string(), pinned: true, ..Default::default() }).collect();
    }
    #[test]
    fn islands_keep_to_their_ends_on_every_screen() {
        let sh = shared();
        for (w, h) in [(2560.0, 1440.0), (1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0), (960.0, 540.0), (720.0, 1280.0)] {
            for edge in Edge::ALL.iter().copied() {
                let (mut ctx, mut st) = screen(w, h);
                spread(&mut st);
                st.cfg.bar.edge = edge;
                for grown in [None, Some((Island::Status, (384.0, 500.0))), Some((Island::Pill, (456.0, 500.0))), Some((Island::Apps, (600.0, 500.0)))] {
                    let v = islands(&st, &sh, &mut ctx, grown);
                    let (seat, whole) = (|n: usize| edge.seat((w, h), v[n].1), edge.turn((w, h)).0);
                    let all: Vec<_> = (0..v.len()).map(seat).collect();
                    assert!(all.windows(2).all(|p| p[0].end() + GAP <= p[1].at + 0.01), "{edge:?}: {v:?} on {w}");
                    assert!(all.iter().all(|s| s.at >= MARGIN && s.end() <= whole - MARGIN) && v.iter().all(|(_, r)| r.y >= 0.0 && r.bottom() <= h), "{edge:?}: {v:?} on {w}");
                    if grown.is_none() || edge.upright() {
                        assert_eq!((v[0].0, all[0].at), (Island::Apps, MARGIN));
                        assert_eq!(all.last().unwrap().end(), whole - MARGIN);
                        for must in [Island::Pill, Island::Status, Island::Apps] {
                            assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
                        }
                    }
                }
                // Here is room enough, so the pill is in the middle and a panel at one end moves nobody.
                if edge.turn((w, h)).0 >= 1440.0 {
                    let rest = islands(&st, &sh, &mut ctx, None);
                    let middle = edge.turn(rest[1].1.center_point()).0;
                    assert!((middle - edge.turn((w, h)).0 / 2.0).abs() <= 1.0, "{edge:?}: {rest:?}");
                    let open = islands(&st, &sh, &mut ctx, Some((Island::Status, (384.0, 500.0))));
                    assert_eq!(open[..2], rest[..2]);
                }
            }
        }
    }
    #[test]
    fn what_is_clicked_stays_longer_than_what_is_read() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1000.0, 900.0);
        spread(&mut st);
        let v = islands(&st, &sh, &mut ctx, None);
        let on = |i| v.iter().any(|x| x.0 == i);
        assert!(on(Island::ShowDesktop) && !on(Island::Cpu), "{v:?}");
    }
    #[test]
    fn an_open_panel_stays_where_it_is_when_its_row_grows() {
        let sh = shared();
        for right in [false, true] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            if right {
                spread(&mut st);
            }
            let open = Some((Island::Status, (384.0, 500.0)));
            let was = islands(&st, &sh, &mut ctx, open);
            let x = was.iter().find(|p| p.0 == Island::Status).unwrap().1.x;
            st.cfg.bar.put(Island::Network, Some(if right { Zone::Right } else { Zone::Middle }));
            let mut now = islands(&st, &sh, &mut ctx, open);
            hold(&st, ctx, &mut now, Island::Status, x);
            assert_eq!(now.iter().find(|p| p.0 == Island::Status).unwrap().1.x, x);
            assert!(now.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x + 0.01), "{now:?}");
        }
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        st.cfg.bar.order = Island::ALL.to_vec();
        for (edge, w) in Edge::ALL.iter().flat_map(|e| [1920.0, 1366.0, 1080.0, 800.0].map(|w| (*e, w))) {
            st.cfg.bar.edge = edge;
            let size = edge.turn((w, 900.0));
            let mut ctx = screen(size.0, size.1).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (edge.seat(size, v[0].1), edge.seat(size, v[v.len() - 1].1));
            assert!(first.at >= MARGIN && (first.at - (w - last.end())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn an_open_widget_survives_a_tighter_bar() {
        let sh = shared();
        for i in [Island::Cpu, Island::Ai, Island::Wallpaper] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.order = vec![Island::Apps, Island::Pill, i, Island::Status];
            let row = islands(&st, &sh, &mut ctx, None);
            // Just too narrow for the button at rest.
            let margin = st.cfg.bar.distance;
            ctx.w = row.last().unwrap().1.right() - row[0].1.x + 2.0 * margin - 1.0;
            assert!(no_room(&st, &sh, ctx).contains(&i));
            let size = crate::views::widgets::size(&st, ctx, &What::Widget(i));
            let open = islands(&st, &sh, &mut ctx, Some((i, size)));
            let panel = open.iter().find(|p| p.0 == i).unwrap().1;
            assert_eq!((panel.w, panel.h), size);
            assert!(panel.x >= margin && panel.right() <= ctx.w - margin);
        }
    }
    #[test]
    fn moved_settings_stay_on_the_screen() {
        let (ctx, _) = screen(1366.0, 768.0);
        let (r, by) = aside(ctx, (880.0, 620.0), (0.0, 0.0));
        assert_eq!((r, by), (middle(ctx, (880.0, 620.0)), (0.0, 0.0)));
        let (r, by) = aside(ctx, (880.0, 620.0), (5000.0, -5000.0));
        assert_eq!((r.right(), r.y), (ctx.w - MARGIN, MARGIN));
        assert_eq!(aside(ctx, (880.0, 620.0), by).0, r, "it is remembered as far as it got");
    }
    #[test]
    fn titles_stand_next_to_the_icons_while_there_is_room() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        (st.cfg.bar.several, st.cfg.bar.titles) = (smooth_core::config::Several::Apart, true);
        let mut wide = |n: isize, on| {
            st.tasks = vec![smooth_core::tasks::Task { id: "a".into(), windows: (1..=n).collect(), pinned: true }];
            st.cfg.bar.titles = on;
            let all = islands(&st, &sh, &mut ctx, None);
            (all.iter().find(|i| i.0 == Island::Apps).unwrap().1.w, ctx.apps)
        };
        assert_eq!((wide(3, true).0 - wide(3, false).0, wide(3, true).1), (390.0, 3));
        assert!(wide(9, true).0 > wide(9, false).0 + 300.0, "narrower ones");
        assert_eq!(wide(16, true), wide(16, false), "too many to read any");
    }
    #[test]
    fn knows_when_there_are_more_apps() {
        let sh = shared();
        let (ctx, mut st) = screen(1366.0, 768.0);
        let task = |n: usize| smooth_core::tasks::Task { id: n.to_string(), windows: vec![n as isize], pinned: false };
        st.tasks = (1..40).map(task).collect();
        assert!(more_apps(&st, &sh, ctx));
        // Their windows were closed while the panel with the rest was open.
        st.tasks.truncate(4);
        assert!(!more_apps(&st, &sh, ctx));
    }
    #[test]
    fn panels_follow_their_island() {
        let sh = shared();
        let (mut ctx, st) = screen(1920.0, 1080.0);
        let open = islands(&st, &sh, &mut ctx, Some((Island::Pill, (640.0, 615.0))));
        let rest = islands(&st, &sh, &mut ctx, None);
        let at = |places: &[(Island, Rect)], i| places.iter().find(|p| p.0 == i).unwrap().1;
        for (what, i) in [(What::Weather, Island::Status), (What::Widget(Island::Cpu), Island::Cpu)] {
            let (old, new) = (at(&open, i), at(&rest, i));
            assert_ne!(old, new, "an open panel moves its neighbours");
            assert_eq!(anchored(&what, old, &rest), new);
            assert_eq!(anchored(&what, old, &[]), old);
        }
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        assert_eq!(anchored(&What::Widget(Island::Apps), button, &rest), button);
    }

    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, mut st) = screen(1366.0, 768.0);
        let screen = (ctx.w, ctx.h);
        for edge in Edge::ALL.iter().copied() {
            st.cfg.bar.edge = edge;
            for part in [0.0, 0.5, 1.0] {
                let along = edge.turn(screen).0 * part;
                let button = edge.place(screen, Seat { at: along, len: 40.0, off: 8.0, deep: 40.0 });
                let r = above(&st, ctx, button, (400.0, 600.0), 10.0);
                assert!(on_screen(ctx, r) && edge.seat(screen, r).off >= 58.0, "{edge:?}: {r:?} at {button:?}");
                let point = edge.place(screen, Seat { at: along, off: 1.0, ..Default::default() });
                let r = at(&st, ctx, point.x, point.y, (200.0, 300.0));
                assert!(on_screen(ctx, r) && edge.seat(screen, r).off >= strip(&st), "{edge:?}: {r:?} at {point:?}");
                // Away from the bar it is where the pointer is.
                assert!(on_screen(ctx, at(&st, ctx, 1366.0 * part, 384.0, (200.0, 300.0))));
            }
        }
    }
    #[test]
    fn what_the_pill_of_an_upright_bar_tells_moves_nobody() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for edge in [Edge::Left, Edge::Right] {
                for place in [Zone::Left, Zone::Middle, Zone::Right] {
                    let (mut ctx, mut st) = screen(w, h);
                    spread(&mut st);
                    st.cfg.bar.put(Island::Pill, Some(place));
                    st.cfg.bar.edge = edge;
                    let rest = islands(&st, &sh, &mut ctx, None);
                    st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
                    let told = islands(&st, &sh, &mut ctx, None);
                    let pill = |v: &[(Island, Rect)]| v.iter().find(|i| i.0 == Island::Pill).unwrap().1;
                    let others = |v: &[(Island, Rect)]| v.iter().filter(|i| i.0 != Island::Pill).copied().collect::<Vec<_>>();
                    assert_eq!(others(&told), others(&rest), "{edge:?} {place:?}");
                    let (short, long) = (edge.seat((w, h), pill(&rest)), edge.seat((w, h), pill(&told)));
                    assert!(long.deep > 150.0 && short.deep == bar::PILL_H && long.off == short.off, "{short:?} {long:?}");
                    assert!((long.middle() - short.middle()).abs() <= 1.0 && others(&told).iter().all(|o| apart(o.1, pill(&told))), "{edge:?} {place:?}");
                    // Where a panel is open in that place it says less, and still nobody moves.
                    st.no_place.set(Some(ctx.monitor));
                    let kept = islands(&st, &sh, &mut ctx, None);
                    assert_eq!((others(&kept), pill(&kept).w), (others(&rest), bar::PILL_H));
                }
            }
        }
    }
    #[test]
    fn a_pill_without_a_place_tells_beside_an_upright_bar() {
        let sh = shared();
        for edge in [Edge::Left, Edge::Right] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            (st.cfg.bar.edge, st.cfg.pill.at_rest) = (edge, AtRest::Nothing);
            let rest = islands(&st, &sh, &mut ctx, None);
            assert!(rest.iter().all(|i| i.0 != Island::Pill));
            st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
            let told = islands(&st, &sh, &mut ctx, None);
            assert_eq!(told[..rest.len()], rest[..]);
            let pill = told.last().unwrap();
            assert!(pill.0 == Island::Pill && on_screen(ctx, pill.1) && rest.iter().all(|o| apart(o.1, pill.1)), "{told:?}");
        }
    }
    #[test]
    fn a_full_load_moves_nothing() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.order = vec![Island::Memory, Island::Cpu, Island::Disk, Island::Status, Island::Pill];
        st.cfg.bar.disk = DiskShows::Activity;
        let mut row = |percent: u8| {
            let v = percent as f32 / 100.0;
            st.stats = Stats { cpu: v, mem_used: percent as u64, mem_total: 100, disks: vec![Disk { busy: v, ..Default::default() }], ..Default::default() };
            st.battery = Some(Battery { percent, charging: false, plugged: true, saver: false, minutes: None });
            islands(&st, &sh, &mut ctx, None)
        };
        let before = row(99);
        assert_eq!(before.len(), 5);
        assert_eq!(row(100), before);
    }
    #[test]
    fn menu_follows_an_island_when_a_panel_closes() {
        let sh = shared();
        for order in [[Island::Status, Island::Pill, Island::Apps], [Island::Apps, Island::Pill, Island::Status]] {
            let (mut ctx, mut st) = screen(2560.0, 1440.0);
            st.cfg.bar.order = order.to_vec();
            let open = islands(&st, &sh, &mut ctx, Some((Island::Pill, (640.0, 615.0))));
            let rest = islands(&st, &sh, &mut ctx, None);
            let old = open.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
            let new = rest.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
            assert_ne!(old.x, new.x);
            assert_eq!(follow_island(Edge::Bottom, (old.x + 24.0, 1400.0), old, new), (new.x + 24.0, 1400.0));
            assert_eq!(follow_island(Edge::Bottom, (new.x + 24.0, 1400.0), new, new), (new.x + 24.0, 1400.0));
            let (old, new) = (rect(8.0, 100.0, 40.0, 90.0), rect(8.0, 300.0, 40.0, 90.0));
            assert_eq!(follow_island(Edge::Left, (20.0, 130.0), old, new), (20.0, 330.0), "up and down on an upright bar");
        }
    }
    #[test]
    fn what_finds_no_room_is_told() {
        let sh = shared();
        let (ctx, mut st) = screen(2560.0, 1440.0);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(no_room(&st, &sh, ctx), [], "an empty group of tray icons does not count");
        st.cfg.bar.order = Island::ALL.to_vec();
        let lost = no_room(&st, &sh, screen(800.0, 600.0).0);
        assert!(lost.contains(&Island::Github) && lost.iter().all(|i| !i.fixed() && *i != Island::Tray), "{lost:?}");
    }
    #[test]
    fn the_bar_keeps_its_distance() {
        let sh = shared();
        for distance in [0.0, 8.0, 24.0] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.arrange(smooth_core::config::Layout::Windows);
            st.cfg.bar.distance = distance;
            for edge in Edge::ALL.iter().copied() {
                st.cfg.bar.edge = edge;
                let v = islands(&st, &sh, &mut ctx, None);
                let seat = |r: Rect| edge.seat((ctx.w, ctx.h), r);
                let pill = seat(v.iter().find(|i| i.0 == Island::Pill).unwrap().1);
                let last = edge.turn((ctx.w, ctx.h)).0 - seat(v[v.len() - 1].1).end();
                assert_eq!((pill.off, seat(v[0].1).at, last), (distance, distance, distance), "{edge:?}");
                assert_eq!(strip(&st) - pill.far(), 4.0, "the windows end just above it");
            }
        }
    }
}
