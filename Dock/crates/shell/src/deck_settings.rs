//! The WPF settings window edits a small, explicit projection of the Dock's
//! state. The same form defines what can be shown and what can be changed.
//! Only the host mutates Config, through its regular Act::Set path.
use crate::state::{Act, State};
use serde_json::{json, Value};
use smooth_core::color::Color;
use smooth_core::config::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

pub fn snapshot(st: &State) -> String {
    let mut form = Form::default();
    describe(st, &mut form);
    json!({"pages": form.pages, "look": panel_look(st), "portable":crate::portable::ProfileFile::export(st)}).to_string()
}

// Use the resolved Dock palette, including Windows contrast colours and the
// adjusted accent. Send only colour stops, never a wallpaper or its file name.
fn panel_look(st: &State) -> Value {
    fn argb(c: Color) -> String {
        let c = smooth_compose::glass::ui_color(c);
        format!("#{:02X}{:02X}{:02X}{:02X}", c.A, c.R, c.G, c.B)
    }

    let p = &st.pal;
    let style = &st.cfg.look;
    let contrast = st.contrast.is_some();
    let glass = st.look.transparency && !contrast && style.glass != Glass::Solid;
    let live = glass && style.glass == Glass::Live && !st.saving() && smooth_platform::util::live_glass();
    // Pass only installed family names; the user's configuration can be edited by hand.
    let font = st.fonts.iter().find(|name| name.eq_ignore_ascii_case(&style.font)).map_or("", String::as_str);
    let mut look = json!({
        "dark": p.dark, "contrast": contrast, "glass": glass, "live": live,
        "scale": st.cfg.general.size.round() as u32, "font": font,
        "corners": style.corners.round() as u32, "shadows": style.shadows.round() as u32
    });
    for (key, value) in [
        ("surface", p.tint.0),
        ("surfaceBottom", p.tint.1),
        ("opaque", p.solid),
        ("rim", p.rim.0),
        ("rimBottom", p.rim.1),
        ("line", p.line),
        ("card", p.card),
        ("track", p.track),
        ("well", p.well),
        ("raised", p.raised),
        ("text", p.text),
        ("dim", p.dim),
        ("faint", p.faint),
        ("accent", p.accent),
        ("onAccent", p.on_accent),
        ("hover", p.glow),
        ("warn", p.warn),
        ("bad", p.bad),
    ] {
        look[key] = Value::String(argb(value));
    }
    look
}

pub fn action(st: &State, key: &str, value: i32) -> Option<Act> {
    if key.is_empty() || key.len() > 32 || value < 0 {
        return None;
    }
    let mut form = Form { request: Some((key, value)), ..Default::default() };
    describe(st, &mut form);
    form.answer
}

#[derive(Default)]
struct Form<'a> {
    request: Option<(&'a str, i32)>,
    answer: Option<Act>,
    pages: Vec<Value>,
}

fn assign<T: Clone + 'static>(value: T, apply: impl Fn(&mut Config, T) + 'static) -> Act {
    Act::Set(Rc::new(move |c| apply(c, value.clone())))
}

impl Form<'_> {
    fn page(&mut self, title: &str) {
        if self.request.is_none() {
            self.pages.push(json!({"title":title,"rows":[]}));
        }
    }
    fn push(&mut self, row: Value) {
        self.pages.last_mut().unwrap()["rows"].as_array_mut().unwrap().push(row);
    }
    fn section(&mut self, key: &str, title: &str) {
        if self.request.is_none() {
            self.push(json!({"kind":"section","key":key,"label":title}));
        }
    }
    fn note(&mut self, key: &str, text: &str) {
        if self.request.is_none() {
            self.push(json!({"kind":"note","key":key,"label":text}));
        }
    }
    fn switch(&mut self, key: &str, label: &str, hint: &str, on: bool, change: impl FnOnce(bool) -> Act) {
        if let Some((k, v)) = self.request {
            if k == key && matches!(v, 0 | 1) {
                self.answer = Some(change(v == 1));
            }
        } else {
            self.push(json!({"kind":"toggle","key":key,"label":label,"hint":hint,"value":i32::from(on)}));
        }
    }
    fn toggle(&mut self, key: &str, label: &str, hint: &str, on: bool, write: impl Fn(&mut Config, bool) + 'static) {
        self.switch(key, label, hint, on, |v| assign(v, write));
    }
    fn slider(&mut self, key: &str, label: &str, value: f32, range: (f32, f32), unit: &str, write: fn(&mut Config, f32)) {
        let (min, max) = (range.0.round() as i32, range.1.round() as i32);
        if let Some((k, v)) = self.request {
            if k == key && (min..=max).contains(&v) {
                self.answer = Some(assign(v as f32, write));
            }
        } else {
            let value = (value.round() as i32).clamp(min, max);
            self.push(json!({"kind":"slider","key":key,"label":label,"value":value,"min":min,"max":max,"unit":unit}));
        }
    }
    fn select(&mut self, key: &str, label: &str, hint: &str, index: usize, labels: &[&str], select: impl FnOnce(usize) -> Act) {
        if let Some((k, v)) = self.request {
            if k == key && (v as usize) < labels.len() {
                self.answer = Some(select(v as usize));
            }
        } else {
            self.push(json!({"kind":"pick","key":key,"label":label,"hint":hint,"value":index,"options":labels}));
        }
    }
    fn pick<T: Copy + PartialEq + 'static>(&mut self, key: &str, label: &str, hint: &str, current: T, items: &[(T, &str)], write: fn(&mut Config, T)) {
        if self.request.is_some_and(|(k, _)| k != key) {
            return;
        }
        let index = items.iter().position(|(v, _)| *v == current).unwrap_or(0);
        let labels = items.iter().map(|(_, label)| *label).collect::<Vec<_>>();
        self.select(key, label, hint, index, &labels, |n| assign(items[n].0, write));
    }
    fn button(&mut self, key: &str, label: &str, hint: &str, caption: &str, press: impl FnOnce() -> Act) {
        if let Some((k, v)) = self.request {
            if k == key && v == 0 {
                self.answer = Some(press());
            }
        } else {
            self.push(json!({"kind":"button","key":key,"label":label,"hint":hint,"options":[caption],"value":0}));
        }
    }
}

fn describe(st: &State, form: &mut Form) {
    general(st, form);
    appearance(st, form);
    dock(st, form);
    applications(st, form);
    calendar(st, form);
    launcher(st, form);
    music(st, form);
}

fn music(st: &State, f: &mut Form) {
    let g = &st.cfg.general;
    f.page("音乐与歌词");
    f.section("music_core", "音乐胶囊（融合 Melos）");
    f.toggle("music_enabled", "启用内置音乐与歌词", "有音乐播放时展开底栏音乐胶囊，暂停时缩为圆形续播按钮，播放器未打开时自动隐藏；按住胶囊可左右自由拖动。", g.music_enabled, |c, v| c.general.music_enabled = v);
    if !g.music_enabled {
        return;
    }
    f.section("music_global", "最大化与全局桌面歌词");
    f.toggle("music_global_lyrics", "窗口最大化时显示底部正中桌面歌词", "无硬框纯文字桌面歌词，贴底居中并避开触底唤出区；暂停时隐藏，底栏弹起时自动让位。", g.music_global_lyrics, |c, v| c.general.music_global_lyrics = v);
    if g.music_global_lyrics {
        f.toggle("music_global_locked", "锁定全局歌词位置并开启鼠标穿透", "锁定后防误拖、鼠标穿透到底层窗口；鼠标移到歌词上点右侧小锁（或按住 Alt 右键歌词）即可随时解锁。", g.music_global_locked, |c, v| c.general.music_global_locked = v);
        f.toggle("music_global_hover_fade", "锁定时鼠标靠近自动淡出", "鼠标移到全局歌词上时自动变为半透明避让。", g.music_global_hover_fade, |c, v| c.general.music_global_hover_fade = v);
        f.toggle("music_global_fullscreen", "真正全屏（视频 / 游戏）时也显示歌词", "开启后在全屏下强制使用鼠标穿透模式，避免误触。", g.music_global_fullscreen, |c, v| c.general.music_global_fullscreen = v);
        f.button("music_reset_pos", "全局歌词位置", "把已拖动过的全局歌词恢复到主屏底部正中。", "归位到底部正中", || Act::MusicResetGlobalPos);
    }
    f.section("music_views", "大卡片、专注模式与高级设置");
    f.button("music_open_panel", "3D 光学圆柱歌词大卡片", "展开 Melos 完整播放器、专辑配色与 3D 滚筒歌词。", "打开歌词大卡片", || Act::MusicOpenPanel);
    f.button("music_open_focus", "29 款动态光影专注模式", "按需加载 WebView2 渲染全屏光影歌词，关闭即释放。", "打开专注模式", || Act::MusicOpenFocus);
    f.button("music_open_settings", "Melos 高级设置", "调整双语歌词、歌词源优先级、时间偏移、字体与收藏。", "打开高级设置", || Act::MusicOpenSettings);
}

fn general(st: &State, f: &mut Form) {
    let g = &st.cfg.general;
    f.page("常规");
    f.section("desktop", "桌面与任务栏");
    let modes = [(FusionLayout::Split, "上岛下栏"), (FusionLayout::Top, "仅顶部"), (FusionLayout::Dock, "仅 Dock"), (FusionLayout::Merged, "合并到底部")];
    f.pick("layout", "桌面布局", "", g.fusion, &modes, |c, v| c.general.fusion = v);
    if st.installed {
        let hint = if g.fusion == FusionLayout::Top {
            "仅顶部布局会保留 Windows 任务栏。切回含 Dock 的布局后生效。"
        } else if st.smart_failed {
            "偏好已开启，但当前未生效（已退回普通 Dock 模式）。请点击下方「重试智能沉浸」或检查 Windows 任务栏设置。"
        } else if g.smart_immersion && st.smart_dock {
            "当前运行正常：已隐藏 Windows 任务栏，窗口最大化时触底唤出 Dock，退出时自动恢复。"
        } else if g.smart_immersion {
            "偏好已开启，正在等待接管 Windows 原生任务栏。"
        } else {
            "已关闭：保留 Windows 原生任务栏。开启后窗口最大化时触底唤出 Dock，退出时自动恢复。"
        };
        // A failed lease must not conceal a saved opt-in: let the user turn it off.
        f.switch("immersion", "智能沉浸模式", hint, g.smart_immersion, |_| Act::SmartDock);
        if st.smart_failed && g.smart_immersion && g.fusion != FusionLayout::Top {
            f.button("immersion_retry", "智能沉浸未生效", "先安全检查并恢复遗留的任务栏状态，再重新开启智能沉浸。", "重试智能沉浸", || Act::RetryImmersion);
        }
        if st.smart_failed || (!st.smart_dock && crate::immersion::has_orphan_lease()) {
            f.button("restore_taskbar", "恢复 Windows 原生任务栏", "检测到可能由 LumaDeck 遗留的任务栏异常，点击安全恢复原生任务栏与工作区。", "恢复任务栏", || Act::RestoreTaskbar);
        }
    }
    let top = matches!(g.fusion, FusionLayout::Split | FusionLayout::Top);
    if top {
        f.section("top", "顶部显示");
        f.pick("classic_island", "顶部样式", "", g.classic_island, &[(true, "悬浮横线"), (false, "常显胶囊")], |c, v| c.general.classic_island = v);
        if !g.classic_island {
            f.pick("island_x", "顶部位置", "", g.island_x, &[(-1.0, "靠左"), (0.0, "居中"), (1.0, "靠右")], |c, v| c.general.island_x = v);
        }
        f.slider("island_gap", "顶部距离", g.island_gap_px(), (0.0, g.island_gap_max()), "px", |c, v| c.general.island_gap = v);
    }
    if !top || !g.classic_island {
        let clocks = [(Clock::Auto, "跟随系统"), (Clock::H24, "24 小时制"), (Clock::H12, "12 小时制")];
        f.pick("clock", "时间格式", "", g.clock, &clocks, |c, v| c.general.clock = v);
        if g.fusion != FusionLayout::Dock {
            f.toggle("show_load", "显示 CPU 与内存占用", "", g.show_load, |c, v| c.general.show_load = v);
        }
    }
    f.section("usage", "AI 用量");
    f.toggle("show_quota", "AI 用量与历史统计", "在用量设置中选择来源。是否联网查询额度由独立开关控制。", g.show_quota, |c, v| c.general.show_quota = v);
    f.section("lifecycle", "启动与退出");
    if st.installed {
        f.switch("autostart", "开机自启动", st.autostart_error.unwrap_or("登录 Windows 后自动打开 LumaDeck"), st.autostart, Act::Autostart);
    }
    f.button("quit", "LumaDeck", "", "退出 LumaDeck", || Act::Quit);
}

fn appearance(st: &State, f: &mut Form) {
    let cfg = &st.cfg;
    let look = &cfg.look;
    f.page("Dock 外观");
    f.section("visuals", "界面与背景");
    f.slider("size", "界面缩放", st.size.unwrap_or(cfg.general.size), (General::SIZE_MIN, General::SIZE_MAX), "%", |c, v| c.general.size = v);
    if st.contrast.is_some() {
        f.note("contrast", "Windows 已启用对比度主题，Dock 沿用系统配色。");
    } else {
        f.pick("theme", "主题", "", look.theme, &[(Theme::Dark, "深色"), (Theme::Light, "浅色"), (Theme::Auto, "跟随系统")], |c, v| c.look.theme = v);
        if st.look.transparency {
            let glass = [(Glass::Live, "实时模糊"), (Glass::Wallpaper, "壁纸模糊"), (Glass::Solid, "纯色")];
            f.pick("glass", "背景", "壁纸模糊更省电", look.glass, &glass, |c, v| c.look.glass = v);
            if look.glass == Glass::Live && st.saving() {
                f.note("glass_saving", "节电期间临时使用壁纸模糊。");
            }
        } else {
            f.note("transparency", "Windows 透明效果已关闭，Dock 使用纯色背景。");
        }
        f.slider("tint", "背景着色浓度", look.tint * 100.0, (30.0, 95.0), "%", |c, v| c.look.tint = v / 100.0);
        f.slider("shadows", "阴影强度", look.shadows, (0.0, 100.0), "%", |c, v| c.look.shadows = v);
        f.pick("border", "边框", "", look.border, &[(Border::Off, "关闭"), (Border::Normal, "标准"), (Border::Clear, "清晰")], |c, v| c.look.border = v);
        colors(st, f);
    }
    f.slider("corners", "圆角", look.corners, (0.0, 100.0), "%", |c, v| c.look.corners = v);
    f.pick("saving", "节电模式", "", look.saving, &[(Saving::Windows, "跟随系统"), (Saving::Always, "始终开启"), (Saving::Never, "关闭")], |c, v| c.look.saving = v);
    fonts(st, f);
    f.section("motion", "动效");
    let animations = [(Animations::Windows, "跟随系统"), (Animations::On, "开启"), (Animations::Off, "关闭")];
    f.pick("animations", "动画", "", look.animations, &animations, |c, v| c.look.animations = v);
    if st.moves() {
        f.pick("style", "动画风格", "", look.style, &[(MotionStyle::Springy, "弹性"), (MotionStyle::Calm, "平缓")], |c, v| c.look.style = v);
        let speeds = [(MotionSpeed::Relaxed, "舒缓"), (MotionSpeed::Normal, "标准"), (MotionSpeed::Snappy, "快速")];
        f.pick("speed", "动画速度", "", look.speed, &speeds, |c, v| c.look.speed = v);
        f.toggle("marquee", "滚动显示长标题", "", look.marquee, |c, v| c.look.marquee = v);
    } else if look.animations == Animations::Windows {
        f.note("system_animations", "Windows 已关闭动画效果。");
    }
}

fn colors(st: &State, f: &mut Form) {
    if f.request.is_some_and(|(k, _)| k != "accent") {
        return;
    }
    let current = &st.cfg.look.accent;
    let mut colors = vec!["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf", "#ffffff"];
    let mut labels = vec!["跟随壁纸", "跟随系统", "蓝色", "紫色", "粉色", "玫红", "橙色", "黄色", "绿色", "青色", "白色"];
    let index = colors.iter().position(|s| s.eq_ignore_ascii_case(current)).unwrap_or_else(|| {
        colors.push(current);
        labels.push("自定义颜色");
        colors.len() - 1
    });
    f.select("accent", "强调色", "", index, &labels, |i| assign(colors[i].to_owned(), |c, v| c.look.accent = v));
}

fn fonts(st: &State, f: &mut Form) {
    if f.request.is_some_and(|(k, _)| k != "font") {
        return;
    }
    let current = &st.cfg.look.font;
    let mut names = vec!["跟随系统"];
    names.extend(st.fonts.iter().map(String::as_str).filter(|s| !s.is_empty()));
    let index = if current.is_empty() {
        0
    } else {
        names.iter().position(|s| s.eq_ignore_ascii_case(current)).unwrap_or_else(|| {
            names.push(current);
            names.len() - 1
        })
    };
    f.select("font", "字体", "", index, &names, |i| assign(if i == 0 { String::new() } else { names[i].to_owned() }, |c, v| c.look.font = v));
}

fn dock(st: &State, f: &mut Form) {
    let cfg = &st.cfg;
    let b = &cfg.bar;
    f.page("底部 Dock");
    f.section("placement", "排列与位置");
    f.toggle("launcher_at_edge", "启动台靠屏幕左侧", "关闭后与应用胶囊一起居中，也可长按拖动调整。", cfg.general.launcher_at_edge, |c, v| c.general.launcher_at_edge = v);
    f.slider("distance", "底部距离", b.distance, (0.0, Bar::DISTANCE_MAX), "px", |c, v| c.bar.distance = v);
    f.toggle("locked", "锁定图标位置", "禁止拖动图标排序", b.locked, |c, v| c.bar.locked = v);
    f.section("status", "状态栏");
    for (key, label, symbol) in
        [("status_clock", "时间与日历", Symbol::Clock), ("status_battery", "电池图标", Symbol::Battery), ("status_network", "网络状态", Symbol::Network), ("status_sound", "音量状态", Symbol::Sound)]
    {
        f.toggle(key, label, "", cfg.status.shows(symbol), move |c, v| c.status.show(symbol, v));
    }
    if cfg.status.shows(Symbol::Battery) {
        let bp = match cfg.status.battery_percent {
            Percentage::Never => Percentage::Never,
            Percentage::Inside => Percentage::Inside,
            Percentage::Always | Percentage::Low => Percentage::Always,
        };
        f.pick(
            "status_battery_percent",
            "电池电量数值",
            "选择不显示百分比、嵌在电池图标内，或显示在电池右侧。",
            bp,
            &[(Percentage::Never, "不显示"), (Percentage::Inside, "电池内"), (Percentage::Always, "电池外")],
            |c, v| c.status.battery_percent = v,
        );
    }
    f.toggle("input_status", "输入法状态", "左键切换中英文或键盘，右键选择输入法", cfg.general.input_status, |c, v| c.general.input_status = v);
    f.toggle("desktop_corner", "右下角显示桌面", "点击屏幕右下角显示桌面，再点还原窗口", cfg.general.desktop_corner, |c, v| c.general.desktop_corner = v);
    f.section("icons", "应用图标");
    f.slider("icon_size", "图标大小", b.icon_size, (Bar::ICON_SIZE_MIN, Bar::ICON_SIZE_MAX), "px", |c, v| c.bar.icon_size = v);
    f.toggle("magnify", "悬停时放大图标", "", b.magnify, |c, v| c.bar.magnify = v);
    if b.magnify {
        f.slider("growth", "放大比例", b.growth * 100.0, (Bar::GROWTH_MIN * 100.0, Bar::GROWTH_MAX * 100.0), "%", |c, v| c.bar.growth = v / 100.0);
    }
    if cfg.look.style == MotionStyle::Springy {
        f.toggle("hop", "图标跳动", "点击、启动或应用请求关注时生效", b.hop, |c, v| c.bar.hop = v);
    }
    f.toggle("round_icons", "方形图标使用圆角", "", b.round_icons, |c, v| c.bar.round_icons = v);
    f.pick("marks", "运行标记", "", b.marks, &[(Marks::Dots, "圆点"), (Marks::Lines, "短线"), (Marks::None, "关闭")], |c, v| c.bar.marks = v);
}

fn applications(st: &State, f: &mut Form) {
    let b = &st.cfg.bar;
    f.page("应用与窗口");
    f.section("windows", "窗口切换");
    let choices = [(Several::Show, "预览全部"), (Several::Next, "循环切换"), (Several::Apart, "独立图标")];
    f.pick("several", "同一应用有多个窗口时", "点击 Dock 图标时的操作", b.several, &choices, |c, v| c.bar.several = v);
    if b.several != Several::Apart {
        let previews = [(Previews::Always, "始终"), (Previews::Several, "仅多窗口"), (Previews::Never, "关闭")];
        f.pick("previews", "悬停预览", "点击缩略图可切换或还原窗口", b.previews, &previews, |c, v| c.bar.previews = v);
    } else if !b.edge.upright() {
        f.toggle("titles", "在图标旁显示窗口标题", "仅在空间足够时显示", b.titles, |c, v| c.bar.titles = v);
    }
    f.toggle("labels", "悬停时显示应用名称", "", b.labels, |c, v| c.bar.labels = v);
    f.toggle("badges", "消息红点与悬浮提醒", "微信、QQ、应用闪烁与 AI 任务状态。全屏时隐藏，不显示消息正文。", b.badges, |c, v| c.bar.badges = v);
    f.toggle("recent_items", "最近使用的文件与文件夹", "在应用右键菜单中显示，遵循 Windows 最近项目设置", st.cfg.general.recent_items, |c, v| c.general.recent_items = v);
    if st.installed {
        f.section("exceptions", "智能沉浸例外");
        f.button("rule_list", "按应用设置 Dock 显示方式", "仅在智能沉浸下生效。真正全屏时始终隐藏。", if st.pick_rule { "收起" } else { "选择运行中的应用" }, || Act::ChooseRule(!st.pick_rule));
        let rules = &st.cfg.general.dock_rules;
        let mut apps: std::collections::BTreeSet<String> = rules.keys().cloned().collect();
        if st.pick_rule {
            apps.extend(st.wins.iter().filter_map(|w| crate::immersion::program(&w.exe)));
        }
        for exe in apps {
            let mut hash = DefaultHasher::new();
            exe.hash(&mut hash);
            let key = format!("rule_{:016x}", hash.finish());
            let value = rules.get(&exe).copied().unwrap_or(0);
            f.select(&key, &exe, "全屏时始终隐藏", value as usize, &["自动", "保持显示", "触底唤出"], |n| {
                let id = exe.clone();
                Act::Set(Rc::new(move |c| {
                    if n == 0 {
                        c.general.dock_rules.remove(&id);
                    } else {
                        c.general.dock_rules.insert(id.clone(), n as u8);
                    }
                }))
            });
        }
    }
    hidden(st, f, false);
}

// A stale restore button must never restore a different app after a sibling
// was removed. Pass an opaque key rather than a path or a mutable list index.
fn hidden(st: &State, f: &mut Form, start: bool) {
    let (prefix, label, ids) = if start { ("restore_start_", "启动台中隐藏的应用", &st.cfg.search.hidden) } else { ("restore_bar_", "Dock 中隐藏的应用", &st.cfg.bar.hidden_apps) };
    if ids.is_empty() || f.request.is_some_and(|(k, _)| !k.starts_with(prefix)) {
        return;
    }
    f.section(if start { "hidden_start" } else { "hidden_bar" }, label);
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            continue;
        }
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        let key = format!("{prefix}{:016x}", hash.finish());
        let name = st.app_name(id);
        f.button(&key, &name, "", "重新显示", || {
            Act::Set(Rc::new({
                let id = id.clone();
                move |c| {
                    let ids = if start { &mut c.search.hidden } else { &mut c.bar.hidden_apps };
                    ids.retain(|item| *item != id);
                }
            }))
        });
    }
}

fn calendar_name(of: Calendar) -> &'static str {
    match of {
        Calendar::Off => "关闭",
        Calendar::Gregorian => "公历",
        Calendar::Persian => "波斯历",
        Calendar::Islamic => "伊斯兰历",
        Calendar::Hebrew => "希伯来历",
        Calendar::Chinese => "中国农历",
        Calendar::Vietnamese => "越南农历",
        Calendar::Korean => "韩国农历",
    }
}

fn calendar(st: &State, f: &mut Form) {
    let g = &st.cfg.general;
    let home = &st.cfg.home;
    f.page("日历与专注");
    f.section("calendar_options", "日历");
    f.toggle("home_calendar", "在主页显示日历", "适用于常显胶囊与合并到底部布局", home.calendar, |c, v| c.home.calendar = v);
    let week = [(Week::Auto, "跟随系统"), (Week::Monday, "星期一"), (Week::Saturday, "星期六"), (Week::Sunday, "星期日")];
    f.pick("week", "每周第一天", "", g.week, &week, |c, v| c.general.week = v);
    let calendars = Calendar::MAIN.map(|of| (of, calendar_name(of)));
    f.pick("calendar", "主日历", "", g.calendar, &calendars, |c, v| c.general.calendar = v);
    let secondary = Calendar::ALL.iter().copied().filter(|of| *of != g.calendar).map(|of| (of, calendar_name(of))).collect::<Vec<_>>();
    f.pick("second_calendar", "辅助日历", "显示在主日历日期下方", g.second_calendar, &secondary, |c, v| c.general.second_calendar = v);
    f.section("timers", "计时与专注");
    f.toggle("home_timer", "在主页显示计时器", "", home.timer, |c, v| c.home.timer = v);
    let intervals = [([3, 10], "3 / 10 分钟"), ([5, 15], "5 / 15 分钟"), ([10, 30], "10 / 30 分钟"), ([20, 60], "20 / 60 分钟")];
    f.pick("quick_timers", "快捷计时", "", home.timers, &intervals, |c, v| c.home.timers = v);
    let focus = [(15, "15 分钟"), (25, "25 分钟"), (45, "45 分钟"), (60, "60 分钟"), (90, "90 分钟")];
    f.pick("focus_minutes", "专注时长", "", home.focus_minutes, &focus, |c, v| c.home.focus_minutes = v);
    let breaks = [(0, "关闭"), (5, "5 分钟"), (10, "10 分钟"), (15, "15 分钟")];
    f.pick("break_minutes", "专注后自动休息", "", home.break_minutes, &breaks, |c, v| c.home.break_minutes = v);
}

fn launcher(st: &State, f: &mut Form) {
    let search = &st.cfg.search;
    f.page("启动台");
    let sizes = [(StartSize::Small, "小"), (StartSize::Normal, "标准"), (StartSize::Large, "大")];
    f.pick("start_size", "启动台大小", "", search.start_size, &sizes, |c, v| c.search.start_size = v);
    f.toggle("pinned", "显示固定应用", "", search.pinned, |c, v| c.search.pinned = v);
    f.toggle("all_apps", "显示所有应用", "关闭后仍可通过搜索找到其他应用", search.all_apps, |c, v| c.search.all_apps = v);
    if search.all_apps {
        f.pick("apps_as", "应用排列", "", search.apps_as, &[(AppsAs::Grid, "网格"), (AppsAs::List, "列表")], |c, v| c.search.apps_as = v);
        if search.apps_as == AppsAs::List {
            f.toggle("folders", "保留 Windows 开始菜单文件夹", "", search.folders, |c, v| c.search.folders = v);
        }
        hidden(st, f, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::state;

    fn apply(st: &mut State, key: &str, value: i32) {
        let Some(Act::Set(write)) = action(st, key, value) else { panic!("setting not editable: {key}") };
        write(&mut st.cfg);
        st.cfg.for_preview();
    }

    fn rows(st: &State) -> Vec<Value> {
        let line = snapshot(st);
        assert!(!line.contains(['\r', '\n']));
        let pages: Value = serde_json::from_str(&line).unwrap();
        let pages = pages["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 7);
        assert_eq!(pages[0]["title"], "常规");
        assert_eq!(pages[6]["title"], "音乐与歌词");
        pages.iter().flat_map(|p| p["rows"].as_array().unwrap().iter().cloned()).collect()
    }

    #[test]
    fn luma_settings_share_dock_tint_theme_scale_and_installed_font() {
        let mut st = state();
        st.cfg.general.size = 115.0;
        st.cfg.look.tint = 0.5;
        st.cfg.look.glass = Glass::Wallpaper;
        st.cfg.look.font = "Example Font".into();
        st.fonts = vec!["Example Font".into()];
        st.colour(true, smooth_core::color::rgb(0x7aa2f7));
        let view: Value = serde_json::from_str(&snapshot(&st)).unwrap();
        let look = &view["look"];
        assert_eq!(look["dark"], true);
        assert_eq!(look["glass"], true);
        assert_eq!(look["live"], false);
        assert_eq!(look["scale"], 115);
        assert_eq!(look["font"], "Example Font");
        assert!(look["surface"].as_str().unwrap().starts_with("#80"));
        assert_eq!(look["accent"], "#FF7AA2F7");
        assert_eq!(look["card"], "#11FFFFFF");
        st.cfg.look.border = Border::Off;
        st.cfg.look.glass = Glass::Solid;
        st.fonts.clear();
        st.colour(false, smooth_core::color::rgb(0x7aa2f7));
        let plain = panel_look(&st);
        assert_eq!(plain["dark"], false);
        assert_eq!(plain["glass"], false);
        assert_eq!(plain["font"], "");
        assert_eq!(plain["rim"], "#00FFFFFF");
        assert_ne!(plain["accent"], look["accent"]);
        st.cfg.look.glass = Glass::Live;
        st.look.transparency = false;
        assert_eq!(panel_look(&st)["glass"], false);
    }

    #[test]
    fn luma_settings_contrast_theme_forces_a_solid_background() {
        let mut st = state();
        st.contrast = Some(smooth_core::color::Contrast { window: Color::BLACK, text: Color::WHITE, highlight: Color::WHITE, highlight_text: Color::BLACK, link: Color::WHITE });
        st.colour(false, Color::BLACK);
        let look = panel_look(&st);
        assert_eq!(look["contrast"], true);
        assert_eq!(look["glass"], false);
        assert_eq!(look["live"], false);
        assert_eq!(look["opaque"], "#FF000000");
        assert_eq!(look["text"], "#FFFFFFFF");
        assert_eq!(look["onAccent"], "#FF000000");
    }

    #[test]
    fn luma_settings_all_visible_rows_are_checked_against_the_current_form() {
        let mut st = state();
        st.cfg.for_preview();
        st.installed = true;
        st.fonts = vec!["Example Font".into()];
        let mut keys = std::collections::HashSet::new();
        for row in rows(&st) {
            let k = row["key"].as_str().unwrap();
            assert!(keys.insert(k.to_owned()), "duplicate row {k}");
            assert!(k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
            let kind = row["kind"].as_str().unwrap();
            assert!(action(&st, k, -1).is_none());
            assert!(action(&st, k, i32::MAX).is_none());
            if matches!(kind, "section" | "note") {
                assert!(action(&st, k, 0).is_none());
            } else {
                let value = row["value"].as_i64().unwrap() as i32;
                assert!(action(&st, k, value).is_some(), "missing action for {k}");
                if kind == "pick" {
                    assert!(action(&st, k, row["options"].as_array().unwrap().len() as i32).is_none());
                }
            }
        }
        for key in ["layout", "show_quota", "immersion", "autostart", "quit", "size", "distance", "status_sound", "several", "badges", "calendar", "start_size"] {
            assert!(keys.contains(key), "{key}");
        }
        assert!(action(&st, "general.replace_taskbar", 1).is_none());
        assert!(action(&st, "quit", 1).is_none());
        assert!(matches!(action(&st, "quit", 0), Some(Act::Quit)));
        assert!(matches!(action(&st, "immersion", 1), Some(Act::SmartDock)));
        assert!(matches!(action(&st, "autostart", 0), Some(Act::Autostart(false))));
        st.cfg.general.smart_immersion = true;
        st.smart_dock = true;
        st.smart_failed = false;
        let running = rows(&st).into_iter().find(|r| r["key"] == "immersion").unwrap();
        assert_eq!(running["value"], 1);
        assert!(running["hint"].as_str().unwrap().contains("运行正常"));
        assert!(action(&st, "immersion_retry", 0).is_none());

        st.smart_dock = false;
        st.smart_requested = false;
        st.smart_failed = true;
        let immersion = rows(&st).into_iter().find(|r| r["key"] == "immersion").unwrap();
        assert_eq!(immersion["value"], 1);
        assert!(immersion["hint"].as_str().unwrap().contains("未生效"));
        assert!(matches!(action(&st, "immersion_retry", 0), Some(Act::RetryImmersion)));
        assert!(matches!(action(&st, "restore_taskbar", 0), Some(Act::RestoreTaskbar)));
        st.installed = false;
        assert!(action(&st, "autostart", 1).is_none());
        assert!(action(&st, "immersion", 1).is_none());
        assert!(action(&st, "immersion_retry", 0).is_none());
        assert!(action(&st, "restore_taskbar", 0).is_none());
    }

    #[test]
    fn luma_settings_replayed_commands_are_idempotent_and_old_controls_expire() {
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.general.fusion = FusionLayout::Split;
        st.cfg.general.classic_island = true;
        assert!(action(&st, "island_gap", 17).is_none());
        for _ in 0..2 {
            apply(&mut st, "show_quota", 1);
            apply(&mut st, "status_sound", 0);
            apply(&mut st, "distance", 0);
        }
        assert!(st.cfg.general.show_quota && !st.cfg.status.shows(Symbol::Sound));
        assert_eq!(st.cfg.bar.distance, 0.0);
        apply(&mut st, "status_battery_percent", 0);
        assert_eq!(st.cfg.status.battery_percent, Percentage::Never);
        apply(&mut st, "status_battery_percent", 1);
        assert_eq!(st.cfg.status.battery_percent, Percentage::Inside);
        apply(&mut st, "status_battery_percent", 2);
        assert_eq!(st.cfg.status.battery_percent, Percentage::Always);
        apply(&mut st, "classic_island", 1);
        apply(&mut st, "island_gap", 37);
        assert_eq!(st.cfg.general.island_gap, 37.0);
        apply(&mut st, "layout", 2);
        assert_eq!(st.cfg.general.fusion, FusionLayout::Dock);
        assert!(action(&st, "island_gap", 2).is_none());
        apply(&mut st, "several", 2);
        assert!(action(&st, "previews", 0).is_none());
        apply(&mut st, "titles", 1);
        apply(&mut st, "all_apps", 1);
        apply(&mut st, "apps_as", 1);
        apply(&mut st, "folders", 1);
        assert!(st.cfg.bar.titles && st.cfg.search.folders);
        apply(&mut st, "all_apps", 0);
        assert!(action(&st, "folders", 0).is_none());
    }

    #[test]
    fn luma_exception_controls_do_not_retarget_after_window_changes() {
        let mut st = state();
        st.installed = true;
        st.pick_rule = true;
        st.wins = vec![smooth_platform::wins::Win { hwnd: 7, pid: 7, title: "Private".into(), exe: r"C:\Sensitive\Demo.exe".into(), aumid: String::new(), monitor: 1, minimized: false }];
        let row = rows(&st).into_iter().find(|r| r["label"] == "demo.exe").unwrap();
        assert!(!snapshot(&st).contains("Sensitive"));
        let key = row["key"].as_str().unwrap();
        apply(&mut st, key, 1);
        assert_eq!(st.cfg.general.dock_rules["demo.exe"], 1);
        st.wins.clear();
        st.pick_rule = false;
        apply(&mut st, key, 0);
        assert!(st.cfg.general.dock_rules.is_empty());
        assert!(action(&st, key, 2).is_none());
    }
    #[test]
    fn luma_settings_hidden_entries_keep_their_identity_and_do_not_send_paths() {
        let mut st = state();
        st.cfg.for_preview();
        st.cfg.bar.hidden_apps = vec![r"C:\ExampleDirectory\First.exe".into(), r"C:\ExampleDirectory\Second.exe".into()];
        st.cfg.search.hidden = st.cfg.bar.hidden_apps.clone();
        st.cfg.search.all_apps = true;
        assert!(!snapshot(&st).contains("ExampleDirectory"));
        let restore = rows(&st).into_iter().filter(|r| r["kind"] == "button" && r["label"] == "First").map(|r| r["key"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(restore.len(), 2);
        apply(&mut st, &restore[0], 0);
        assert!(action(&st, &restore[0], 0).is_none());
        assert_eq!(st.cfg.bar.hidden_apps.len(), 1);
        assert_eq!(st.cfg.search.hidden.len(), 2);
        apply(&mut st, &restore[1], 0);
        assert_eq!(st.cfg.search.hidden, st.cfg.bar.hidden_apps);
    }
}
