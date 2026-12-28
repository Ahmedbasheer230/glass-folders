use crate::config::{FolderConfig, GlassStyle};
use crate::desktop::{CardMetrics, RectF, ResizeHandle};
use crate::icons::IconCache;
use windows::core::{w, Interface};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER,
    D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory1, ID2D1Image,
    ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_PROPERTY_TYPE_ENUM, D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteTextFormat, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

#[derive(Debug, Default, Clone)]
pub struct FolderRenderState {
    pub light_title: bool,
    pub hovered_slot: Option<usize>,
    pub pressed_slot: Option<usize>,
    pub slot_hover: Vec<f32>,
    pub slot_press: Vec<f32>,
    pub tooltip_alpha: f32,
    pub tooltip_label: Option<String>,
    pub is_drop_target: bool,
    pub resize_mode: bool,
    pub resize_pulse: f32,
    pub active_handle: Option<ResizeHandle>,
    pub is_resizing: bool,
}

#[derive(Debug, Default, Clone)]
pub struct PopupRenderState {
    pub hovered_item: Option<usize>,
    pub item_hover: Vec<f32>,
    pub hovered_add: bool,
    pub add_hover: f32,
    pub dragging_from: Option<usize>,
    pub dragging_to: Option<usize>,
    pub drag_cursor: (f32, f32),
    pub scroll_y: f32,
    pub is_drop_target: bool,
}

pub struct BackdropContext<'a> {
    pub d2d_factory: &'a ID2D1Factory1,
    pub blurred_wallpaper: Option<&'a ID2D1Bitmap1>,
    pub monitor_rect: RECT,
    pub downscale: f32,
    pub window_pos_px: (i32, i32),
    pub dpi_scale: f32,
}

/// Renders a pre-blurred copy of the half-res wallpaper bitmap ONCE onto an offscreen
/// GPU `ID2D1Bitmap1` so every frame during dragging, hovering, or resizing is a
/// single <0.1ms GPU blit instead of re-running Gaussian blur every frame.
pub fn build_preblurred_wallpaper(
    ctx: &ID2D1DeviceContext,
    raw_wp: &ID2D1Bitmap1,
    blur_radius_dip: f32,
    dpi_scale: f32,
    downscale: f32,
) -> Option<ID2D1Bitmap1> {
    unsafe {
        let size = raw_wp.GetPixelSize();
        if size.width == 0 || size.height == 0 {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let target_bmp = ctx
            .CreateBitmap(
                D2D_SIZE_U {
                    width: size.width,
                    height: size.height,
                },
                None,
                0,
                &props,
            )
            .ok()?;

        let prev_target = ctx.GetTarget().ok();
        let mut prev_dpi_x = 96.0;
        let mut prev_dpi_y = 96.0;
        ctx.GetDpi(&mut prev_dpi_x, &mut prev_dpi_y);

        ctx.SetTarget(&target_bmp);
        ctx.SetDpi(96.0, 96.0);
        ctx.BeginDraw();
        ctx.SetTransform(&Matrix3x2::identity());

        let sigma = (blur_radius_dip * 0.55 * dpi_scale * downscale).clamp(0.0, 32.0);
        if sigma > 0.4 {
            if let Ok(blur) = ctx.CreateEffect(&CLSID_D2D1GaussianBlur) {
                let img: ID2D1Image = raw_wp.cast().unwrap();
                blur.SetInput(0, &img, false);
                let _ = blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &sigma.to_le_bytes(),
                );
                let border_hard: u32 = 1;
                let _ = blur.SetValue(
                    D2D1_GAUSSIANBLUR_PROP_BORDER_MODE.0 as u32,
                    D2D1_PROPERTY_TYPE_ENUM,
                    &border_hard.to_le_bytes(),
                );
                if let Ok(out_img) = blur.GetOutput() {
                    ctx.DrawImage(
                        &out_img,
                        Some(&D2D_POINT_2F { x: 0.0, y: 0.0 }),
                        None,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        D2D1_COMPOSITE_MODE_SOURCE_OVER,
                    );
                }
            }
        } else {
            let full = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: size.width as f32,
                bottom: size.height as f32,
            };
            ctx.DrawBitmap(
                raw_wp,
                Some(&full),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }

        let _ = ctx.EndDraw(None, None);
        if let Some(prev) = prev_target {
            ctx.SetTarget(&prev);
        } else {
            ctx.SetTarget(None);
        }
        ctx.SetDpi(prev_dpi_x, prev_dpi_y);
        Some(target_bmp)
    }
}

pub fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

pub fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.w,
        bottom: r.y + r.h,
    }
}

fn inset_rect(r: RectF, dx: f32, dy: f32) -> RectF {
    RectF {
        x: r.x + dx,
        y: r.y + dy,
        w: (r.w - dx * 2.0).max(1.0),
        h: (r.h - dy * 2.0).max(1.0),
    }
}

pub fn make_text_format(
    dwrite: &IDWriteFactory,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
) -> Option<IDWriteTextFormat> {
    unsafe {
        let fmt = dwrite
            .CreateTextFormat(
                w!("Segoe UI Variable Text"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-US"),
            )
            .or_else(|_| {
                dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-US"),
                )
            })
            .ok()?;
        let _ = fmt.SetTextAlignment(align);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        Some(fmt)
    }
}

/// Draws the frosted liquid-glass card background:
/// 1. Clipped to an anti-aliased rounded rectangle geometry
/// 2. Real GPU Gaussian-blurred desktop wallpaper sampled at exact screen coordinates
/// 3. Subtle translucent tint wash + diagonal liquid-glass sheen
/// 4. Crisp multi-stop specular rim around the card
pub fn draw_frosted_glass_card(
    ctx: &ID2D1DeviceContext,
    backdrop: &BackdropContext<'_>,
    w: f32,
    h: f32,
    radius: f32,
    style: GlassStyle,
    highlight: bool,
) {
    unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: w,
                bottom: h,
            },
            radiusX: radius,
            radiusY: radius,
        };

        let geom = backdrop
            .d2d_factory
            .CreateRoundedRectangleGeometry(&rr)
            .ok();

        let pushed_layer = if let Some(ref g) = geom {
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: rr.rect,
                geometricMask: std::mem::ManuallyDrop::new(Some(g.cast().unwrap())),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            ctx.PushLayer(&params, None);
            // Release ManuallyDrop reference manually after PushLayer copied it
            let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
            true
        } else {
            false
        };

        // 1. Ultra-fast GPU blit of the pre-blurred wallpaper slice behind this window (<0.1ms)
        if let Some(wp_bmp) = backdrop.blurred_wallpaper {
            let ds = backdrop.downscale;
            let src_x = (backdrop.window_pos_px.0 - backdrop.monitor_rect.left) as f32 * ds;
            let src_y = (backdrop.window_pos_px.1 - backdrop.monitor_rect.top) as f32 * ds;
            let src_w = w * backdrop.dpi_scale * ds;
            let src_h = h * backdrop.dpi_scale * ds;
            let src_rect = D2D_RECT_F {
                left: src_x,
                top: src_y,
                right: src_x + src_w,
                bottom: src_y + src_h,
            };
            ctx.DrawBitmap(
                wp_bmp,
                Some(&rr.rect),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                Some(&src_rect),
                None,
            );
        }

        // 2. Translucent frosted glass tint wash
        let tr = style.tint_color[0] as f32 / 255.0;
        let tg = style.tint_color[1] as f32 / 255.0;
        let tb = style.tint_color[2] as f32 / 255.0;
        let ta = style.tint_opacity.clamp(0.04, 0.94);
        if let Ok(tint_brush) = ctx.CreateSolidColorBrush(&color(tr, tg, tb, ta), None) {
            ctx.FillRectangle(&rr.rect, &tint_brush);
        }

        // 3. Subtle diagonal liquid-glass light sheen (gives depth like HyperOS / iOS glass)
        let sheen_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color(1.0, 1.0, 1.0, 0.14),
            },
            D2D1_GRADIENT_STOP {
                position: 0.42,
                color: color(1.0, 1.0, 1.0, 0.02),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color(1.0, 1.0, 1.0, 0.07),
            },
        ];
        if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &sheen_stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: w, y: h },
            };
            if let Ok(sheen) = ctx.CreateLinearGradientBrush(&props, None, &sc) {
                ctx.FillRectangle(&rr.rect, &sheen);
            }
        }

        if pushed_layer {
            ctx.PopLayer();
        }

        // 4. Crisp specular glass rim
        draw_specular_card_rim(ctx, w, h, radius, style, highlight);
    }
}

fn draw_specular_card_rim(
    ctx: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    radius: f32,
    style: GlassStyle,
    highlight: bool,
) {
    unsafe {
        let base_a = if highlight {
            (style.border_opacity + 0.35).min(0.92)
        } else {
            style.border_opacity
        };
        let [r, g, b] = style.rim_color.map(|v| v as f32 / 255.);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: color(r, g, b, (base_a * 1.60).min(0.92)),
            },
            D2D1_GRADIENT_STOP {
                position: 0.45,
                color: color(r, g, b, base_a * 0.37),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: color(r, g, b, (base_a * 0.85).min(0.75)),
            },
        ];
        if let Ok(stop_collection) = ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: w, y: h },
            };
            if let Ok(brush) = ctx.CreateLinearGradientBrush(&props, None, &stop_collection) {
                let stroke = if highlight { 2.0 } else { 1.25 };
                let inset = stroke * 0.5;
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: inset,
                        top: inset,
                        right: w - inset,
                        bottom: h - inset,
                    },
                    radiusX: (radius - inset).max(2.0),
                    radiusY: (radius - inset).max(2.0),
                };
                ctx.DrawRoundedRectangle(&rr, &brush, stroke, None);
            }
        }
    }
}

pub fn draw_shadowed_text(
    ctx: &ID2D1DeviceContext,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RectF,
    text_color: D2D1_COLOR_F,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        if let Ok(shadow) = ctx.CreateSolidColorBrush(
            &if text_color.r < 0.2 {
                color(1.0, 1.0, 1.0, 0.50)
            } else {
                color(0.0, 0.0, 0.0, 0.72)
            },
            None,
        ) {
            let mut srect = to_d2d_rect(rect);
            srect.top += 1.25;
            srect.bottom += 1.25;
            ctx.DrawText(
                &wide,
                fmt,
                &srect,
                &shadow,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        if let Ok(fg) = ctx.CreateSolidColorBrush(&text_color, None) {
            let drect = to_d2d_rect(rect);
            ctx.DrawText(
                &wide,
                fmt,
                &drect,
                &fg,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

pub fn render_folder(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    backdrop: &BackdropContext<'_>,
    icons: &mut IconCache,
    folder: &FolderConfig,
    metrics: &CardMetrics,
    style: GlassStyle,
    state: &FolderRenderState,
) {
    unsafe {
        ctx.BeginDraw();
        ctx.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));

        let effective_radius = style
            .corner_radius
            .min(metrics.card_w.min(metrics.card_h) * 0.44);

        // Frosted liquid-glass card background + specular rim
        draw_frosted_glass_card(
            ctx,
            backdrop,
            metrics.card_w,
            metrics.card_h,
            effective_radius,
            style,
            state.is_drop_target || state.resize_mode,
        );

        let tile_radius = style
            .tile_corner_radius
            .min(metrics.tile_w.min(metrics.tile_h) * 0.45);

        let cap = metrics.capacity();
        let has_overflow = metrics.has_overflow(folder.items.len());

        if folder.items.is_empty() && folder.directory.is_none() {
            if let Ok(brush) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.42), None) {
                let cx = metrics.card_w * 0.5;
                let cy = metrics.card_h * 0.5;
                let arm = 16.0;
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx - arm, y: cy },
                    D2D_POINT_2F { x: cx + arm, y: cy },
                    &brush,
                    2.2,
                    None,
                );
                ctx.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - arm },
                    D2D_POINT_2F { x: cx, y: cy + arm },
                    &brush,
                    2.2,
                    None,
                );
            }
        } else {
            for idx in 0..cap {
                let is_overflow_slot = has_overflow && idx == cap - 1;
                if !is_overflow_slot && idx >= folder.items.len() {
                    if state.hovered_slot == Some(idx) && folder.directory.is_none() {
                        let slot = metrics.slot_rect(idx);
                        if let Some(fmt) = make_text_format(
                            dwrite,
                            slot.w * 0.52,
                            DWRITE_FONT_WEIGHT_MEDIUM,
                            DWRITE_TEXT_ALIGNMENT_CENTER,
                        ) {
                            draw_shadowed_text(ctx, &fmt, "+", slot, color(1.0, 1.0, 1.0, 0.80));
                        }
                    }
                    continue;
                }

                let mut slot = metrics.slot_rect(idx);
                let h_t = state.slot_hover.get(idx).copied().unwrap_or(
                    if state.hovered_slot == Some(idx) {
                        1.0
                    } else {
                        0.0
                    },
                );
                let p_t = state.slot_press.get(idx).copied().unwrap_or(
                    if state.pressed_slot == Some(idx) {
                        1.0
                    } else {
                        0.0
                    },
                );

                // Smooth spring-like scale inset from animated hover & press
                let delta = -slot.w.min(72.0) * 0.045 * h_t + 2.2 * p_t;
                if delta.abs() > 0.01 {
                    slot = inset_rect(slot, delta, delta);
                }

                // Subtle transparent inner glass tile (lets blurred wallpaper shine right through)
                let fill_a = 0.055 + 0.095 * h_t + 0.08 * p_t;
                let rim_a = 0.22 + 0.28 * h_t.max(p_t);

                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(slot),
                    radiusX: tile_radius,
                    radiusY: tile_radius,
                };
                for k in 1..=4 {
                    let mut shadow = rr;
                    shadow.rect.top += k as f32;
                    shadow.rect.bottom += k as f32;
                    if let Ok(brush) = ctx.CreateSolidColorBrush(&color(0.0, 0.0, 0.0, 0.028), None)
                    {
                        ctx.FillRoundedRectangle(&shadow, &brush);
                    }
                }
                if let Ok(fill) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, fill_a), None) {
                    ctx.FillRoundedRectangle(&rr, &fill);
                }
                if let Ok(rim) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, rim_a), None) {
                    ctx.DrawRoundedRectangle(&rr, &rim, 1.0, None);
                }

                if is_overflow_slot {
                    let pad = slot.w * 0.12;
                    let mini_gap = slot.w * 0.08;
                    let mini_sz = (slot.w - pad * 2.0 - mini_gap) * 0.5;
                    for sub in 0..4 {
                        let item_idx = (cap - 1) + sub;
                        if item_idx >= folder.items.len() {
                            break;
                        }
                        let mc = (sub % 2) as f32;
                        let mr = (sub / 2) as f32;
                        let mrect = RectF {
                            x: slot.x + pad + mc * (mini_sz + mini_gap),
                            y: slot.y + pad + mr * (mini_sz + mini_gap),
                            w: mini_sz,
                            h: mini_sz,
                        };
                        if let Some(bmp) = icons.get_or_load(ctx, &folder.items[item_idx].target) {
                            let drect = to_d2d_rect(mrect);
                            ctx.DrawBitmap(
                                &bmp,
                                Some(&drect),
                                1.0,
                                D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                                None,
                                None,
                            );
                        }
                    }
                    let n = folder.items.len() - cap + 1;
                    let size = (slot.w * 0.34).clamp(12.0, 21.0);
                    let width = (size * 1.6).min(slot.w);
                    let badge = RectF {
                        x: slot.x + slot.w - width + 1.0,
                        y: slot.y + slot.h - size + 1.0,
                        w: width,
                        h: size,
                    };
                    if let Ok(brush) =
                        ctx.CreateSolidColorBrush(&color(0.09, 0.14, 0.23, 0.96), None)
                    {
                        ctx.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: to_d2d_rect(badge),
                                radiusX: size / 2.0,
                                radiusY: size / 2.0,
                            },
                            &brush,
                        );
                    }
                    if let Some(fmt) = make_text_format(
                        dwrite,
                        size * 0.56,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    ) {
                        draw_shadowed_text(
                            ctx,
                            &fmt,
                            &if n > 99 {
                                "99+".into()
                            } else {
                                format!("+{n}")
                            },
                            badge,
                            color(1.0, 1.0, 1.0, 1.0),
                        );
                    }
                } else {
                    // Icon sizing does not change hit targets.
                    let icon_pad = (slot.w * (1. - style.icon_size as f32 / 100.) * 0.5).round();
                    let irect = inset_rect(slot, icon_pad, icon_pad);
                    if let Some(bmp) = icons.get_or_load(ctx, &folder.items[idx].target) {
                        let drect = to_d2d_rect(irect);
                        ctx.DrawBitmap(
                            &bmp,
                            Some(&drect),
                            1.0,
                            D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                            None,
                            None,
                        );
                    } else if let Some(fmt) = make_text_format(
                        dwrite,
                        slot.w * 0.35,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_TEXT_ALIGNMENT_CENTER,
                    ) {
                        let initial: String = folder.items[idx]
                            .label
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().to_string())
                            .unwrap_or_else(|| "?".into());
                        draw_shadowed_text(ctx, &fmt, &initial, slot, color(1.0, 1.0, 1.0, 0.90));
                    }
                }
            }
        }

        // Smoothly animated hover tooltip pill near bottom edge of glass card
        if !state.resize_mode && state.tooltip_alpha > 0.02 {
            if let Some(ref label) = state.tooltip_label {
                let a = state.tooltip_alpha.clamp(0.0, 1.0);
                let slide_y = (1.0 - a) * 5.0;
                let pill_w = (metrics.card_w - 20.0)
                    .max(40.0)
                    .min((label.len() as f32 * 7.2 + 20.0).max(56.0));
                let pill_h = 22.0;
                let pill = RectF {
                    x: (metrics.card_w - pill_w) * 0.5,
                    y: (metrics.card_h - pill_h - 6.0).max(4.0) + slide_y,
                    w: pill_w,
                    h: pill_h,
                };
                let prr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(pill),
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                if let Ok(bg) = ctx.CreateSolidColorBrush(&color(0.06, 0.06, 0.09, 0.80 * a), None)
                {
                    ctx.FillRoundedRectangle(&prr, &bg);
                }
                if let Ok(br) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.26 * a), None) {
                    ctx.DrawRoundedRectangle(&prr, &br, 0.8, None);
                }
                if let Some(fmt) = make_text_format(
                    dwrite,
                    11.0,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                ) {
                    draw_shadowed_text(ctx, &fmt, label, pill, color(1.0, 1.0, 1.0, 0.96 * a));
                }
            }
        }

        // Resize Mode visual overlay: breathing glow border + pill handles + live size badge
        if state.resize_mode {
            let pulse = 0.55 + 0.35 * state.resize_pulse;
            let glow_rr = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 1.5,
                    top: 1.5,
                    right: metrics.card_w - 1.5,
                    bottom: metrics.card_h - 1.5,
                },
                radiusX: (effective_radius - 1.5).max(4.0),
                radiusY: (effective_radius - 1.5).max(4.0),
            };
            if let Ok(b) = ctx.CreateSolidColorBrush(&color(0.55, 0.82, 1.0, pulse), None) {
                ctx.DrawRoundedRectangle(&glow_rr, &b, 2.2, None);
            }

            // Right edge pill handle
            let rh_active = state.active_handle == Some(ResizeHandle::Right);
            let rh_h = (metrics.card_h * 0.30).clamp(18.0, 38.0);
            let rh_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: metrics.card_w - 7.0,
                    top: (metrics.card_h - rh_h) * 0.5,
                    right: metrics.card_w - 2.0,
                    bottom: (metrics.card_h + rh_h) * 0.5,
                },
                radiusX: 2.5,
                radiusY: 2.5,
            };
            if let Ok(b) = ctx.CreateSolidColorBrush(
                &color(1.0, 1.0, 1.0, if rh_active { 0.98 } else { 0.78 }),
                None,
            ) {
                ctx.FillRoundedRectangle(&rh_rect, &b);
            }

            // Bottom edge pill handle
            let bh_active = state.active_handle == Some(ResizeHandle::Bottom);
            let bh_w = (metrics.card_w * 0.30).clamp(18.0, 38.0);
            let bh_rect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: (metrics.card_w - bh_w) * 0.5,
                    top: metrics.card_h - 7.0,
                    right: (metrics.card_w + bh_w) * 0.5,
                    bottom: metrics.card_h - 2.0,
                },
                radiusX: 2.5,
                radiusY: 2.5,
            };
            if let Ok(b) = ctx.CreateSolidColorBrush(
                &color(1.0, 1.0, 1.0, if bh_active { 0.98 } else { 0.78 }),
                None,
            ) {
                ctx.FillRoundedRectangle(&bh_rect, &b);
            }

            // Bottom-right corner circular grip handle
            let br_active = state.active_handle == Some(ResizeHandle::BottomRight);
            let grip = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: metrics.card_w - 15.0,
                    top: metrics.card_h - 15.0,
                    right: metrics.card_w - 3.0,
                    bottom: metrics.card_h - 3.0,
                },
                radiusX: 6.0,
                radiusY: 6.0,
            };
            if let Ok(b) = ctx.CreateSolidColorBrush(
                &color(
                    if br_active { 0.60 } else { 1.0 },
                    if br_active { 0.88 } else { 1.0 },
                    1.0,
                    if br_active { 0.98 } else { 0.88 },
                ),
                None,
            ) {
                ctx.FillRoundedRectangle(&grip, &b);
            }

            // Live grid & dimension badge while resizing
            let badge_text = if state.is_resizing {
                format!(
                    "{}×{}  •  {}×{}",
                    metrics.rows,
                    metrics.cols,
                    metrics.card_w.round() as i32,
                    metrics.card_h.round() as i32
                )
            } else {
                "Drag edge to resize • Esc done".to_string()
            };
            let bw = (metrics.card_w - 14.0)
                .max(52.0)
                .min((badge_text.len() as f32 * 6.5 + 16.0).max(74.0));
            let bh = 20.0;
            let brect = RectF {
                x: (metrics.card_w - bw) * 0.5,
                y: (metrics.card_h - bh - 10.0).max(4.0),
                w: bw,
                h: bh,
            };
            let brr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(brect),
                radiusX: 9.0,
                radiusY: 9.0,
            };
            if let Ok(bg) = ctx.CreateSolidColorBrush(&color(0.05, 0.08, 0.14, 0.86), None) {
                ctx.FillRoundedRectangle(&brr, &bg);
            }
            if let Some(fmt) = make_text_format(
                dwrite,
                10.5,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            ) {
                draw_shadowed_text(ctx, &fmt, &badge_text, brect, color(0.86, 0.95, 1.0, 0.98));
            }
        }

        // Centered folder title underneath the frosted card
        if let Some(fmt) = make_text_format(
            dwrite,
            13.5,
            DWRITE_FONT_WEIGHT_MEDIUM,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        ) {
            draw_shadowed_text(
                ctx,
                &fmt,
                &folder.title,
                metrics.label_rect(),
                if state.light_title {
                    color(0.045, 0.055, 0.08, 1.0)
                } else {
                    color(1.0, 1.0, 1.0, 0.98)
                },
            );
        }

        let _ = ctx.EndDraw(None, None);
    }
}

pub struct PopupLayout {
    pub width: f32,
    pub height: f32,
    pub header_h: f32,
    pub pad: f32,
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    pub gap: f32,
    pub add_btn: RectF,
}

impl PopupLayout {
    pub fn standard() -> Self {
        let width = 388.0;
        let height = 360.0;
        let pad = 20.0;
        let header_h = 48.0;
        let cols = 4;
        let gap = 12.0;
        let cell_w = (width - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let cell_h = cell_w + 22.0;
        let add_btn = RectF {
            x: width - pad - 30.0,
            y: 12.0,
            w: 30.0,
            h: 26.0,
        };
        Self {
            width,
            height,
            header_h,
            pad,
            cols,
            cell_w,
            cell_h,
            gap,
            add_btn,
        }
    }

    pub fn item_rect(&self, index: usize, scroll_y: f32) -> RectF {
        let col = index % self.cols;
        let row = index / self.cols;
        RectF {
            x: self.pad + col as f32 * (self.cell_w + self.gap),
            y: self.header_h + 8.0 + row as f32 * (self.cell_h + self.gap) - scroll_y,
            w: self.cell_w,
            h: self.cell_h,
        }
    }
}

pub fn render_popup(
    ctx: &ID2D1DeviceContext,
    dwrite: &IDWriteFactory,
    backdrop: &BackdropContext<'_>,
    icons: &mut IconCache,
    folder: &FolderConfig,
    layout: &PopupLayout,
    style: GlassStyle,
    state: &PopupRenderState,
) {
    unsafe {
        ctx.BeginDraw();
        ctx.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));
        ctx.SetTransform(&Matrix3x2::identity());

        let mut popup_style = style;
        popup_style.tint_opacity = (style.tint_opacity + 0.12).min(0.94);
        draw_frosted_glass_card(
            ctx,
            backdrop,
            layout.width,
            layout.height,
            style.corner_radius.min(28.0),
            popup_style,
            state.is_drop_target,
        );

        // Header title
        if let Some(fmt) = make_text_format(
            dwrite,
            16.0,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        ) {
            let title_rect = RectF {
                x: layout.pad,
                y: 8.0,
                w: layout.width - layout.pad * 2.0 - 40.0,
                h: 34.0,
            };
            draw_shadowed_text(
                ctx,
                &fmt,
                &folder.title,
                title_rect,
                color(1.0, 1.0, 1.0, 0.96),
            );
        }

        if folder.directory.is_none() {
            let add_rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(layout.add_btn),
                radiusX: 8.0,
                radiusY: 8.0,
            };
            let add_bg = 0.12 + 0.16 * state.add_hover.clamp(0.0, 1.0);
            if let Ok(b) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, add_bg), None) {
                ctx.FillRoundedRectangle(&add_rr, &b);
            }
            if let Ok(b) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.30), None) {
                ctx.DrawRoundedRectangle(&add_rr, &b, 1.0, None);
            }
            if let Some(fmt) = make_text_format(
                dwrite,
                17.0,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            ) {
                draw_shadowed_text(ctx, &fmt, "+", layout.add_btn, color(1.0, 1.0, 1.0, 0.95));
            }

            // Subtle divider line
            if let Ok(div) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.16), None) {
                ctx.DrawLine(
                    D2D_POINT_2F {
                        x: layout.pad,
                        y: layout.header_h,
                    },
                    D2D_POINT_2F {
                        x: layout.width - layout.pad,
                        y: layout.header_h,
                    },
                    &div,
                    1.0,
                    None,
                );
            }
        }
        // Clip item grid region
        let grid_clip = D2D_RECT_F {
            left: 0.0,
            top: layout.header_h + 2.0,
            right: layout.width,
            bottom: layout.height - 10.0,
        };
        ctx.PushAxisAlignedClip(&grid_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

        let label_fmt = make_text_format(
            dwrite,
            11.0,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        );

        for (idx, item) in folder.items.iter().enumerate() {
            let cell = layout.item_rect(idx, state.scroll_y);
            if cell.y + cell.h < layout.header_h || cell.y > layout.height {
                continue;
            }
            let mut icon_tile = RectF {
                x: cell.x + 6.0,
                y: cell.y,
                w: cell.w - 12.0,
                h: cell.w - 12.0,
            };
            let h_t =
                state
                    .item_hover
                    .get(idx)
                    .copied()
                    .unwrap_or(if state.hovered_item == Some(idx) {
                        1.0
                    } else {
                        0.0
                    });
            if h_t > 0.01 {
                icon_tile = inset_rect(icon_tile, -1.5 * h_t, -1.5 * h_t);
            }
            let is_drag_src = state.dragging_from == Some(idx);
            let is_drag_dst = state.dragging_to == Some(idx) && state.dragging_from.is_some();

            let fill_a = if is_drag_dst { 0.26 } else { 0.06 + 0.10 * h_t };
            let rim_a = if is_drag_dst { 0.78 } else { 0.22 + 0.24 * h_t };

            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(icon_tile),
                radiusX: style.tile_corner_radius.min(icon_tile.w * 0.45),
                radiusY: style.tile_corner_radius.min(icon_tile.h * 0.45),
            };
            if let Ok(b) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, fill_a), None) {
                ctx.FillRoundedRectangle(&rr, &b);
            }
            if let Ok(b) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, rim_a), None) {
                ctx.DrawRoundedRectangle(&rr, &b, if is_drag_dst { 1.6 } else { 1.0 }, None);
            }

            let alpha = if is_drag_src { 0.35 } else { 1.0 };
            if let Some(bmp) = icons.get_or_load(ctx, &item.target) {
                let pad = icon_tile.w * (1. - style.icon_size as f32 / 100.) * 0.5;
                let irect = inset_rect(icon_tile, pad, pad);
                let drect = to_d2d_rect(irect);
                ctx.DrawBitmap(
                    &bmp,
                    Some(&drect),
                    alpha,
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }

            if let Some(ref fmt) = label_fmt {
                let lrect = RectF {
                    x: cell.x - 2.0,
                    y: icon_tile.y + icon_tile.h + 4.0,
                    w: cell.w + 4.0,
                    h: 18.0,
                };
                draw_shadowed_text(
                    ctx,
                    fmt,
                    &item.label,
                    lrect,
                    color(1.0, 1.0, 1.0, 0.94 * alpha),
                );
            }
        }

        // Draw floating ghost icon while drag-reordering
        if let Some(src_idx) = state.dragging_from {
            if let Some(item) = folder.items.get(src_idx) {
                let sz = layout.cell_w - 10.0;
                let ghost = RectF {
                    x: state.drag_cursor.0 - sz * 0.5,
                    y: state.drag_cursor.1 - sz * 0.5,
                    w: sz,
                    h: sz,
                };
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(ghost),
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                if let Ok(b) = ctx.CreateSolidColorBrush(&color(1.0, 1.0, 1.0, 0.24), None) {
                    ctx.FillRoundedRectangle(&rr, &b);
                }
                if let Some(bmp) = icons.get_or_load(ctx, &item.target) {
                    let irect = inset_rect(ghost, sz * 0.12, sz * 0.12);
                    let drect = to_d2d_rect(irect);
                    ctx.DrawBitmap(
                        &bmp,
                        Some(&drect),
                        0.92,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                }
            }
        }

        ctx.PopAxisAlignedClip();
        let _ = ctx.EndDraw(None, None);
    }
}
