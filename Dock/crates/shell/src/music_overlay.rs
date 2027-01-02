//! Native pure-Rust Direct2D/DirectComposition Dock Music Capsule, Floating Desktop Lyrics,
//! and Hover Padlock Unlock Chip. Uses ~2 MB extra RAM and zero GPU driver overhead.
use crate::state::State;
use crate::ui::g;
use smooth_compose::{Align, Bitmap, Gfx, Layer, TextStyle};
use smooth_core::color::{rgb, Color};
use smooth_core::lyrics;
use smooth_core::rect;
use smooth_platform::util::hwnd;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;
use windows::core::{w, Interface, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_MENU};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const CAPSULE_W: f32 = 264.0;
const CAPSULE_H: f32 = 40.0;
const LYRICS_H: f32 = 28.0;
const LYRICS_MIN_W: f32 = 120.0;
const LYRICS_MAX_W: f32 = 640.0;
const LYRICS_BOTTOM_GAP: f32 = 4.0;
const CHIP_SIZE: f32 = 24.0;
const EDGE_MARGIN: f32 = 8.0;
const GRACE_MS: u128 = 1500;

const MENU_PANEL: usize = 1001;
const MENU_FOCUS: usize = 1002;
const MENU_RESET_DOCK: usize = 1003;
const MENU_TOGGLE_LOCK: usize = 1004;
const MENU_RESET_GLOBAL: usize = 1005;
const MENU_SETTINGS: usize = 1006;

#[derive(Clone, Debug, PartialEq)]
pub enum MusicAction {
    TogglePlay,
    Prev,
    Next,
    VolumeStep(i32),
    OpenPanel,
    OpenFocus,
    OpenSettings,
    ResetDockPos,
    ResetGlobalPos,
    SetGlobalLocked(bool),
    SaveDockX(f32),
    SaveGlobalPos(Option<(f32, f32)>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Dock,
    Lyrics,
    Chip,
}

#[derive(Default)]
struct SharedInput {
    queue: VecDeque<MusicAction>,
    dock_hwnd: isize,
    lyrics_hwnd: isize,
    chip_hwnd: isize,
    dock_hover: bool,
    lyrics_hover: bool,
    chip_hover: bool,
    dragging: Option<Role>,
    drag_moved: bool,
    drag_cursor: (i32, i32),
    drag_win: (i32, i32),
    drag_y: i32,
    drag_min_x: i32,
    drag_max_x: i32,
    drag_scale: f32,
    mon_rect: (i32, i32, i32, i32),
    cur_w_dip: f32,
    cur_h_dip: f32,
    paused_circle: bool,
    global_locked: bool,
    lyrics_click_through: bool,
    menu_open: bool,
    dirty: bool,
}

fn lyrics_click_through_state(
    locked_pref: bool,
    fullscreen: bool,
    over_lyrics: bool,
    alt_held: bool,
    menu_open: bool,
    dragging_lyrics: bool,
) -> (bool, bool) {
    let locked = locked_pref || fullscreen;
    let want_bypass = locked && !fullscreen && ((over_lyrics && alt_held) || menu_open || dragging_lyrics);
    let click_through = locked && !want_bypass;
    (want_bypass, click_through)
}

thread_local! {
    static INPUT: RefCell<SharedInput> = RefCell::new(SharedInput::default());
}

static REG: OnceLock<()> = OnceLock::new();

fn register_class() {
    REG.get_or_init(|| unsafe {
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wnd_proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: w!("LumaMusicOverlay"),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

fn push(action: MusicAction) {
    INPUT.with(|i| {
        let mut s = i.borrow_mut();
        s.queue.push_back(action);
        s.dirty = true;
    });
}

pub fn take_dirty() -> bool {
    INPUT.with(|i| {
        let mut s = i.borrow_mut();
        std::mem::replace(&mut s.dirty, false)
    })
}

pub fn drain_actions() -> Vec<MusicAction> {
    INPUT.with(|i| i.borrow_mut().queue.drain(..).collect())
}

fn role_of(h: isize) -> Option<Role> {
    INPUT.with(|i| {
        let s = i.borrow();
        if h == s.dock_hwnd {
            Some(Role::Dock)
        } else if h == s.lyrics_hwnd {
            Some(Role::Lyrics)
        } else if h == s.chip_hwnd {
            Some(Role::Chip)
        } else {
            None
        }
    })
}

fn show_popup_menu(h: HWND, locked: bool, is_dock: bool) {
    INPUT.with(|i| i.borrow_mut().menu_open = true);
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            INPUT.with(|i| i.borrow_mut().menu_open = false);
            return;
        };
        let add = |id: usize, text: &str, checked: bool| {
            let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, flags, id, &HSTRING::from(text));
        };
        if is_dock {
            add(MENU_PANEL, "打开 3D 歌词大卡片", false);
            add(MENU_FOCUS, "打开 29 款光影专注模式", false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            add(MENU_RESET_DOCK, "音乐胶囊恢复默认左下位置", false);
            add(MENU_TOGGLE_LOCK, "锁定桌面歌词位置（鼠标穿透）", locked);
            add(MENU_RESET_GLOBAL, "桌面歌词归位到底部正中", false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            add(MENU_SETTINGS, "Melos 高级歌词与外观设置", false);
        } else {
            add(MENU_TOGGLE_LOCK, if locked { "取消锁定（允许拖动与右键）" } else { "锁定位置并开启鼠标穿透" }, locked);
            add(MENU_RESET_GLOBAL, "归位到底部正中", false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            add(MENU_PANEL, "打开 3D 歌词大卡片", false);
            add(MENU_FOCUS, "打开 29 款光影专注模式", false);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
            add(MENU_SETTINGS, "Melos 高级歌词与外观设置", false);
        }
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(h);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, None, h, None).0 as usize;
        let _ = DestroyMenu(menu);
        match cmd {
            MENU_PANEL => push(MusicAction::OpenPanel),
            MENU_FOCUS => push(MusicAction::OpenFocus),
            MENU_RESET_DOCK => push(MusicAction::ResetDockPos),
            MENU_TOGGLE_LOCK => push(MusicAction::SetGlobalLocked(!locked)),
            MENU_RESET_GLOBAL => push(MusicAction::ResetGlobalPos),
            MENU_SETTINGS => push(MusicAction::OpenSettings),
            _ => {}
        }
    }
    INPUT.with(|i| i.borrow_mut().menu_open = false);
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let me = h.0 as isize;
    let Some(role) = role_of(me) else { return unsafe { DefWindowProcW(h, msg, w, l) } };
    unsafe {
        match msg {
            WM_NCHITTEST => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(HTTRANSPARENT as isize);
                }
                return DefWindowProcW(h, msg, w, l);
            }
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(0);
                }
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                let mut drag_pos = None;
                INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    match role {
                        Role::Dock if !s.dock_hover => {
                            s.dock_hover = true;
                            s.dirty = true;
                        }
                        Role::Lyrics if !s.lyrics_hover => {
                            s.lyrics_hover = true;
                            s.dirty = true;
                        }
                        Role::Chip if !s.chip_hover => {
                            s.chip_hover = true;
                            s.dirty = true;
                        }
                        _ => {}
                    }
                    if s.dragging == Some(role) {
                        let mut pt = POINT::default();
                        if GetCursorPos(&mut pt).is_ok() {
                            let dx = pt.x - s.drag_cursor.0;
                            let dy = pt.y - s.drag_cursor.1;
                            if !s.drag_moved && dx.abs().max(dy.abs()) >= (5.0 * s.drag_scale.max(1.0)) as i32 {
                                s.drag_moved = true;
                            }
                            if s.drag_moved {
                                let nx = (s.drag_win.0 + dx).clamp(s.drag_min_x, s.drag_max_x);
                                let ny = if role == Role::Dock { s.drag_y } else { s.drag_win.1 + dy };
                                drag_pos = Some((nx, ny));
                            }
                        }
                    }
                });
                if let Some((nx, ny)) = drag_pos {
                    let _ = SetWindowPos(h, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING);
                }
                return LRESULT(0);
            }
            0x02A3 /* WM_MOUSELEAVE */ => {
                INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    match role {
                        Role::Dock if s.dock_hover => {
                            s.dock_hover = false;
                            s.dirty = true;
                        }
                        Role::Lyrics if s.lyrics_hover => {
                            s.lyrics_hover = false;
                            s.dirty = true;
                        }
                        Role::Chip if s.chip_hover => {
                            s.chip_hover = false;
                            s.dirty = true;
                        }
                        _ => {}
                    }
                });
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(0);
                }
                if role == Role::Chip {
                    push(MusicAction::SetGlobalLocked(false));
                    return LRESULT(0);
                }
                let mut pt = POINT::default();
                let mut rc = RECT::default();
                if GetCursorPos(&mut pt).is_ok() && GetWindowRect(h, &mut rc).is_ok() {
                    INPUT.with(|i| {
                        let mut s = i.borrow_mut();
                        s.dragging = Some(role);
                        s.drag_moved = false;
                        s.drag_cursor = (pt.x, pt.y);
                        s.drag_win = (rc.left, rc.top);
                        let w_px = (rc.right - rc.left).max(1);
                        let pad = (EDGE_MARGIN * s.drag_scale).round() as i32;
                        s.drag_min_x = s.mon_rect.0 + pad;
                        s.drag_max_x = (s.mon_rect.0 + s.mon_rect.2 - w_px - pad).max(s.drag_min_x);
                    });
                    let _ = SetCapture(h);
                }
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(0);
                }
                push(MusicAction::OpenPanel);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let mut commit = None;
                let mut click_role = None;
                let (x, _y) = ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32);
                INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    if s.dragging == Some(role) {
                        s.dragging = None;
                        if s.drag_moved {
                            let mut rc = RECT::default();
                            if GetWindowRect(h, &mut rc).is_ok() {
                                commit = Some((rc, s.mon_rect, s.drag_scale, s.cur_w_dip, s.cur_h_dip));
                            }
                        } else {
                            click_role = Some((role, s.paused_circle, s.drag_scale, x));
                        }
                    }
                });
                let _ = ReleaseCapture();
                if let Some((rc, mon, scale, _w_dip, _h_dip)) = commit {
                    match role {
                        Role::Dock => {
                            let mon_w_dip = (mon.2 as f32 / scale).max(1.0);
                            let left_dip = (rc.left - mon.0) as f32 / scale;
                            // Anchor relative to the expanded capsule width so collapsing/expanding keeps the left disc stationary.
                            let ratio = ((left_dip + CAPSULE_W * 0.5) / mon_w_dip).clamp(0.0, 1.0);
                            push(MusicAction::SaveDockX(ratio));
                        }
                        Role::Lyrics => {
                            let w_px = (rc.right - rc.left).max(1);
                            let h_px = (rc.bottom - rc.top).max(1);
                            let cx = rc.left + w_px / 2;
                            let pcx = mon.0 + mon.2 / 2;
                            let dist_bot = (mon.1 + mon.3) - rc.bottom;
                            if (cx - pcx).abs() as f32 <= 18.0 * scale && dist_bot as f32 >= -8.0 * scale && dist_bot as f32 <= 48.0 * scale {
                                push(MusicAction::SaveGlobalPos(None));
                            } else {
                                let max_x = (mon.2 - w_px).max(1) as f32;
                                let max_y = (mon.3 - h_px).max(1) as f32;
                                let nx = ((rc.left - mon.0) as f32 / max_x).clamp(0.0, 1.0);
                                let ny = ((rc.top - mon.1) as f32 / max_y).clamp(0.0, 1.0);
                                push(MusicAction::SaveGlobalPos(Some((nx, ny))));
                            }
                        }
                        Role::Chip => {}
                    }
                } else if let Some((Role::Dock, paused, scale, lx)) = click_role {
                    if paused {
                        push(MusicAction::TogglePlay);
                    } else {
                        let x_dip = lx as f32 / scale.max(0.5);
                        if x_dip >= 52.0 && x_dip < 92.0 {
                            push(MusicAction::Prev);
                        } else if x_dip >= 92.0 && x_dip < 132.0 {
                            push(MusicAction::TogglePlay);
                        } else if x_dip >= 132.0 && x_dip < 172.0 {
                            push(MusicAction::Next);
                        } else {
                            push(MusicAction::OpenPanel);
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(0);
                }
                let locked = INPUT.with(|i| i.borrow().global_locked);
                show_popup_menu(h, locked, role == Role::Dock);
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                if role == Role::Lyrics && INPUT.with(|i| i.borrow().lyrics_click_through) {
                    return LRESULT(0);
                }
                let delta = (w.0 >> 16) as i16 as i32;
                let shift = (GetAsyncKeyState(0x10) as u16 & 0x8000) != 0;
                if shift {
                    if delta > 0 {
                        push(MusicAction::Prev);
                    } else if delta < 0 {
                        push(MusicAction::Next);
                    }
                } else {
                    push(MusicAction::VolumeStep(if delta > 0 { 1 } else { -1 }));
                }
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    if s.dragging == Some(role) {
                        s.dragging = None;
                    }
                });
                return LRESULT(0);
            }
            _ => DefWindowProcW(h, msg, w, l),
        }
    }
}

struct CompWin {
    hwnd: isize,
    _target: DesktopWindowTarget,
    layer: Layer,
    visible: bool,
    placed: (i32, i32, i32, i32),
    click_through: bool,
}

impl CompWin {
    fn new(gfx: &Rc<Gfx>, role: Role) -> windows::core::Result<Self> {
        register_class();
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let h = unsafe { CreateWindowExW(ex, w!("LumaMusicOverlay"), w!(""), WS_POPUP, -10000, -10000, 10, 10, None, None, Some(GetModuleHandleW(None)?.into()), None)? };
        let interop: ICompositorDesktopInterop = gfx.compositor.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(h, true)? };
        let layer = gfx.layer()?;
        target.SetRoot(&layer.visual)?;
        let id = h.0 as isize;
        INPUT.with(|i| {
            let mut s = i.borrow_mut();
            match role {
                Role::Dock => s.dock_hwnd = id,
                Role::Lyrics => s.lyrics_hwnd = id,
                Role::Chip => s.chip_hwnd = id,
            }
        });
        Ok(Self { hwnd: id, _target: target, layer, visible: false, placed: (i32::MIN, 0, 0, 0), click_through: false })
    }

    fn set_click_through(&mut self, on: bool) {
        if self.click_through == on {
            return;
        }
        self.click_through = on;
        unsafe {
            let h = hwnd(self.hwnd);
            // DirectComposition popups use WS_EX_NOREDIRECTIONBITMAP; Windows DWM requires
            // WS_EX_LAYERED together with WS_EX_TRANSPARENT for true cross-process click-through.
            let mask = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            let next = if on { ex | mask } else { ex & !mask };
            SetWindowLongW(h, GWL_EXSTYLE, next as i32);
            if on && !smooth_platform::util::see_behind(self.hwnd) {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            }
            let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }

    fn place(&mut self, x: i32, y: i32, w: i32, h: i32, show: bool) {
        let wh = hwnd(self.hwnd);
        if !show {
            if self.visible {
                self.visible = false;
                unsafe {
                    let _ = ShowWindow(wh, SW_HIDE);
                }
            }
            return;
        }
        if self.placed != (x, y, w, h) {
            self.placed = (x, y, w, h);
            unsafe {
                let _ = SetWindowPos(wh, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOSENDCHANGING);
            }
            self.visible = true;
        } else if !self.visible {
            self.visible = true;
            unsafe {
                let _ = ShowWindow(wh, SW_SHOWNOACTIVATE);
            }
        }
    }
}

impl Drop for CompWin {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(hwnd(self.hwnd));
        }
    }
}

pub struct MusicOverlay {
    dock: Option<CompWin>,
    lyrics: Option<CompWin>,
    chip: Option<CompWin>,
    last_playing_at: Option<Instant>,
    cover_angle: f32,
    expand_t: f32,
    last_target: f32,
    expand_initialized: bool,
    alt_bypass: bool,
    last_lock_hover: Option<Instant>,
    last_tick: Instant,
    last_lyrics_key: String,
    last_dock_key: String,
}

impl Default for MusicOverlay {
    fn default() -> Self {
        Self {
            dock: None,
            lyrics: None,
            chip: None,
            last_playing_at: None,
            cover_angle: 0.0,
            expand_t: 0.0,
            last_target: 0.0,
            expand_initialized: false,
            alt_bypass: false,
            last_lock_hover: None,
            last_tick: Instant::now(),
            last_lyrics_key: String::new(),
            last_dock_key: String::new(),
        }
    }
}

impl MusicOverlay {
    pub fn any_visible(&self) -> bool {
        self.dock.as_ref().is_some_and(|w| w.visible) || self.lyrics.as_ref().is_some_and(|w| w.visible)
    }

    pub fn is_animating(&self) -> bool {
        self.dock.as_ref().is_some_and(|w| w.visible) && (self.expand_t - self.last_target).abs() > 0.003
    }

    pub fn dock_physical_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let d = self.dock.as_ref()?;
        if d.visible {
            let mut rc = RECT::default();
            if unsafe { GetWindowRect(hwnd(d.hwnd), &mut rc) }.is_ok() && rc.right > rc.left && rc.bottom > rc.top {
                return Some((rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top));
            }
        }
        if d.placed.2 > 10 && d.placed.3 > 10 {
            Some(d.placed)
        } else {
            None
        }
    }

    pub fn hide_all(&mut self) {
        self.expand_initialized = false;
        if let Some(d) = &mut self.dock {
            d.place(0, 0, 1, 1, false);
        }
        if let Some(l) = &mut self.lyrics {
            l.place(0, 0, 1, 1, false);
        }
        if let Some(c) = &mut self.chip {
            c.place(0, 0, 1, 1, false);
        }
    }

    fn ensure(&mut self, gfx: &Rc<Gfx>) {
        if self.dock.is_none() {
            self.dock = CompWin::new(gfx, Role::Dock).ok();
        }
        if self.lyrics.is_none() {
            self.lyrics = CompWin::new(gfx, Role::Lyrics).ok();
        }
        if self.chip.is_none() {
            self.chip = CompWin::new(gfx, Role::Chip).ok();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        gfx: &Rc<Gfx>,
        st: &State,
        mon: (i32, i32, i32, i32),
        scale: f32,
        slot_left_dip: f32,
        slot_right_dip: f32,
        bottom_dip: f32,
        dock_visible: bool,
        maximized: bool,
        fullscreen: bool,
    ) {
        let g = &st.cfg.general;
        if !g.music_enabled || !crate::installed() {
            self.hide_all();
            return;
        }
        let Some(track) = st.track.as_ref().filter(|t| !t.title.trim().is_empty()) else {
            self.last_playing_at = None;
            self.hide_all();
            return;
        };
        let now_inst = Instant::now();
        let dt = (now_inst - self.last_tick).as_secs_f32().clamp(0.0, 0.25);
        self.last_tick = now_inst;
        if track.playing {
            self.last_playing_at = Some(now_inst);
            self.cover_angle = (self.cover_angle + dt * 36.0) % 360.0;
        }
        let in_grace = self.last_playing_at.is_some_and(|t| t.elapsed().as_millis() < GRACE_MS);
        let active_playing = track.playing || in_grace;

        self.ensure(gfx);
        let mon_w_dip = mon.2 as f32 / scale;
        let dark = st.pal.dark;
        let cover_bmp: Option<Rc<Bitmap>> = st.cover.as_ref().map(|c| c.1.clone());

        let (lyric_text, lyric_prog) = match st.lyrics.as_deref().and_then(|l| lyrics::progress_at(l, track.now())) {
            Some((line, prog)) if !line.text.trim().is_empty() => (line.text.clone(), prog),
            _ => {
                let fallback = if track.artist.trim().is_empty() { track.title.clone() } else { format!("{} · {}", track.title, track.artist) };
                (fallback, 1.0)
            }
        };

        let (dock_hover, lyrics_hover, chip_hover, dragging_role, menu_open) = INPUT.with(|i| {
            let mut s = i.borrow_mut();
            s.drag_scale = scale;
            s.mon_rect = mon;
            s.global_locked = g.music_global_locked;
            (s.dock_hover, s.lyrics_hover, s.chip_hover, s.dragging, s.menu_open)
        });

        // --- 1. Dock Music Capsule (unified 32x32 disc, left-anchored, smooth retract/expand) ---
        if let Some(dock_win) = &mut self.dock {
            let target = if active_playing { 1.0_f32 } else { 0.0_f32 };
            self.last_target = target;
            if !self.expand_initialized {
                self.expand_t = target;
                self.expand_initialized = true;
            } else if (self.expand_t - target).abs() > 0.003 {
                let alpha = 1.0 - (-dt * 14.0).exp();
                self.expand_t += (target - self.expand_t) * alpha;
                if (self.expand_t - target).abs() <= 0.003 {
                    self.expand_t = target;
                }
            }
            let settling = (self.expand_t - target).abs() > 0.003;
            let paused_settled = !active_playing && self.expand_t < 0.08;
            let avail = (slot_right_dip - slot_left_dip).max(0.0);
            let show_dock = dock_visible && !fullscreen && (g.music_dock_x.is_some() || avail >= if paused_settled { CAPSULE_H } else { 120.0 });
            if !show_dock {
                dock_win.place(0, 0, 1, 1, false);
            } else {
                let expanded_w = CAPSULE_W.min(avail.max(180.0));
                let w_dip = CAPSULE_H + (expanded_w - CAPSULE_H) * self.expand_t;
                // Keep transparent surface fixed during transition for zero SetWindowPos jitter; shrink to 40x40 once settled.
                let surface_w_dip = if self.expand_t > 0.003 || settling { expanded_w } else { CAPSULE_H };
                let h_dip = CAPSULE_H;
                let left_dip = match g.music_dock_x {
                    Some(ratio) => (ratio * mon_w_dip - CAPSULE_W * 0.5).clamp(EDGE_MARGIN, (mon_w_dip - expanded_w - EDGE_MARGIN).max(EDGE_MARGIN)),
                    None => slot_left_dip,
                };
                let x = mon.0 + (left_dip * scale).round() as i32;
                let y = mon.1 + ((bottom_dip - h_dip) * scale).round() as i32;
                let w_px = (surface_w_dip * scale).round().max(1.0) as i32;
                let h_px = (h_dip * scale).round().max(1.0) as i32;

                INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    s.paused_circle = !active_playing && self.expand_t < 0.2;
                    s.drag_y = y;
                    if s.dragging != Some(Role::Dock) {
                        s.cur_w_dip = surface_w_dip;
                        s.cur_h_dip = h_dip;
                    }
                });

                let key = format!(
                    "{}|{}|{}|{dark}|{dock_hover}|{}|{}|{lyric_text}|{:.2}|{:?}|{}",
                    (self.expand_t * 1000.0) as i32,
                    w_px,
                    paused_settled,
                    cover_bmp.is_some(),
                    (self.cover_angle / 2.0) as i32,
                    lyric_prog,
                    st.levels.map(|v| (v * 20.0) as i32),
                    track.playing
                );
                if key != self.last_dock_key || dock_win.layer.stale() {
                    self.last_dock_key = key;
                    let t = self.expand_t;
                    let angle = self.cover_angle;
                    let levels = st.levels;
                    let playing = track.playing;
                    let exp_corner = (h_dip * 0.5).min(24.0) * st.cfg.look.corners / 100.0;
                    let corner = h_dip * 0.5 + (exp_corner - h_dip * 0.5) * t;
                    let _ = dock_win.layer.paint(surface_w_dip, h_dip, scale, |p| {
                        let pill = rect(0.0, 0.0, w_dip, h_dip);
                        let bg = if dark { rgb(0x161922).alpha(0.78) } else { rgb(0xf5f7fc).alpha(0.86) };
                        let rim = if dark { Color::WHITE.alpha(0.18) } else { rgb(0x141c2c).alpha(0.16) };
                        p.fill(pill, corner, bg);
                        p.stroke(pill, corner, 1.0, rim);

                        // Unified 32x32 album disc pinned identically at (4, 4) across playing, transitioning, and paused states.
                        let art = rect(4.0, 4.0, 32.0, 32.0);
                        if let Some(bmp) = &cover_bmp {
                            p.rotated(art.cx(), art.cy(), angle, |rp| rp.image(bmp, art, 16.0, 1.0));
                        } else {
                            p.fill(art, 16.0, if dark { Color::WHITE.alpha(0.12) } else { rgb(0x141c2c).alpha(0.10) });
                            p.icon(if paused_settled { g::PLAY } else { g::MUSIC }, art, 13.5, if dark { Color::WHITE } else { rgb(0x1e293b) });
                        }
                        if paused_settled && dock_hover {
                            p.circle(art.cx(), art.cy(), 16.0, rgb(0x0c1018).alpha(0.62));
                            p.icon(g::PLAY, art, 13.5, Color::WHITE);
                        }

                        // Right-side content slides & fades smoothly into the disc when retracting.
                        if w_dip > CAPSULE_H + 2.0 {
                            let ca = ((t - 0.12) / 0.88).clamp(0.0, 1.0);
                            p.clip(rect(40.0, 0.0, (w_dip - 40.0).max(0.0), h_dip));
                            if dock_hover && t > 0.35 {
                                let ink = if dark { Color::WHITE.alpha(ca) } else { rgb(0x141c2c).alpha(ca) };
                                p.icon(g::PREV, rect(52.0, 0.0, 40.0, h_dip), 13.0, ink);
                                p.icon(if playing { g::PAUSE } else { g::PLAY }, rect(92.0, 0.0, 40.0, h_dip), 14.0, ink);
                                p.icon(g::NEXT, rect(132.0, 0.0, 40.0, h_dip), 13.0, ink);
                            } else {
                                let text_r = rect(44.0, 0.0, expanded_w - 98.0, h_dip);
                                let base_ink = if dark { Color::WHITE.alpha(0.55 * ca) } else { rgb(0x141c2c).alpha(0.52 * ca) };
                                let st_base = TextStyle { size: 12.5, weight: 500, align: Align::Left, color: base_ink, wrap: false };
                                p.text(&lyric_text, text_r, st_base);
                                let lit_w = (p.measure(&lyric_text, 12.5, 600).min(text_r.w) * lyric_prog).max(0.0);
                                if lit_w > 0.5 {
                                    p.clip(rect(text_r.x, text_r.y, lit_w, text_r.h));
                                    let st_lit = TextStyle { size: 12.5, weight: 600, align: Align::Left, color: Color::WHITE.alpha(ca), wrap: false };
                                    if dark {
                                        p.text_gradient(&lyric_text, text_r, st_lit, &[(0.0, rgb(0x7cf7ff).alpha(ca)), (0.52, rgb(0x52b8ff).alpha(ca)), (1.0, rgb(0xa998ff).alpha(ca))]);
                                    } else {
                                        p.text(&lyric_text, text_r, TextStyle { color: rgb(0x0066cc).alpha(ca), ..st_lit });
                                    }
                                    p.unclip();
                                }
                            }
                            let bar_col = if dark { rgb(0x7cf7ff) } else { rgb(0x0078d4) };
                            let bars: [f32; 9] = [levels[4], levels[3], levels[2], levels[1], levels[0], levels[1], levels[2], levels[3], levels[4]];
                            let sx = expanded_w - 46.0;
                            for (i, &lv) in bars.iter().enumerate() {
                                let bh = (3.0 + lv.clamp(0.0, 1.0) * 16.0).round();
                                p.fill(rect(sx + i as f32 * 4.0, (h_dip - bh) * 0.5, 2.2, bh), 1.1, bar_col.alpha(0.85 * ca));
                            }
                            p.unclip();
                        }
                    });
                }
                if dragging_role != Some(Role::Dock) {
                    dock_win.place(x, y, w_px, h_px, true);
                }
            }
        }

        // --- 2. Floating Desktop Lyrics + Side Padlock Unlock Chip ---
        let allowed_lyrics = !dock_visible && ((maximized && !fullscreen) || (fullscreen && g.music_global_fullscreen));
        let show_lyrics = active_playing && g.music_global_lyrics && allowed_lyrics;
        if let Some(lw) = &mut self.lyrics {
            if !show_lyrics {
                let locked_now = g.music_global_locked || fullscreen;
                let release_capture = INPUT.with(|i| {
                    let mut s = i.borrow_mut();
                    s.lyrics_click_through = locked_now;
                    if s.dragging == Some(Role::Lyrics) {
                        s.dragging = None;
                        s.drag_moved = false;
                        true
                    } else {
                        false
                    }
                });
                if release_capture {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                }
                lw.set_click_through(locked_now);
                lw.place(0, 0, 1, 1, false);
                if let Some(cw) = &mut self.chip {
                    cw.place(0, 0, 1, 1, false);
                }
                return;
            }

            let text_w = gfx.shared.measure(&lyric_text, 15.0, 600, None).0;
            let w_dip = (text_w + 28.0).clamp(LYRICS_MIN_W, LYRICS_MAX_W);
            let h_dip = LYRICS_H;
            let w_px = (w_dip * scale).round().max(1.0) as i32;
            let h_px = (h_dip * scale).round().max(1.0) as i32;

            let (x, y) = match g.music_global_pos {
                Some((nx, ny)) => {
                    let max_x = (mon.2 - w_px).max(0) as f32;
                    let max_y = (mon.3 - h_px).max(0) as f32;
                    (mon.0 + (nx.clamp(0.0, 1.0) * max_x).round() as i32, mon.1 + (ny.clamp(0.0, 1.0) * max_y).round() as i32)
                }
                None => (mon.0 + (mon.2 - w_px) / 2, mon.1 + mon.3 - h_px - (LYRICS_BOTTOM_GAP * scale).round() as i32),
            };

            let mut cur_pt = POINT::default();
            let over_lyrics = unsafe { GetCursorPos(&mut cur_pt).is_ok() } && cur_pt.x >= x && cur_pt.x <= x + w_px && cur_pt.y >= y && cur_pt.y <= y + h_px;
            let alt_held = unsafe { (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
            let locked = g.music_global_locked || fullscreen;
            let (want_bypass, click_through) = lyrics_click_through_state(
                g.music_global_locked,
                fullscreen,
                over_lyrics,
                alt_held,
                menu_open,
                dragging_role == Some(Role::Lyrics),
            );
            self.alt_bypass = want_bypass;
            let release_capture = INPUT.with(|i| {
                let mut s = i.borrow_mut();
                s.lyrics_click_through = click_through;
                if click_through && s.dragging == Some(Role::Lyrics) {
                    s.dragging = None;
                    s.drag_moved = false;
                    true
                } else {
                    false
                }
            });
            if release_capture {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            lw.set_click_through(click_through);

            let faded = locked && !want_bypass && over_lyrics && g.music_global_hover_fade;
            let show_plate = (!locked && (lyrics_hover || dragging_role == Some(Role::Lyrics))) || want_bypass;
            let alpha_mul = if faded { 0.14 } else { 1.0 };

            let key = format!("{lyric_text}|{lyric_prog:.2}|{w_px}|{show_plate}|{faded}");
            if key != self.last_lyrics_key || lw.layer.stale() {
                self.last_lyrics_key = key;
                let _ = lw.layer.paint(w_dip, h_dip, scale, |p| {
                    let full = rect(0.0, 0.0, w_dip, h_dip);
                    if show_plate {
                        p.fill(full, 10.0, rgb(0x121620).alpha(0.50));
                        p.stroke(full, 10.0, 1.0, Color::WHITE.alpha(0.22));
                    } else if !locked || want_bypass {
                        // Near-invisible hit target so unlocked desktop lyrics stay easy to drag.
                        p.fill(full, 0.0, Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 / 255.0 });
                    }
                    let tw = p.measure(&lyric_text, 15.0, 600).min(w_dip - 24.0);
                    let tr = rect(((w_dip - tw) * 0.5).max(12.0), 0.0, tw, h_dip);
                    let shadow_st = TextStyle { size: 15.0, weight: 600, align: Align::Left, color: rgb(0x000000).alpha(0.86 * alpha_mul), wrap: false };
                    p.text(&lyric_text, tr.offset(0.0, 1.0), shadow_st);
                    p.text(&lyric_text, tr.offset(0.8, 0.8), shadow_st);
                    p.text(&lyric_text, tr.offset(-0.6, 0.4), shadow_st);
                    let base_st = TextStyle { size: 15.0, weight: 600, align: Align::Left, color: rgb(0xf3f7ff).alpha(0.92 * alpha_mul), wrap: false };
                    p.text(&lyric_text, tr, base_st);
                    let lit_w = (tw * lyric_prog).max(0.0);
                    if lit_w > 0.5 {
                        p.clip(rect(tr.x, tr.y, lit_w, tr.h));
                        let lit_st = TextStyle { size: 15.0, weight: 600, align: Align::Left, color: Color::WHITE.alpha(alpha_mul), wrap: false };
                        p.text_gradient(&lyric_text, tr, lit_st, &[(0.0, rgb(0x7cf7ff).alpha(alpha_mul)), (0.52, rgb(0x52b8ff).alpha(alpha_mul)), (1.0, rgb(0xa998ff).alpha(alpha_mul))]);
                        p.unclip();
                    }
                });
            }
            if dragging_role != Some(Role::Lyrics) {
                lw.place(x, y, w_px, h_px, true);
            }
            INPUT.with(|i| {
                let mut s = i.borrow_mut();
                if s.dragging != Some(Role::Lyrics) {
                    s.cur_w_dip = w_dip;
                    s.cur_h_dip = h_dip;
                }
            });

            // Side padlock unlock chip (hidden in true fullscreen).
            if let Some(cw) = &mut self.chip {
                let chip_px = (CHIP_SIZE * scale).round().max(1.0) as i32;
                let gap_px = (6.0 * scale).round().max(2.0) as i32;
                let mut cx = x + w_px + gap_px;
                if cx + chip_px > mon.0 + mon.2 - 4 {
                    cx = (x - chip_px - gap_px).max(mon.0 + 4);
                }
                let cy = y + (h_px - chip_px) / 2;
                let over_chip = cw.visible && cur_pt.x >= cx - 4 && cur_pt.x <= cx + chip_px + 4 && cur_pt.y >= cy - 4 && cur_pt.y <= cy + chip_px + 4;
                if locked && !fullscreen && (over_lyrics || over_chip || chip_hover || menu_open) {
                    self.last_lock_hover = Some(now_inst);
                    let _ = cw.layer.paint(CHIP_SIZE, CHIP_SIZE, scale, |p| {
                        let full = rect(0.0, 0.0, CHIP_SIZE, CHIP_SIZE);
                        p.fill(full, CHIP_SIZE * 0.5, rgb(0x141923).alpha(0.84));
                        p.stroke(full, CHIP_SIZE * 0.5, 1.0, Color::WHITE.alpha(0.28));
                        p.icon(g::LOCK, full, 11.5, rgb(0xf2f6ff));
                    });
                    cw.place(cx, cy, chip_px, chip_px, true);
                } else if !locked || fullscreen || self.last_lock_hover.is_none_or(|t| t.elapsed().as_millis() >= 450) {
                    cw.place(0, 0, 1, 1, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::lyrics_click_through_state;

    #[test]
    fn luma_locked_lyrics_click_through_rules() {
        // Locked in maximized mode without Alt: strictly click-through.
        assert_eq!(lyrics_click_through_state(true, false, true, false, false, false), (false, true));
        // Locked in maximized mode with Alt held over lyrics: temporary bypass.
        assert_eq!(lyrics_click_through_state(true, false, true, true, false, false), (true, false));
        // True fullscreen: ALWAYS click-through, even if unlocked or Alt held.
        assert_eq!(lyrics_click_through_state(false, true, true, true, false, false), (false, true));
        // Entering true fullscreen while dragging immediately revokes bypass.
        assert_eq!(lyrics_click_through_state(true, true, true, true, true, true), (false, true));
        // Unlocked in maximized mode: interactive.
        assert_eq!(lyrics_click_through_state(false, false, false, false, false, false), (false, false));
    }
}
