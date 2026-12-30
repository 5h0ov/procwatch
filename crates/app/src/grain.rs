//! The fine grain of Frosted glass: one small square of noise, repeated over the window.
use egui::{Color32, ColorImage, Context, Mesh, Painter, Rect, TextureHandle, TextureOptions};

/// Side of the noise square in pixels: big enough that the repeat isn't seen.
const SIDE: usize = 256;

/// Draws the grain over `rect`. `strength` (0 to 1) is how light or dark the strongest speck is.
pub fn paint(painter: &Painter, rect: Rect, strength: f32) {
    let ctx = painter.ctx();
    // One noise dot per screen pixel at any display scale, or the grain turns into blotches.
    let side = SIDE as f32 / ctx.pixels_per_point();
    let mut mesh = Mesh::with_texture(texture(ctx).id());
    let tint = Color32::from_white_alpha((strength.clamp(0.0, 1.0) * 255.0) as u8);
    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let mut y = rect.top();
    while y < rect.bottom() {
        let mut x = rect.left();
        while x < rect.right() {
            mesh.add_rect_with_uv(Rect::from_min_size(egui::pos2(x, y), egui::Vec2::splat(side)), uv, tint);
            x += side;
        }
        y += side;
    }
    painter.with_clip_rect(rect).add(mesh);
}

/// The noise, made the first time it's needed and kept.
fn texture(ctx: &Context) -> TextureHandle {
    let id = egui::Id::unique("grain");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let mut seed = 0x9E37_79B9_u32;
    let mut random = || {
        // xorshift: plenty for noise, and the same grain every time.
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let pixels = (0..SIDE * SIDE)
        .map(|_| {
            // Mostly faint specks, few strong ones; as much light as dark, so the colour stays the same.
            let v = random() - random();
            let a = (v.abs() * 255.0) as u8;
            if v > 0.0 {
                Color32::from_white_alpha(a)
            } else {
                Color32::from_black_alpha(a)
            }
        })
        .collect();
    let t = ctx.load_texture("grain", ColorImage::new([SIDE, SIDE], pixels), TextureOptions::NEAREST);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}
