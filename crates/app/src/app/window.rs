//! The main window: first-frame sizing, remembering size and position, the blur behind it, and the
//! tray icon with close-to-tray.
use super::App;
use crate::format;
use procwatch_core::settings;

impl App {
    /// First frame: size the window to the monitor, then show it.
    /// No saved size: about 70% x 75% of the monitor, centred. Saved size bigger than this monitor
    /// (e.g. it was saved on a larger screen): shrink it and centre it.
    pub(super) fn fit_window(&mut self, ctx: &egui::Context) {
        let Some(monitor) = ctx.input(|i| i.viewport().monitor_size) else {
            // Monitor not known yet; try again next frame.
            ctx.request_repaint();
            return;
        };
        // Centre in the usable area (above the taskbar), not the whole screen.
        let ppp = ctx.pixels_per_point();
        let area = procwatch_platform::work_area()
            .map(|[x, y, w, h]| egui::Rect::from_min_size(egui::pos2(x, y) / ppp, egui::vec2(w, h) / ppp))
            .unwrap_or(egui::Rect::from_min_size(egui::Pos2::ZERO, monitor));
        // Title bar and borders: outer size minus inner size (known even while hidden).
        let chrome = ctx.input(|i| match (i.viewport().outer_rect, i.viewport().inner_rect) {
            (Some(o), Some(inn)) => o.size() - inn.size(),
            _ => egui::vec2(16.0, 39.0),
        });
        let max = area.size() * egui::vec2(0.95, 0.92) - chrome;
        let want = match self.settings.window_size {
            None => egui::vec2((area.width() * 0.7).max(1000.0), (area.height() * 0.75).max(640.0)).min(max),
            Some([w, h]) => egui::vec2(w, h).min(max),
        };
        let outer = want + chrome;
        let fits = self.settings.window_size.is_some_and(|[w, h]| w <= max.x && h <= max.y)
            && self
                .settings
                .window_pos
                .is_some_and(|[x, y]| area.contains_rect(egui::Rect::from_min_size(egui::pos2(x, y), outer)));
        if !self.settings.window_maximized && !fits {
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            let pos = area.min + ((area.size() - outer) / 2.0).max(egui::Vec2::ZERO);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        if self.minimized {
            // Started at sign-in: into the tray when there is one, else minimised.
            if self.settings.close_to_tray && procwatch_platform::caps().tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        self.window_shown = true;
    }

    /// Keeps the last normal (not maximized) size and position, and whether it's maximized.
    pub(super) fn remember_window(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let v = i.viewport();
            let maximized = v.maximized.unwrap_or(false);
            self.settings.window_maximized = maximized;
            if !maximized && !v.minimized.unwrap_or(false) {
                if let Some(r) = v.inner_rect {
                    self.settings.window_size = Some([r.width(), r.height()]);
                }
                if let Some(r) = v.outer_rect {
                    self.settings.window_pos = Some([r.min.x, r.min.y]);
                }
            }
        });
    }

    /// Keeps the tray icon in step with "close to tray", and hides instead of closing while it's on.
    pub(super) fn tray_and_close(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use std::sync::atomic::Ordering::Relaxed;
        if self.hwnd.load(Relaxed) == 0 {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = frame.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    self.hwnd.store(w.hwnd.get(), Relaxed);
                    let wake = ctx.clone();
                    procwatch_platform::snap::install(w.hwnd.get(), Box::new(move || wake.request_repaint()));
                    procwatch_platform::use_app_icon(w.hwnd.get());
                    // The installer asking to quit (to update or uninstall): like Exit in the tray, a
                    // normal close that saves everything, even when the window is hidden.
                    let h = w.hwnd.get();
                    let quitting = self.quitting.clone();
                    procwatch_platform::quit::listen(Box::new(move || {
                        quitting.store(true, Relaxed);
                        procwatch_platform::show_window(h);
                        procwatch_platform::close_window(h);
                    }));
                }
            }
        }
        let want = self.settings.close_to_tray && procwatch_platform::caps().tray;
        if want && self.tray.is_none() {
            let (hwnd, quitting) = (self.hwnd.clone(), self.quitting.clone());
            self.tray = procwatch_platform::tray::show(move |e| {
                let h = hwnd.load(Relaxed);
                if h == 0 {
                    return;
                }
                match e {
                    procwatch_platform::tray::TrayEvent::Open => procwatch_platform::show_window(h),
                    procwatch_platform::tray::TrayEvent::Exit => {
                        quitting.store(true, Relaxed);
                        // Shown first so egui runs its normal close (and saves everything).
                        procwatch_platform::show_window(h);
                        procwatch_platform::close_window(h);
                    }
                }
            });
        } else if !want {
            self.tray = None;
        }
        if want && ctx.input(|i| i.viewport().close_requested()) && !self.quitting.load(Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }
}

/// Sets the blur behind the window and the title bar style: Blur is an untinted blur, Acrylic is
/// tinted with the theme's background. Clear and Opaque have no blur.
pub(super) fn apply_backdrop(frame: &eframe::Frame, backdrop: settings::Backdrop, dark: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = frame.window_handle() else { return };
    let hwnd = match handle.as_raw() {
        RawWindowHandle::Win32(h) => h.hwnd.get(),
        _ => return,
    };
    // The theme's background colour, so the blur blends with procwatch instead of colouring it.
    let [r, g, b] = if dark { [0x1E, 0x1F, 0x22] } else { [0xF7, 0xF7, 0xF8] };
    use procwatch_platform::Blur;
    let blur = match backdrop {
        // A saved Blur on a Windows build without plain blur falls back to Acrylic.
        settings::Backdrop::Blur if procwatch_platform::caps().plain_blur => Some(Blur::Plain),
        // Frosted: half the theme colour over the blur. (A fully transparent tint draws black.)
        settings::Backdrop::Blur | settings::Backdrop::Acrylic => Some(Blur::Acrylic([r, g, b, 0x80])),
        settings::Backdrop::Off | settings::Backdrop::Clear => None,
    };
    procwatch_platform::set_backdrop(hwnd, blur, dark);
}

/// What hovering the tray icon shows: the headline numbers, so a glance is enough.
pub(super) fn tray_tip(s: &procwatch_core::model::Snapshot) -> String {
    let sys = &s.system;
    let mut tip = format!(
        "procwatch\nCPU {} · Memory {} / {}",
        format::percent(Some(sys.cpu_busy_percent)),
        format::gigabytes(sys.mem_used),
        format::gigabytes(sys.mem_total)
    );
    if s.power.package_w.is_some() {
        tip += &format!("\nCPU power {}", format::watts(s.power.package_w));
    }
    if let Some(line) = crate::updater::tray_line() {
        tip += &format!("\n{line}");
    }
    tip
}
