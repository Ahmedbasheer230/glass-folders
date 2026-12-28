use crate::wallpaper::{load_wallpaper_for_point, WallpaperPixels};
use std::cell::RefCell;
use windows::core::{h, Interface, Result};
use windows::Foundation::Numerics::{Vector2, Vector3};
use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{Compositor, ContainerVisual, SpriteVisual};

pub struct GraphicsContext {
    pub d3d_device: ID3D11Device,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub d2d_device: ID2D1Device,
    pub dwrite_factory: IDWriteFactory,
    pub compositor: Compositor,
    _dispatcher_queue: DispatcherQueueController,
    wallpaper_cache: RefCell<std::collections::HashMap<(i32, i32), Option<WallpaperPixels>>>,
    wallpaper_gen: RefCell<u64>,
}

impl GraphicsContext {
    pub fn new() -> Result<Self> {
        unsafe {
            let options = DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            let dispatcher_queue = CreateDispatcherQueueController(options)?;

            let mut d3d_device = None;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_device),
                None,
                None,
            )?;
            let d3d_device = d3d_device.unwrap();
            let dxgi_device: IDXGIDevice = d3d_device.cast()?;
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;

            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let compositor = Compositor::new()?;

            let initial_wp = Default::default();

            Ok(Self {
                d3d_device,
                dxgi_factory,
                d2d_factory,
                d2d_device,
                dwrite_factory,
                compositor,
                _dispatcher_queue: dispatcher_queue,
                wallpaper_cache: RefCell::new(initial_wp),
                wallpaper_gen: RefCell::new(1),
            })
        }
    }

    pub fn reload_wallpaper(&self) {
        self.wallpaper_cache.borrow_mut().clear();
        *self.wallpaper_gen.borrow_mut() += 1;
    }

    pub fn wallpaper_gen(&self) -> u64 {
        *self.wallpaper_gen.borrow()
    }

    pub fn with_wallpaper<F, R>(&self, mon: windows::Win32::Foundation::RECT, f: F) -> Option<R>
    where
        F: FnOnce(&WallpaperPixels) -> R,
    {
        self.wallpaper_cache
            .borrow_mut()
            .entry((mon.left, mon.top))
            .or_insert_with(|| load_wallpaper_for_point(mon.left, mon.top))
            .as_ref()
            .map(f)
    }
}

pub struct GlassSurface {
    compositor: Compositor,
    _target: DesktopWindowTarget,
    _root: ContainerVisual,
    content_visual: SpriteVisual,
    swap_chain: IDXGISwapChain1,
    pub d2d_ctx: ID2D1DeviceContext,
    width_px: u32,
    height_px: u32,
}

impl GlassSurface {
    pub fn new(gfx: &GraphicsContext, hwnd: HWND, dpi_scale: f32) -> Result<Self> {
        unsafe {
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let width_px = (rc.right - rc.left).max(1) as u32;
            let height_px = (rc.bottom - rc.top).max(1) as u32;

            let desktop_interop: ICompositorDesktopInterop = gfx.compositor.cast()?;
            let target = desktop_interop.CreateDesktopWindowTarget(hwnd, false)?;
            let root = gfx.compositor.CreateContainerVisual()?;
            root.SetSize(Vector2::new(width_px as f32, height_px as f32))?;
            target.SetRoot(&root)?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width_px,
                Height: height_px,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };
            let swap_chain =
                gfx.dxgi_factory
                    .CreateSwapChainForComposition(&gfx.d3d_device, &sc_desc, None)?;

            let comp_interop: ICompositorInterop = gfx.compositor.cast()?;
            let comp_surface = comp_interop.CreateCompositionSurfaceForSwapChain(&swap_chain)?;
            let surface_brush = gfx
                .compositor
                .CreateSurfaceBrushWithSurface(&comp_surface)?;

            let content_visual = gfx.compositor.CreateSpriteVisual()?;
            content_visual.SetSize(Vector2::new(width_px as f32, height_px as f32))?;
            content_visual.SetBrush(&surface_brush)?;

            root.Children()?.InsertAtTop(&content_visual)?;

            let d2d_ctx = gfx
                .d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            bind_swapchain_target(&d2d_ctx, &swap_chain, dpi_scale)?;

            Ok(Self {
                compositor: gfx.compositor.clone(),
                _target: target,
                _root: root,
                content_visual,
                swap_chain,
                d2d_ctx,
                width_px,
                height_px,
            })
        }
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi_scale: f32) -> Result<()> {
        let width_px = width_px.max(1);
        let height_px = height_px.max(1);
        if width_px != self.width_px || height_px != self.height_px {
            unsafe {
                self.d2d_ctx.SetTarget(None);
                self.swap_chain.ResizeBuffers(
                    2,
                    width_px,
                    height_px,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                bind_swapchain_target(&self.d2d_ctx, &self.swap_chain, dpi_scale)?;
            }
            self.width_px = width_px;
            self.height_px = height_px;
        }
        let _ = self
            ._root
            .SetSize(Vector2::new(width_px as f32, height_px as f32));
        let _ = self
            .content_visual
            .SetSize(Vector2::new(width_px as f32, height_px as f32));
        Ok(())
    }

    pub fn fade(&self, opacity: f32) {
        if let Ok(anim) = self.compositor.CreateScalarKeyFrameAnimation() {
            let _ = anim.InsertKeyFrame(1.0, opacity);
            let _ = anim.SetDuration(windows::Foundation::TimeSpan { Duration: 2200000 });
            let _ = self.content_visual.StartAnimation(h!("Opacity"), &anim);
        }
    }
    pub fn present(&self) {
        unsafe {
            let _ = self.swap_chain.Present(1, DXGI_PRESENT(0));
        }
    }

    /// Animate only the composited visual. Replacing a running animation without
    /// a zero keyframe starts from the current presentation value on close.
    pub fn animate_popup(
        &self,
        motion: crate::motion::Motion,
        origin: (f32, f32),
        closing: bool,
    ) -> u32 {
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
        };
        let mut enabled = windows::Win32::Foundation::BOOL(1);
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(std::ptr::addr_of_mut!(enabled).cast()),
                Default::default(),
            );
        }
        let Some(t) = motion.transition(
            (self.width_px as f32, self.height_px as f32),
            origin,
            closing,
            enabled.as_bool(),
        ) else {
            return 0;
        };
        if self.run_popup(&t, closing).is_err() {
            let _ = self.content_visual.StopAnimation(h!("Scale"));
            let _ = self.content_visual.StopAnimation(h!("Opacity"));
            let _ = self.content_visual.SetScale(Vector3::new(1., 1., 1.));
            let _ = self.content_visual.SetOpacity(1.);
            return 0;
        }
        t.ms
    }

    fn run_popup(&self, t: &crate::motion::Transition, closing: bool) -> Result<()> {
        let c = &self.compositor;
        let v = &self.content_visual;
        let duration = |ms: u32| TimeSpan {
            Duration: i64::from(ms) * 10_000,
        };
        let ease = if closing {
            c.CreateCubicBezierEasingFunction(Vector2::new(0.38, 0.), Vector2::new(0.82, 0.62))?
        } else {
            c.CreateCubicBezierEasingFunction(Vector2::new(0.18, 0.82), Vector2::new(0.25, 1.))?
        };
        if t.scale != (1., 1.) {
            v.SetCenterPoint(Vector3::new(t.pivot.0, t.pivot.1, 0.))?;
            let scale = c.CreateVector3KeyFrameAnimation()?;
            let small = Vector3::new(t.scale.0, t.scale.1, 1.);
            let full = Vector3::new(1., 1., 1.);
            if closing {
                scale.InsertKeyFrameWithEasingFunction(1., small, &ease)?;
            } else {
                scale.InsertKeyFrame(0., small)?;
                if t.spring {
                    // Settle inward rather than overshooting the HWND boundary.
                    scale.InsertKeyFrameWithEasingFunction(0.61, full, &ease)?;
                    let settle = 1. - (1. - t.scale.0) * 0.049;
                    let soft = c.CreateCubicBezierEasingFunction(
                        Vector2::new(0.42, 0.),
                        Vector2::new(0.58, 1.),
                    )?;
                    scale.InsertKeyFrameWithEasingFunction(
                        0.79,
                        Vector3::new(settle, settle, 1.),
                        &soft,
                    )?;
                }
                scale.InsertKeyFrameWithEasingFunction(1., full, &ease)?;
            }
            scale.SetDuration(duration(t.ms))?;
            v.StartAnimation(h!("Scale"), &scale)?;
        }
        let alpha = c.CreateScalarKeyFrameAnimation()?;
        if !closing {
            alpha.InsertKeyFrame(0., 0.)?;
        }
        alpha.InsertKeyFrameWithEasingFunction(1., if closing { 0. } else { 1. }, &ease)?;
        let fade_ms = if closing || t.scale == (1., 1.) {
            t.ms
        } else {
            t.ms * 3 / 4
        };
        alpha.SetDuration(duration(fade_ms))?;
        v.StartAnimation(h!("Opacity"), &alpha)
    }
}

unsafe fn bind_swapchain_target(
    d2d_ctx: &ID2D1DeviceContext,
    swap_chain: &IDXGISwapChain1,
    dpi_scale: f32,
) -> Result<()> {
    let surface: IDXGISurface = swap_chain.GetBuffer(0)?;
    let dpi = 96.0 * dpi_scale;
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        colorContext: std::mem::ManuallyDrop::new(None),
    };
    let bitmap: ID2D1Bitmap1 = d2d_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
    d2d_ctx.SetTarget(&bitmap);
    d2d_ctx.SetDpi(dpi, dpi);
    Ok(())
}
