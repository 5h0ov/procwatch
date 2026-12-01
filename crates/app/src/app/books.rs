//! Bookkeeping fed by the collector thread for every snapshot: energy since start, per-app
//! history per day and the Recorder. Kept off the UI thread so it keeps counting while the window
//! is hidden in the tray.
use std::path::Path;

pub struct Books {
    pub energy: procwatch_core::power::EnergyLedger,
    pub history: procwatch_core::apphistory::AppHistory,
    /// Local date of the latest snapshot, "YYYY-MM-DD".
    pub today: String,
    saved: std::time::Instant,
    /// The recording in progress (Recorder page). Fed here so it keeps going while hidden.
    pub recorder: Option<procwatch_core::recorder::Recorder>,
    /// Set when a recording ends on its own (time limit or a write error), for the page to show.
    pub recorder_ended: Option<Result<std::path::PathBuf, String>>,
}

impl Books {
    /// Loads app history from `history_dir`, keeping `days` days (0: all of them).
    pub fn load(history_dir: &Path, days: u32) -> Self {
        let today = procwatch_platform::local_date();
        Self {
            energy: Default::default(),
            history: procwatch_core::apphistory::AppHistory::load(history_dir, days.min(365) as usize, &today),
            today,
            saved: std::time::Instant::now(),
            recorder: None,
            recorder_ended: None,
        }
    }

    pub fn add(&mut self, snap: &procwatch_core::model::Snapshot) {
        self.energy.add(snap);
        self.today = procwatch_platform::local_date();
        self.history.add(snap, &self.today);
        if let Some(r) = &mut self.recorder {
            match r.add(snap) {
                Ok(true) => {}
                Ok(false) => self.recorder_ended = self.recorder.take().map(|r| r.finish().map_err(|e| e.to_string())),
                Err(e) => {
                    self.recorder = None;
                    self.recorder_ended = Some(Err(format!("Recording stopped: {e}")));
                }
            }
        }
        // Saved about once a minute (and on exit), so a crash loses at most a minute.
        if self.saved.elapsed() >= std::time::Duration::from_secs(60) {
            self.history.save();
            self.saved = std::time::Instant::now();
        }
    }

    /// On exit: save history and finish a recording in progress (it keeps everything up to now).
    pub fn close(&mut self) {
        self.history.save();
        if let Some(r) = self.recorder.take() {
            let _ = r.finish();
        }
    }
}
