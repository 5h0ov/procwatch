//! Settings → Appearance: theme swatches, background, transparency and the two resets.
use super::layout::{grid, name, row, section};
use super::Reset;
use crate::theme::Palette;
use crate::widgets::controls::segmented;
use crate::widgets::text::hint;
use egui::{RichText, Sense, Ui, Vec2};
use procwatch_core::settings::{Backdrop, Settings, Theme, ThemePreset};

/// The Appearance group. Returns a reset the user asked for, if any.
pub(super) fn show(ui: &mut Ui, s: &mut Settings, p: Palette) -> Option<Reset> {
    let mut reset = None;
    section(ui, "Appearance", p);
    // The swatches wrap over several rows, which a grid row can't size for: they get their own.
    name(ui, "Theme", p);
    ui.add_space(4.0);
    swatches(ui, s, p);
    ui.add_space(10.0);
    grid(ui, "appearance2", |ui| {
        name(ui, "Background", p);
        ui.horizontal(|ui| {
            // Only what this system can draw: plain Blur exists on Windows 10 and early Windows 11,
            // Acrylic on all Windows; elsewhere only Opaque and Clear for now.
            let mut choices = vec![(Backdrop::Off, "Opaque"), (Backdrop::Clear, "Clear")];
            let caps = procwatch_platform::caps();
            if caps.plain_blur {
                choices.push((Backdrop::Blur, "Blur"));
            }
            if caps.acrylic {
                choices.push((Backdrop::Acrylic, "Acrylic"));
                choices.push((Backdrop::Glass, "Glass"));
                choices.push((Backdrop::TintedGlass, "Tinted glass"));
                choices.push((Backdrop::FrostedGlass, "Frosted glass"));
            }
            // A saved Blur where plain blur doesn't exist is drawn as Acrylic; show it that way.
            if s.backdrop == Backdrop::Blur && !caps.plain_blur {
                s.backdrop = Backdrop::Acrylic;
            }
            // Coming from Opaque, the slider is at solid, and glass would look like nothing changed.
            if segmented(ui, &mut s.backdrop, choices) && s.backdrop.is_glass() && s.opacity > 0.5 {
                s.opacity = 0.2;
            }
        });
        ui.end_row();
        // Shown as transparency (0% = solid), stored as opacity.
        row(ui, "Transparency", p, |ui| {
            // Up to 90% (see `MIN_OPACITY`).
            let most = 1.0 - procwatch_core::settings::MIN_OPACITY;
            let mut transparency = (1.0 - s.opacity).min(most);
            let slider =
                egui::Slider::new(&mut transparency, 0.0..=most).custom_formatter(|v, _| format!("{:.0}%", v * 100.0));
            let r = ui.add_enabled(s.backdrop != Backdrop::Off, slider);
            // A slider takes focus (then ←/→ move it) rather than a click.
            crate::widgets::access::focus(ui, r.rect, r.id, "Transparency");
            if r.changed() {
                s.opacity = 1.0 - transparency;
            }
            hint(ui, "How much of what's behind the window shows through.", p);
        });
        row(ui, "Layout", p, |ui| {
            ui.horizontal(|ui| {
                if crate::widgets::access::button(ui, "Reset layout").clicked() {
                    reset = Some(Reset::Layout);
                    done_now(ui, "layout");
                }
                done_mark(ui, "layout");
            });
            hint(ui, "Puts every page's cards, charts and table columns back where they started.", p);
        });
        row(ui, "All settings", p, |ui| {
            let asking_id = egui::Id::unique("reset-all-asking");
            ui.horizontal(|ui| {
                if crate::widgets::access::button(ui, "Reset all settings").clicked() {
                    ui.data_mut(|d| d.insert_temp(asking_id, true));
                }
                done_mark(ui, "all");
            });
            hint(ui, "Every option and layout back to how procwatch starts. App history and recordings are kept.", p);
            // It can't be undone, so it asks first.
            if ui.data(|d| d.get_temp::<bool>(asking_id).unwrap_or(false)) {
                let answer = crate::widgets::dialog::confirm(
                    ui.ctx(),
                    "reset-all",
                    p,
                    "Reset all settings?",
                    "Every option, theme, column and card layout goes back to how procwatch starts. This can't be undone. App history and recordings are kept.",
                    "Reset everything",
                    None,
                );
                if let Some(go) = answer {
                    ui.data_mut(|d| d.insert_temp(asking_id, false));
                    if go {
                        reset = Some(Reset::All);
                        done_now(ui, "all");
                    }
                }
            }
        });
    });
    reset
}

/// One swatch per theme: its background, a card, the accent and a text line. procwatch's own
/// colours come first as System (follows the OS light/dark setting), Dark and Light.
fn swatches(ui: &mut Ui, s: &mut Settings, p: Palette) {
    let system_dark = ui.ctx().system_theme().is_none_or(|t| t == egui::Theme::Dark);
    let mut choices: Vec<(ThemePreset, Theme, String, Palette)> = vec![
        (
            ThemePreset::Default,
            Theme::System,
            format!("System ({})", if system_dark { "dark" } else { "light" }),
            crate::theme::default_palette(system_dark, s.accent),
        ),
        (ThemePreset::Default, Theme::Dark, "Dark".into(), crate::theme::default_palette(true, s.accent)),
        (ThemePreset::Default, Theme::Light, "Light".into(), crate::theme::default_palette(false, s.accent)),
    ];
    for t in ThemePreset::ALL {
        if let Some(c) = crate::theme::preset_colors(t) {
            choices.push((t, s.theme, t.label().into(), c));
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
        for (t, mode, label, c) in choices {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(128.0, 64.0), Sense::click());
            let painter = ui.painter();
            let selected = s.preset == t && (t != ThemePreset::Default || s.theme == mode);
            painter.rect_filled(rect, 6.0, c.bg);
            let card = egui::Rect::from_min_size(rect.min + Vec2::new(8.0, 8.0), Vec2::new(rect.width() - 16.0, 22.0));
            painter.rect_filled(card, 4.0, c.card);
            painter.rect_filled(
                egui::Rect::from_min_size(card.min + Vec2::new(6.0, 9.0), Vec2::new(36.0, 4.0)),
                2.0,
                c.accent,
            );
            painter.text(
                rect.left_bottom() + Vec2::new(8.0, -10.0),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.0),
                c.text,
            );
            let ring = if selected {
                egui::Stroke::new(2.0, p.accent)
            } else if resp.hovered() {
                egui::Stroke::new(1.0, p.muted)
            } else {
                egui::Stroke::new(1.0, c.border)
            };
            painter.rect_stroke(rect, 6.0, ring, egui::StrokeKind::Inside);
            if resp.clicked() {
                s.preset = t;
                s.theme = mode;
            }
        }
    });
}

/// How long "✓ Done" stays beside a button after it worked.
const DONE_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// Marks the action `key` as just done (shows "✓ Done" beside its button).
fn done_now(ui: &Ui, key: &str) {
    ui.data_mut(|d| d.insert_temp(egui::Id::unique(("done", key)), std::time::Instant::now()));
}

/// A green "✓ Done" for a few seconds after `key`'s action, so an action with no other visible
/// result (a reset) still says it worked.
fn done_mark(ui: &mut Ui, key: &str) {
    let at: Option<std::time::Instant> = ui.data(|d| d.get_temp(egui::Id::unique(("done", key))));
    let Some(left) = at.and_then(|t| DONE_FOR.checked_sub(t.elapsed())) else { return };
    // The tick from the icon font: the UI font (Segoe UI) has no ✓ and drew an empty box.
    let green = egui::Color32::from_rgb(0x3F, 0xB9, 0x50);
    let (g, f) = crate::theme::icon(crate::theme::icons::CHECK, 14.0);
    ui.label(RichText::new(g).font(f).color(green));
    ui.label(RichText::new("Done").color(green));
    // One more frame when it should disappear; nothing in between.
    ui.ctx().request_repaint_after(left);
}
