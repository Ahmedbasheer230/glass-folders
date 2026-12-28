use crate::actions::{post_action, AppAction};
use crate::config::{CardScale, FolderConfig, GlassStyle, GridLayout};
use crate::desktop::{
    pin_to_desktop, snap_position, work_area_for_point, CardHit, CardMetrics, ResizeHandle,
};
use crate::glass::{GlassSurface, GraphicsContext};
use crate::icons::{launch_target, open_file_location, IconCache};
use crate::popup_window::extract_dropped_paths;
use crate::renderer::{
    build_preblurred_wallpaper, render_folder, BackdropContext, FolderRenderState,
};
use crate::wallpaper::create_d2d_wallpaper_bitmap;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW, RegisterClassW,
    SetCursor, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TrackPopupMenu,
    GWLP_USERDATA, HWND_BOTTOM, IDC_ARROW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, MF_CHECKED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SW_SHOWNOACTIVATE, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN, WINDOWPOS, WM_DPICHANGED,
    WM_DROPFILES, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WM_WINDOWPOSCHANGING, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_POPUP,
};

const TIMER_LONG_PRESS: usize = 1;
const TIMER_ANIM: usize = 2;

struct SnapGlide {
    start_pos: (i32, i32),
    target_pos: (i32, i32),
    started_at: Instant,
    duration_secs: f32,
}

struct FolderInner {
    faded: bool,
    editing: bool,
    velocity: Vec<f32>,
    hwnd: HWND,
    gfx: Rc<GraphicsContext>,
    surface: GlassSurface,
    wallpaper_bmp: Option<ID2D1Bitmap1>,
    blurred_bmp: Option<ID2D1Bitmap1>,
    blurred_radius: f32,
    wallpaper_mon_rect: RECT,
    wallpaper_downscale: f32,
    wallpaper_gen: u64,
    icons: IconCache,
    folder: FolderConfig,
    other_folders: Vec<(String, String)>,
    scale: CardScale,
    snap_grid: i32,
    locked: bool,
    style: GlassStyle,
    metrics: CardMetrics,
    dpi_scale: f32,
    render_state: FolderRenderState,
    tracking_mouse: bool,
    mouse_down: bool,
    is_dragging: bool,
    long_press_triggered: bool,
    drag_start_screen: POINT,
    win_start_pos: (i32, i32),
    pressed_hit: Option<CardHit>,
    resize_handle: Option<ResizeHandle>,
    resize_start_size: (f32, f32),
    anim_running: bool,
    pulse_phase: f32,
    snap_glide: Option<SnapGlide>,
}

impl FolderInner {
    fn ensure_wallpaper(&mut self, rc: RECT) {
        let mon = crate::wallpaper::monitor_rect_for_point(
            (rc.left + rc.right) / 2,
            (rc.top + rc.bottom) / 2,
        );
        let cur_gen = self.gfx.wallpaper_gen();
        let need_raw = self.wallpaper_gen != cur_gen || self.wallpaper_mon_rect != mon;
        if need_raw {
            self.wallpaper_mon_rect = mon;
            self.wallpaper_bmp = None;
            self.blurred_bmp = None;
            let ctx = &self.surface.d2d_ctx;
            if let Some((bmp, mon, ds)) = self.gfx.with_wallpaper(mon, |wp| {
                (
                    create_d2d_wallpaper_bitmap(ctx, wp),
                    wp.monitor_rect,
                    wp.downscale,
                )
            }) {
                self.wallpaper_bmp = bmp;
                self.wallpaper_mon_rect = mon;
                self.wallpaper_downscale = ds;
                self.blurred_bmp = None;
            }
            self.wallpaper_gen = cur_gen;
        }
        let target_blur = self.style.blur_radius;
        if self.blurred_bmp.is_none() || (self.blurred_radius - target_blur).abs() > 0.25 {
            if let Some(ref raw) = self.wallpaper_bmp {
                self.blurred_bmp = build_preblurred_wallpaper(
                    &self.surface.d2d_ctx,
                    raw,
                    target_blur,
                    self.dpi_scale,
                    self.wallpaper_downscale,
                );
                self.blurred_radius = target_blur;
            }
        }
    }

    fn start_anim(&mut self) {
        if !self.anim_running {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, 16, None);
            }
            self.anim_running = true;
        }
    }

    fn stop_anim(&mut self) {
        if self.anim_running {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.anim_running = false;
        }
    }

    fn step_animations(&mut self) -> bool {
        let cap = self.metrics.capacity();
        if self.render_state.slot_hover.len() != cap {
            self.render_state.slot_hover.resize(cap, 0.0);
        }
        if self.render_state.slot_press.len() != cap {
            self.render_state.slot_press.resize(cap, 0.0);
        }

        let mut keep_running = false;

        for i in 0..cap {
            let h_target =
                if self.render_state.hovered_slot == Some(i) && !self.render_state.resize_mode {
                    1.0
                } else {
                    0.0
                };
            let h_cur = self.render_state.slot_hover[i];
            self.velocity.resize(cap, 0.0);
            self.velocity[i] = 0.61 * self.velocity[i] + 0.19 * (h_target - h_cur);
            let h_next = h_cur + self.velocity[i];
            if (h_target - h_next).abs() > 0.008 || self.velocity[i].abs() > 0.008 {
                self.render_state.slot_hover[i] = h_next;
                keep_running = true;
            } else {
                self.velocity[i] = 0.0;
                self.render_state.slot_hover[i] = h_target;
            }

            let p_target =
                if self.render_state.pressed_slot == Some(i) && !self.render_state.resize_mode {
                    1.0
                } else {
                    0.0
                };
            let p_cur = self.render_state.slot_press[i];
            let p_next = p_cur + (p_target - p_cur) * 0.40;
            if (p_target - p_next).abs() > 0.008 {
                self.render_state.slot_press[i] = p_next;
                keep_running = true;
            } else {
                self.render_state.slot_press[i] = p_target;
            }
        }

        // Smooth hover tooltip fade
        let has_hover_tip =
            !self.render_state.resize_mode && self.render_state.hovered_slot.is_some();
        let tip_target = if has_hover_tip { 1.0 } else { 0.0 };
        let tip_next =
            self.render_state.tooltip_alpha + (tip_target - self.render_state.tooltip_alpha) * 0.24;
        if (tip_target - tip_next).abs() > 0.01 {
            self.render_state.tooltip_alpha = tip_next;
            keep_running = true;
        } else {
            self.render_state.tooltip_alpha = tip_target;
            if tip_target == 0.0 {
                self.render_state.tooltip_label = None;
            }
        }

        // Breathing glow in Resize Mode
        if self.render_state.resize_mode {
            self.pulse_phase = (self.pulse_phase + 0.09) % (std::f32::consts::TAU);
            self.render_state.resize_pulse = (self.pulse_phase.sin() + 1.0) * 0.5;
            keep_running = true;
        }

        // Smooth snap-to-grid glide animation
        if let Some(glide) = &self.snap_glide {
            let elapsed = glide.started_at.elapsed().as_secs_f32();
            let t = (elapsed / glide.duration_secs).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - t).powi(3);
            let gx =
                glide.start_pos.0 as f32 + (glide.target_pos.0 - glide.start_pos.0) as f32 * ease;
            let gy =
                glide.start_pos.1 as f32 + (glide.target_pos.1 - glide.start_pos.1) as f32 * ease;
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_BOTTOM,
                    gx.round() as i32,
                    gy.round() as i32,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            if t >= 1.0 {
                self.snap_glide = None;
            } else {
                keep_running = true;
            }
        }

        keep_running
    }

    fn redraw(&mut self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut rc);
        }
        self.ensure_wallpaper(rc);
        let light = self
            .gfx
            .with_wallpaper(self.wallpaper_mon_rect, |wp| wp.luminance(rc))
            .unwrap_or(0.3);
        let mut style = self.style;
        style.tint_opacity = (style.tint_opacity + 0.24 * (light - 0.38).max(0.0)).min(0.94);
        self.render_state.light_title = self
            .gfx
            .with_wallpaper(self.wallpaper_mon_rect, |wp| {
                wp.luminance(RECT {
                    top: rc.bottom - (26.0 * self.dpi_scale) as i32,
                    ..rc
                })
            })
            .unwrap_or(0.3)
            > 0.62;
        let backdrop = BackdropContext {
            d2d_factory: &self.gfx.d2d_factory,
            blurred_wallpaper: self.blurred_bmp.as_ref(),
            monitor_rect: self.wallpaper_mon_rect,
            downscale: self.wallpaper_downscale,
            window_pos_px: (rc.left, rc.top),
            dpi_scale: self.dpi_scale,
        };
        render_folder(
            &self.surface.d2d_ctx,
            &self.gfx.dwrite_factory,
            &backdrop,
            &mut self.icons,
            &self.folder,
            &self.metrics,
            style,
            &self.render_state,
        );
        self.surface.present();
    }

    fn apply_layout_and_resize(&mut self) {
        self.metrics =
            CardMetrics::compute_with_size(self.folder.grid, self.scale, self.folder.custom_size);
        let px_w = (self.metrics.total_w * self.dpi_scale).round() as i32;
        let px_h = (self.metrics.total_h * self.dpi_scale).round() as i32;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_BOTTOM,
                self.folder.x,
                self.folder.y,
                px_w,
                px_h,
                SWP_NOACTIVATE,
            );
        }
        let _ = self
            .surface
            .resize(px_w as u32, px_h as u32, self.dpi_scale);
        self.redraw();
    }

    fn enter_resize_mode(&mut self) {
        self.render_state.resize_mode = true;
        self.render_state.pressed_slot = None;
        self.render_state.hovered_slot = None;
        self.render_state.tooltip_alpha = 0.0;
        self.start_anim();
        self.redraw();
    }

    fn exit_resize_mode(&mut self) {
        self.render_state.resize_mode = false;
        self.render_state.is_resizing = false;
        self.render_state.active_handle = None;
        self.resize_handle = None;
        self.redraw();
    }
}

pub struct FolderWindow {
    pub hwnd: HWND,
    pub _folder_id: String,
    inner_ptr: *mut RefCell<FolderInner>,
}

impl FolderWindow {
    pub fn create(
        gfx: Rc<GraphicsContext>,
        folder: FolderConfig,
        other_folders: Vec<(String, String)>,
        scale: CardScale,
        snap_grid: i32,
        locked: bool,
        global_style: GlassStyle,
    ) -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("GlassFoldersCardWindow");
            let wc = WNDCLASSW {
                style: windows::Win32::UI::WindowsAndMessaging::CS_DBLCLKS,
                lpfnWndProc: Some(folder_wndproc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let metrics = CardMetrics::compute_with_size(folder.grid, scale, folder.custom_size);
            let mut folder = folder;
            let work = work_area_for_point(folder.x, folder.y);
            (folder.x, folder.y) = snap_position(
                folder.x,
                folder.y,
                metrics.total_w as i32,
                metrics.total_h as i32,
                1,
                work,
            );
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                class_name,
                w!("Glass Folder"),
                WS_POPUP,
                folder.x,
                folder.y,
                metrics.total_w as i32,
                metrics.total_h as i32,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;

            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            let dpi_scale = dpi / 96.0;
            let px_w = (metrics.total_w * dpi_scale).round() as i32;
            let px_h = (metrics.total_h * dpi_scale).round() as i32;
            (folder.x, folder.y) = snap_position(folder.x, folder.y, px_w, px_h, 1, work);

            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                folder.x,
                folder.y,
                px_w,
                px_h,
                SWP_NOACTIVATE,
            );
            pin_to_desktop(hwnd);
            DragAcceptFiles(hwnd, true);

            let effective_style = global_style.with_override(folder.style_override.as_ref());
            let surface = GlassSurface::new(&gfx, hwnd, dpi_scale).ok()?;

            let folder_id = folder.id.clone();
            let mut inner = FolderInner {
                faded: false,
                editing: false,
                velocity: vec![],
                hwnd,
                gfx,
                surface,
                wallpaper_bmp: None,
                blurred_bmp: None,
                blurred_radius: -1.0,
                wallpaper_mon_rect: RECT::default(),
                wallpaper_downscale: 0.5,
                wallpaper_gen: 0,
                icons: IconCache::new(),
                folder,
                other_folders,
                scale,
                snap_grid,
                locked,
                style: effective_style,
                metrics,
                dpi_scale,
                render_state: FolderRenderState::default(),
                tracking_mouse: false,
                mouse_down: false,
                is_dragging: false,
                long_press_triggered: false,
                drag_start_screen: POINT::default(),
                win_start_pos: (0, 0),
                pressed_hit: None,
                resize_handle: None,
                resize_start_size: (metrics.card_w, metrics.card_h),
                anim_running: false,
                pulse_phase: 0.0,
                snap_glide: None,
            };
            inner.redraw();

            let inner_ptr = Box::into_raw(Box::new(RefCell::new(inner)));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, inner_ptr as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

            Some(Self {
                hwnd,
                _folder_id: folder_id,
                inner_ptr,
            })
        }
    }

    pub fn fade(&self, fade: bool) {
        unsafe {
            if let Ok(mut st) = (*self.inner_ptr).try_borrow_mut() {
                if fade != st.faded {
                    st.faded = fade;
                    st.surface.fade(if fade { 0.16 } else { 1.0 });
                }
            }
        }
    }
    pub fn edit(&self, edit: bool, locked: bool) {
        unsafe {
            let mut st = (*self.inner_ptr).borrow_mut();
            st.editing = edit;
            st.locked = locked && !edit;
            if edit {
                st.enter_resize_mode()
            } else {
                st.exit_resize_mode()
            }
        }
    }
    pub fn sync(
        &self,
        folder: FolderConfig,
        other_folders: Vec<(String, String)>,
        scale: CardScale,
        snap_grid: i32,
        locked: bool,
        global_style: GlassStyle,
    ) {
        unsafe {
            if self.inner_ptr.is_null() {
                return;
            }
            let mut inner = (*self.inner_ptr).borrow_mut();
            let layout_changed = inner.folder.grid != folder.grid
                || inner.folder.custom_size != folder.custom_size
                || inner.scale != scale;
            let effective_style = global_style.with_override(folder.style_override.as_ref());
            // Timing changes don't alter the resting card. Avoid a GPU present
            // on every desktop card for every movement of a duration slider.
            let visual_changed = inner.style
                != GlassStyle {
                    motion: inner.style.motion,
                    open_on_click: inner.style.open_on_click,
                    ..effective_style
                }
                || inner.folder.title != folder.title
                || inner.folder.items != folder.items
                || inner.folder.directory != folder.directory;
            let (x, y) = (inner.folder.x, inner.folder.y);
            inner.folder = folder;
            inner.folder.x = x;
            inner.folder.y = y;
            inner.other_folders = other_folders;
            inner.scale = scale;
            inner.snap_grid = snap_grid;
            inner.locked = locked && !inner.editing;
            inner.style = effective_style;
            if layout_changed {
                inner.apply_layout_and_resize();
            } else if visual_changed {
                inner.redraw();
            }
        }
    }

    pub fn rect(&self) -> RECT {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut rc);
        }
        rc
    }

    pub fn destroy(self) {
        unsafe {
            if !self.hwnd.is_invalid() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe extern "system" fn folder_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<FolderInner>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;

    match msg {
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => return LRESULT(0),
        WM_WINDOWPOSCHANGING => {
            let wp = &mut *(lparam.0 as *mut WINDOWPOS);
            wp.hwndInsertAfter = HWND_BOTTOM;
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as f32;
            if new_dpi >= 96.0 {
                let Ok(mut inner) = cell.try_borrow_mut() else {
                    return LRESULT(0);
                };
                let suggested = &*(lparam.0 as *const RECT);
                inner.folder.x = suggested.left;
                inner.folder.y = suggested.top;
                inner.blurred_bmp = None;
                inner.dpi_scale = new_dpi / 96.0;
                inner.apply_layout_and_resize();
            }
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut ps = windows::Win32::Graphics::Gdi::PAINTSTRUCT::default();
            let _ = windows::Win32::Graphics::Gdi::BeginPaint(hwnd, &mut ps);
            let _ = windows::Win32::Graphics::Gdi::EndPaint(hwnd, &ps);
            if let Ok(mut inner) = cell.try_borrow_mut() {
                inner.redraw();
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_LONG_PRESS {
                let _ = KillTimer(hwnd, TIMER_LONG_PRESS);
                let mut inner = cell.borrow_mut();
                if inner.mouse_down && !inner.is_dragging && !inner.locked {
                    inner.long_press_triggered = true;
                    inner.enter_resize_mode();
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_ANIM {
                let mut inner = cell.borrow_mut();
                let keep = inner.step_animations();
                inner.redraw();
                if !keep {
                    inner.stop_anim();
                }
                return LRESULT(0);
            }
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                let mut inner = cell.borrow_mut();
                if inner.render_state.resize_mode {
                    if inner.editing {
                        post_action(AppAction::Tools(2005));
                    } else {
                        inner.exit_resize_mode();
                    }
                    return LRESULT(0);
                }
            }
        }
        WM_SETCURSOR => {
            if let Ok(inner) = cell.try_borrow() {
                if inner.render_state.resize_mode {
                    let cursor_id = match inner.render_state.active_handle {
                        Some(ResizeHandle::Right) => IDC_SIZEWE,
                        Some(ResizeHandle::Bottom) => IDC_SIZENS,
                        Some(ResizeHandle::BottomRight) => IDC_SIZENWSE,
                        None => IDC_ARROW,
                    };
                    if let Ok(cur) = LoadCursorW(None, cursor_id) {
                        SetCursor(cur);
                        return LRESULT(1);
                    }
                }
            }
        }
        WM_MOUSEMOVE => {
            let mut inner = cell.borrow_mut();
            if !inner.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
                inner.tracking_mouse = true;
            }

            let dip_x = (lparam.0 & 0xFFFF) as i16 as f32 / inner.dpi_scale;
            let dip_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / inner.dpi_scale;

            // Active live resizing of the folder card
            if let Some(handle) = inner.resize_handle {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let dx_dip = (pt.x - inner.drag_start_screen.x) as f32 / inner.dpi_scale;
                let dy_dip = (pt.y - inner.drag_start_screen.y) as f32 / inner.dpi_scale;

                let (mut nw, mut nh) = inner.resize_start_size;
                match handle {
                    ResizeHandle::Right => nw += dx_dip,
                    ResizeHandle::Bottom => nh += dy_dip,
                    ResizeHandle::BottomRight => {
                        nw += dx_dip;
                        nh += dy_dip;
                    }
                }
                nw = nw.clamp(68.0, 920.0).round();
                nh = nh.clamp(60.0, 680.0).round();

                let new_grid = CardMetrics::auto_grid_for_size(nw, nh);
                inner.folder.custom_size = Some((nw, nh));
                inner.folder.grid = new_grid;
                inner.render_state.is_resizing = true;
                inner.apply_layout_and_resize();
                return LRESULT(0);
            }

            // Hovering over resize handles in Resize Mode
            if inner.render_state.resize_mode && (!inner.mouse_down || !inner.editing) {
                let h = inner.metrics.hit_test_resize(dip_x, dip_y);
                if h != inner.render_state.active_handle {
                    inner.render_state.active_handle = h;
                    inner.redraw();
                }
                return LRESULT(0);
            }

            // Dragging the folder to reposition
            if inner.mouse_down && matches!(inner.pressed_hit, Some(CardHit::Item(_))) {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                if inner.is_dragging
                    || (pt.x - inner.drag_start_screen.x)
                        .abs()
                        .max((pt.y - inner.drag_start_screen.y).abs())
                        > 6
                {
                    let _ = KillTimer(hwnd, TIMER_LONG_PRESS);
                    inner.is_dragging = true;
                    if let Some(CardHit::Item(i)) = inner.pressed_hit {
                        inner.render_state.hovered_slot = Some(i);
                        inner.render_state.tooltip_label = Some("Move to folder".into());
                        inner.start_anim();
                    }
                    if let Ok(cur) =
                        LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_HAND)
                    {
                        SetCursor(cur);
                    }
                    return LRESULT(0);
                }
            }
            if inner.mouse_down
                && !inner.locked
                && !matches!(inner.pressed_hit, Some(CardHit::Item(_)))
            {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let dx = pt.x - inner.drag_start_screen.x;
                let dy = pt.y - inner.drag_start_screen.y;
                if inner.is_dragging || dx * dx + dy * dy > 36 {
                    let _ = KillTimer(hwnd, TIMER_LONG_PRESS);
                    inner.is_dragging = true;
                    inner.snap_glide = None;
                    inner.render_state.pressed_slot = None;
                    let nx = inner.win_start_pos.0 + dx;
                    let ny = inner.win_start_pos.1 + dy;
                    drop(inner);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_BOTTOM,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                    if let Ok(mut inner2) = cell.try_borrow_mut() {
                        inner2.redraw();
                    }
                    return LRESULT(0);
                }
            }

            let hit = inner
                .metrics
                .hit_test(dip_x, dip_y, inner.folder.items.len());
            let new_hover = match hit {
                CardHit::EmptySlot => (0..inner.metrics.capacity())
                    .find(|i| inner.metrics.slot_rect(*i).contains(dip_x, dip_y)),
                CardHit::Item(i) => Some(i),
                CardHit::Overflow => Some(inner.metrics.capacity() - 1),
                _ => None,
            };
            if new_hover != inner.render_state.hovered_slot {
                inner.render_state.hovered_slot = new_hover;
                if let Some(idx) = new_hover {
                    let cap = inner.metrics.capacity();
                    let has_ov = inner.metrics.has_overflow(inner.folder.items.len());
                    inner.render_state.tooltip_label = if has_ov && idx == cap - 1 {
                        Some(format!("+{} more", inner.folder.items.len() - (cap - 1)))
                    } else {
                        inner.folder.items.get(idx).map(|i| i.label.clone())
                    };
                }
                inner.start_anim();
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut inner = cell.borrow_mut();
            inner.tracking_mouse = false;
            if inner.render_state.hovered_slot.is_some()
                || inner.render_state.pressed_slot.is_some()
            {
                inner.render_state.hovered_slot = None;
                inner.render_state.pressed_slot = None;
                inner.start_anim();
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mut inner = cell.borrow_mut();
            let dip_x = (lparam.0 & 0xFFFF) as i16 as f32 / inner.dpi_scale;
            let dip_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / inner.dpi_scale;

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);

            // In Resize Mode: start dragging a handle, or exit resize mode if clicking elsewhere
            if inner.render_state.resize_mode {
                if let Some(handle) = inner.metrics.hit_test_resize(dip_x, dip_y) {
                    inner.resize_handle = Some(handle);
                    inner.render_state.active_handle = Some(handle);
                    inner.render_state.is_resizing = true;
                    inner.drag_start_screen = pt;
                    inner.resize_start_size = (inner.metrics.card_w, inner.metrics.card_h);
                    SetCapture(hwnd);
                    inner.redraw();
                    return LRESULT(0);
                } else if !inner.editing {
                    inner.exit_resize_mode();
                    return LRESULT(0);
                }
            }

            let hit = if inner.editing {
                CardHit::Background
            } else {
                inner
                    .metrics
                    .hit_test(dip_x, dip_y, inner.folder.items.len())
            };
            let mut rc = RECT::default();
            let _ = GetWindowRect(hwnd, &mut rc);

            inner.mouse_down = true;
            inner.is_dragging = false;
            inner.long_press_triggered = false;
            inner.snap_glide = None;
            inner.drag_start_screen = pt;
            inner.win_start_pos = (rc.left, rc.top);
            inner.pressed_hit = Some(hit);
            inner.render_state.pressed_slot = match hit {
                CardHit::Item(i) => Some(i),
                CardHit::Overflow => Some(inner.metrics.capacity() - 1),
                _ => None,
            };
            inner.start_anim();
            SetCapture(hwnd);
            if !inner.locked && !inner.editing {
                let _ = SetTimer(hwnd, TIMER_LONG_PRESS, 450, None);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = KillTimer(hwnd, TIMER_LONG_PRESS);
            let _ = ReleaseCapture();
            let mut inner = cell.borrow_mut();

            // Finish resizing handle drag & save new size + auto-grid
            if inner.resize_handle.is_some() {
                inner.resize_handle = None;
                inner.render_state.is_resizing = false;
                let fid = inner.folder.id.clone();
                let custom_size = inner.folder.custom_size;
                let grid = inner.folder.grid;
                inner.redraw();
                drop(inner);
                post_action(AppAction::ResizeFolder {
                    folder_id: fid,
                    custom_size,
                    grid,
                });
                return LRESULT(0);
            }

            let was_long_press = inner.long_press_triggered;
            inner.long_press_triggered = false;
            let was_dragging = inner.is_dragging;
            let hit = inner.pressed_hit.take();
            inner.mouse_down = false;
            inner.is_dragging = false;
            inner.render_state.pressed_slot = None;
            inner.start_anim();

            if was_long_press {
                return LRESULT(0);
            }

            if was_dragging {
                if let Some(CardHit::Item(i)) = hit {
                    inner.render_state.hovered_slot = None;
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    post_action(AppAction::DropIcon(inner.folder.id.clone(), i, pt.x, pt.y));
                    return LRESULT(0);
                }
                let snap_grid = inner.snap_grid;
                let fid = inner.folder.id.clone();
                let mut rc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rc);
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                let work = work_area_for_point(rc.left + w / 2, rc.top + h / 2);
                let (gx, gy) = snap_position(rc.left, rc.top, w, h, snap_grid, work);
                let neighbors = crate::APP.with(|app| {
                    app.try_borrow()
                        .ok()
                        .and_then(|b| {
                            b.as_ref().map(|a| {
                                a.folders
                                    .values()
                                    .filter(|f| f.hwnd != hwnd)
                                    .map(|f| f.rect())
                                    .collect::<Vec<_>>()
                            })
                        })
                        .unwrap_or_default()
                });
                let (mx, my) = magnet(rc, gx, gy, &neighbors);
                let (sx, sy) = snap_position(mx, my, w, h, 1, work);
                inner.folder.x = sx;
                inner.folder.y = sy;
                if sx != rc.left || sy != rc.top {
                    inner.snap_glide = Some(SnapGlide {
                        start_pos: (rc.left, rc.top),
                        target_pos: (sx, sy),
                        started_at: Instant::now(),
                        duration_secs: 0.14,
                    });
                    inner.start_anim();
                }
                drop(inner);
                post_action(AppAction::MoveFolder {
                    folder_id: fid,
                    x: sx,
                    y: sy,
                });
                return LRESULT(0);
            }

            if inner.style.open_on_click
                && !inner.editing
                && !inner.render_state.resize_mode
                && matches!(hit, Some(CardHit::Item(_) | CardHit::Background))
            {
                post_action(AppAction::OpenPopup(inner.folder.id.clone()));
                return LRESULT(0);
            }
            match hit {
                Some(CardHit::Item(idx)) => {
                    if let Some(item) = inner.folder.items.get(idx) {
                        let target = item.target.clone();
                        drop(inner);
                        launch_target(&target);
                    }
                }
                Some(CardHit::Overflow) | Some(CardHit::EmptySlot) => {
                    let fid = inner.folder.id.clone();
                    drop(inner);
                    post_action(AppAction::OpenPopup(fid));
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            {
                let st = cell.borrow();
                if ((lparam.0 >> 16) & 65535) as f32 >= st.metrics.card_h * st.dpi_scale {
                    post_action(AppAction::PromptRename(st.folder.id.clone()));
                    return LRESULT(0);
                }
            }
            let mut inner = cell.borrow_mut();
            if inner.render_state.resize_mode {
                if !inner.editing {
                    inner.exit_resize_mode();
                }
                return LRESULT(0);
            }
            let fid = inner.folder.id.clone();
            drop(inner);
            post_action(AppAction::OpenPopup(fid));
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (hit, fid, grid, other_folders, target_opt, is_resize_mode, has_custom_size) = {
                let mut inner = cell.borrow_mut();
                let was_resize = inner.render_state.resize_mode;
                if was_resize && !inner.editing {
                    inner.exit_resize_mode();
                }
                let dip_x = (lparam.0 & 0xFFFF) as i16 as f32 / inner.dpi_scale;
                let dip_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / inner.dpi_scale;
                let hit = inner
                    .metrics
                    .hit_test(dip_x, dip_y, inner.folder.items.len());
                let target = match hit {
                    CardHit::Item(i) => inner.folder.items.get(i).map(|it| it.target.clone()),
                    _ => None,
                };
                (
                    hit,
                    inner.folder.id.clone(),
                    inner.folder.grid,
                    inner.other_folders.clone(),
                    target,
                    was_resize,
                    inner.folder.custom_size.is_some(),
                )
            };
            let _ = is_resize_mode;

            let cmd = show_folder_context_menu(hwnd, hit, grid, &other_folders, has_custom_size);
            match cmd {
                10 => {
                    if let Some(t) = target_opt {
                        launch_target(&t);
                    }
                }
                11 => {
                    if let Some(t) = target_opt {
                        open_file_location(&t);
                    }
                }
                12 => {
                    if let CardHit::Item(idx) = hit {
                        post_action(AppAction::RemoveItem {
                            folder_id: fid,
                            item_index: idx,
                        });
                    }
                }
                20 => post_action(AppAction::OpenPopup(fid)),
                21 => post_action(AppAction::PromptAddApp(fid)),
                22 => post_action(AppAction::PromptAddFile(fid)),
                23 => post_action(AppAction::PromptRename(fid)),
                24 => {
                    cell.borrow_mut().enter_resize_mode();
                }
                25 => post_action(AppAction::ResizeFolder {
                    folder_id: fid,
                    custom_size: None,
                    grid: GridLayout::THREE_BY_THREE,
                }),
                30 => post_action(AppAction::SetFolderGrid {
                    folder_id: fid,
                    grid: GridLayout::TWO_BY_TWO,
                }),
                31 => post_action(AppAction::SetFolderGrid {
                    folder_id: fid,
                    grid: GridLayout::THREE_BY_THREE,
                }),
                32 => post_action(AppAction::SetFolderGrid {
                    folder_id: fid,
                    grid: GridLayout::TWO_BY_FOUR,
                }),
                33 => post_action(AppAction::SetFolderGrid {
                    folder_id: fid,
                    grid: GridLayout::FOUR_BY_TWO,
                }),
                40 => post_action(AppAction::OpenFolderOverrideSettings(fid)),
                41 => post_action(AppAction::OpenGlobalSettings),
                42 => post_action(AppAction::NewFolder(GridLayout::THREE_BY_THREE)),
                49 => post_action(AppAction::DeleteFolder(fid)),
                c if c >= 200 => {
                    if let CardHit::Item(idx) = hit {
                        if let Some((to_id, _)) = other_folders.get((c - 200) as usize) {
                            post_action(AppAction::MoveItemToFolder {
                                from_folder: fid,
                                item_index: idx,
                                to_folder: to_id.clone(),
                            });
                        }
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as _);
            let paths = extract_dropped_paths(hdrop);
            DragFinish(hdrop);
            if !paths.is_empty() {
                let fid = cell.borrow().folder.id.clone();
                post_action(AppAction::AddPaths {
                    folder_id: fid,
                    paths,
                });
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = KillTimer(hwnd, TIMER_LONG_PRESS);
            let _ = KillTimer(hwnd, TIMER_ANIM);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Box::from_raw(ptr);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn show_folder_context_menu(
    hwnd: HWND,
    hit: CardHit,
    grid: GridLayout,
    other_folders: &[(String, String)],
    has_custom_size: bool,
) -> u32 {
    let Ok(menu) = CreatePopupMenu() else {
        return 0;
    };

    if let CardHit::Item(_) = hit {
        let _ = AppendMenuW(menu, MF_STRING, 10, w!("Open"));
        let _ = AppendMenuW(menu, MF_STRING, 11, w!("Open File Location"));
        if !other_folders.is_empty() {
            if let Ok(sub) = CreatePopupMenu() {
                for (i, (_, title)) in other_folders.iter().enumerate() {
                    let h = HSTRING::from(title.as_str());
                    let _ = AppendMenuW(sub, MF_STRING, 200 + i, PCWSTR(h.as_ptr()));
                }
                let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Move to Folder"));
            }
        }
        let _ = AppendMenuW(menu, MF_STRING, 12, w!("Remove from Folder"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    }

    let _ = AppendMenuW(menu, MF_STRING, 20, w!("Open Folder Popup"));
    let _ = AppendMenuW(menu, MF_STRING, 21, w!("Add Installed App…"));
    let _ = AppendMenuW(menu, MF_STRING, 22, w!("Add File or Shortcut…"));
    let _ = AppendMenuW(menu, MF_STRING, 23, w!("Rename Folder…"));
    let _ = AppendMenuW(menu, MF_STRING, 24, w!("Resize Folder (or Long-Click)"));
    if has_custom_size {
        let _ = AppendMenuW(menu, MF_STRING, 25, w!("Reset to Default Size"));
    }

    if let Ok(grid_sub) = CreatePopupMenu() {
        let _ = AppendMenuW(
            grid_sub,
            MF_STRING
                | if !has_custom_size && grid == GridLayout::TWO_BY_TWO {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            30,
            w!("2×2"),
        );
        let _ = AppendMenuW(
            grid_sub,
            MF_STRING
                | if !has_custom_size && grid == GridLayout::THREE_BY_THREE {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            31,
            w!("3×3"),
        );
        let _ = AppendMenuW(
            grid_sub,
            MF_STRING
                | if !has_custom_size && grid == GridLayout::TWO_BY_FOUR {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            32,
            w!("2×4 Wide"),
        );
        let _ = AppendMenuW(
            grid_sub,
            MF_STRING
                | if !has_custom_size && grid == GridLayout::FOUR_BY_TWO {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            33,
            w!("4×2 Tall"),
        );
        let _ = AppendMenuW(menu, MF_POPUP, grid_sub.0 as usize, w!("Grid Preset"));
    }

    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, 40, w!("Folder Settings…"));
    let _ = AppendMenuW(menu, MF_STRING, 41, w!("Global Settings…"));
    let _ = AppendMenuW(menu, MF_STRING, 42, w!("New Folder"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, 49, w!("Delete Folder"));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let cmd = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
    cmd.0 as u32
}

fn magnet(rc: RECT, gx: i32, gy: i32, others: &[RECT]) -> (i32, i32) {
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let near = |v: i32, g: i32, options: Vec<i32>| {
        options
            .into_iter()
            .filter(|a| a.abs_diff(v) <= 12)
            .min_by_key(|a| a.abs_diff(v))
            .unwrap_or(g)
    };
    (
        near(
            rc.left,
            gx,
            others
                .iter()
                .flat_map(|r| [r.left, r.right - w, r.right + 12, r.left - w - 12])
                .collect(),
        ),
        near(
            rc.top,
            gy,
            others
                .iter()
                .flat_map(|r| [r.top, r.bottom - h, r.bottom + 12, r.top - h - 12])
                .collect(),
        ),
    )
}
#[test]
fn magnet_respects_distance() {
    let a = RECT {
        left: 40,
        top: 40,
        right: 140,
        bottom: 140,
    };
    let b = RECT {
        left: 154,
        top: 75,
        right: 254,
        bottom: 175,
    };
    assert_eq!(magnet(b, 160, 80, &[a]), (152, 80));
}
