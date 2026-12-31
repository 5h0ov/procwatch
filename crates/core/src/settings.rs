//! User settings, stored as TOML in the per-user config folder.
//! Loading never fails: a missing or broken file gives defaults (a broken one is kept as `.bak`).
use crate::sort::{SortDir, SortKey};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

pub const SETTINGS_VERSION: u32 = 1;
/// Earlier versions' default columns: a list still equal to one of them was never customised, so
/// it moves to the current default (which added separate disk read/write, then GPU).
const OLD_DEFAULT_COLUMNS: [&[Column]; 4] = [
    // Briefly the default, with a separate GPU engine column.
    &[
        Column::Name,
        Column::Cpu,
        Column::Memory,
        Column::DiskRead,
        Column::DiskWrite,
        Column::Gpu,
        Column::GpuEngine,
        Column::Power,
    ],
    &[Column::Name, Column::Pid, Column::Memory, Column::Cpu, Column::Power, Column::Disk],
    &[Column::Name, Column::Pid, Column::Memory, Column::Cpu, Column::Power, Column::DiskRead, Column::DiskWrite],
    &[
        Column::Name,
        Column::Pid,
        Column::Cpu,
        Column::Memory,
        Column::DiskRead,
        Column::DiskWrite,
        Column::Gpu,
        Column::Power,
    ],
];
pub const REFRESH_CHOICES_MS: [u64; 4] = [500, 1000, 2000, 5000];

/// What shows behind the window's background where it's transparent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Backdrop {
    /// Shown as "Opaque".
    #[default]
    Off,
    /// Plain see-through, no blur.
    Clear,
    /// Blur of whatever is behind the window, no tint. (Earlier builds had a "Mica" option.)
    #[serde(alias = "Mica")]
    Blur,
    /// Blur tinted with the theme's background.
    Acrylic,
    /// Untinted blur, and panels drawn as light glass.
    Glass,
    /// Glass coloured with the accent.
    TintedGlass,
    /// Glass with a fine grain, like frosted glass.
    FrostedGlass,
}

impl Backdrop {
    pub fn is_glass(self) -> bool {
        matches!(self, Backdrop::Glass | Backdrop::TintedGlass | Backdrop::FrostedGlass)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Units {
    /// Show binary units with their real names (MiB) instead of Task Manager's "MB".
    pub binary_names: bool,
    /// Temperatures in °F.
    pub fahrenheit: bool,
    /// Network rates in bytes per second (KB/s) instead of bits (Kbps, like Task Manager).
    pub network_bytes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Column {
    Name,
    Pid,
    Memory,
    Cpu,
    Power,
    Disk,
    Commit,
    Threads,
    Handles,
    CommandLine,
    // Added later; keep new variants at the end so saved settings keep loading.
    Status,
    User,
    Description,
    CpuTime,
    WorkingSet,
    PeakWorkingSet,
    PagedPool,
    NonPagedPool,
    PageFaults,
    DiskRead,
    DiskWrite,
    IoReads,
    IoWrites,
    BasePriority,
    Session,
    Architecture,
    Elevated,
    StartTime,
    ImagePath,
    Gpu,
    GpuMemory,
    GpuEngine,
    // Only where `caps().process_network` (Windows: administrator); appended like the rest.
    Network,
}

impl Column {
    pub const ALL: [Column; 33] = [
        Column::Name,
        Column::Pid,
        Column::Memory,
        Column::Cpu,
        Column::Power,
        Column::Disk,
        Column::Commit,
        Column::Threads,
        Column::Handles,
        Column::CommandLine,
        Column::Status,
        Column::User,
        Column::Description,
        Column::CpuTime,
        Column::WorkingSet,
        Column::PeakWorkingSet,
        Column::PagedPool,
        Column::NonPagedPool,
        Column::PageFaults,
        Column::DiskRead,
        Column::DiskWrite,
        Column::IoReads,
        Column::IoWrites,
        Column::BasePriority,
        Column::Session,
        Column::Architecture,
        Column::Elevated,
        Column::StartTime,
        Column::ImagePath,
        Column::Gpu,
        Column::GpuMemory,
        Column::GpuEngine,
        Column::Network,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub theme: Theme,
    pub accent: [u8; 3],
    pub refresh_ms: u64,
    pub units: Units,
    pub columns: Vec<Column>,
    pub group_by_app: bool,
    pub sort: (SortKey, SortDir),
    /// Serialized overview layout (owned by the app).
    pub layout_json: Option<String>,
    /// Saved board layouts by key ("overview", "cpu", "gpu", ...), owned by the app.
    pub layouts: std::collections::BTreeMap<String, String>,
    /// The fastest each fan has run (RPM, by sensor id): the top of its dial when the hardware
    /// doesn't say. Learned, so it fits this PC's fans rather than a typical one.
    pub fan_tops: std::collections::BTreeMap<String, f32>,
    /// Ask before ending a task ("Don't ask again" in the dialog turns it off; Settings turns it
    /// back on). The OS's own core processes always ask.
    pub confirm_end_task: bool,
    /// Size and position of the window when it was last not maximized, in screen points.
    pub window_size: Option<[f32; 2]>,
    pub window_pos: Option<[f32; 2]>,
    pub window_maximized: bool,
    pub backdrop: Backdrop,
    /// Opacity of the window background (text stays solid): 0.0 to 1.0.
    pub opacity: f32,
    /// The CPU's idle draw learned last time (`power::IdleBaseline`), so per-app watts are right from
    /// the start instead of after ten minutes of learning.
    pub cpu_idle_w: Option<f32>,
    /// Ask for administrator rights every time procwatch starts (Windows: the UAC prompt).
    pub always_admin: bool,
    pub preset: ThemePreset,
    /// Days of app history to keep.
    /// Days of app history to keep; 0 keeps it all.
    pub history_days: u32,
    /// Start procwatch when you sign in.
    pub start_with_os: bool,
    /// Open minimised (to the taskbar) when started at sign-in.
    pub start_minimized: bool,
    /// The close button hides procwatch to the tray (it keeps collecting); Exit is in the tray menu.
    pub close_to_tray: bool,
    /// Look for a newer release at start and every 6 hours (one request to GitHub).
    pub check_updates: bool,
    /// The version last opened, to offer its notes once after an update. A settings file from
    /// before this was kept has none, which counts as an update; a new install starts at its own.
    #[serde(default)]
    pub seen_version: String,
    /// The sidebar shows icons only (names appear on hover).
    pub sidebar_collapsed: bool,
    /// How `pw tui` was last left (owned by the CLI).
    pub terminal: TerminalView,
}

/// `pw tui`'s view, kept between runs. The sort column is stored by name so the CLI can add
/// columns without a migration; an unknown name falls back to CPU.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminalView {
    pub sort: String,
    pub reverse: bool,
    pub by_app: bool,
    pub refresh_ms: u64,
}

impl Default for TerminalView {
    fn default() -> Self {
        Self { sort: "cpu".into(), reverse: false, by_app: true, refresh_ms: 1000 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: Theme::System,
            accent: [0x4C, 0x8D, 0xF6],
            refresh_ms: 1000,
            units: Units::default(),
            // Task Manager's order: CPU, memory, disk, GPU, power. No PID: it's in the name's
            // tooltip, and the column picker adds it back.
            columns: vec![
                Column::Name,
                Column::Cpu,
                Column::Memory,
                Column::DiskRead,
                Column::DiskWrite,
                // Shows which GPU too ("GPU 1  6.3%"): a laptop has two.
                Column::Gpu,
                Column::Power,
            ],
            group_by_app: true,
            sort: (SortKey::Cpu, SortDir::Desc),
            layout_json: None,
            layouts: Default::default(),
            fan_tops: Default::default(),
            confirm_end_task: true,
            window_size: None,
            window_pos: None,
            window_maximized: false,
            backdrop: Backdrop::Off,
            opacity: 1.0,
            cpu_idle_w: None,
            always_admin: false,
            preset: ThemePreset::Default,
            history_days: 30,
            start_with_os: false,
            start_minimized: true,
            close_to_tray: false,
            check_updates: true,
            seen_version: env!("CARGO_PKG_VERSION").into(),
            sidebar_collapsed: false,
            terminal: TerminalView::default(),
        }
    }
}

pub fn load(path: &Path) -> Settings {
    // Defaults for when the user's own settings can't be known. How long to keep history is unknown
    // then too, and days past the limit are deleted: keep all.
    let unknown = || Settings { history_days: 0, ..Settings::default() };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        // A new install, unless there's history: then the file was removed.
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return if path.with_file_name("history").exists() { unknown() } else { Settings::default() };
        }
        // Locked by another program, no access, not text.
        Err(e) => {
            eprintln!("procwatch: couldn't read the settings file ({e}); using defaults");
            let _ = std::fs::copy(path, path.with_extension("toml.bak"));
            return unknown();
        }
    };
    match toml::from_str::<Settings>(&text) {
        Ok(mut s) => {
            s.refresh_ms = s.refresh_ms.clamp(REFRESH_CHOICES_MS[0], REFRESH_CHOICES_MS[3]);
            s.opacity = if s.opacity.is_finite() { s.opacity.clamp(0.0, 1.0) } else { 1.0 };
            // Empty, or an untouched earlier default: use the current default.
            if s.columns.is_empty() || OLD_DEFAULT_COLUMNS.contains(&s.columns.as_slice()) {
                s.columns = Settings::default().columns;
            }
            s
        }
        Err(e) => {
            eprintln!("procwatch: settings file unreadable ({e}); using defaults");
            let _ = std::fs::rename(path, path.with_extension("toml.bak"));
            unknown()
        }
    }
}

/// Writes to a temporary file then renames it over the old one, so a crash never leaves half a file.
pub fn save(path: &Path, s: &Settings) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(s).map_err(io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn default_path() -> PathBuf {
    directories::ProjectDirs::from("", "", "procwatch")
        .map(|d| d.config_dir().join("settings.toml"))
        .unwrap_or_else(|| PathBuf::from("procwatch-settings.toml"))
}

/// Colour themes. `Default` follows the Theme setting (system / dark / light); the others are
/// well-known schemes with their own colours and fixed light or dark mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePreset {
    #[default]
    Default,
    GitHubDark,
    OneDark,
    Dracula,
    Nord,
    Monokai,
    SolarizedDark,
    GruvboxDark,
    CatppuccinMocha,
    TokyoNight,
    GitHubLight,
    SolarizedLight,
    GruvboxLight,
    CatppuccinLatte,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 14] = [
        ThemePreset::Default,
        ThemePreset::GitHubDark,
        ThemePreset::OneDark,
        ThemePreset::Dracula,
        ThemePreset::Nord,
        ThemePreset::Monokai,
        ThemePreset::SolarizedDark,
        ThemePreset::GruvboxDark,
        ThemePreset::CatppuccinMocha,
        ThemePreset::TokyoNight,
        ThemePreset::GitHubLight,
        ThemePreset::SolarizedLight,
        ThemePreset::GruvboxLight,
        ThemePreset::CatppuccinLatte,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemePreset::Default => "procwatch",
            ThemePreset::GitHubDark => "GitHub Dark",
            ThemePreset::OneDark => "One Dark",
            ThemePreset::Dracula => "Dracula",
            ThemePreset::Nord => "Nord",
            ThemePreset::Monokai => "Monokai",
            ThemePreset::SolarizedDark => "Solarized Dark",
            ThemePreset::GruvboxDark => "Gruvbox Dark",
            ThemePreset::CatppuccinMocha => "Catppuccin Mocha",
            ThemePreset::TokyoNight => "Tokyo Night",
            ThemePreset::GitHubLight => "GitHub Light",
            ThemePreset::SolarizedLight => "Solarized Light",
            ThemePreset::GruvboxLight => "Gruvbox Light",
            ThemePreset::CatppuccinLatte => "Catppuccin Latte",
        }
    }

    /// `None` for Default (follows the Theme setting).
    pub fn dark(self) -> Option<bool> {
        match self {
            ThemePreset::Default => None,
            ThemePreset::GitHubLight
            | ThemePreset::SolarizedLight
            | ThemePreset::GruvboxLight
            | ThemePreset::CatppuccinLatte => Some(false),
            _ => Some(true),
        }
    }
}
