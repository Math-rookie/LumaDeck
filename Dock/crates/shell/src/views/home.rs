//! The local dashboard and the calendar it shares with the clock.
use super::bar;
use crate::state::*;
use crate::ui::*;
use smooth_core::color::Color;
use smooth_core::date::{minutes, part, Part};
use smooth_core::i18n::{capital, tr, weekday_short};
use smooth_core::{rect, Rect};

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const GAP: f32 = 10.0;
const HEADER: f32 = 50.0;
const VITALS: f32 = 124.0;
const QUOTA: f32 = 56.0;
const TIMER: f32 = 52.0;
const EVENT: f32 = 40.0;
const EVENTS: usize = 4;

fn weeks(st: &State) -> usize {
    if !st.month {
        return 1;
    }
    let (first, len) = st.month_of(st.day);
    let start = first.week_start(st.first_day());
    ((first.days() - start.days() + len) as usize).div_ceil(7)
}

struct Parts {
    header: bool,
    vitals: bool,
    quota: bool,
    timer: bool,
    // Zero rows means the standalone calendar is available from the header.
    events: usize,
    weeks: usize,
}

impl Parts {
    fn height(&self) -> f32 {
        let mut y = PAD * 2.0 - GAP;
        if self.header {
            y += HEADER + GAP;
        }
        if self.vitals {
            y += VITALS + GAP;
        }
        if self.quota {
            y += QUOTA + GAP;
        }
        if self.timer {
            y += TIMER + GAP;
        }
        if self.events > 0 {
            y += 34.0 + 22.0 + self.weeks as f32 * 40.0 + 8.0 + self.events as f32 * EVENT + 8.0 + 40.0 + GAP;
        }
        y
    }
}

/// Short screens keep the clock and timer controls. When the month is explicitly
/// expanded, give the calendar priority until the user folds it back to a week.
fn parts(st: &State, ctx: Ctx) -> Parts {
    let room = crate::layout::room(st, ctx).min(ctx.h - 24.0);
    let quota = st.cfg.general.show_quota && !(st.local_quota.codex_off && st.local_quota.antigravity_off);
    let mut p = Parts { header: true, vitals: true, quota, timer: st.cfg.home.timer || st.timer.is_some(), events: usize::from(st.cfg.home.calendar), weeks: weeks(st) };
    if p.events > 0 && !st.month && p.height() > room {
        p.events = 0;
    }
    if p.height() > room {
        p.vitals = false;
    }
    if p.height() > room {
        p.quota = false;
    }
    if p.height() > room {
        p.timer = false;
    }
    if p.height() > room && p.events > 0 {
        p.header = false;
    }
    if p.events > 0 {
        let more = ((room - p.height()) / EVENT).max(0.0) as usize;
        p.events = st.agenda(st.day).len().clamp(1, EVENTS).min(1 + more);
    }
    p
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    (W, parts(st, ctx).height().min(ctx.h - 24.0))
}

fn header(ui: &mut Ui, mut r: Rect) {
    let (st, c) = (ui.st, ui.c);
    for (glyph, name, action) in [
        (g::CLOSE, "收起", Act::Close),
        (g::SETTINGS, bar::preview_settings(), Act::Open(What::Settings(Page::General))),
        (g::CALENDAR, "打开日历", Act::Open(What::Calendar)),
        (g::APPS, "应用启动台", Act::Open(What::Start)),
    ] {
        ui.icon_button(r.cut_right(36.0).center(32.0, 32.0), glyph, name, action);
    }
    let logo = r.cut_left(38.0).center(36.0, 36.0);
    ui.wash(logo, 12.0, bar::luma_colors(&c)[0], 0.04);
    bar::luma_mark(ui, logo);
    r.cut_left(10.0);
    let mut top = r.cut_top(27.0);
    ui.text("LumaDeck", top.cut_left(102.0), 19.0, 600, c.text);
    ui.text(&st.clock(minutes(st.now)), top, 16.0, 600, c.dim);
    ui.text(&capital(&st.long_date(st.today())), r, 12.5, 400, c.dim);
}

fn bar_line(ui: &Ui, rail: Rect, portion: f32, col: Color) {
    ui.p.fill(rail, rail.h / 2.0, col.alpha(0.18));
    let w = rail.w * portion.clamp(0.0, 1.0);
    if w > 0.0 {
        ui.p.fill(rect(rail.x, rail.y, w, rail.h), w.min(rail.h) / 2.0, col);
    }
}

/// The sparkline uses only CPU samples from the shared system monitor.
fn vitals(ui: &Ui, mut r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let [mint, violet, sky] = bar::luma_colors(&c);
    let stats = &st.stats;
    let cards = r.cut_top(86.0).columns(2, GAP);
    let memory = bar::part(stats.mem_used, stats.mem_total);
    for (index, (title, color, value)) in [("CPU", mint, Some(stats.cpu)), ("内存", violet, (stats.mem_total > 0).then_some(memory))].into_iter().enumerate() {
        let card = cards[index];
        ui.card(card);
        if c.edge.is_none() {
            ui.p.fill_gradient(card, 16.0, &[(0.0, color.alpha(0.12)), (1.0, color.alpha(0.01))], true);
        }
        let mut a = card.inset(13.0, 10.0);
        let ring = a.cut_left(46.0);
        ui.p.ring(ring.cx(), ring.cy(), 20.0, 4.0, value.unwrap_or_default().clamp(0.0, 1.0), color, color.alpha(0.18));
        ui.p.icon(if index == 0 { g::CPU } else { g::MEMORY }, ring, 16.0, color);
        a.cut_left(12.0);
        let mut headline = a.cut_top(32.0);
        ui.text(title, headline.cut_left(38.0), 13.0, 600, c.dim);
        let number = value.map(bar::percent).unwrap_or_else(|| "—".to_owned());
        ui.right(&number, headline, 23.0, 600, c.text);
        a.cut_top(5.0);
        if index == 0 {
            let recent: Vec<_> = st.cpu.iter().skip(st.cpu.len().saturating_sub(32)).copied().collect();
            if recent.len() >= 2 {
                ui.p.chart(a.inset(1.0, 2.0), &recent, 1.8, mint, true);
            } else {
                bar_line(ui, a.center(a.w, 4.0), stats.cpu, mint);
            }
        } else if value.is_some() {
            let used = format!("{} / {}", bytes(stats.mem_used), bytes(stats.mem_total));
            ui.text(&used, a.cut_top(18.0), 11.5, 400, c.dim);
            bar_line(ui, a.cut_bottom(4.0), memory, violet);
        } else {
            ui.text("读取中", a, 12.0, 400, c.dim);
        }
    }
    r.cut_top(3.0);
    let slots = r.columns(if st.battery.is_some() { 3 } else { 2 }, 6.0);
    for (slot, label, rate, color) in [(slots[0], "↓", stats.down, sky), (slots[1], "↑", stats.up, mint)] {
        let mut slot = slot.inset(6.0, 0.0);
        ui.text(label, slot.cut_left(20.0), 17.0, 600, color);
        ui.text(&bar::speed(&st.cfg.bar, rate), slot, 13.0, 600, c.text);
    }
    if let Some(b) = &st.battery {
        let mut cell = slots[2];
        let suffix = if b.charging {
            "充电中"
        } else if b.plugged {
            "已接电"
        } else if b.saver {
            "节电"
        } else {
            "电量"
        };
        let v = format!("{suffix}  {}%", b.percent);
        let width = ui.p.measure(&v, 12.5, 600) + 4.0;
        ui.right(&v, cell.cut_right(width), 12.5, 600, c.text);
        ui.p.icon(bar::battery_glyph(b), cell.cut_right(25.0), 16.0, bar::battery_color(b, &c, mint));
    }
}

fn quota(ui: &Ui, r: Rect) {
    let c = ui.c;
    let [mint, _, sky] = bar::luma_colors(&c);
    ui.card(r);
    let quotas = ui.st.local_quota;
    let area = r.inset(14.0, 8.0);
    let slots = area.columns(2, 20.0);
    let draw = |mut slot: Rect, name: &str, left: Option<u8>, color: Color, detail: String| {
        let headline = slot.cut_top(21.0);
        ui.text(name, headline, 13.5, 600, color);
        ui.right(&left.map_or_else(|| "—".to_owned(), |v| format!("{v}%")), headline, 14.0, 600, c.text);
        ui.text(&detail, slot, 11.0, 400, c.dim);
    };
    if !quotas.codex_off {
        let detail = quotas.codex.map_or_else(|| "暂无本地数据".into(), |(_, week)| format!("5 小时剩余 · 7 天剩余 {week}%"));
        draw(if quotas.antigravity_off { area } else { slots[0] }, "Codex", quotas.codex.map(|v| v.0), mint, detail);
    }
    if !quotas.antigravity_off {
        let detail = quotas.antigravity.map_or_else(|| "暂无本地数据".into(), |q| format!("上次剩余 {}", q.label()));
        draw(if quotas.codex_off { area } else { slots[1] }, "Antigravity", quotas.antigravity.map(|q| q.remaining), sky, detail);
    }
}

pub fn draw(ui: &mut Ui) {
    let p = parts(ui.st, ui.ctx);
    let mut a = ui.p.area().inset(PAD, PAD);
    if p.header {
        header(ui, a.cut_top(HEADER));
        a.cut_top(GAP);
    }
    if p.vitals {
        vitals(ui, a.cut_top(VITALS));
        a.cut_top(GAP);
    }
    if p.quota {
        quota(ui, a.cut_top(QUOTA));
        a.cut_top(GAP);
    }
    if p.timer {
        timer(ui, a.cut_top(TIMER));
        a.cut_top(GAP);
    }
    if p.events > 0 {
        calendar(ui, a, p.events, None);
    }
}

// An old player request may still arrive from a saved command. Keep it local.
pub fn player_size(_: &State) -> (f32, f32) {
    (W, 2.0 * PAD + HEADER + GAP + VITALS)
}

pub fn draw_player(ui: &mut Ui) {
    let mut a = ui.p.area().inset(PAD, PAD);
    header(ui, a.cut_top(HEADER));
    a.cut_top(GAP);
    vitals(ui, a);
}

/// How many weeks the calendar of the clock shows: always as many as the longest month has, so that it stays as it is while
/// one turns its leaves.
const WEEKS: usize = 6;
fn month_events(st: &State, ctx: Ctx) -> (usize, f32) {
    let rest = PAD + 34.0 + 22.0 + WEEKS as f32 * 40.0 + 8.0 + 8.0 + 40.0 + PAD - 4.0;
    let most = ((crate::layout::room(st, ctx) - rest) / EVENT).max(1.0) as usize;
    let n = st.agenda(st.day).len().clamp(1, EVENTS).min(most);
    (n, rest + n as f32 * EVENT)
}
pub fn month_size(st: &State, ctx: Ctx) -> (f32, f32) {
    (384.0, month_events(st, ctx).1)
}
/// The month on its own, for the clock.
pub fn month(ui: &mut Ui) {
    let a = ui.p.area().inset(PAD, PAD);
    calendar(ui, a, month_events(ui.st, ui.ctx).0, Some(WEEKS));
}

pub(super) fn transport_keys(
    ui: &mut Ui,
    keys: Rect,
    playing: bool,
    prev: Option<smooth_platform::media::Cmd>,
    toggle: Option<smooth_platform::media::Cmd>,
    next: Option<smooth_platform::media::Cmd>,
) {
    let c = ui.c;
    let m = keys.center(128.0, 32.0);
    // They point along the song, so they stay in their order.
    let [p, k, n] = [0.0, 48.0, 96.0].map(|x| ui.fixed(rect(m.x + x, m.y, 32.0, 32.0), m));
    if let Some(cmd) = prev {
        ui.icon_button(p, g::PREV, tr("Previous"), Act::Media(cmd));
    }
    if let Some(cmd) = toggle {
        ui.p.circle(k.cx(), k.cy(), 16.0, c.text);
        let ink = match c.edge {
            Some(_) => c.solid,
            None if c.dark => smooth_core::color::rgb(0x111114),
            None => smooth_core::color::Color::WHITE,
        };
        ui.p.icon(if playing { g::PAUSE } else { g::PLAY }, k, 14.0, ink);
        ui.spot(k, if playing { tr("Pause") } else { tr("Play") }, 16.0, Act::Media(cmd));
    }
    if let Some(cmd) = next {
        ui.icon_button(n, g::NEXT, tr("Next"), Act::Media(cmd));
    }
}

fn timer(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    ui.card(r);
    let mut a = r.inset(10.0, 9.0);
    if let Some(t) = &st.timer {
        let (time, full) = t.shown();
        let ring = a.cut_left(34.0);
        ui.p.ring(ring.cx(), ring.cy(), 13.0, 3.2, full, c.accent, c.track);
        a.cut_left(10.0);
        ui.text(&time, a.cut_left(86.0), 20.0, 600, c.text);
        ui.icon_button(a.cut_right(34.0), g::CLOSE, tr("End"), Act::TimerStop);
        a.cut_right(4.0);
        let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
        ui.icon_button(a.cut_right(34.0), gl, l, Act::TimerPause);
        let what = match t {
            t if t.focus => "专注计时",
            t if t.counts_up() => tr("Stopwatch"),
            _ => tr("Timer"),
        };
        ui.text(what, a, 12.5, 400, c.dim);
        return;
    }
    let label = format!("专注 {} 分钟", st.cfg.home.focus_minutes);
    let focus = a.cut_right((ui.p.measure(&label, 13.0, 600) + 40.0).max(118.0));
    ui.button(focus, Some(g::FOCUS), &label, Kind::Primary, Act::Focus);
    a.cut_right(8.0);
    // A time that was typed can be started without Enter too, and has more room.
    if st.drafts.get(&Field::Timer).is_some_and(|t| !t.composing() && smooth_core::quickadd::duration(&t.text).is_some()) {
        ui.icon_button(a.cut_right(34.0), g::PLAY, tr("Set a timer"), Act::Submit(Field::Timer));
    } else {
        for n in st.cfg.home.timers.into_iter().rev() {
            let label = format!("{n} {}", tr("min"));
            let w = (ui.p.measure(&label, 13.0, 600) + 24.0).max(55.0);
            ui.button(a.cut_right(w), None, &label, Kind::Normal, Act::Timer(n * 60)).label = format!("{} {label}", tr("Timer"));
            a.cut_right(6.0);
        }
    }
    ui.spot(a, tr("Set a timer"), 10.0, Act::Field(Field::Timer)).role = Role::Field;
    ui.icon_button(a.cut_left(24.0).center(28.0, 28.0), g::TIMER, tr("Stopwatch"), Act::Stopwatch).tip = Some(tr("Stopwatch").into());
    a.cut_left(4.0);
    ui.edit(a, Field::Timer, "计时 1h 30…", 13.0);
}

pub fn ago(st: &State, utc: i64) -> String {
    let s = (super::bar::utc(st) - utc).max(0);
    match s {
        0..=59 => tr("now").into(),
        60..=3599 => format!("{} {}", s / 60, tr("min")),
        3600..=86399 => format!("{} {}", s / 3600, tr("h")),
        _ => smooth_core::i18n::plural((s / 86400) as u64, "day", "days"),
    }
}

/// Only the calendar can scroll in this view, through its own day list.
pub fn body(_: &mut Ui) {}

/// `fixed`: so many weeks of the whole month, whatever is chosen for the panel of the pill.
fn calendar(ui: &mut Ui, mut a: Rect, events: usize, fixed: Option<usize>) {
    let (st, c) = (ui.st, ui.c);
    let (whole, weeks) = (fixed.is_some() || st.month, fixed.unwrap_or_else(|| weeks(st)));
    let today = st.today();
    ui.out.leaves = Some(rect(a.x, a.y, a.w, 34.0 + 22.0 + weeks as f32 * 40.0));
    let mut head = a.cut_top(34.0);
    let step = |n: i64| Act::Day(st.leaf(n, whole));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Later"), step(1));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Earlier"), step(-1));
    if st.day != today {
        ui.button(head.cut_right(68.0).inset(2.0, 3.0), None, tr("Today"), Kind::Normal, Act::Day(today));
    }
    let title = st.month_year(st.day);
    let w = ui.p.measure(&title, 14.0, 600) + 34.0;
    let mut t = head.cut_left(w);
    if fixed.is_none() {
        ui.spot(t.inset(-4.0, 3.0), tr("Whole month"), 9.0, Act::Month).role = Role::Toggle(st.month);
        ui.p.icon(if st.month { g::UP } else { g::DOWN }, t.cut_right(20.0), 10.0, c.dim);
        head.cut_left(8.0);
    }
    ui.text(&title, t, 14.0, 600, c.text);
    // What the chosen day is called in the second calendar, if that fits.
    if let Some(d) = st.second(st.day).filter(|d| ui.p.measure(&d.full, 12.0, 400) <= head.w) {
        ui.text(&d.full, head, 12.0, 400, c.faint);
    }

    let (from, len) = st.month_of(st.day);
    let first = if whole { from } else { st.day }.week_start(st.first_day());
    let names = a.cut_top(22.0).columns(7, 4.0);
    for (i, r) in names.into_iter().enumerate() {
        ui.center(weekday_short(first.add(i as i64).weekday()).trim_end_matches('.'), r, 11.5, 400, c.faint);
    }
    for week in 0..weeks {
        for (i, r) in a.cut_top(40.0).inset(0.0, 1.0).columns(7, 4.0).into_iter().enumerate() {
            let d = first.add((week * 7 + i) as i64);
            let on = d == st.day;
            let q = r.center(36.0, 36.0);
            if on {
                ui.p.fill(q, 12.0, c.accent);
            } else if d == today {
                ui.p.stroke(q, 12.0, 1.5, c.accent);
            }
            let col = if on {
                c.on_accent
            } else if whole && !(0..len).contains(&(d.days() - from.days())) {
                c.faint
            } else {
                c.text
            };
            let mut number = rect(q.x, q.y - 1.0, q.w, q.h - 4.0);
            let mut dots = q.bottom() - 6.5;
            let mut detail = String::new();
            // The day of the second calendar goes between the two, so that the month needs no more room.
            if let Some(o) = st.second(d) {
                number.y -= 4.5;
                dots += 2.5;
                let color = if on || col == c.faint {
                    col
                } else if o.marked(st.cfg.general.second_calendar) {
                    c.accent
                } else {
                    c.dim
                };
                // The first of a month says which one it is.
                let short = if o.first() && ui.p.measure(&o.title, 9.0, 400) <= r.w { &o.title } else { &o.number };
                ui.center(short, rect(r.x, q.y + 18.0, r.w, 12.0), 9.0, 400, color);
                detail = o.full.clone();
            }
            ui.center(&st.day_number(d), number, 13.5, 600, col);
            let n = st.count(d, 3);
            for k in 0..n {
                ui.p.circle(q.cx() + (k as f32 - (n as f32 - 1.0) / 2.0) * 5.0, dots, 1.7, if on { c.on_accent } else { c.accent });
            }
            let spot = ui.spot(q, &st.long_date(d), 12.0, Act::Day(d));
            spot.role = Role::Radio(on);
            spot.detail = detail;
        }
    }
    a.cut_top(8.0);
    let list = a.cut_top(events as f32 * EVENT);
    match st.agenda(st.day).len() {
        0 => ui.text(tr("Nothing planned"), list.inset(4.0, 0.0), 13.0, 400, c.dim),
        n => ui.out.day = Some((list, n as f32 * EVENT)),
    }
    a.cut_top(8.0);
    let hint = if st.day == today { tr("Add to today: lunch 13:00") } else { tr("Add to this day: lunch 13:00") };
    ui.field(a.cut_top(40.0), Field::Agenda, hint, Some(g::ADD), 13.0);
}

/// Where a row of the list of the day is.
pub fn day_row(w: f32, i: usize) -> Rect {
    rect(0.0, i as f32 * EVENT, w, EVENT)
}
/// The list of the day, which scrolls when it is long.
pub fn day(ui: &mut Ui) {
    let (st, c, w) = (ui.st, ui.c, ui.p.area().w);
    let list = st.agenda(st.day);
    let times: Vec<(bool, String)> = list
        .iter()
        .map(|(start, end, _, _, own, _)| match part(*start, *end, st.day) {
            Part::Whole => (true, tr("All day").into()),
            // One of your own without a time is kept at midnight.
            Part::From(0) if own.is_some() => (true, tr("All day").into()),
            Part::From(m) => (false, st.clock(m)),
            Part::Until(m) => (false, format!("– {}", st.clock(m))),
        })
        .collect();
    // The titles stay in line, also behind a long time.
    let wide = times.iter().map(|t| ui.p.measure(&t.1, 12.5, 600) + 8.0).fold(62.0, f32::max);
    for (i, ((_, end, title, place, own, link), (all_day, when))) in list.iter().zip(&times).enumerate() {
        let mut r = day_row(w, i).inset(0.0, 2.0);
        ui.plate(r, 11.0, c.card);
        let past = st.day < st.today() || !all_day && *end < st.now;
        ui.p.fill(rect(r.x + 7.0, r.y + 8.0, 3.0, r.h - 16.0), 1.5, if past { c.faint } else { c.accent });
        r.cut_left(18.0);
        ui.text(when, r.cut_left(wide), 12.5, 600, c.dim);
        if let Some(k) = own {
            ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::EventDelete(*k));
        }
        if let Some(link) = link.as_ref().filter(|_| !past) {
            let w = ui.p.measure(tr("Join"), 12.5, 600) + 22.0;
            ui.button(r.cut_right(w + 5.0).center(w, 26.0), None, tr("Join"), Kind::Normal, Act::Join(link.clone())).detail = title.clone();
            r.cut_right(6.0);
        }
        let w = ui.p.measure(title, 13.0, 400).min(r.w);
        ui.text(title, r, 13.0, 400, if past { c.dim } else { c.text });
        if !place.is_empty() && r.w - w > 60.0 {
            ui.text(place, rect(r.x + w + 10.0, r.y, r.w - w - 18.0, r.h), 12.0, 400, c.faint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::config::Edge;
    #[test]
    fn luma_home_exposes_local_actions_without_notification_or_media_tabs() {
        let (ctx, mut st) = (screen(1080.0), state());
        st.cfg.for_preview();
        let easel = Easel::new();
        let size_without_quota = size(&st, ctx);
        st.cfg.general.show_quota = true;
        let dim = size(&st, ctx);
        assert_eq!(dim.1 - size_without_quota.1, QUOTA + GAP);
        for value in [None, Some((100, 0))] {
            st.local_quota.codex = value;
            st.local_quota.antigravity = value.map(|_| crate::local_quota::SavedQuota { remaining: 100, window: "5 小时", gemini: true });
            let out = easel.draw(&st, ctx, dim, draw);
            assert!(out.body.is_none());
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Start))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Settings(Page::General)))));
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Calendar))));
            assert!(out.spots.iter().all(|s| !matches!(s.act, Act::Tab(_) | Act::Media(_) | Act::NotesClear)));
            assert!(out.spots.iter().all(|s| s.r.x >= 0.0 && s.r.right() <= dim.0 && s.r.bottom() <= dim.1));
        }
    }
    #[test]
    fn a_typed_time_has_one_button_to_start_it() {
        let easel = Easel::new();
        let (ctx, mut st) = (screen(1080.0), state());
        st.drafts.insert(Field::Timer, smooth_core::edit::TextBox::new("1h 30"));
        let out = easel.draw(&st, ctx, size(&st, ctx), draw);
        let buttons: Vec<_> = out.spots.iter().filter(|s| s.label == tr("Set a timer") && s.role != Role::Field).map(|s| &s.act).collect();
        assert!(matches!(buttons[..], [Act::Submit(Field::Timer)]), "{} buttons", buttons.len());
    }
    #[test]
    fn luma_running_timer_remains_controllable_when_the_shortcuts_are_hidden() {
        let (ctx, mut st) = (screen(720.0), state());
        st.cfg.home.timer = false;
        st.cfg.home.calendar = false;
        let before = size(&st, ctx);
        st.timer = Some(Timer::new(300, false));
        let dim = size(&st, ctx);
        assert_eq!(dim.1 - before.1, TIMER + GAP);
        let out = Easel::new().draw(&st, ctx, dim, draw);
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::TimerPause)));
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::TimerStop)));
    }
    #[test]
    fn every_event_of_a_full_day_can_be_reached() {
        let easel = Easel::new();
        let mut st = state();
        st.own = (8..15).map(|h| smooth_core::store::OwnEvent { title: "Lunch".into(), start: st.day.at(h * 60) }).collect();
        let ctx = screen(1080.0);
        let (list, total) = easel.draw(&st, ctx, size(&st, ctx), draw).day.unwrap();
        assert_eq!((list.h, total), (4.0 * EVENT, 7.0 * EVENT));
        let rows = easel.draw(&st, ctx, (list.w, total), day).spots;
        assert_eq!(rows.iter().filter(|s| matches!(s.act, Act::EventDelete(_))).count(), 7);
    }
    #[test]
    fn the_month_of_the_clock_keeps_its_height() {
        let easel = Easel::new();
        let mut st = state();
        for h in [1080.0, 617.0, 540.0] {
            let ctx = screen(h);
            // Four, five and six weeks.
            let tall: Vec<f32> = [(2027, 2), (2026, 9), (2026, 8)]
                .map(|(y, m)| {
                    st.day = smooth_core::date::Date::new(y, m, 1);
                    month_size(&st, ctx).1
                })
                .into();
            assert!(tall.iter().all(|t| *t == tall[0] && *t <= crate::layout::room(&st, ctx)), "{tall:?} on {h}");
            let out = easel.draw(&st, ctx, month_size(&st, ctx), month);
            assert_eq!(out.spots.iter().filter(|s| matches!(s.role, Role::Radio(_))).count(), 42);
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Field(Field::Agenda)) && s.r.bottom() <= tall[0]));
        }
    }
    #[test]
    fn luma_a_new_event_can_be_typed_on_a_low_screen() {
        let easel = Easel::new();
        let mut st = state();
        // Six weeks, and more on that day than is ever shown.
        st.day = smooth_core::date::Date::new(2026, 8, 14);
        st.own = (8..14).map(|h| smooth_core::store::OwnEvent { title: "Lunch".into(), start: st.day.at(h * 60) }).collect();
        st.cfg.general.show_quota = true;
        // 1080 lines at 100, 125, 150, 175 and 200 %, and a small laptop.
        for h in [1080.0, 864.0, 768.0, 720.0, 617.0, 540.0] {
            for (month, floating, edge) in [false, true].into_iter().flat_map(|m| [(m, false, Edge::Bottom), (m, true, Edge::Bottom), (m, false, Edge::Left)]) {
                (st.month, st.cfg.bar.floating_panels, st.cfg.bar.edge) = (month, floating, edge);
                let ctx = screen(h);
                if !month && h < 730.0 {
                    continue;
                }
                let (w, tall) = size(&st, ctx);
                let field = easel.draw(&st, ctx, (w, tall), draw).spots.into_iter().find(|s| matches!(s.act, Act::Field(Field::Agenda))).unwrap().r;
                let room = crate::layout::room(&st, ctx);
                // Beside a floating bar the lowest screen cuts a little of its edge.
                assert!(field.h >= 36.0 && field.bottom() <= tall && field.bottom() - 8.0 <= room, "{field:?} in {tall} of {room} on {h}, month: {month}");
            }
        }
    }
}
