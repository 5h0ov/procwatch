//! Settings: appearance (theme, colours, background), units, data, startup, administrator, layout
//! and about. Every option shown is one this system supports.
mod appearance;
mod data;
mod layout;
mod system;

use crate::theme::Palette;
use egui::Ui;
use procwatch_core::settings::Settings;

pub use system::restart_as_admin_button;

/// What the user asked to reset.
pub enum Reset {
    Layout,
    All,
}

/// Returns a reset the user asked for, if any.
pub fn show(ui: &mut Ui, s: &mut Settings, p: Palette) -> Option<Reset> {
    let mut reset = None;
    let before = (s.start_with_os, s.start_minimized);
    crate::widgets::text::title(ui, "Settings", p);
    ui.add_space(8.0);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        reset = appearance::show(ui, s, p);
        data::units(ui, s, p);
        data::refresh_and_history(ui, s, p);
        system::show(ui, s, p);
        system::about(ui, p);
    });

    if (s.start_with_os, s.start_minimized) != before {
        if let Err(e) = procwatch_platform::set_autostart(s.start_with_os, s.start_minimized) {
            // Leave the box as it really is.
            s.start_with_os = before.0;
            eprintln!("procwatch: couldn't change start at sign-in: {e}");
        }
    }
    reset
}
