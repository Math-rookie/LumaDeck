//! Authentic pure-Rust recreation of the original LumaIsland matte-black expanded panel.
//! 4 tabs: AI 额度 (Usage) | 用量统计 (Stats, with inline 价格表 toggle) | 性能监控 (Monitor) | 进程监控 (Processes).
//! Intentionally NO Calendar tab (the bottom-right Dock clock already opens the calendar).
use super::bar::{curve, part, percent, speed};
use crate::state::*;
use crate::ui::*;
use smooth_core::ai_history::{self, DateFilter, ProviderUsage};
use smooth_core::color::{rgb, Color};
use smooth_core::date::{minutes, Date};
use smooth_core::{rect, Rect};
use smooth_platform::proc_net::ProcNetState;

pub const W: f32 = 540.0;
const PAD_X: f32 = 14.0;
const TOOLBAR_H: f32 = 36.0;

#[derive(Clone, Copy)]
struct Look {
    dark: bool,
    surface: Color,
    text: Color,
    secondary: Color,
    tertiary: Color,
    hairline: Color,
    row_divider: Color,
    track: Color,
    switch_fill: Color,
    fill: Color,
    fill_selected: Color,
    rim: Color,
    codex: Color,
    ag: Color,
    accent: Color,
}

impl Look {
    fn of(dark: bool) -> Self {
        if dark {
            // Exact tokens from original BrimDeck Island `dark.json`.
            Self {
                dark: true,
                surface: rgb(0x000000),
                text: rgb(0xF5F5F7),
                secondary: rgb(0xEBEBF5).alpha(0.64),
                tertiary: rgb(0xEBEBF5).alpha(0.55),
                hairline: Color::WHITE.alpha(0.09),
                row_divider: Color::WHITE.alpha(0.06),
                track: Color::WHITE.alpha(0.20),
                switch_fill: Color::WHITE.alpha(0.06),
                fill: Color::WHITE.alpha(0.07),
                fill_selected: Color::WHITE.alpha(0.15),
                rim: Color::WHITE.alpha(0.12),
                codex: rgb(0x98DBB0),
                ag: rgb(0x9CB9FF),
                accent: rgb(0x0A84FF),
            }
        } else {
            Self {
                dark: false,
                surface: rgb(0xF7F8FC),
                text: rgb(0x161922),
                secondary: rgb(0x3D4657).alpha(0.78),
                tertiary: rgb(0x525D70).alpha(0.72),
                hairline: rgb(0x101828).alpha(0.10),
                row_divider: rgb(0x101828).alpha(0.07),
                track: rgb(0x101828).alpha(0.12),
                switch_fill: rgb(0x101828).alpha(0.06),
                fill: rgb(0x101828).alpha(0.05),
                fill_selected: rgb(0xFFFFFF),
                rim: rgb(0x101828).alpha(0.14),
                codex: rgb(0x1F8A4C),
                ag: rgb(0x2D5FD6),
                accent: rgb(0x0078D4),
            }
        }
    }
}

pub fn radius(st: &State) -> f32 {
    20.0 * st.cfg.look.corners / 100.0
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let tab = active_tab(st);
    let h: f32 = match tab {
        IslandTab::Usage | IslandTab::Monitor => 228.0,
        IslandTab::Stats if st.pricing_view && st.pricing_adding => 376.0,
        IslandTab::Stats if !st.pricing_view && st.usage_calendar_open => 376.0,
        IslandTab::Stats | IslandTab::Processes => 272.0,
    };
    (W.min(ctx.w - 24.0), h.min(ctx.h - 80.0))
}

fn available_tabs(st: &State) -> Vec<(IslandTab, &'static str)> {
    let g = &st.cfg.general;
    let mut tabs = Vec::with_capacity(4);
    if g.island_usage_tab {
        tabs.push((IslandTab::Usage, "AI 额度"));
        tabs.push((IslandTab::Stats, "用量统计"));
    }
    if g.island_monitor_tab {
        tabs.push((IslandTab::Monitor, "性能监控"));
        tabs.push((IslandTab::Processes, "进程监控"));
    }
    if tabs.is_empty() {
        tabs.push((IslandTab::Usage, "AI 额度"));
    }
    tabs
}

fn active_tab(st: &State) -> IslandTab {
    let tabs = available_tabs(st);
    if tabs.iter().any(|t| t.0 == st.island_tab) {
        st.island_tab
    } else {
        tabs[0].0
    }
}

fn paint_shell(ui: &Ui, lk: Look) {
    let full = ui.p.area();
    let r = radius(ui.st);
    // Replace the hazy Dock-glass look with the original crisp obsidian surface & delicate specular rim.
    ui.p.fill(full, r, lk.surface);
    ui.p.stroke(full.inset(0.5, 0.5), (r - 0.5).max(0.0), 1.0, lk.rim);
}

fn draw_pills(ui: &mut Ui, r: Rect, lk: Look, items: &[(String, bool, Act)]) {
    ui.p.fill(r, 8.0, lk.switch_fill);
    let inner = r.inset(2.0, 2.0);
    let n = items.len().max(1) as f32;
    let gap = 2.0;
    let cell_w = (inner.w - gap * (n - 1.0)) / n;
    let mut x = inner.x;
    for (label, on, act) in items {
        let cell = rect(x, inner.y, cell_w, inner.h);
        if *on {
            ui.p.fill(cell, 6.0, lk.fill_selected);
        }
        let col = if *on { lk.text } else { lk.secondary };
        ui.center(label, cell.inset(3.0, 0.0), 11.5, if *on { 600 } else { 500 }, col);
        let s = ui.spot(cell, label, 6.0, act.clone());
        s.role = Role::Radio(*on);
        x += cell_w + gap;
    }
}

pub fn draw(ui: &mut Ui) {
    let lk = Look::of(ui.c.dark);
    paint_shell(ui, lk);

    let full = ui.p.area();
    let mut a = rect(full.x + PAD_X, full.y + 6.0, full.w - PAD_X * 2.0, full.h - 14.0);
    let mut bar = a.cut_top(TOOLBAR_H);

    // Right actions: Refresh + Settings gear (authentic slim outline icons)
    let gear_r = bar.cut_right(26.0).center(24.0, 24.0);
    ui.p.icon(g::SETTINGS, gear_r, 14.0, lk.secondary);
    ui.spot(gear_r, "设置", 6.0, Act::Open(What::Settings(Page::Islands))).tip = Some("灵动岛设置".into());
    bar.cut_right(4.0);
    let ref_r = bar.cut_right(26.0).center(24.0, 24.0);
    ui.p.icon(g::REFRESH, ref_r, 13.5, lk.secondary);
    ui.spot(ref_r, "刷新", 6.0, Act::PricingRefresh).tip = Some("刷新数据与价格".into());

    // Left: slim segmented tab bar
    let tab = active_tab(ui.st);
    let tabs = available_tabs(ui.st);
    let sw_w = (tabs.len() as f32 * 64.0).min(bar.w - 8.0);
    let sw_r = rect(bar.x, bar.cy() - 13.0, sw_w, 26.0);
    let items: Vec<(String, bool, Act)> = tabs.into_iter().map(|(t, label)| (label.to_string(), t == tab, Act::IslandTab(t))).collect();
    draw_pills(ui, sw_r, lk, &items);

    // Center quiet clock if clear of left switcher & right buttons
    let clock_r = rect(full.cx() - 28.0, bar.y, 56.0, bar.h);
    if clock_r.x > sw_r.right() + 8.0 && clock_r.right() < ref_r.x - 8.0 {
        ui.center(&ui.st.clock(minutes(ui.st.now)), clock_r, 12.0, 500, lk.tertiary);
    }

    a.cut_top(4.0);
    let body_h = measure_body(ui, tab, a.h);
    ui.out.body = Some((a, body_h));
}

fn measure_body(ui: &Ui, tab: IslandTab, view_h: f32) -> f32 {
    let st = ui.st;
    match tab {
        // Fit cleanly with zero scrollbar.
        IslandTab::Usage | IslandTab::Monitor => view_h,
        IslandTab::Stats => {
            if st.pricing_view {
                let matches = st.pricing.search(st.draft(Field::PricingSearch)).len().min(120);
                let editor = if st.pricing_adding { 114.0 } else { 0.0 };
                let status = if st.pricing_status.is_empty() { 0.0 } else { 20.0 };
                (30.0 + 34.0 + status + editor + 20.0 + matches.max(1) as f32 * 28.0 + 10.0).max(view_h)
            } else {
                let today = crate::ai_usage::today_date();
                let summary = ai_history::summarize(&st.ai_providers, st.usage_filter, today, &st.pricing);
                let cal_h = if st.usage_calendar_open { 176.0 } else { 0.0 };
                (30.0 + cal_h + 38.0 + 18.0 + summary.models.len().max(1) as f32 * 26.0 + 10.0).max(view_h)
            }
        }
        IslandTab::Processes => {
            let rows = if st.monitor_sort == MonitorSort::Network { st.proc_net.len().max(1) } else { st.top.len().max(1) };
            (30.0 + 20.0 + rows as f32 * 26.0 + 10.0).max(view_h)
        }
    }
}

pub fn body(ui: &mut Ui) {
    let lk = Look::of(ui.c.dark);
    let a = ui.p.area();
    match active_tab(ui.st) {
        IslandTab::Usage => draw_usage(ui, a, lk),
        IslandTab::Stats => draw_stats(ui, a, lk),
        IslandTab::Monitor => draw_monitor(ui, a, lk),
        IslandTab::Processes => draw_processes(ui, a, lk),
    }
}

fn provider_summary(st: &State, needle: &str, filter: DateFilter) -> (u64, f64, bool) {
    let today = crate::ai_usage::today_date();
    let matched: Vec<ProviderUsage> = st.ai_providers.iter().filter(|p| p.id.to_ascii_lowercase().contains(needle)).cloned().collect();
    if matched.is_empty() {
        return (0, 0.0, false);
    }
    let s = ai_history::summarize(&matched, filter, today, &st.pricing);
    (s.total_tokens, s.total_cost_usd, s.priced_models > 0 || s.total_tokens == 0)
}

fn draw_usage(ui: &mut Ui, a: Rect, lk: Look) {
    let st = ui.st;
    let half = (a.w - 25.0) * 0.5;
    let left = rect(a.x, a.y + 4.0, half, a.h - 8.0);
    let right = rect(a.x + half + 25.0, a.y + 4.0, half, a.h - 8.0);

    // Crisp vertical hairline divider between the two providers (no heavy boxes)
    ui.p.fill(rect(a.x + half + 12.0, a.y + 8.0, 1.0, a.h - 16.0), 0.0, lk.hairline);

    // Column 1: Codex
    let codex_rows: Vec<(String, f32)> = match st.local_quota.codex {
        Some((h5, d7)) => vec![("5 小时".into(), h5 as f32 / 100.0), ("7 天".into(), d7 as f32 / 100.0)],
        None => vec![],
    };
    draw_quota_column(ui, left, lk, "Codex", lk.codex, &codex_rows, provider_summary(st, "codex", DateFilter::Today), provider_summary(st, "codex", DateFilter::Last7Days));

    // Column 2: Antigravity
    let ag_rows: Vec<(String, f32)> = match st.local_quota.antigravity {
        Some(q) => vec![(q.label(), q.remaining as f32 / 100.0)],
        None => vec![],
    };
    draw_quota_column(ui, right, lk, "Antigravity", lk.ag, &ag_rows, provider_summary(st, "antigravity", DateFilter::Today), provider_summary(st, "antigravity", DateFilter::Last7Days));
}

#[allow(clippy::too_many_arguments)]
fn draw_quota_column(ui: &mut Ui, mut r: Rect, lk: Look, name: &str, col: Color, quotas: &[(String, f32)], today: (u64, f64, bool), week: (u64, f64, bool)) {
    let mut head = r.cut_top(24.0);
    ui.p.circle(head.x + 4.0, head.cy(), 3.5, col);
    head.cut_left(13.0);
    ui.text(name, head, 15.0, 600, lk.text);
    r.cut_top(6.0);

    let foot_h = 44.0;
    let body_h = (r.h - foot_h).max(40.0);
    let mut body = r.cut_top(body_h);

    if quotas.is_empty() {
        ui.text("暂无本地额度数据", body.cut_top(26.0), 12.0, 400, lk.tertiary);
    } else {
        let slot_h = if quotas.len() >= 2 { 46.0 } else { 54.0 };
        for (label, frac) in quotas.iter().take(2) {
            let mut slot = body.cut_top(slot_h);
            let mut top = slot.cut_top(26.0);
            ui.text(&percent(*frac), top.cut_left(76.0), 21.0, 700, lk.text);
            ui.right(&format!("{label}剩余"), top.offset(0.0, 3.0), 11.5, 400, lk.tertiary);
            slot.cut_top(3.0);
            let track = slot.cut_top(4.5);
            ui.p.fill(track, 2.25, lk.track);
            ui.p.fill(rect(track.x, track.y, (track.w * frac.clamp(0.0, 1.0)).max(0.0), track.h), 2.25, col);
            body.cut_top(6.0);
        }
    }

    // Crisp horizontal hairline + compact 2-line footer (今日 / 七日)
    ui.p.fill(rect(r.x, r.y, r.w, 1.0), 0.0, lk.hairline);
    r.cut_top(6.0);
    for (cap, (tok, usd, priced)) in [("今日", today), ("七日", week)] {
        let mut line = r.cut_top(18.0);
        ui.text(cap, line.cut_left(38.0), 11.5, 500, lk.tertiary);
        let usd_s = if tok == 0 { "—".into() } else if priced { format!("${usd:.3}") } else { "未定价".into() };
        ui.right(&usd_s, line.cut_right(62.0), 11.5, 500, lk.secondary);
        ui.text(&format!("{} tok", ai_history::format_tokens(tok)), line, 11.5, 500, lk.secondary);
    }
}

fn draw_stats(ui: &mut Ui, mut a: Rect, lk: Look) {
    let st = ui.st;
    let today = crate::ai_usage::today_date();

    // Compact toolbar row: date filters on left (or search hint in pricing view) + 价格表 toggle pill on right
    let mut top = a.cut_top(26.0);
    let price_btn_w = 68.0;
    let price_r = top.cut_right(price_btn_w);
    ui.p.fill(price_r, 6.0, if st.pricing_view { lk.fill_selected } else { lk.switch_fill });
    ui.center(if st.pricing_view { "返回统计" } else { "价格表" }, price_r, 11.5, 600, if st.pricing_view { lk.text } else { lk.secondary });
    ui.spot(price_r, if st.pricing_view { "返回统计" } else { "价格表" }, 6.0, Act::PricingToggleView(!st.pricing_view));
    top.cut_right(6.0);

    if st.pricing_view {
        ui.text("模型价格目录（支持搜索、在线刷新与自定义）", top, 12.0, 500, lk.secondary);
        a.cut_top(6.0);
        draw_pricing(ui, a, lk);
        return;
    }

    let next_btn = top.cut_right(22.0);
    let prev_btn = top.cut_right(22.0);
    top.cut_right(4.0);
    let base_day = match st.usage_filter {
        DateFilter::SingleDay(d) => d,
        _ => today,
    };
    ui.p.icon(g::RIGHT, next_btn, 10.0, lk.secondary);
    ui.spot(next_btn, "后一天", 5.0, Act::UsageFilter(DateFilter::SingleDay(base_day.add(1))));
    ui.p.icon(g::LEFT, prev_btn, 10.0, lk.secondary);
    ui.spot(prev_btn, "前一天", 5.0, Act::UsageFilter(DateFilter::SingleDay(base_day.add(-1))));

    let cal_label = if matches!(st.usage_filter, DateFilter::SingleDay(_)) { st.usage_filter.label() } else { "选日期".into() };
    let filters = vec![
        ("今日".to_string(), st.usage_filter == DateFilter::Today, Act::UsageFilter(DateFilter::Today)),
        ("近 7 天".to_string(), st.usage_filter == DateFilter::Last7Days, Act::UsageFilter(DateFilter::Last7Days)),
        ("近 30 天".to_string(), st.usage_filter == DateFilter::Last30Days, Act::UsageFilter(DateFilter::Last30Days)),
        ("全部".to_string(), st.usage_filter == DateFilter::All, Act::UsageFilter(DateFilter::All)),
        (cal_label, st.usage_calendar_open || matches!(st.usage_filter, DateFilter::SingleDay(_)), Act::UsageToggleCalendar),
    ];
    draw_pills(ui, top, lk, &filters);

    let summary = ai_history::summarize(&st.ai_providers, st.usage_filter, today, &st.pricing);
    if st.usage_calendar_open {
        a.cut_top(6.0);
        draw_usage_calendar(ui, a.cut_top(168.0), lk, &summary.active_days, today);
    }

    a.cut_top(6.0);
    let tot = a.cut_top(30.0);
    ui.p.fill(tot, 8.0, lk.fill);
    let mut ti = tot.inset(12.0, 0.0);
    let cost_s = if summary.priced_models == 0 && summary.unpriced_models > 0 { "待补价格".into() } else { format!("${:.4}", summary.total_cost_usd) };
    ui.right(&format!("估算 {cost_s}"), ti.cut_right(120.0), 13.0, 600, lk.codex);
    ui.text(&format!("{} · {} tokens", st.usage_filter.label(), ai_history::format_tokens(summary.total_tokens)), ti, 12.5, 600, lk.text);

    a.cut_top(6.0);
    let hdr = a.cut_top(18.0).inset(4.0, 0.0);
    ui.text("模型", hdr, 11.0, 500, lk.tertiary);
    ui.right("Tokens / 费用", hdr, 11.0, 500, lk.tertiary);
    ui.p.fill(rect(a.x, a.y, a.w, 1.0), 0.0, lk.hairline);

    if summary.models.is_empty() {
        ui.center("所选日期暂无 AI 使用记录", a.cut_top(36.0), 12.0, 400, lk.tertiary);
        return;
    }
    for m in &summary.models {
        let row = a.cut_top(26.0);
        let mut inner = row.inset(4.0, 0.0);
        let cost_m = m.cost_usd.map_or("未定价".into(), |v| format!("${v:.4}"));
        ui.right(&format!("{} · {cost_m}", ai_history::format_tokens(m.total_tokens)), inner.cut_right(140.0), 11.5, 500, lk.secondary);
        let dot_col = if m.provider.to_ascii_lowercase().contains("codex") { lk.codex } else { lk.ag };
        ui.p.circle(inner.x + 3.0, inner.cy(), 2.5, dot_col);
        inner.cut_left(11.0);
        ui.text(&format!("{} · {}", m.provider, m.model), inner, 12.0, 500, lk.text);
        ui.p.fill(rect(a.x, row.bottom() - 1.0, a.w, 1.0), 0.0, lk.row_divider);
    }
}

fn draw_usage_calendar(ui: &mut Ui, r: Rect, lk: Look, active_days: &std::collections::BTreeSet<Date>, today: Date) {
    ui.p.fill(r, 10.0, lk.fill);
    let mut a = r.inset(10.0, 6.0);
    let head = a.cut_top(22.0);
    let month = ui.st.usage_calendar_month;
    ui.p.icon(g::LEFT, rect(head.x, head.y, 22.0, head.h), 10.0, lk.secondary);
    ui.spot(rect(head.x, head.y, 22.0, head.h), "上个月", 5.0, Act::UsagePickMonth(-1));
    ui.p.icon(g::RIGHT, rect(head.right() - 22.0, head.y, 22.0, head.h), 10.0, lk.secondary);
    ui.spot(rect(head.right() - 22.0, head.y, 22.0, head.h), "下个月", 5.0, Act::UsagePickMonth(1));
    ui.center(&format!("{} 年 {} 月", month.y, month.m), head, 12.0, 600, lk.text);

    let mut wrow = a.cut_top(14.0);
    let cw = wrow.w / 7.0;
    for w in ["一", "二", "三", "四", "五", "六", "日"] {
        ui.center(w, wrow.cut_left(cw), 10.0, 500, lk.tertiary);
    }

    let first = Date::new(month.y, month.m, 1);
    let lead = first.weekday() as usize;
    let next_m = if month.m == 12 { Date::new(month.y + 1, 1, 1) } else { Date::new(month.y, month.m + 1, 1) };
    let days_in_month = (next_m.days() - first.days()).clamp(28, 31);
    let selected = match ui.st.usage_filter {
        DateFilter::SingleDay(d) => Some(d),
        _ => None,
    };
    let ch = (a.h / 6.0).floor().max(18.0);
    for idx in 0..42 {
        let day_num = idx as i64 - lead as i64 + 1;
        if day_num < 1 || day_num > days_in_month {
            continue;
        }
        let cell = rect(a.x + (idx % 7) as f32 * cw, a.y + (idx / 7) as f32 * ch, cw, ch).inset(2.0, 1.0);
        let d = Date::new(month.y, month.m, day_num as u8);
        let is_sel = selected == Some(d);
        let is_today = d == today;
        if is_sel {
            ui.p.fill(cell, 5.0, lk.accent);
        } else if is_today {
            ui.p.stroke(cell, 5.0, 1.0, lk.accent.alpha(0.75));
        }
        ui.center(&day_num.to_string(), cell, 11.0, if is_sel || is_today { 700 } else { 400 }, if is_sel { rgb(0x000000) } else { lk.text });
        if active_days.contains(&d) {
            ui.p.circle(cell.cx(), cell.bottom() - 2.5, 1.8, if is_sel { rgb(0x000000) } else { lk.codex });
        }
        ui.spot(cell, &format!("{}-{:02}-{:02}", d.y, d.m, d.d), 5.0, Act::UsageFilter(DateFilter::SingleDay(d)));
    }
}

fn draw_pricing(ui: &mut Ui, mut a: Rect, lk: Look) {
    let st = ui.st;
    let mut top = a.cut_top(28.0);
    let add_btn = top.cut_right(66.0);
    top.cut_right(4.0);
    let ref_btn = top.cut_right(54.0);
    top.cut_right(6.0);
    ui.field(top, Field::PricingSearch, "搜索模型（deepseek / gpt / claude）", Some(g::SEARCH), 11.5);
    ui.p.fill(ref_btn, 6.0, lk.fill);
    ui.center("刷新", ref_btn, 11.5, 500, lk.text);
    ui.spot(ref_btn, "刷新价格", 6.0, Act::PricingRefresh);
    ui.p.fill(add_btn, 6.0, if st.pricing_adding { lk.accent } else { lk.fill });
    ui.center("自定义", add_btn, 11.5, 600, if st.pricing_adding { rgb(0x000000) } else { lk.text });
    ui.spot(add_btn, "自定义价格", 6.0, Act::PricingToggleAdd(!st.pricing_adding));

    if !st.pricing_status.is_empty() {
        a.cut_top(3.0);
        ui.text(&st.pricing_status, a.cut_top(16.0), 11.0, 400, lk.secondary);
    }
    if st.pricing_adding {
        a.cut_top(5.0);
        let box_r = a.cut_top(108.0);
        ui.p.fill(box_r, 8.0, lk.fill);
        let mut bi = box_r.inset(8.0, 6.0);
        ui.field(bi.cut_top(28.0), Field::PriceModel, "模型 ID", None, 11.5);
        bi.cut_top(5.0);
        let mut nums = bi.cut_top(28.0);
        let w3 = (nums.w - 10.0) / 3.0;
        ui.field(nums.cut_left(w3), Field::PriceIn, "输入 $/M", None, 11.0);
        nums.cut_left(5.0);
        ui.field(nums.cut_left(w3), Field::PriceOut, "输出 $/M", None, 11.0);
        nums.cut_left(5.0);
        ui.field(nums, Field::PriceCache, "缓存 $/M", None, 11.0);
        bi.cut_top(5.0);
        let mut ar = bi.cut_top(24.0);
        let save_r = ar.cut_right(54.0);
        ui.p.fill(save_r, 6.0, lk.accent);
        ui.center("保存", save_r, 11.5, 600, rgb(0x000000));
        ui.spot(save_r, "保存价格", 6.0, Act::PricingSaveManual);
        ar.cut_right(6.0);
        let cancel_r = ar.cut_right(50.0);
        ui.p.fill(cancel_r, 6.0, lk.switch_fill);
        ui.center("取消", cancel_r, 11.5, 500, lk.secondary);
        ui.spot(cancel_r, "取消", 6.0, Act::PricingToggleAdd(false));
    }

    a.cut_top(6.0);
    let hdr = a.cut_top(18.0).inset(4.0, 0.0);
    ui.text("模型 ID", hdr, 11.0, 500, lk.tertiary);
    ui.right("输入 / 输出 / 缓存 ($/1M)", hdr, 11.0, 500, lk.tertiary);
    ui.p.fill(rect(a.x, a.y, a.w, 1.0), 0.0, lk.hairline);

    let list = st.pricing.search(st.draft(Field::PricingSearch));
    if list.is_empty() {
        ui.center("无匹配模型，点击「自定义」添加", a.cut_top(34.0), 11.5, 400, lk.tertiary);
        return;
    }
    for mp in list.into_iter().take(120) {
        let row = a.cut_top(28.0);
        let mut inner = row.inset(4.0, 0.0);
        if mp.manual {
            let del = inner.cut_right(20.0).center(18.0, 18.0);
            ui.p.icon(g::DELETE, del, 11.0, lk.secondary);
            ui.spot(del, "删除", 4.0, Act::PricingDeleteManual(mp.model.clone()));
            inner.cut_right(3.0);
        }
        let edit = inner.cut_right(20.0).center(18.0, 18.0);
        ui.p.icon(g::EDIT, edit, 11.0, lk.secondary);
        ui.spot(edit, "编辑", 4.0, Act::PricingEditModel(mp.model.clone()));
        inner.cut_right(6.0);

        let inp = mp.prices.input * 1_000_000.0;
        let out = mp.prices.output * 1_000_000.0;
        let cache = mp.prices.cache_read.map_or("—".into(), |v| format!("{:.3}", v * 1_000_000.0));
        ui.right(&format!("{inp:.2} / {out:.2} / {cache}"), inner.cut_right(138.0), 11.0, 500, lk.secondary);

        let badge = if mp.manual { "自定义" } else if mp.off_peak.is_some() { "峰谷" } else if !mp.tiers.is_empty() { "阶梯" } else { "" };
        if !badge.is_empty() {
            let b = inner.cut_right(38.0).center(34.0, 15.0);
            ui.p.fill(b, 7.5, lk.fill_selected);
            ui.center(badge, b, 9.0, 600, lk.text);
            inner.cut_right(4.0);
        }
        ui.text(&mp.model, inner, 11.5, 500, lk.text);
        ui.p.fill(rect(a.x, row.bottom() - 1.0, a.w, 1.0), 0.0, lk.row_divider);
    }
}

fn draw_monitor(ui: &mut Ui, a: Rect, lk: Look) {
    let st = ui.st;
    let pad = 12.0;
    let w1 = (a.w * 0.39).round();
    let w2 = (a.w * 0.31).round();
    let w3 = a.w - w1 - w2;

    let mut c1 = rect(a.x, a.y + 4.0, w1 - pad, a.h - 8.0);
    let mut c2 = rect(a.x + w1 + pad, a.y + 4.0, w2 - pad * 2.0, a.h - 8.0);
    let mut c3 = rect(a.x + w1 + w2 + pad, a.y + 4.0, w3 - pad, a.h - 8.0);

    ui.p.fill(rect(a.x + w1, a.y + 10.0, 1.0, a.h - 20.0), 0.0, lk.hairline);
    ui.p.fill(rect(a.x + w1 + w2, a.y + 10.0, 1.0, a.h - 20.0), 0.0, lk.hairline);

    // Zone 1: CPU large gauge + sparkline curve
    ui.text("CPU 处理器", c1.cut_top(18.0), 11.5, 500, lk.tertiary);
    ui.text(&percent(st.stats.cpu), c1.cut_top(34.0), 26.0, 700, lk.text);
    c1.cut_top(8.0);
    curve(ui, c1.inset(0.0, 4.0), &st.cpu, 30, 1.8);

    // Zone 2: RAM (top) + GPU (bottom)
    let ram_p = part(st.stats.mem_used, st.stats.mem_total);
    let mut ram = c2.cut_top(c2.h * 0.5 - 6.0);
    ui.text("内存", ram.cut_top(16.0), 11.5, 500, lk.tertiary);
    ui.text(&percent(ram_p), ram.cut_top(26.0), 19.0, 700, lk.text);
    let bar = ram.cut_top(4.0);
    ui.p.fill(bar, 2.0, lk.track);
    ui.p.fill(rect(bar.x, bar.y, bar.w * ram_p.clamp(0.0, 1.0), bar.h), 2.0, lk.ag);
    ram.cut_top(4.0);
    ui.text(&format!("{} / {}", bytes(st.stats.mem_used), bytes(st.stats.mem_total)), ram, 10.5, 400, lk.secondary);

    ui.p.fill(rect(c2.x, c2.y + 4.0, c2.w, 1.0), 0.0, lk.hairline);
    c2.cut_top(12.0);
    ui.text("GPU 显卡", c2.cut_top(16.0), 11.5, 500, lk.tertiary);
    if let Some(g) = st.stats.gpus.first() {
        ui.text(&percent(g.load), c2.cut_top(26.0), 19.0, 700, lk.text);
        let info = match g.celsius {
            Some(t) => format!("{:.0}°C · {}", t, bytes(g.used)),
            None => format!("显存 {}", bytes(g.used)),
        };
        ui.text(&info, c2, 10.5, 400, lk.secondary);
    } else {
        ui.text("—", c2.cut_top(26.0), 19.0, 700, lk.tertiary);
        ui.text("暂无显卡数据", c2, 10.5, 400, lk.tertiary);
    }

    // Zone 3: Network (top) + Disk (bottom)
    let mut net = c3.cut_top(c3.h * 0.5 - 6.0);
    ui.text("网络", net.cut_top(16.0), 11.5, 500, lk.tertiary);
    net.cut_top(4.0);
    ui.text(&format!("↓ {}", speed(&st.cfg.bar, st.stats.down)), net.cut_top(22.0), 13.5, 600, lk.codex);
    ui.text(&format!("↑ {}", speed(&st.cfg.bar, st.stats.up)), net.cut_top(22.0), 13.5, 600, lk.ag);

    ui.p.fill(rect(c3.x, c3.y + 4.0, c3.w, 1.0), 0.0, lk.hairline);
    c3.cut_top(12.0);
    ui.text("磁盘", c3.cut_top(16.0), 11.5, 500, lk.tertiary);
    let busy = st.stats.disks.iter().map(|d| d.busy).fold(0.0_f32, f32::max);
    let free: u64 = st.stats.disks.iter().map(|d| d.free).sum();
    ui.text(&percent(busy), c3.cut_top(26.0), 19.0, 700, lk.text);
    ui.text(&format!("可用 {}", bytes(free)), c3, 10.5, 400, lk.secondary);
}

fn draw_processes(ui: &mut Ui, mut a: Rect, lk: Look) {
    let st = ui.st;
    let mut top = a.cut_top(26.0);
    let mut sorts = vec![
        ("CPU".to_string(), st.monitor_sort == MonitorSort::Cpu, Act::MonitorSort(MonitorSort::Cpu)),
        ("内存".to_string(), st.monitor_sort == MonitorSort::Memory, Act::MonitorSort(MonitorSort::Memory)),
        ("GPU".to_string(), st.monitor_sort == MonitorSort::Gpu, Act::MonitorSort(MonitorSort::Gpu)),
    ];
    if st.cfg.general.island_proc_net {
        sorts.push(("网速".to_string(), st.monitor_sort == MonitorSort::Network, Act::MonitorSort(MonitorSort::Network)));
    }
    let sw_w = sorts.len() as f32 * 56.0;
    draw_pills(ui, top.cut_left(sw_w), lk, &sorts);
    let count = if st.monitor_sort == MonitorSort::Network { st.proc_net.len() } else { st.top.len() };
    ui.right(&format!("共 {count} 项"), top, 11.0, 400, lk.tertiary);

    a.cut_top(6.0);
    let hdr = a.cut_top(18.0).inset(4.0, 0.0);
    ui.text("进程", hdr, 11.0, 500, lk.tertiary);
    let col_label = match st.monitor_sort {
        MonitorSort::Cpu => "CPU 占比",
        MonitorSort::Memory => "内存占用",
        MonitorSort::Gpu => "GPU 占比",
        MonitorSort::Network => "实时网速 (↓ / ↑)",
    };
    ui.right(col_label, hdr, 11.0, 500, lk.tertiary);
    ui.p.fill(rect(a.x, a.y, a.w, 1.0), 0.0, lk.hairline);

    if st.monitor_sort == MonitorSort::Network {
        if st.proc_net.is_empty() {
            let msg = match st.proc_net_state {
                ProcNetState::AccessDenied => "需要管理员权限才能统计按进程实时网速，已安全跳过。",
                ProcNetState::Unavailable => "当前系统不支持进程级网速统计。",
                ProcNetState::Waiting | ProcNetState::Active => "正在采样各进程外网流量…",
                ProcNetState::Inactive => "切换至网速排行时自动开启采样。",
            };
            ui.center(msg, a.cut_top(38.0), 11.5, 400, lk.tertiary);
            return;
        }
        for rate in st.proc_net.iter().take(12) {
            let row = a.cut_top(26.0);
            let mut inner = row.inset(4.0, 0.0);
            let name = process_name(st, rate.pid);
            ui.right(&format!("↓ {} · ↑ {}", bytes(rate.down_bps as u64), bytes(rate.up_bps as u64)), inner.cut_right(168.0), 11.5, 500, lk.codex);
            ui.text(&format!("{name} ({})", rate.pid), inner, 12.0, 500, lk.text);
            ui.p.fill(rect(a.x, row.bottom() - 1.0, a.w, 1.0), 0.0, lk.row_divider);
        }
    } else if st.top.is_empty() {
        ui.center("正在收集进程占用信息…", a.cut_top(38.0), 11.5, 400, lk.tertiary);
    } else {
        for p in st.top.iter().take(12) {
            let row = a.cut_top(26.0);
            let mut inner = row.inset(4.0, 0.0);
            let val = match st.monitor_sort {
                MonitorSort::Cpu | MonitorSort::Network => percent(p.cpu),
                MonitorSort::Memory => bytes(p.memory),
                MonitorSort::Gpu => percent(p.gpu),
            };
            ui.right(&val, inner.cut_right(92.0), 11.5, 500, lk.secondary);
            ui.text(&short_exe(&p.exe), inner, 12.0, 500, lk.text);
            ui.p.fill(rect(a.x, row.bottom() - 1.0, a.w, 1.0), 0.0, lk.row_divider);
        }
    }
}

fn process_name(st: &State, pid: u32) -> String {
    if let Some(p) = st.top.iter().find(|p| p.all.iter().any(|i| i.pid == pid)) {
        return short_exe(&p.exe);
    }
    if let Some(w) = st.wins.iter().find(|w| w.pid == pid) {
        return short_exe(&w.exe);
    }
    format!("PID {pid}")
}

fn short_exe(exe: &str) -> String {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim_end_matches(".exe").to_string()
}
