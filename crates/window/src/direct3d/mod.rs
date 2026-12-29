//! The window and its frame loop on Windows, drawn with Direct3D 11. Input, clipboard and window
//! commands are egui-winit's, the same code eframe uses; this adds when to draw, and carrying on
//! after the graphics driver restarts.
mod gpu;
mod renderer;
#[cfg(test)]
mod tests;

pub use gpu::Gpu;

use crate::{App, Error, Setup};
use egui::{ViewportBuilder, ViewportCommand, ViewportEvent, ViewportId, ViewportInfo};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use renderer::Pictures;
use std::time::{Duration, Instant};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::windows::WindowAttributesExtWindows;
use winit::window::{Window, WindowId};

/// The largest texture every Direct3D 10 card can hold; egui's text atlas is no bigger.
const MAX_TEXTURE: usize = 8192;
/// A driver that restarts or updates is gone for a moment: how often to look for it, and how many
/// times before drawing in software instead.
const RETRY_EVERY: Duration = Duration::from_millis(500);
const RETRIES: u32 = 20;

/// egui asking for a frame, from any thread: when, and the frame it was asked in.
struct Repaint {
    at: Instant,
    pass: u64,
}

struct Running<A> {
    app: A,
    input: egui_winit::State,
    info: ViewportInfo,
    /// `None` while the graphics driver is away.
    gpu: Option<Gpu>,
    /// Tries to get it back so far, and when the next is due (frames in between don't count).
    tries: u32,
    retry_at: Option<Instant>,
    pictures: Pictures,
    hwnd: isize,
    /// The app has decided whether its window shows. Until then it's drawn although hidden.
    settled: bool,
    // Last: everything above refers to it.
    window: Window,
}

struct Runner<A, F> {
    ctx: egui::Context,
    viewport: ViewportBuilder,
    /// Used once, when the window opens.
    start: Option<(Gpu, F)>,
    run: Option<Running<A>>,
    next: Option<Instant>,
    began: Instant,
    error: Option<Error>,
}

pub fn run<A: App, F: FnOnce(Setup) -> A>(gpu: Gpu, viewport: ViewportBuilder, create: F) -> Result<(), Error> {
    let events = EventLoop::<Repaint>::with_user_event().build()?;
    let ctx = egui::Context::default();
    let wake = std::sync::Mutex::new(events.create_proxy());
    ctx.set_request_repaint_callback(move |r| {
        // "Never" doesn't fit in a time.
        let Some(at) = Instant::now().checked_add(r.delay) else { return };
        if let Ok(w) = wake.lock() {
            let _ = w.send_event(Repaint { at, pass: r.current_cumulative_pass_nr });
        }
    });
    let start = Some((gpu, create));
    let mut runner = Runner { ctx, viewport, start, run: None, next: None, began: Instant::now(), error: None };
    events.run_app(&mut runner)?;
    runner.error.map_or(Ok(()), Err)
}

impl<A: App> Running<A> {
    fn showing(&self) -> bool {
        self.window.is_visible() != Some(false) && self.window.is_minimized() != Some(true)
    }

    fn size(&self) -> [u32; 2] {
        self.window.inner_size().into()
    }

    /// Tries to get a graphics device again after losing it. Returns when to draw next: at once with
    /// a new device, or at the next try.
    fn recover(&mut self) -> Instant {
        let now = Instant::now();
        if let Some(at) = self.retry_at.filter(|at| now < *at) {
            return at;
        }
        self.tries += 1;
        let gpu = if self.tries < RETRIES { Gpu::hardware() } else { Gpu::start(true) };
        self.gpu = gpu.and_then(|mut g| g.attach(self.hwnd, self.size()).map(|()| g)).ok();
        let next = if self.gpu.is_some() { now } else { now + RETRY_EVERY };
        self.retry_at = self.gpu.is_none().then_some(next);
        next
    }
}

impl<A: App, F: FnOnce(Setup) -> A> Runner<A, F> {
    fn open(&mut self, events: &ActiveEventLoop, mut gpu: Gpu, create: F) -> Result<Running<A>, Error> {
        let attributes = egui_winit::create_winit_window_attributes(&self.ctx, self.viewport.clone())
            // Windows' own copy of the window's picture, which would sit behind ours.
            .with_no_redirection_bitmap(true);
        let window = events.create_window(attributes)?;
        egui_winit::apply_viewport_builder_to_window(&self.ctx, &window, &self.viewport);
        let RawWindowHandle::Win32(h) = window.window_handle()?.as_raw() else { return Err("not a window".into()) };
        let hwnd = h.hwnd.get();
        gpu.attach(hwnd, window.inner_size().into())?;
        let theme = window.theme();
        let input = egui_winit::State::new(self.ctx.clone(), ViewportId::ROOT, &window, None, theme, Some(MAX_TEXTURE));
        let mut info = ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.ctx, &window, true);
        let app = create(Setup { ctx: self.ctx.clone(), see_through: true });
        let pictures = Pictures::default();
        Ok(Running {
            app,
            input,
            info,
            gpu: Some(gpu),
            tries: 0,
            retry_at: None,
            pictures,
            hwnd,
            settled: false,
            window,
        })
    }

    fn frame(&mut self, events: &ActiveEventLoop) {
        self.next = None;
        let Some(r) = &mut self.run else { return };
        egui_winit::update_viewport_info(&mut r.info, &self.ctx, &r.window, false);
        let closing = r.info.close_requested();
        // Hidden or minimised: nothing to draw, until it's shown again. Closing still asks the app.
        if r.settled && !closing && !r.showing() {
            return;
        }
        let mut raw = r.input.take_egui_input(&r.window);
        raw.time = Some(self.began.elapsed().as_secs_f64());
        raw.viewports = std::iter::once((ViewportId::ROOT, r.info.clone())).collect();
        r.info.events.clear();
        let (app, hwnd) = (&mut r.app, r.hwnd);
        let mut out = self.ctx.run_ui(raw, |ui| app.ui(ui, hwnd));
        r.input.handle_platform_output(&r.window, out.platform_output);

        let size = r.size();
        let mut drawn = r.pictures.update(&mut out.textures_delta, r.gpu.as_mut().map(|g| &mut g.renderer));
        if size[0] > 0 && size[1] > 0 {
            if let (Ok(()), Some(g)) = (&drawn, &mut r.gpu) {
                let meshes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
                drawn = g.paint(size, out.pixels_per_point, &meshes, &r.pictures);
                if drawn.is_ok() {
                    r.tries = 0;
                }
            }
        }
        if let Err(e) = drawn {
            eprintln!("procwatch: lost the graphics device ({e}); starting it again");
            r.gpu = None;
        }
        if r.gpu.is_none() {
            // The next frame draws everything again.
            self.next = Some(r.recover());
        }

        let commands: Vec<_> = out.viewport_output.into_values().flat_map(|v| v.commands).collect();
        let stay = commands.contains(&ViewportCommand::CancelClose);
        r.settled |= commands.iter().any(|c| matches!(c, ViewportCommand::Visible(_)));
        egui_winit::process_viewport_commands(&self.ctx, &mut r.info, commands, &r.window, &mut Vec::new());
        if closing && !stay {
            events.exit();
        } else if r.info.close_requested() {
            // The app's own close button: the next frame goes through closing.
            self.next = Some(Instant::now());
        }
    }

    /// Draws if a frame is due, or sets when to wake up for it.
    fn schedule(&mut self, events: &ActiveEventLoop) {
        if let (Some(at), Some(r)) = (self.next, &self.run) {
            if at <= Instant::now() {
                if r.showing() {
                    // Through Windows, so frames keep coming while the window is moved or resized.
                    self.next = None;
                    r.window.request_redraw();
                } else {
                    // Windows never asks a hidden window to draw.
                    self.frame(events);
                }
            }
        }
        events.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

impl<A: App, F: FnOnce(Setup) -> A> winit::application::ApplicationHandler<Repaint> for Runner<A, F> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        let Some((gpu, create)) = self.start.take() else { return };
        match self.open(events, gpu, create) {
            Ok(r) => {
                self.run = Some(r);
                self.frame(events);
            }
            Err(e) => {
                self.error = Some(e);
                events.exit();
            }
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, r: Repaint) {
        // Asked before the latest frames: they've covered it.
        let now = self.ctx.cumulative_pass_nr_for(ViewportId::ROOT);
        if now == r.pass || now == r.pass + 1 {
            self.next = Some(self.next.map_or(r.at, |n| n.min(r.at)));
            self.schedule(events);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(r) = &mut self.run else { return };
        let mut now = r.input.on_window_event(&r.window, &event).repaint;
        match event {
            // Resized: drawn at once, so the picture follows the edge being dragged.
            WindowEvent::RedrawRequested | WindowEvent::Resized(_) => return self.frame(events),
            WindowEvent::CloseRequested => {
                r.info.events.push(ViewportEvent::Close);
                now = true;
            }
            _ => {}
        }
        if now {
            self.next = Some(Instant::now());
            self.schedule(events);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.schedule(events);
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(mut r) = self.run.take() {
            r.app.on_exit();
        }
    }
}
