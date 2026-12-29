//! Draws into memory with Windows' software renderer, so these run without a graphics card.
use super::gpu::device;
use super::renderer::{Pictures, Renderer};
use egui::epaint::{ClippedPrimitive, ImageDelta, Mesh, Primitive};
use egui::{pos2, Color32, ColorImage, Rect, TextureId, TextureOptions, TexturesDelta};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

const ID: TextureId = TextureId::Managed(0);

struct Screen {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    renderer: Renderer,
}

impl Screen {
    fn new() -> Self {
        let (device, ctx) = device(D3D_DRIVER_TYPE_WARP).unwrap();
        let renderer = Renderer::new(&device, &ctx).unwrap();
        Self { device, ctx, renderer }
    }

    /// Draws the texture over the whole of a `w` × `h` picture (one pixel each) and reads it back.
    fn draw(&mut self, w: u32, h: u32, points: f32, tint: Color32, pictures: &Pictures) -> Vec<[u8; 4]> {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(w as f32 / points, h as f32 / points));
        let mut mesh = Mesh::with_texture(ID);
        mesh.add_rect_with_uv(area, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        let meshes = [ClippedPrimitive { clip_rect: area, primitive: Primitive::Mesh(mesh) }];
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        unsafe {
            let (mut to, mut view, mut copy) = (None, None, None);
            self.device.CreateTexture2D(&desc, None, Some(&mut to)).unwrap();
            let to = to.unwrap();
            self.device.CreateRenderTargetView(&to, None, Some(&mut view)).unwrap();
            self.renderer.draw(&view.unwrap(), [w, h], points, &meshes, pictures).unwrap();
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            self.device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
            let copy = copy.unwrap();
            self.ctx.CopyResource(&copy, &to);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| *m.pData.cast::<u8>().add((y * m.RowPitch + x * 4) as usize).cast::<[u8; 4]>())
                .collect()
        }
    }
}

fn change(delta: ImageDelta) -> TexturesDelta {
    let mut d = TexturesDelta::default();
    d.set.entry(ID).or_default().push(delta);
    d
}

/// 13 × 5, every pixel different: rows whose width isn't a multiple of what graphics cards align to.
fn picture() -> ColorImage {
    ColorImage::new([13, 5], (0..65).map(|i| Color32::from_rgb(i * 3, 255 - i, i)).collect())
}

// egui adds letters to its text atlas piece by piece. Catches a piece landing in the wrong rows on
// cards that pad each row (garbled text), which a renderer that ignores the padding does.
#[test]
fn part_of_a_texture_is_replaced_in_the_right_place() {
    let (mut s, mut p) = (Screen::new(), Pictures::default());
    p.update(&mut change(ImageDelta::full(picture(), TextureOptions::LINEAR)), Some(&mut s.renderer)).unwrap();
    s.draw(13, 5, 1.0, Color32::WHITE, &p);
    let patch = ColorImage::filled([3, 2], Color32::from_rgb(9, 8, 7));
    p.update(&mut change(ImageDelta::partial([7, 2], patch, TextureOptions::LINEAR)), Some(&mut s.renderer)).unwrap();
    let mut want: Vec<[u8; 4]> = picture().pixels.iter().map(|c| c.to_array()).collect();
    for (x, y) in [(7, 2), (8, 2), (9, 2), (7, 3), (8, 3), (9, 3)] {
        want[y * 13 + x] = [9, 8, 7, 255];
    }
    assert_eq!(s.draw(13, 5, 1.0, Color32::WHITE, &p), want);
}

// egui sends each texture once. Catches text and icons staying missing after the graphics driver
// restarts, including letters added while there was no device at all.
#[test]
fn textures_come_back_on_a_new_device() {
    let (mut old, mut p) = (Screen::new(), Pictures::default());
    p.update(&mut change(ImageDelta::full(picture(), TextureOptions::LINEAR)), Some(&mut old.renderer)).unwrap();
    old.draw(13, 5, 1.0, Color32::WHITE, &p);
    drop(old);
    let dot = ColorImage::filled([1, 1], Color32::from_rgb(1, 2, 3));
    p.update(&mut change(ImageDelta::partial([0, 0], dot, TextureOptions::LINEAR)), None).unwrap();
    let mut want: Vec<[u8; 4]> = picture().pixels.iter().map(|c| c.to_array()).collect();
    want[0] = [1, 2, 3, 255];
    assert_eq!(Screen::new().draw(13, 5, 1.0, Color32::WHITE, &p), want);
}

// The whole reason for this renderer: catches the window losing its transparency (black behind
// Acrylic and Glass), and a picture that doesn't fill the window at other display scales.
#[test]
fn transparency_reaches_the_window_at_any_scale() {
    let (mut s, mut p) = (Screen::new(), Pictures::default());
    let white = ColorImage::filled([1, 1], Color32::WHITE);
    p.update(&mut change(ImageDelta::full(white, TextureOptions::LINEAR)), Some(&mut s.renderer)).unwrap();
    let half = Color32::from_rgba_premultiplied(100, 50, 0, 128);
    for points in [1.0, 1.25, 1.5, 2.0] {
        assert_eq!(s.draw(20, 10, points, half, &p), vec![[100, 50, 0, 128]; 200], "at {points}");
    }
}
