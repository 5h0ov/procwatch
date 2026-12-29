//! The Direct3D 11 device and the picture it hands to the compositor.
use super::renderer::{Pictures, Renderer};
use egui::epaint::ClippedPrimitive;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

pub struct Gpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    composition: IDCompositionDevice,
    pub renderer: Renderer,
    window: Option<Attached>,
}

/// What exists once there's a window to draw in.
struct Attached {
    swap: IDXGISwapChain1,
    size: [u32; 2],
    target: Option<ID3D11RenderTargetView>,
    // Held so the window keeps showing the swap chain.
    _root: (IDCompositionTarget, IDCompositionVisual),
}

impl Gpu {
    /// The graphics card, or without one that works (or when `software` is asked for) Windows' own
    /// software renderer.
    pub fn start(software: bool) -> Result<Gpu> {
        if software {
            return Self::on(D3D_DRIVER_TYPE_WARP);
        }
        Self::hardware().or_else(|_| Self::on(D3D_DRIVER_TYPE_WARP))
    }

    /// The card Windows gives procwatch: the one the main display is on (on a laptop with two,
    /// normally the integrated one, so the other can stay off), or the user's choice in Windows'
    /// graphics settings.
    pub fn hardware() -> Result<Gpu> {
        Self::on(D3D_DRIVER_TYPE_HARDWARE)
    }

    fn on(kind: D3D_DRIVER_TYPE) -> Result<Gpu> {
        let (device, ctx) = device(kind)?;
        // SAFETY: a live device.
        let composition: IDCompositionDevice = unsafe { DCompositionCreateDevice(&device.cast::<IDXGIDevice>()?) }?;
        let renderer = Renderer::new(&device, &ctx)?;
        Ok(Gpu { device, ctx, composition, renderer, window: None })
    }

    pub fn attach(&mut self, hwnd: isize, size: [u32; 2]) -> Result<()> {
        let size = size.map(|v| v.max(1));
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            // The point of all this: the compositor respects the picture's transparency.
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            ..Default::default()
        };
        // SAFETY: live objects of one device, and a window that outlives them (see `Running`).
        unsafe {
            let dxgi: IDXGIDevice1 = self.device.cast()?;
            // One frame at a time, so the picture never trails behind the mouse.
            dxgi.SetMaximumFrameLatency(1)?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let swap = factory.CreateSwapChainForComposition(&self.device, &desc, None)?;
            let target = self.composition.CreateTargetForHwnd(HWND(hwnd as *mut _), true)?;
            let visual = self.composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            target.SetRoot(&visual)?;
            self.composition.Commit()?;
            self.window = Some(Attached { swap, size, target: None, _root: (target, visual) });
        }
        Ok(())
    }

    /// Draws one frame and shows it. An error means the device is gone (the driver restarted or was
    /// updated, or the card was removed): start a new one.
    pub fn paint(
        &mut self,
        size: [u32; 2],
        points: f32,
        meshes: &[ClippedPrimitive],
        pictures: &Pictures,
    ) -> Result<()> {
        let Some(w) = &mut self.window else { return Ok(()) };
        // SAFETY: live objects of one device; nothing refers to the old buffers when they're resized.
        unsafe {
            if w.size != size {
                w.target = None;
                self.ctx.ClearState();
                w.swap.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                w.size = size;
            }
            if w.target.is_none() {
                let buffer: ID3D11Texture2D = w.swap.GetBuffer(0)?;
                self.device.CreateRenderTargetView(&buffer, None, Some(&mut w.target))?;
            }
            if let Some(target) = &w.target {
                self.renderer.draw(target, size, points, meshes, pictures)?;
            }
            w.swap.Present(1, DXGI_PRESENT(0)).ok()
        }
    }
}

pub fn device(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut ctx) = (None, None);
    // SAFETY: out-pointers that live through the call.
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            // Used from one thread, and without the driver starting threads of its own: less memory.
            D3D11_CREATE_DEVICE_BGRA_SUPPORT
                | D3D11_CREATE_DEVICE_SINGLETHREADED
                | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
            Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut ctx),
        )?;
    }
    match (device, ctx) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(windows::Win32::Foundation::E_FAIL.into()),
    }
}
