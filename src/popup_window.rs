use crate::actions::{post_action, AppAction};
use crate::config::{FolderConfig, GlassStyle};
use crate::desktop::{popup_reorder_index, work_area_for_point};
use crate::glass::{GlassSurface, GraphicsContext};
use crate::icons::{launch_target, open_file_location, IconCache};
use crate::renderer::{
    build_preblurred_wallpaper, render_popup, BackdropContext, PopupLayout, PopupRenderState,
};
use crate::wallpaper::create_d2d_wallpaper_bitmap;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, GetWindowLongPtrW, GetWindowRect, KillTimer, LoadCursorW, RegisterClassW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow, TrackPopupMenu, GWLP_USERDATA,
    IDC_ARROW, MF_POPUP, MF_SEPARATOR, MF_STRING, SW_SHOW, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_TOPALIGN, WA_INACTIVE, WM_ACTIVATE, WM_DROPFILES, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const POPUP_TIMER_ANIM: usize = 1;
const POPUP_TIMER_CLOSE: usize = 2;

struct PopupInner {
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
    other_folders: Vec<(String, String)>, // (id, title)
    style: GlassStyle,
    layout: PopupLayout,
    dpi_scale: f32,
    state: PopupRenderState,
    tracking_mouse: bool,
    mouse_down_item: Option<usize>,
    mouse_down_pos: (f32, f32),
    suppress_deactivate: bool,
    anim_running: bool,
    is_closing: bool,
    origin_offset_px: (f32, f32),
    target_scroll_y: f32,
}

impl PopupInner {
    fn start_anim(&mut self) {
        if !self.anim_running {
            unsafe {
                let _ = SetTimer(self.hwnd, POPUP_TIMER_ANIM, 16, None);
            }
            self.anim_running = true;
        }
    }

    fn stop_anim(&mut self) {
        if self.anim_running {
            unsafe {
                let _ = KillTimer(self.hwnd, POPUP_TIMER_ANIM);
            }
            self.anim_running = false;
        }
    }

    fn begin_close(&mut self) {
        if !self.is_closing {
            self.is_closing = true;
            self.stop_anim();
            let ms = self
                .surface
                .animate_popup(self.style.motion, self.origin_offset_px, true);
            if ms == 0 || unsafe { SetTimer(self.hwnd, POPUP_TIMER_CLOSE, ms + 16, None) } == 0 {
                post_action(AppAction::DestroyPopupNow(self.hwnd));
            }
        }
    }

    fn step_animations(&mut self) -> bool {
        let mut keep = false;

        // Smooth hover glow on items
        let count = self.folder.items.len();
        if self.state.item_hover.len() != count {
            self.state.item_hover.resize(count, 0.0);
        }
        for i in 0..count {
            let target = if self.state.hovered_item == Some(i) {
                1.0
            } else {
                0.0
            };
            let cur = self.state.item_hover[i];
            let next = cur + (target - cur) * 0.28;
            if (target - next).abs() > 0.01 {
                self.state.item_hover[i] = next;
                keep = true;
            } else {
                self.state.item_hover[i] = target;
            }
        }

        // Smooth "+" button hover
        let add_t = if self.state.hovered_add { 1.0 } else { 0.0 };
        let add_next = self.state.add_hover + (add_t - self.state.add_hover) * 0.28;
        if (add_t - add_next).abs() > 0.01 {
            self.state.add_hover = add_next;
            keep = true;
        } else {
            self.state.add_hover = add_t;
        }

        // Smooth scroll interpolation
        let s_next = self.state.scroll_y + (self.target_scroll_y - self.state.scroll_y) * 0.30;
        if (self.target_scroll_y - s_next).abs() > 0.4 {
            self.state.scroll_y = s_next;
            keep = true;
        } else {
            self.state.scroll_y = self.target_scroll_y;
        }

        keep
    }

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

        let backdrop = BackdropContext {
            d2d_factory: &self.gfx.d2d_factory,
            blurred_wallpaper: self.blurred_bmp.as_ref(),
            monitor_rect: self.wallpaper_mon_rect,
            downscale: self.wallpaper_downscale,
            window_pos_px: (rc.left, rc.top),
            dpi_scale: self.dpi_scale,
        };
        render_popup(
            &self.surface.d2d_ctx,
            &self.gfx.dwrite_factory,
            &backdrop,
            &mut self.icons,
            &self.folder,
            &self.layout,
            style,
            &self.state,
        );
        self.surface.present();
    }

    fn hit_item(&self, dip_x: f32, dip_y: f32) -> Option<usize> {
        if dip_y < self.layout.header_h {
            return None;
        }
        for idx in 0..self.folder.items.len() {
            if self
                .layout
                .item_rect(idx, self.state.scroll_y)
                .contains(dip_x, dip_y)
            {
                return Some(idx);
            }
        }
        None
    }

    fn max_scroll(&self) -> f32 {
        let rows = (self.folder.items.len() + self.layout.cols - 1) / self.layout.cols;
        let content_h = rows as f32 * (self.layout.cell_h + self.layout.gap) + 16.0;
        let visible_h = self.layout.height - self.layout.header_h - 12.0;
        (content_h - visible_h).max(0.0)
    }
}

pub struct PopupWindow {
    pub hwnd: HWND,
    pub folder_id: String,
    inner_ptr: *mut RefCell<PopupInner>,
}

impl PopupWindow {
    pub fn open(
        gfx: Rc<GraphicsContext>,
        folder: FolderConfig,
        other_folders: Vec<(String, String)>,
        style: GlassStyle,
        folder_center_x: i32,
        folder_center_y: i32,
    ) -> Option<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("GlassFoldersPopupWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(popup_wndproc),
                hInstance: hinst.into(),
                lpszClassName: class_name,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let layout = PopupLayout::standard();
            let work = work_area_for_point(folder_center_x, folder_center_y);
            let approx_w = layout.width as i32;
            let approx_h = layout.height as i32;
            let x = (folder_center_x - approx_w / 2)
                .clamp(work.left + 12, (work.right - approx_w - 12).max(work.left));
            let y = (folder_center_y - approx_h / 2)
                .clamp(work.top + 12, (work.bottom - approx_h - 12).max(work.top));

            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                class_name,
                w!("Glass Folder"),
                WS_POPUP,
                x,
                y,
                approx_w,
                approx_h,
                None,
                None,
                hinst,
                None,
            )
            .ok()?;

            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            let dpi_scale = dpi / 96.0;
            let px_w = (layout.width * dpi_scale).round() as i32;
            let px_h = (layout.height * dpi_scale).round() as i32;
            let clamped_x = (folder_center_x - px_w / 2)
                .clamp(work.left + 12, (work.right - px_w - 12).max(work.left));
            let clamped_y = (folder_center_y - px_h / 2)
                .clamp(work.top + 12, (work.bottom - px_h - 12).max(work.top));
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowPos(
                hwnd,
                None,
                clamped_x,
                clamped_y,
                px_w,
                px_h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );

            // The compositor pivots around the card, even near screen edges.
            let popup_cx = clamped_x as f32 + px_w as f32 * 0.5;
            let popup_cy = clamped_y as f32 + px_h as f32 * 0.5;
            let origin_dx_px =
                (folder_center_x as f32 - popup_cx).clamp(-140.0 * dpi_scale, 140.0 * dpi_scale);
            let origin_dy_px =
                (folder_center_y as f32 - popup_cy).clamp(-140.0 * dpi_scale, 140.0 * dpi_scale);

            DragAcceptFiles(hwnd, true);

            let mut popup_style = style;
            popup_style.corner_radius = style.corner_radius.min(28.0);
            let Ok(surface) = GlassSurface::new(&gfx, hwnd, dpi_scale) else {
                let _ = DestroyWindow(hwnd);
                return None;
            };

            let folder_id = folder.id.clone();
            let mut inner = PopupInner {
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
                style: popup_style,
                layout,
                dpi_scale,
                state: PopupRenderState::default(),
                tracking_mouse: false,
                mouse_down_item: None,
                mouse_down_pos: (0.0, 0.0),
                suppress_deactivate: false,
                anim_running: false,
                is_closing: false,
                origin_offset_px: (origin_dx_px, origin_dy_px),
                target_scroll_y: 0.0,
            };
            inner.redraw();
            inner
                .surface
                .animate_popup(inner.style.motion, inner.origin_offset_px, false);

            let inner_ptr = Box::into_raw(Box::new(RefCell::new(inner)));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, inner_ptr as isize);

            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);

            Some(Self {
                hwnd,
                folder_id,
                inner_ptr,
            })
        }
    }

    pub fn update(
        &self,
        folder: FolderConfig,
        other_folders: Vec<(String, String)>,
        style: GlassStyle,
    ) {
        unsafe {
            if !self.inner_ptr.is_null() {
                let mut inner = (*self.inner_ptr).borrow_mut();
                inner.folder = folder;
                inner.other_folders = other_folders;
                let mut ps = style;
                ps.corner_radius = style.corner_radius.min(28.0);
                inner.style = ps;
                let max_s = inner.max_scroll();
                inner.target_scroll_y = inner.target_scroll_y.min(max_s);
                inner.state.scroll_y = inner.state.scroll_y.clamp(0.0, max_s);
                inner.redraw();
            }
        }
    }

    pub fn closing(&self) -> bool {
        unsafe { (*self.inner_ptr).try_borrow().is_ok_and(|p| p.is_closing) }
    }

    pub fn start_close(&self) {
        unsafe {
            if !self.inner_ptr.is_null() {
                if let Ok(mut inner) = (*self.inner_ptr).try_borrow_mut() {
                    inner.begin_close();
                }
            }
        }
    }

    pub fn close(self) {
        unsafe {
            if !self.hwnd.is_invalid() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe extern "system" fn popup_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<PopupInner>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let cell = &*ptr;

    if matches!(
        msg,
        WM_KEYDOWN
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_RBUTTONUP
            | WM_MOUSEWHEEL
            | WM_MOUSEMOVE
            | WM_MOUSELEAVE
    ) && cell.try_borrow().is_ok_and(|p| p.is_closing)
    {
        return LRESULT(0);
    }
    match msg {
        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE => {
            post_action(AppAction::ClosePopup(hwnd));
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == POPUP_TIMER_CLOSE {
                let _ = KillTimer(hwnd, POPUP_TIMER_CLOSE);
                post_action(AppAction::DestroyPopupNow(hwnd));
                return LRESULT(0);
            }
            if wparam.0 == POPUP_TIMER_ANIM {
                let mut inner = cell.borrow_mut();
                let keep = inner.step_animations();
                inner.redraw();
                if !keep {
                    inner.stop_anim();
                }
                return LRESULT(0);
            }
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
        WM_KEYDOWN => {
            let key = wparam.0;
            if matches!(key, 13 | 35..=40) {
                let mut inner = cell.borrow_mut();
                let n = inner.folder.items.len();
                if n == 0 {
                    return LRESULT(0);
                }
                let i = inner.state.hovered_item.unwrap_or(0).min(n - 1);
                if key == 13 {
                    let target = inner.folder.items[i].target.clone();
                    drop(inner);
                    post_action(AppAction::ClosePopup(hwnd));
                    launch_target(&target);
                    return LRESULT(0);
                }
                let cols = inner.layout.cols;
                let next = match key {
                    35 => n - 1,
                    36 => 0,
                    _ if inner.state.hovered_item.is_none() => 0,
                    37 => i.saturating_sub(1),
                    38 => i.saturating_sub(cols),
                    39 => i + 1,
                    _ => i + cols,
                }
                .min(n - 1);
                inner.state.hovered_item = Some(next);
                let rect = inner.layout.item_rect(next, inner.target_scroll_y);
                let top = inner.layout.header_h + 8.0;
                let bottom = inner.layout.height - 10.0;
                inner.target_scroll_y = (inner.target_scroll_y
                    + (rect.y - top).min(0.0)
                    + (rect.y + rect.h - bottom).max(0.0))
                .clamp(0.0, inner.max_scroll());
                inner.start_anim();
                return LRESULT(0);
            }
            if wparam.0 == VK_ESCAPE.0 as usize {
                post_action(AppAction::ClosePopup(hwnd));
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xFFFF) as u32;
            if active == WA_INACTIVE {
                let suppress = cell.borrow().suppress_deactivate;
                if !suppress {
                    post_action(AppAction::ClosePopup(hwnd));
                }
            }
            return LRESULT(0);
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

            if let Some(src) = inner.mouse_down_item {
                let dx = dip_x - inner.mouse_down_pos.0;
                let dy = dip_y - inner.mouse_down_pos.1;
                if inner.state.dragging_from.is_some() || dx * dx + dy * dy > 36.0 {
                    inner.state.dragging_from = Some(src);
                    inner.state.drag_cursor = (dip_x, dip_y);
                    let target = popup_reorder_index(
                        dip_x,
                        dip_y + inner.state.scroll_y,
                        inner.layout.cols,
                        inner.folder.items.len(),
                        inner.layout.pad,
                        inner.layout.header_h + 8.0,
                        inner.layout.cell_w,
                        inner.layout.cell_h,
                        inner.layout.gap,
                    );
                    inner.state.dragging_to = Some(target);
                    inner.redraw();
                    return LRESULT(0);
                }
            }

            let new_hover_add = inner.layout.add_btn.contains(dip_x, dip_y);
            let new_hover_item = inner.hit_item(dip_x, dip_y);
            if new_hover_add != inner.state.hovered_add
                || new_hover_item != inner.state.hovered_item
            {
                inner.state.hovered_add = new_hover_add;
                inner.state.hovered_item = new_hover_item;
                inner.start_anim();
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let mut inner = cell.borrow_mut();
            inner.tracking_mouse = false;
            inner.state.hovered_add = false;
            inner.state.hovered_item = None;
            inner.start_anim();
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let mut inner = cell.borrow_mut();
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            let max_s = inner.max_scroll();
            let step = inner.layout.cell_h + inner.layout.gap;
            let page = step
                * ((inner.layout.height - inner.layout.header_h - 16.0) / step)
                    .floor()
                    .max(1.0);
            inner.target_scroll_y =
                (inner.target_scroll_y - delta.signum() * page).clamp(0.0, max_s);
            inner.state.hovered_item = None;
            inner.start_anim();
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let mut inner = cell.borrow_mut();
            let dip_x = (lparam.0 & 0xFFFF) as i16 as f32 / inner.dpi_scale;
            let dip_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / inner.dpi_scale;

            if inner.folder.directory.is_none() && inner.layout.add_btn.contains(dip_x, dip_y) {
                let fid = inner.folder.id.clone();
                inner.suppress_deactivate = true;
                drop(inner);

                let cmd = show_add_menu(hwnd);
                cell.borrow_mut().suppress_deactivate = false;
                if cmd == 1 {
                    post_action(AppAction::PromptAddApp(fid));
                } else if cmd == 2 {
                    post_action(AppAction::PromptAddFile(fid));
                }
                return LRESULT(0);
            }

            if let Some(idx) = inner.hit_item(dip_x, dip_y) {
                inner.mouse_down_item = Some(idx);
                inner.mouse_down_pos = (dip_x, dip_y);
                SetCapture(hwnd);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let mut inner = cell.borrow_mut();
            let drag_from = inner.state.dragging_from.take();
            let drag_to = inner.state.dragging_to.take();
            let down_item = inner.mouse_down_item.take();

            if let (Some(from), Some(to)) = (drag_from, drag_to) {
                let fid = inner.folder.id.clone();
                inner.redraw();
                drop(inner);
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                let mut rc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rc);
                if pt.x < rc.left || pt.x >= rc.right || pt.y < rc.top || pt.y >= rc.bottom {
                    post_action(AppAction::DropIcon(fid, from, pt.x, pt.y));
                    return LRESULT(0);
                }
                if from != to {
                    post_action(AppAction::ReorderItem {
                        folder_id: fid,
                        from_index: from,
                        to_index: to,
                    });
                }
                return LRESULT(0);
            }

            if let Some(idx) = down_item {
                if let Some(item) = inner.folder.items.get(idx) {
                    let target = item.target.clone();
                    drop(inner);
                    launch_target(&target);
                    post_action(AppAction::ClosePopup(hwnd));
                    return LRESULT(0);
                }
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (hit_item, folder_id, other_folders, target_opt) = {
                let inner = cell.borrow();
                let dip_x = (lparam.0 & 0xFFFF) as i16 as f32 / inner.dpi_scale;
                let dip_y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / inner.dpi_scale;
                let hit = inner.hit_item(dip_x, dip_y);
                let target =
                    hit.and_then(|i| inner.folder.items.get(i).map(|it| it.target.clone()));
                (
                    hit,
                    inner.folder.id.clone(),
                    inner.other_folders.clone(),
                    target,
                )
            };

            if let (Some(idx), Some(target)) = (hit_item, target_opt) {
                cell.borrow_mut().suppress_deactivate = true;
                let cmd = show_popup_item_menu(hwnd, &other_folders);
                cell.borrow_mut().suppress_deactivate = false;
                match cmd {
                    1 => {
                        launch_target(&target);
                        post_action(AppAction::ClosePopup(hwnd));
                    }
                    2 => open_file_location(&target),
                    3 => post_action(AppAction::RemoveItem {
                        folder_id,
                        item_index: idx,
                    }),
                    c if c >= 100 => {
                        if let Some((to_id, _)) = other_folders.get((c - 100) as usize) {
                            post_action(AppAction::MoveItemToFolder {
                                from_folder: folder_id,
                                item_index: idx,
                                to_folder: to_id.clone(),
                            });
                        }
                    }
                    _ => {}
                }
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
            let _ = KillTimer(hwnd, POPUP_TIMER_ANIM);
            let _ = KillTimer(hwnd, POPUP_TIMER_CLOSE);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = Box::from_raw(ptr);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn show_add_menu(hwnd: HWND) -> u32 {
    let Ok(menu) = CreatePopupMenu() else {
        return 0;
    };
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Add Installed App…"));
    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Add File or Shortcut…"));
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

unsafe fn show_popup_item_menu(hwnd: HWND, other_folders: &[(String, String)]) -> u32 {
    let Ok(menu) = CreatePopupMenu() else {
        return 0;
    };
    let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open"));
    let _ = AppendMenuW(menu, MF_STRING, 2, w!("Open File Location"));
    if !other_folders.is_empty() {
        if let Ok(sub) = CreatePopupMenu() {
            for (i, (_, title)) in other_folders.iter().enumerate() {
                let h = HSTRING::from(title.as_str());
                let _ = AppendMenuW(sub, MF_STRING, 100 + i, PCWSTR(h.as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, w!("Move to Folder"));
        }
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, MF_STRING, 3, w!("Remove from Folder"));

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

pub unsafe fn extract_dropped_paths(hdrop: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None);
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
        if copied > 0 {
            let s = String::from_utf16_lossy(&buf[..copied as usize]);
            paths.push(PathBuf::from(s));
        }
    }
    paths
}
