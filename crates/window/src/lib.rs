//! The window procwatch runs in and how it's drawn. On Windows that's Direct3D 11, handed to the
//! compositor the way Windows' own apps do it (`direct3d`): NVIDIA's OpenGL driver drops the
//! window's transparency, so blur and see-through backgrounds came out black there. Direct3D also
//! takes less memory. Everywhere else, and if Direct3D can't start, it's OpenGL through eframe
//! (`opengl`).
#[cfg(windows)]
mod direct3d;
mod opengl;

pub type Error = Box<dyn std::error::Error>;

/// What the app is told when it's created.
pub struct Setup {
    pub ctx: egui::Context,
    /// See-through backgrounds can be relied on. Without it, the app should paint a solid one.
    pub see_through: bool,
}

pub trait App {
    /// Draws one frame. `hwnd` is the native window handle (0 where there's none to use).
    fn ui(&mut self, ui: &mut egui::Ui, hwnd: isize);
    /// The window is closing: save everything.
    fn on_exit(&mut self);
}

/// Opens the window and runs until it closes. The window starts hidden; the app shows it with
/// `ViewportCommand::Visible` once it has its size.
///
/// `PROCWATCH_RENDERER=opengl` or `software` overrides how it's drawn (to tell a graphics driver
/// problem from one of procwatch's).
pub fn run<A: App + 'static>(viewport: egui::ViewportBuilder, create: impl FnOnce(Setup) -> A) -> Result<(), Error> {
    let viewport = viewport.with_visible(false).with_transparent(true);
    #[cfg(windows)]
    {
        let want = std::env::var("PROCWATCH_RENDERER").unwrap_or_default().to_ascii_lowercase();
        if want != "opengl" {
            match direct3d::Gpu::start(want == "software") {
                Ok(gpu) => return direct3d::run(gpu, viewport, create),
                Err(e) => eprintln!("procwatch: Direct3D 11 unavailable ({e}); using OpenGL"),
            }
        }
    }
    opengl::run(viewport, create)
}
