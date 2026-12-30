//! The fine grain of Frosted glass: one small square of noise, repeated over the window.
use egui::{Color32, ColorImage, Context, Mesh, Rect, TextureHandle, TextureOptions};

/// Side of the noise square in pixels: big enough that the repeat isn't seen.
const SIDE: usize = 256;

/// The grain over `rect`, except inside `clear`. `strength` (0 to 1) is how light or dark the
/// strongest speck is.
pub fn shape(ctx: &Context, rect: Rect, clear: &[Rect], strength: f32) -> Mesh {
    // One noise dot per screen pixel at any display scale, or the grain turns into blotches.
    let side = SIDE as f32 / ctx.pixels_per_point();
    let mut mesh = Mesh::with_texture(texture(ctx).id());
    let tint = Color32::from_white_alpha((strength.clamp(0.0, 1.0) * 255.0) as u8);
    // A grid with a line at every repeat of the noise and every edge of `clear`: each of its cells
    // is then wholly inside or outside, and within one copy of the noise.
    let lines = |from: f32, to: f32, edges: &mut dyn Iterator<Item = f32>| {
        let mut v: Vec<f32> = edges.filter(|x| *x > from && *x < to).collect();
        v.extend((0..).map(|i| from + i as f32 * side).take_while(|x| *x < to));
        v.push(to);
        v.sort_by(f32::total_cmp);
        v.dedup();
        v
    };
    let xs = lines(rect.left(), rect.right(), &mut clear.iter().flat_map(|c| [c.left(), c.right()]));
    let ys = lines(rect.top(), rect.bottom(), &mut clear.iter().flat_map(|c| [c.top(), c.bottom()]));
    for y in ys.windows(2) {
        for x in xs.windows(2) {
            let cell = Rect::from_min_max(egui::pos2(x[0], y[0]), egui::pos2(x[1], y[1]));
            if clear.iter().any(|c| c.contains(cell.center())) {
                continue;
            }
            let at = (cell.center() - rect.min) / side;
            let start = rect.min + at.floor() * side;
            let uv = Rect::from_min_max(((cell.min - start) / side).to_pos2(), ((cell.max - start) / side).to_pos2());
            mesh.add_rect_with_uv(cell, uv, tint);
        }
    }
    mesh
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
