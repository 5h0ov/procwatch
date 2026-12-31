//! Background reader for a page's list: reads on its own thread, keeps the latest result and
//! repaints when it lands. Runs only between `ensure` and `leave` (the page being open), re-reads
//! every `every`, and re-reads at once when asked (after an action, or F5). Waits while the window is
//! minimised or in the tray, where nobody sees the list.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Whether the window can be seen. Not read from egui: nothing is drawn while it can't.
static SHOWING: AtomicBool = AtomicBool::new(true);

/// Tells every loader whether the window can be seen. An overdue list is re-read when it's back.
pub fn set_showing(on: bool) {
    SHOWING.store(on, Ordering::Relaxed);
}

pub struct Loader<T> {
    value: Arc<Mutex<Option<T>>>,
    stop: Option<Arc<AtomicBool>>,
    poke: Reload,
}

impl<T> Default for Loader<T> {
    fn default() -> Self {
        Self { value: Default::default(), stop: None, poke: Default::default() }
    }
}

/// Asks a [`Loader`] to re-read now; cheap to clone into action threads.
#[derive(Clone, Default)]
pub struct Reload(Arc<AtomicBool>);

impl Reload {
    pub fn request(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl<T: Clone + Send + 'static> Loader<T> {
    /// Starts the reader thread unless it's running. `start` runs on that thread and returns the
    /// read itself, so a source that can't leave its thread is made there.
    pub fn ensure<R: FnMut() -> T>(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        every: Duration,
        start: impl FnOnce() -> R + Send + 'static,
    ) {
        // F5 re-reads the open page's lists now, as in Explorer. Pressed, not consumed: a page
        // with two lists reloads both.
        if self.stop.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
                self.poke.request();
            }
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (value, flag, poke, ctx) = (self.value.clone(), stop.clone(), self.poke.0.clone(), ctx.clone());
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let mut read = start();
                while !flag.load(Ordering::Relaxed) {
                    let v = read();
                    *value.lock().unwrap() = Some(v);
                    ctx.request_repaint();
                    // Sleep in short steps so leaving the page or an action reacts quickly.
                    let read_at = Instant::now();
                    loop {
                        let showing = SHOWING.load(Ordering::Relaxed);
                        let due = showing && read_at.elapsed() >= every;
                        if due || flag.load(Ordering::Relaxed) || poke.swap(false, Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(if showing { 100 } else { 500 }));
                    }
                }
            })
            .ok();
        self.stop = Some(stop);
    }

    /// The latest read; `None` until the first one finishes.
    pub fn get(&self) -> Option<T> {
        self.value.lock().unwrap().clone()
    }

    /// A handle that asks for a re-read.
    pub fn reload(&self) -> Reload {
        self.poke.clone()
    }

    /// Stops the reader; call when another page is showing. The last value is kept.
    pub fn leave(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    // Lists went on being re-read in the tray, since closing the window to it doesn't leave the page.
    // Also catches a list that stays old once the window is back.
    #[test]
    fn waits_while_the_window_is_hidden() {
        let reads = Arc::new(AtomicUsize::new(0));
        let count = reads.clone();
        let mut list = Loader::default();
        set_showing(false);
        list.ensure(&egui::Context::default(), "test-loader", Duration::from_millis(1), move || {
            move || count.fetch_add(1, Ordering::Relaxed)
        });
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(reads.load(Ordering::Relaxed), 1, "read again while hidden");
        set_showing(true);
        std::thread::sleep(Duration::from_millis(1200));
        assert!(reads.load(Ordering::Relaxed) > 1, "not read again once shown");
        list.leave();
    }
}
