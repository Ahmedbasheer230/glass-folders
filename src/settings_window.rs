use crate::actions::{post_action, AppAction};
use crate::config::{GlassOverride, GlassStyle};
use crate::desktop::RectF;
use crate::glass::{GlassSurface, GraphicsContext};
use crate::motion::Effect;
use crate::renderer::*;
use std::{cell::RefCell, rc::Rc};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
};
use windows::Win32::UI::{
    Controls::Dialogs::*,
    Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
    WindowsAndMessaging::*,
};

const WIDTH: f32 = 492.;
const HEIGHT: f32 = 476.;
const LEFT: f32 = 156.;
const TRACK: f32 = 230.;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Glass,
    Themes,
    Motion,
}

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Tab(Page),
    Theme(usize),
    Slider(usize),
    Tint,
    Rim,
    Mode(Effect),
    Click(bool),
    Preview,
    Reset,
    Done,
}

const ROWS: [(&str, i32, i32, &str); 10] = [
    ("Blur", 0, 60, "px"),
    ("Tint opacity", 5, 90, "%"),
    ("Border", 0, 90, "%"),
    ("Corners", 0, 48, "px"),
    ("Tile corners", 0, 32, "px"),
    ("Icon size", 50, 96, "%"),
    ("Snap grid", 1, 48, "px"),
    ("Open", 80, 700, "ms"),
    ("Close", 60, 500, "ms"),
    ("Strength", 0, 100, "%"),
];

struct Theme {
    name: &'static str,
    tint: [u8; 3],
    rim: [u8; 3],
    opacity: f32,
    blur: f32,
    border: f32,
}
impl Theme {
    const fn new(
        name: &'static str,
        tint: [u8; 3],
        rim: [u8; 3],
        opacity: f32,
        blur: f32,
        border: f32,
    ) -> Self {
        Self {
            name,
            tint,
            rim,
            opacity,
            blur,
            border,
        }
    }
    fn selected(&self, g: GlassStyle) -> bool {
        (
            g.tint_color,
            g.rim_color,
            g.tint_opacity,
            g.blur_radius,
            g.border_opacity,
        ) == (self.tint, self.rim, self.opacity, self.blur, self.border)
    }
    fn set(&self, g: &mut GlassStyle, ov: &mut GlassOverride) {
        g.tint_color = self.tint;
        ov.tint_color = Some(self.tint);
        g.rim_color = self.rim;
        ov.rim_color = Some(self.rim);
        g.tint_opacity = self.opacity;
        ov.tint_opacity = Some(self.opacity);
        g.border_opacity = self.border;
        ov.border_opacity = Some(self.border);
        g.blur_radius = self.blur;
        ov.blur_radius = Some(self.blur);
    }
}
const THEMES: [Theme; 9] = [
    Theme::new("Crystal", [27, 51, 73], [255; 3], 0.12, 7., 0.56),
    Theme::new("Frosted", [44, 59, 80], [255; 3], 0.32, 32., 0.42),
    Theme::new("Smoky", [14, 16, 25], [255; 3], 0.68, 24., 0.24),
    Theme::new("Lagoon", [0, 88, 119], [128, 241, 255], 0.52, 28., 0.62),
    Theme::new("Orchid", [82, 42, 137], [225, 187, 255], 0.51, 34., 0.54),
    Theme::new("Rose", [143, 43, 88], [255, 186, 213], 0.48, 26., 0.52),
    Theme::new("Forest", [16, 85, 59], [154, 255, 193], 0.58, 22., 0.47),
    Theme::new("Ember", [151, 61, 24], [255, 207, 128], 0.57, 18., 0.62),
    Theme::new("Midnight", [11, 20, 57], [120, 155, 255], 0.81, 38., 0.57),
];

struct Panel {
    gfx: Rc<GraphicsContext>,
    surface: GlassSurface,
    dpi: f32,
    glass: GlassStyle,
    overrides: GlassOverride,
    snap: i32,
    folder: Option<String>,
    preview: Option<String>,
    title: String,
    page: Page,
    focus: Control,
    drag: Option<usize>,
    custom_colors: [COLORREF; 16],
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

// A single layout drives painting, mouse hit tests and keyboard navigation.
fn controls(page: Page, local: bool, preview: bool) -> Vec<(Control, RectF)> {
    use Control::*;
    let mut list = Vec::with_capacity(20);
    let col = |i: usize| 24. + 151. * i as f32;
    for (i, p) in [Page::Glass, Page::Themes, Page::Motion]
        .into_iter()
        .enumerate()
    {
        list.push((Tab(p), rect(col(i), 58., 142., 36.)));
    }
    match page {
        Page::Glass => {
            for i in 0..if local { 6 } else { 7 } {
                list.push((Slider(i), rect(24., 107. + i as f32 * 35., 444., 33.)));
            }
            list.push((Tint, rect(24., 360., 216., 38.)));
            list.push((Rim, rect(252., 360., 216., 38.)));
        }
        Page::Themes => {
            for i in 0..THEMES.len() {
                list.push((
                    Theme(i),
                    rect(col(i % 3), 118. + (i / 3) as f32 * 82., 142., 70.),
                ));
            }
        }
        Page::Motion => {
            for (i, (mode, _)) in Effect::ALL.into_iter().enumerate() {
                list.push((Mode(mode), rect(24. + 90. * i as f32, 122., 84., 36.)));
            }
            for i in 7..10 {
                list.push((Slider(i), rect(24., 170. + (i - 7) as f32 * 36., 444., 34.)));
            }
            list.push((Click(false), rect(24., 319., 216., 38.)));
            list.push((Click(true), rect(252., 319., 216., 38.)));
        }
    }
    if preview {
        list.push((Preview, rect(24., 416., 142., 38.)));
    }
    list.push((Reset, rect(175., 416., 142., 38.)));
    list.push((Done, rect(326., 416., 142., 38.)));
    list
}
impl Panel {
    fn controls(&self) -> Vec<(Control, RectF)> {
        controls(self.page, self.folder.is_some(), self.preview.is_some())
    }
    fn value(&self, i: usize) -> i32 {
        let g = self.glass;
        [
            g.blur_radius.round() as i32,
            (g.tint_opacity * 100.).round() as i32,
            (g.border_opacity * 100.).round() as i32,
            g.corner_radius.round() as i32,
            g.tile_corner_radius.round() as i32,
            g.icon_size as i32,
            self.snap,
            g.motion.open_ms as i32,
            g.motion.close_ms as i32,
            g.motion.strength as i32,
        ][i]
    }
    fn update(&mut self, i: usize, v: i32) {
        let v = v.clamp(ROWS[i].1, ROWS[i].2);
        if self.value(i) == v {
            self.draw();
            return;
        }
        let g = &mut self.glass;
        let o = &mut self.overrides;
        match i {
            0 => {
                g.blur_radius = v as f32;
                o.blur_radius = Some(g.blur_radius);
            }
            1 => {
                g.tint_opacity = v as f32 / 100.;
                o.tint_opacity = Some(g.tint_opacity);
            }
            2 => {
                g.border_opacity = v as f32 / 100.;
                o.border_opacity = Some(g.border_opacity);
            }
            3 => {
                g.corner_radius = v as f32;
                o.corner_radius = Some(g.corner_radius);
            }
            4 => {
                g.tile_corner_radius = v as f32;
                o.tile_corner_radius = Some(g.tile_corner_radius);
            }
            5 => {
                g.icon_size = v as u8;
                o.icon_size = Some(g.icon_size);
            }
            6 => self.snap = v,
            7 => g.motion.open_ms = v as u32,
            8 => g.motion.close_ms = v as u32,
            _ => g.motion.strength = v as u32,
        }
        if i >= 7 {
            o.motion = Some(g.motion);
        }
        self.apply();
    }
    fn apply(&self) {
        if let Some(id) = &self.folder {
            post_action(AppAction::ApplyFolderOverride {
                folder_id: id.clone(),
                style_override: Some(self.overrides),
            });
        } else {
            post_action(AppAction::ApplyGlobalStyle {
                glass: self.glass,
                snap_grid: self.snap,
            });
        }
        self.draw();
    }
    fn draw(&self) {
        unsafe {
            let ctx = &self.surface.d2d_ctx;
            ctx.BeginDraw();
            ctx.Clear(Some(&color(0., 0., 0., 0.)));
            let backdrop = BackdropContext {
                d2d_factory: &self.gfx.d2d_factory,
                blurred_wallpaper: None,
                monitor_rect: RECT::default(),
                downscale: 1.,
                window_pos_px: (0, 0),
                dpi_scale: self.dpi,
            };
            draw_frosted_glass_card(
                ctx,
                &backdrop,
                WIDTH,
                HEIGHT,
                24.,
                GlassStyle {
                    tint_color: [10, 17, 30],
                    tint_opacity: 0.94,
                    ..Default::default()
                },
                false,
            );
            let pill = |r: RectF, radius, c| {
                if r.w <= 0. {
                    return;
                }
                if let Ok(b) = ctx.CreateSolidColorBrush(&c, None) {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(r),
                            radiusX: radius,
                            radiusY: radius,
                        },
                        &b,
                    );
                }
            };
            let text = |s: &str, r: RectF, size, center| {
                if let Some(fmt) = make_text_format(
                    &self.gfx.dwrite_factory,
                    size,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    if center {
                        DWRITE_TEXT_ALIGNMENT_CENTER
                    } else {
                        DWRITE_TEXT_ALIGNMENT_LEADING
                    },
                ) {
                    draw_shadowed_text(ctx, &fmt, s, r, color(0.95, 0.98, 1., 1.));
                }
            };
            let rgb =
                |[r, g, b]: [u8; 3], a| color(r as f32 / 255., g as f32 / 255., b as f32 / 255., a);
            let accent = color(0.51, 0.85, 1., 1.);
            text(&self.title, rect(24., 10., 444., 40.), 20., false);
            if self.page == Page::Motion {
                text(
                    "Single click on a desktop icon",
                    rect(24., 282., 444., 30.),
                    13.,
                    false,
                );
                text(
                    "Windows animation settings take priority.",
                    rect(24., 367., 444., 30.),
                    12.,
                    false,
                );
            } else if self.page == Page::Themes {
                text(
                    "Themes keep your icon size, corners and motion.",
                    rect(24., 365., 444., 30.),
                    12.,
                    false,
                );
            } else if self.folder.is_some() {
                text(
                    "Only edited settings override the global style.",
                    rect(24., 319., 444., 32.),
                    12.,
                    false,
                );
            }
            for (c, r) in self.controls() {
                use Control::*;
                let focused = self.focus == c;
                let cy = r.y + r.h * 0.5;
                if let Slider(i) = c {
                    let (label, min, max, unit) = ROWS[i];
                    let v = self.value(i);
                    let len = TRACK * ((v - min) as f32 / (max - min) as f32).clamp(0., 1.);
                    text(label, rect(r.x, r.y, 124., r.h), 13., false);
                    pill(rect(LEFT, cy - 2., TRACK, 4.), 2., color(1., 1., 1., 0.2));
                    pill(rect(LEFT, cy - 2., len, 4.), 2., accent);
                    if focused {
                        pill(
                            rect(LEFT + len - 11., cy - 11., 22., 22.),
                            11.,
                            color(0.51, 0.85, 1., 0.25),
                        );
                    }
                    pill(rect(LEFT + len - 7., cy - 7., 14., 14.), 7., accent);
                    text(&format!("{v} {unit}"), rect(396., r.y, 72., r.h), 13., true);
                    continue;
                }
                let (name, selected) = match c {
                    Tab(p) => (
                        match p {
                            Page::Glass => "Glass",
                            Page::Themes => "Themes",
                            Page::Motion => "Motion",
                        },
                        self.page == p,
                    ),
                    Theme(i) => (THEMES[i].name, THEMES[i].selected(self.glass)),
                    Tint => ("Tint color", false),
                    Rim => ("Border color", false),
                    Mode(m) => (
                        Effect::ALL.iter().find(|e| e.0 == m).unwrap().1,
                        self.glass.motion.effect == m,
                    ),
                    Click(open) => (
                        if open {
                            "Open folder"
                        } else {
                            "Launch shortcut"
                        },
                        self.glass.open_on_click == open,
                    ),
                    Preview => ("Try folder", false),
                    Reset => (
                        if self.folder.is_some() {
                            "Use global"
                        } else {
                            "Reset all"
                        },
                        false,
                    ),
                    Done => ("Done", true),
                    Slider(_) => unreachable!(),
                };
                if focused || selected {
                    pill(
                        rect(r.x - 2., r.y - 2., r.w + 4., r.h + 4.),
                        12.,
                        if focused {
                            color(1., 1., 1., 0.85)
                        } else {
                            accent
                        },
                    );
                }
                if let Theme(i) = c {
                    let t = &THEMES[i];
                    pill(r, 10., rgb(t.tint, 1.));
                    pill(rect(r.x + 12., r.y + 11., 32., 6.), 3., rgb(t.rim, 1.));
                    if selected {
                        text("✓", rect(r.x + r.w - 34., r.y + 3., 26., 22.), 14., true);
                    }
                    text(name, rect(r.x + 12., r.y + 29., r.w - 20., 30.), 14., false);
                } else {
                    pill(
                        r,
                        10.,
                        if selected {
                            color(0.08, 0.35, 0.62, 1.)
                        } else if focused {
                            color(0.18, 0.26, 0.35, 1.)
                        } else {
                            color(1., 1., 1., 0.10)
                        },
                    );
                    if matches!(c, Tint | Rim) {
                        pill(
                            rect(r.x + 15., cy - 10., 20., 20.),
                            10.,
                            color(1., 1., 1., 0.64),
                        );
                        pill(
                            rect(r.x + 16., cy - 9., 18., 18.),
                            9.,
                            rgb(
                                if c == Tint {
                                    self.glass.tint_color
                                } else {
                                    self.glass.rim_color
                                },
                                1.,
                            ),
                        );
                    }
                    text(name, r, 13., true);
                }
            }
            let _ = ctx.EndDraw(None, None);
            self.surface.present();
        }
    }
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    use Control::*;
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<Panel>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    if msg == WM_NCDESTROY {
        ACTIVE.with(|a| {
            if a.get() == hwnd {
                a.set(HWND::default())
            }
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(ptr));
        return DefWindowProcW(hwnd, msg, w, l);
    }
    let Ok(mut p) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    let x = l.0 as i16 as f32 / p.dpi;
    let y = (l.0 >> 16) as i16 as f32 / p.dpi;
    let change = |p: &mut Panel, i: usize| {
        let (_, min, max, _) = ROWS[i];
        let v = min + (((x - LEFT) / TRACK).clamp(0., 1.) * (max - min) as f32).round() as i32;
        p.update(i, v);
    };
    let c = match msg {
        WM_KEYDOWN => match w.0 {
            13 | 27 => Done,
            32 => p.focus,
            37 | 39 if matches!(p.focus, Slider(_)) => {
                if let Slider(i) = p.focus {
                    let v = p.value(i);
                    p.update(i, v + if w.0 == 37 { -1 } else { 1 });
                }
                return LRESULT(0);
            }
            9 | 37..=40 => {
                let all = p.controls();
                let index = all.iter().position(|(c, _)| *c == p.focus).unwrap_or(0);
                let back = w.0 == 37
                    || w.0 == 38
                    || (w.0 == 9
                        && windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(16) < 0);
                p.focus = all[(index + if back { all.len() - 1 } else { 1 }) % all.len()].0;
                p.draw();
                return LRESULT(0);
            }
            _ => return LRESULT(0),
        },
        WM_LBUTTONDOWN => {
            if y < 50. {
                drop(p);
                return SendMessageW(
                    hwnd,
                    WM_NCLBUTTONDOWN,
                    WPARAM(HTCAPTION as usize),
                    LPARAM(0),
                );
            }
            let Some((control, _)) = p.controls().into_iter().find(|(_, r)| r.contains(x, y))
            else {
                return LRESULT(0);
            };
            p.focus = control;
            if let Slider(i) = control {
                if (LEFT - 12. ..=LEFT + TRACK + 12.).contains(&x) {
                    p.drag = Some(i);
                    SetCapture(hwnd);
                    change(&mut p, i);
                } else {
                    p.draw();
                }
                return LRESULT(0);
            }
            control
        }
        WM_MOUSEMOVE => {
            if let Some(i) = p.drag {
                change(&mut p, i);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let had = p.drag.take().is_some();
            drop(p);
            if had && msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        _ => {
            drop(p);
            return DefWindowProcW(hwnd, msg, w, l);
        }
    };
    match c {
        Tab(page) => {
            p.page = page;
            p.draw();
        }
        Theme(i) => {
            let panel = &mut *p;
            THEMES[i].set(&mut panel.glass, &mut panel.overrides);
            p.apply();
        }
        Mode(mode) => {
            p.glass.motion.effect = mode;
            p.overrides.motion = Some(p.glass.motion);
            p.apply();
        }
        Click(open) => {
            p.glass.open_on_click = open;
            p.overrides.open_on_click = Some(open);
            p.apply();
        }
        Preview => {
            if let Some(fid) = &p.preview {
                post_action(AppAction::OpenPopup(fid.clone()));
            }
        }
        Tint | Rim => {
            let [r, g, b] = if c == Tint {
                p.glass.tint_color
            } else {
                p.glass.rim_color
            };
            let mut colors = p.custom_colors;
            let mut cc = CHOOSECOLORW {
                lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
                hwndOwner: hwnd,
                rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
                lpCustColors: colors.as_mut_ptr(),
                Flags: CC_FULLOPEN | CC_RGBINIT,
                ..Default::default()
            };
            drop(p);
            if ChooseColorW(&mut cc).as_bool()
                && IsWindow(hwnd).as_bool()
                && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == ptr as isize
            {
                let mut p = (*ptr).borrow_mut();
                p.custom_colors = colors;
                let [r, g, b, _] = cc.rgbResult.0.to_le_bytes();
                if c == Tint {
                    p.glass.tint_color = [r, g, b];
                    p.overrides.tint_color = Some([r, g, b]);
                } else {
                    p.glass.rim_color = [r, g, b];
                    p.overrides.rim_color = Some([r, g, b]);
                }
                p.apply();
            }
        }
        Reset if p.folder.is_none() => {
            p.glass = GlassStyle::default();
            p.snap = 16;
            p.apply();
        }
        Reset | Done => {
            if c == Reset {
                if let Some(id) = &p.folder {
                    post_action(AppAction::ApplyFolderOverride {
                        folder_id: id.clone(),
                        style_override: None,
                    });
                }
            }
            drop(p);
            let _ = DestroyWindow(hwnd);
        }
        Slider(_) => {}
    }
    LRESULT(0)
}

// Keep only one editor, so an old panel cannot overwrite a new configuration.
thread_local! { static ACTIVE:std::cell::Cell<HWND>=std::cell::Cell::new(HWND::default()); }
pub fn dismiss() {
    ACTIVE.with(|a| unsafe {
        let h = a.take();
        if !h.is_invalid() && IsWindow(h).as_bool() {
            let _ = DestroyWindow(h);
        }
    });
}
pub fn show(
    gfx: Rc<GraphicsContext>,
    glass: GlassStyle,
    snap: i32,
    folder: Option<String>,
    title: String,
    overrides: Option<GlassOverride>,
    preview: Option<String>,
) {
    dismiss();
    unsafe {
        let class = w!("GlassFoldersAppearance");
        let hinst =
            windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(panel_proc),
            hInstance: hinst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let area = crate::desktop::work_area_for_point(pt.x, pt.y);
        let cx = (area.left + area.right) / 2;
        let cy = (area.top + area.bottom) / 2;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            class,
            w!("Glass Folders Settings"),
            WS_POPUP,
            cx,
            cy,
            1,
            1,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };
        let dpi = (windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) as f32 / 96.0)
            .min((area.right - area.left) as f32 / WIDTH)
            .min((area.bottom - area.top) as f32 / HEIGHT);
        let width = (WIDTH * dpi).round() as i32;
        let height = (HEIGHT * dpi).round() as i32;
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            cx - width / 2,
            cy - height / 2,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let Ok(surface) = GlassSurface::new(&gfx, hwnd, dpi) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        let focus = Control::Slider(0);
        let p = Panel {
            gfx,
            surface,
            glass,
            snap,
            folder,
            title,
            dpi,
            focus,
            page: Page::Glass,
            preview,
            overrides: overrides.unwrap_or_default(),
            custom_colors: [COLORREF(0xffffff); 16],
            drag: None,
        };
        p.draw();
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            Box::into_raw(Box::new(RefCell::new(p))) as isize,
        );
        ACTIVE.with(|a| a.set(hwnd));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_preserve_motion_and_geometry() {
        let mut g = GlassStyle::default();
        g.motion.effect = Effect::Off;
        g.icon_size = 65;
        for t in THEMES {
            let mut ov = GlassOverride::default();
            t.set(&mut g, &mut ov);
            assert!(t.selected(g));
            assert!(t.selected(GlassStyle::default().with_override(Some(&ov))));
            assert_eq!(g.motion.effect, Effect::Off);
            assert_eq!(g.icon_size, 65);
            assert!(ov.motion.is_none() && ov.icon_size.is_none());
        }
    }
    #[test]
    fn all_targets_fit_and_do_not_overlap() {
        for page in [Page::Glass, Page::Themes, Page::Motion] {
            for local in [true, false] {
                let all = controls(page, local, true);
                for (i, (c, r)) in all.iter().enumerate() {
                    assert!(r.x >= 0. && r.y >= 50. && r.x + r.w <= WIDTH && r.y + r.h <= HEIGHT);
                    assert!(!(local && *c == Control::Slider(6)));
                    for (_, s) in &all[i + 1..] {
                        assert!(
                            r.x + r.w < s.x
                                || s.x + s.w < r.x
                                || r.y + r.h < s.y
                                || s.y + s.h < r.y
                        );
                    }
                }
            }
        }
    }
}
