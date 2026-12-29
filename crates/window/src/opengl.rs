//! OpenGL through eframe: every system but Windows, and Windows without a working Direct3D 11.
use crate::{App, Error, Setup};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

struct Adapter<A>(A);

impl<A: App> eframe::App for Adapter<A> {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let hwnd = match frame.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
            _ => 0,
        };
        self.0.ui(ui, hwnd);
    }

    /// Fully transparent: the app paints its own background, at the opacity it wants.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.0.on_exit();
    }
}

pub fn run<A: App + 'static>(viewport: egui::ViewportBuilder, create: impl FnOnce(Setup) -> A) -> Result<(), Error> {
    let options = eframe::NativeOptions { centered: viewport.position.is_none(), viewport, ..Default::default() };
    eframe::run_native(
        "procwatch",
        options,
        Box::new(|cc| {
            // On Windows this depends on the graphics driver (NVIDIA's draws it black).
            Ok(Box::new(Adapter(create(Setup { ctx: cc.egui_ctx.clone(), see_through: !cfg!(windows) }))))
        }),
    )?;
    Ok(())
}
