//! Colours and fonts. Neutral greys, one accent colour (charts and the selected item only),
//! no shadows or gradients.
use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use procwatch_core::settings::{Backdrop, Theme, ThemePreset};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    /// `card` for things that float over other content (tooltips, dialogs): never see-through.
    pub popup: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub hover: Color32,
    pub accent: Color32,
}

/// Background opacity (1.0 = solid). Set by `apply`; read by every palette lookup.
static OPACITY_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000); // 1.0

/// 0: flat panels. 1: glass. 2: glass coloured with the accent. 3: glass with grain. Set by `apply`.
static GLASS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn glass() -> u8 {
    GLASS.load(std::sync::atomic::Ordering::Relaxed)
}

fn opacity() -> f32 {
    f32::from_bits(OPACITY_BITS.load(std::sync::atomic::Ordering::Relaxed))
}

fn with_alpha(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Alpha for a surface drawn on top of the page background so that, stacked, the two cover
/// `target` of what's behind the window. Stacking alphas a and b covers a + b·(1 − a), so without
/// this, cards on a 60% page would cover ~90% and the blur or see-through would vanish.
fn on_page(target: f32, page: f32) -> f32 {
    if page >= 1.0 {
        1.0
    } else {
        ((target - page) / (1.0 - page)).clamp(0.0, 1.0)
    }
}

/// Text colour that stays readable on `fill`: near-black on light colours (yellow, lime, orange
/// accents), white on dark ones. Uses relative luminance (WCAG), so it's decided per colour, not
/// per theme.
pub fn text_on(fill: Color32) -> Color32 {
    let lin = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let l = 0.2126 * lin(fill.r()) + 0.7152 * lin(fill.g()) + 0.0722 * lin(fill.b());
    // Above ~0.18, black text has the higher contrast ratio.
    if l > 0.18 {
        Color32::from_rgb(0x14, 0x14, 0x14)
    } else {
        Color32::WHITE
    }
}

pub fn palette(dark: bool, accent: [u8; 3]) -> Palette {
    let p = base_palette(dark, accent);
    let o = opacity();
    if glass() > 0 {
        return glass_palette(p, dark, o, glass());
    }
    // Only backgrounds fade; text, borders and the accent stay solid so everything stays readable.
    // The page (and sidebar) take the chosen opacity. Cards and hover highlights sit on the page and
    // add only a little, so the total is the same everywhere and the window doesn't turn solid.
    Palette {
        bg: with_alpha(p.bg, o),
        sidebar: with_alpha(p.sidebar, o),
        card: with_alpha(p.card, on_page((o + 0.06).min(1.0), o)),
        // Hover and selected fills carry text, so they stay mostly opaque: at high transparency
        // over a bright window the text would otherwise vanish into them.
        hover: with_alpha(p.hover, on_page((o + 0.12).clamp(0.85, 1.0), o)),
        // Lines fade too (never fully), or they stand out as hard strokes over what's behind.
        border: with_alpha(p.border, 0.3 + 0.7 * o),
        // Greys that are easy to read on a flat colour get lost over what's behind.
        muted: p.muted.lerp_to_gamma(p.text, 1.2 * (1.0 - o).min(0.5)),
        ..p
    }
}

/// The blur shows through a thin film of the theme's background, and panels lighten it (or, in a
/// light theme, whiten it) instead of covering it with a colour of their own.
fn glass_palette(p: Palette, dark: bool, o: f32, kind: u8) -> Palette {
    // Frosted glass is milkier than clear glass.
    let film = film(if kind == 3 { FROSTED_FILM } else { GLASS_FILM }, o);
    let tinted = kind == 2;
    // A darker (or whiter) film keeps text as readable while covering less of what's behind. Near
    // solid it returns to the theme's own colour.
    let deep = |c: Color32| c.lerp_to_gamma(if dark { Color32::BLACK } else { Color32::WHITE }, 0.6 * (1.0 - film));
    let (panel, edge, hover) = if dark { (0.07, 0.18, 0.14) } else { (0.34, 0.70, 0.60) };
    let tint = |c: Color32| if tinted { c.lerp_to_gamma(p.accent, if dark { 0.45 } else { 0.35 }) } else { c };
    let white = |a| with_alpha(Color32::WHITE, a);
    let text = p.text.lerp_to_gamma(if dark { Color32::WHITE } else { Color32::BLACK }, 0.6);
    Palette {
        bg: with_alpha(deep(tint(p.bg)), film),
        sidebar: with_alpha(deep(tint(p.sidebar)), (film + 0.08).min(1.0)),
        card: white(panel),
        popup: tint(p.popup),
        hover: white(hover),
        border: white(edge),
        // Greys that are easy to read on a flat colour get lost over a moving background.
        text,
        muted: p.muted.lerp_to_gamma(text, 0.7),
        ..p
    }
}

/// How much of the theme's colour covers what's behind, at 90% and at 100% transparency.
type Film = (f32, f32);

/// The film at `opacity`. It thins evenly up to 90%, where text is still easy to read over most
/// windows; the last stretch goes quickly to as clear as that background gets.
fn film((at_90, at_100): Film, opacity: f32) -> f32 {
    let o = opacity.clamp(0.0, 1.0);
    if o < 0.1 {
        egui::lerp(at_100..=at_90, o / 0.1)
    } else {
        egui::lerp(at_90..=1.0, (o - 0.1) / 0.9)
    }
}

/// Acrylic keeps more of the theme's colour than glass: the calm, easy-to-read one.
const ACRYLIC_FILM: Film = (0.62, 0.40);
const GLASS_FILM: Film = (0.38, 0.08);
const FROSTED_FILM: Film = (0.44, 0.20);

/// The panels drawn this frame, which Frosted glass's grain stays out of: behind text it's a
/// distraction.
static PANELS: std::sync::Mutex<Vec<egui::Rect>> = std::sync::Mutex::new(Vec::new());

/// Keeps a place for Frosted glass's grain under everything drawn after this; `grain` fills it once
/// the panels are known. `None` on the other backgrounds.
pub fn grain_place(painter: &egui::Painter) -> Option<egui::layers::ShapeIdx> {
    PANELS.lock().unwrap().clear();
    (glass() == 3).then(|| painter.add(egui::Shape::Noop))
}

/// Draws the grain over the window, around the panels, in the place kept for it.
pub fn grain(painter: &egui::Painter, place: egui::layers::ShapeIdx, rect: egui::Rect, p: Palette) {
    // The page's film goes on top and hides part of it: draw it that much stronger.
    let seen = 1.0 - p.bg.a() as f32 / 255.0;
    let mesh = crate::grain::shape(painter.ctx(), rect, &PANELS.lock().unwrap(), GRAIN / seen.max(GRAIN));
    painter.set(place, mesh);
}

/// How light or dark the strongest speck looks.
const GRAIN: f32 = 0.06;

/// A panel's background (every card on every page). Glass also gets a bright line along its top
/// edge, where light catches it.
pub fn panel(painter: &egui::Painter, rect: egui::Rect, p: Palette) {
    PANELS.lock().unwrap().push(rect.intersect(painter.clip_rect()));
    painter.add(panel_shape(rect, p));
}

/// A panel as big as what `add` draws in it, for cards that aren't given a size.
pub fn panel_around(ui: &mut egui::Ui, margin: f32, p: Palette, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    let behind = ui.painter().add(egui::Shape::Noop);
    let r = egui::Frame::NONE.inner_margin(margin).show(ui, add).response;
    PANELS.lock().unwrap().push(r.rect.intersect(ui.clip_rect()));
    ui.painter().set(behind, panel_shape(r.rect, p));
    r
}

fn panel_shape(rect: egui::Rect, p: Palette) -> egui::Shape {
    let r = panel_radius();
    let edge = Stroke::new(1.0, p.border);
    let mut shapes = vec![egui::epaint::RectShape::new(rect, r, p.card, edge, egui::StrokeKind::Inside).into()];
    if glass() > 0 {
        let y = rect.top() + 0.5;
        let (a, b) = (rect.left() + r, rect.right() - r);
        let mid = (a + b) / 2.0;
        // Brightest in the middle and gone by the corners, so it reads as a reflection.
        let shine = with_alpha(Color32::WHITE, 0.45);
        let mut m = egui::Mesh::default();
        for (x, c) in [(a, Color32::TRANSPARENT), (mid, shine), (b, Color32::TRANSPARENT)] {
            m.colored_vertex(egui::pos2(x, y - 0.5), c);
            m.colored_vertex(egui::pos2(x, y + 0.5), c);
        }
        for i in [0, 2] {
            m.add_triangle(i, i + 1, i + 2);
            m.add_triangle(i + 1, i + 2, i + 3);
        }
        shapes.push(m.into());
    }
    egui::Shape::Vec(shapes)
}

/// How round a panel's corners are.
pub fn panel_radius() -> f32 {
    if glass() > 0 {
        12.0
    } else {
        6.0
    }
}

/// The chosen colour preset, set by `apply` (index into `ThemePreset::ALL`).
static PRESET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn preset() -> ThemePreset {
    ThemePreset::ALL[PRESET.load(std::sync::atomic::Ordering::Relaxed).min(ThemePreset::ALL.len() - 1)]
}

/// A preset's colours from its published palette, with greys moved where needed so that muted text
/// is readable on every surface (4.5:1, also on a hovered row) and card edges can be seen: bg, sidebar, card, border, text, muted, hover,
/// accent (charts and selection).
fn preset_palette(t: ThemePreset) -> Option<Palette> {
    let c = |v: u32| Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
    let p = |v: [u32; 8]| Palette {
        bg: c(v[0]),
        sidebar: c(v[1]),
        card: c(v[2]),
        popup: c(v[2]),
        border: c(v[3]),
        text: c(v[4]),
        muted: c(v[5]),
        hover: c(v[6]),
        accent: c(v[7]),
    };
    Some(match t {
        ThemePreset::Default => return None,
        ThemePreset::GitHubDark => p([0x0D1117, 0x010409, 0x161B22, 0x30363D, 0xE6EDF3, 0x8D96A0, 0x21262D, 0x2F81F7]),
        ThemePreset::OneDark => p([0x282C34, 0x21252B, 0x2F343E, 0x434955, 0xDCDFE4, 0x9DA5B4, 0x353B45, 0x61AFEF]),
        ThemePreset::Dracula => p([0x282A36, 0x21222C, 0x343746, 0x4B4E61, 0xF8F8F2, 0xB0B5D1, 0x44475A, 0xBD93F9]),
        ThemePreset::Nord => p([0x2E3440, 0x2B303B, 0x3B4252, 0x4D5667, 0xECEFF4, 0xB3BCCD, 0x434C5E, 0x88C0D0]),
        ThemePreset::Monokai => p([0x272822, 0x1E1F1C, 0x31322C, 0x49483E, 0xF8F8F2, 0xACA78F, 0x3E3D32, 0xA6E22E]),
        ThemePreset::SolarizedDark => {
            p([0x002B36, 0x00252F, 0x073642, 0x174C57, 0xEEE8D5, 0x98A5A4, 0x0B3F4C, 0x268BD2])
        }
        ThemePreset::GruvboxDark => p([0x282828, 0x1D2021, 0x32302F, 0x504945, 0xEBDBB2, 0xAFA089, 0x3C3836, 0xFABD2F]),
        ThemePreset::CatppuccinMocha => {
            p([0x1E1E2E, 0x181825, 0x262637, 0x3A3C4F, 0xCDD6F4, 0xA6ADC8, 0x313244, 0x89B4FA])
        }
        ThemePreset::TokyoNight => p([0x1A1B26, 0x16161E, 0x1F2335, 0x34394F, 0xC0CAF5, 0x9AA5CE, 0x292E42, 0x7AA2F7]),
        ThemePreset::GitHubLight => p([0xF6F8FA, 0xEFF2F5, 0xFFFFFF, 0xD0D7DE, 0x1F2328, 0x636B74, 0xEAEEF2, 0x0969DA]),
        ThemePreset::SolarizedLight => {
            p([0xFDF6E3, 0xEEE8D5, 0xFFFBEF, 0xDDD6C1, 0x073642, 0x506970, 0xE9E2CC, 0x268BD2])
        }
        ThemePreset::GruvboxLight => {
            p([0xFBF1C7, 0xF2E5BC, 0xFFF8DA, 0xD5C4A1, 0x3C3836, 0x695F57, 0xEBDBB2, 0xB57614])
        }
        ThemePreset::CatppuccinLatte => {
            p([0xEFF1F5, 0xE6E9EF, 0xFFFFFF, 0xCCD0DA, 0x4C4F69, 0x5F627A, 0xDCE0E8, 0x1E66F5])
        }
    })
}

fn base_palette(dark: bool, accent: [u8; 3]) -> Palette {
    preset_palette(preset()).unwrap_or_else(|| default_palette(dark, accent))
}

/// procwatch's own colours (the Default preset).
pub fn default_palette(dark: bool, accent: [u8; 3]) -> Palette {
    let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
    if dark {
        Palette {
            bg: Color32::from_rgb(0x1E, 0x1F, 0x22),
            sidebar: Color32::from_rgb(0x19, 0x1A, 0x1C),
            card: Color32::from_rgb(0x24, 0x25, 0x29),
            popup: Color32::from_rgb(0x24, 0x25, 0x29),
            border: Color32::from_rgb(0x39, 0x3B, 0x40),
            text: Color32::from_rgb(0xE4, 0xE5, 0xE8),
            muted: Color32::from_rgb(0x9A, 0x9C, 0xA3),
            hover: Color32::from_rgb(0x2B, 0x2D, 0x31),
            accent,
        }
    } else {
        Palette {
            bg: Color32::from_rgb(0xF7, 0xF7, 0xF8),
            sidebar: Color32::from_rgb(0xEE, 0xEF, 0xF1),
            card: Color32::WHITE,
            popup: Color32::WHITE,
            border: Color32::from_rgb(0xD8, 0xD9, 0xDE),
            text: Color32::from_rgb(0x1D, 0x1E, 0x21),
            muted: Color32::from_rgb(0x65, 0x68, 0x70),
            hover: Color32::from_rgb(0xE6, 0xE7, 0xEA),
            accent,
        }
    }
}

fn visuals(p: Palette, dark: bool) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.faint_bg_color = p.hover;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.window_corner_radius = CornerRadius::same(6);
    v.override_text_color = Some(p.text);
    // Fills, not outlines: outlines look busy over a blurred or see-through background.
    v.selection.bg_fill = selection_fill(p, true);
    // No outline (zero width), but the colour stays: selected text in a text box is drawn in it,
    // and with `Stroke::NONE` (transparent) the selected text vanished.
    v.selection.stroke = Stroke::new(0.0, p.text);
    v.hyperlink_color = p.accent;
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(4);
        w.bg_stroke = Stroke::NONE;
    }
    // Separators and table lines keep a faint line.
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.bg_fill = p.card;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    // Checkbox boxes, radio dots and slider rails: a shade off the card, or an unticked checkbox
    // is invisible (buttons use `weak_bg_fill`, below, and stay flat).
    v.widgets.inactive.bg_fill = p.hover;
    v.widgets.inactive.weak_bg_fill = p.card;
    v.widgets.hovered.bg_fill = p.hover;
    v.widgets.hovered.weak_bg_fill = p.hover;
    v.widgets.active.bg_fill = p.hover;
    v.widgets.active.weak_bg_fill = p.hover;
    v
}

/// `opacity` is the window background opacity: 1.0 solid, lower lets the backdrop show through.
pub fn apply(
    ctx: &egui::Context,
    theme: Theme,
    preset: ThemePreset,
    accent: [u8; 3],
    opacity: f32,
    backdrop: Backdrop,
) {
    let glass = match backdrop {
        Backdrop::Glass => 1,
        Backdrop::TintedGlass => 2,
        Backdrop::FrostedGlass => 3,
        _ => 0,
    };
    GLASS.store(glass, std::sync::atomic::Ordering::Relaxed);
    PRESET.store(ThemePreset::ALL.iter().position(|t| *t == preset).unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    // Blur is only its own choice where Windows has it; elsewhere a saved one is drawn as Acrylic.
    let acrylic = match backdrop {
        Backdrop::Acrylic => true,
        Backdrop::Blur => !procwatch_platform::caps().plain_blur,
        _ => false,
    };
    let opacity = if acrylic { film(ACRYLIC_FILM, opacity) } else { opacity };
    OPACITY_BITS.store(opacity.clamp(0.0, 1.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
    // An app, not a document: labels shouldn't select like text on a web page.
    ctx.all_styles_mut(|s| {
        s.interaction.selectable_labels = false;
        // Tooltips appear almost at once (egui default 0.5 s); 50 ms stops flashes when sweeping past.
        s.interaction.tooltip_delay = 0.05;
        // Keep a tooltip open while the pointer moves over the same item (egui hides it by default).
        s.interaction.show_tooltips_only_when_still = false;
        // No fade animations: each one keeps redrawing for a while after every data update, which
        // roughly tripled idle frames. Instant changes also suit a monitoring tool.
        s.animation_time = 0.0;
        // Scrollbars, macOS style: hidden until the pointer is over the list (or it scrolls), thin,
        // one width, and in a gutter of their own so the thumb never sits on top of the data.
        let sc = &mut s.spacing.scroll;
        sc.floating = true;
        sc.bar_width = 6.0;
        sc.floating_width = 6.0;
        sc.floating_allocated_width = 10.0;
        sc.bar_inner_margin = 2.0;
        sc.bar_outer_margin = 2.0;
        sc.handle_min_length = 24.0;
        sc.foreground_color = true;
        sc.dormant_background_opacity = 0.0;
        sc.active_background_opacity = 0.0;
        sc.interact_background_opacity = 0.0;
        sc.dormant_handle_opacity = 0.0;
        sc.active_handle_opacity = 0.3;
        sc.interact_handle_opacity = 0.5;
    });
    // Popups (tooltips, menus) float over other content, so they stay solid at any transparency:
    // a see-through tooltip shows the table text behind it through its own.
    for dark in [true, false] {
        let p = palette(dark, accent);
        let mut v = visuals(p, dark);
        v.window_fill = p.popup;
        ctx.set_visuals_of(if dark { egui::Theme::Dark } else { egui::Theme::Light }, v);
    }
    // A preset has its own light or dark mode; Default follows the Theme setting.
    let theme = match preset.dark() {
        Some(true) => Theme::Dark,
        Some(false) => Theme::Light,
        None => theme,
    };
    ctx.set_theme(match theme {
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
        Theme::System => egui::ThemePreference::System,
    });
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = procwatch_platform::system_ui_font() {
        fonts.font_data.insert("system-ui".into(), FontData::from_owned(bytes).into());
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "system-ui".into());
    }
    // Lucide icons (ISC licence, assets/LUCIDE-LICENSE), cut down to the glyphs procwatch uses
    // so it adds ~11 KB. Its own family, so its glyphs never stand in for text. Same on every OS.
    fonts.font_data.insert("icons".into(), FontData::from_static(include_bytes!("../assets/lucide-subset.ttf")).into());
    fonts.families.insert(FontFamily::Name(ICONS.into()), vec!["icons".into()]);
    ctx.set_fonts(fonts);
}

const ICONS: &str = "icons";

/// Lucide glyphs, by the name Lucide gives them. Adding one means adding its codepoint to the
/// subset too (see assets/README-icons.md).
pub mod icons {
    pub const ACTIVITY: char = '\u{E038}';
    pub const CPU: char = '\u{E0A9}';
    pub const MEMORY_STICK: char = '\u{E445}';
    pub const GPU: char = '\u{E66A}';
    pub const HARD_DRIVE: char = '\u{E0ED}';
    pub const ETHERNET_PORT: char = '\u{E620}';
    pub const WIFI: char = '\u{E1AE}';
    pub const BATTERY_FULL: char = '\u{E055}';
    pub const ZAP: char = '\u{E1B4}';
    pub const THERMOMETER: char = '\u{E186}';
    pub const NETWORK: char = '\u{E125}';
    pub const GAUGE: char = '\u{E1BF}';
    pub const CIRCLE_DOT: char = '\u{E345}';
    pub const HISTORY: char = '\u{E1F5}';
    pub const ROCKET: char = '\u{E286}';
    pub const USERS: char = '\u{E1A4}';
    pub const PUZZLE: char = '\u{E29C}';
    pub const PACKAGE: char = '\u{E129}';
    pub const COG: char = '\u{E30B}';
    pub const CHART_PIE: char = '\u{E06B}';
    pub const SETTINGS: char = '\u{E154}';
    pub const MENU: char = '\u{E115}';
    pub const SEARCH: char = '\u{E151}';
    pub const X: char = '\u{E1B2}';
    pub const CHECK: char = '\u{E06C}';
}

/// Whether the user is driving with the keyboard (Tab, arrows) rather than the mouse.
static KEYBOARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// An accent ring around whatever has keyboard focus, so Tab and the arrow keys can be followed
/// (the theme draws no widget outlines otherwise). Only while the keyboard is in use: a mouse
/// click hides it. Call last in the frame so it draws over everything.
pub fn focus_ring(ctx: &egui::Context, p: Palette) {
    use std::sync::atomic::Ordering::Relaxed;
    let (keys, clicked) = ctx.input(|i| {
        let nav =
            [egui::Key::Tab, egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::ArrowLeft, egui::Key::ArrowRight];
        (nav.iter().any(|k| i.key_pressed(*k)), i.pointer.any_pressed())
    });
    if keys {
        KEYBOARD.store(true, Relaxed);
    } else if clicked {
        KEYBOARD.store(false, Relaxed);
    }
    if !KEYBOARD.load(Relaxed) {
        return;
    }
    // The part of the widget actually on screen (clipped by its panel or scroll area), with the ring
    // drawn inside it: drawn outside, it spilled past the window's edge for full-width items like the
    // sidebar's, and over neighbours.
    let Some(rect) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|r| r.interact_rect) else {
        return;
    };
    if !rect.is_positive() {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("focus-ring")));
    painter.rect_stroke(rect, 6.0, Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
}

/// The selection fill (selected rows, chosen options): full while the window has focus, faded
/// while it doesn't, so it's clear that keys (Delete, arrows) won't reach procwatch right now.
pub fn selection_fill(p: Palette, focused: bool) -> Color32 {
    p.accent.gamma_multiply(if focused { 0.45 } else { 0.2 })
}

/// Keeps the selection fill in step with window focus (see `selection_fill`). Call once a frame;
/// changes the style only when focus changes.
pub fn follow_focus(ui: &egui::Ui, p: Palette) {
    let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
    let want = selection_fill(p, focused);
    if ui.visuals().selection.bg_fill != want {
        ui.ctx().all_styles_mut(|s| s.visuals.selection.bg_fill = want);
    }
}

/// An icon glyph and the font to draw it at `size`.
pub fn icon(glyph: char, size: f32) -> (String, egui::FontId) {
    (glyph.to_string(), egui::FontId::new(size, FontFamily::Name(ICONS.into())))
}

/// Where the middle of the capital letters of `font` sits, for text vertically centred on
/// `row_center_y` (how labels are laid out in a row). Icons and arrows next to text line up with
/// this, not with the text box, whose top includes space above the capitals.
pub fn cap_center_y(painter: &egui::Painter, font: egui::FontId, row_center_y: f32) -> f32 {
    let h = painter.layout_no_wrap("H".into(), font, Color32::WHITE);
    row_center_y - h.size().y / 2.0 + h.mesh_bounds.center().y
}

/// Paints `glyph` with its drawn shape (not its font box) centred on `center`.
pub fn paint_icon(painter: &egui::Painter, glyph: char, size: f32, center: egui::Pos2, color: Color32) {
    let (g, f) = icon(glyph, size);
    let galley = painter.layout_no_wrap(g, f, color);
    let pos = center - galley.mesh_bounds.center().to_vec2();
    painter.galley(pos, galley, color);
}

/// The palette for whatever theme is showing right now.
pub fn current(ui: &egui::Ui, accent: [u8; 3]) -> Palette {
    palette(ui.visuals().dark_mode, accent)
}

/// A preset's colours for its swatch in Settings (`None` for Default: it follows the Theme setting).
pub fn preset_colors(t: ThemePreset) -> Option<Palette> {
    preset_palette(t)
}
