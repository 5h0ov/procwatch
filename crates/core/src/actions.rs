//! Things the user can do to a process. The platform crate carries them out.
use crate::model::Pid;
use std::path::Path;

/// Windows' own core processes: ending one crashes the PC (a blue screen) or logs everyone out,
/// so procwatch always asks first, even with "Don't ask again" ticked. The list Task Manager
/// warns about.
pub fn is_critical(name: &str) -> bool {
    const CORE: [&str; 9] = [
        "System",
        "Registry",
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "winlogon.exe",
        "services.exe",
        "lsass.exe",
        "dwm.exe",
    ];
    CORE.iter().any(|c| c.eq_ignore_ascii_case(name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyWhat {
    Name,
    Pid,
    Path,
    CommandLine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessAction {
    /// PID plus the start time seen when the user chose the action, so a PID that the OS has
    /// since handed to a different process is never ended by mistake.
    EndTask(Pid, Option<u64>),
    /// The process and every descendant (descendants listed so the platform can end them first).
    EndTree(Pid, Option<u64>, Vec<(Pid, Option<u64>)>),
    /// Close the desktop shell (Windows Explorer) and start it again, like Task Manager's
    /// "Restart". Only offered where `ProcessControl::restartable` says so.
    Restart(Pid, Option<u64>),
    OpenFileLocation(Pid),
    Copy(CopyWhat, Pid),
    /// Bring the process's window to the front.
    SwitchTo(Pid),
    SetPriority(Pid, Option<u64>, Priority),
    /// Turn the OS's efficiency mode (Windows 11: Efficiency mode) on or off.
    SetEfficiency(Pid, Option<u64>, bool),
    /// Full memory dump to the temp folder, like Task Manager.
    CreateDump(Pid, Option<u64>),
    /// The executable's file properties dialog.
    Properties(Pid),
    /// Look the executable's name up in the browser.
    SearchOnline(Pid),
    /// Everything procwatch knows about the process, in a panel (its whole command line).
    Details(Pid),
}

/// Scheduling priority, in Task Manager's names. Windows priority classes; on Linux and macOS
/// these map to nice levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    Low,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    /// Can starve the rest of the system, including input: the UI asks first.
    Realtime,
}

impl Priority {
    pub const ALL: [Priority; 6] = [
        Priority::Realtime,
        Priority::High,
        Priority::AboveNormal,
        Priority::Normal,
        Priority::BelowNormal,
        Priority::Low,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::BelowNormal => "Below normal",
            Priority::Normal => "Normal",
            Priority::AboveNormal => "Above normal",
            Priority::High => "High",
            Priority::Realtime => "Realtime",
        }
    }

    /// From a Windows base priority (what the process list reports): 4, 6, 8, 10, 13, 24.
    pub fn from_base(base: i32) -> Option<Self> {
        Some(match base {
            4 => Priority::Low,
            6 => Priority::BelowNormal,
            8 => Priority::Normal,
            10 => Priority::AboveNormal,
            13 => Priority::High,
            24 => Priority::Realtime,
            _ => return None,
        })
    }
}

/// What this system's process control can do, so menus offer only what works here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub switch_to: bool,
    pub priority: bool,
    pub efficiency_mode: bool,
    pub dump: bool,
    pub properties: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    AccessDenied,
    NotFound,
    /// This system has no such feature.
    Unsupported,
    /// The user declined the permission prompt: nothing to report.
    Cancelled,
    Other(String),
}

impl std::fmt::Display for ActionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActionError::AccessDenied => f.write_str("The system didn't allow this. It needs administrator rights."),
            ActionError::NotFound => f.write_str("The process has already exited."),
            ActionError::Unsupported => f.write_str("This system doesn't support that."),
            ActionError::Cancelled => f.write_str("Cancelled."),
            ActionError::Other(e) => f.write_str(e),
        }
    }
}

pub trait ProcessControl: Send {
    /// Ends `pid` only if it is still the process that started at `expected_start`
    /// (`None` skips the check). A mismatch is reported as `NotFound`.
    fn end_checked(&self, pid: Pid, expected_start: Option<u64>) -> Result<(), ActionError>;

    fn end(&self, pid: Pid) -> Result<(), ActionError> {
        self.end_checked(pid, None)
    }

    /// Ends descendants first (deepest first), then `pid`. Descendants that already exited are skipped.
    fn end_tree(&self, pid: Pid, start: Option<u64>, descendants: &[(Pid, Option<u64>)]) -> Result<(), ActionError> {
        for &(d, s) in descendants {
            match self.end_checked(d, s) {
                Ok(()) | Err(ActionError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        self.end_checked(pid, start)
    }

    fn reveal(&self, path: &Path) -> Result<(), ActionError>;

    /// Whether this process is one the system knows how to restart cleanly (the desktop shell:
    /// Explorer on Windows; Finder or plasmashell elsewhere). Each platform decides from the name
    /// and executable path, so a look-alike copy elsewhere on disk is never offered.
    fn restartable(&self, _name: &str, _exe: Option<&Path>) -> bool {
        false
    }

    /// Closes the process gracefully (forcefully if it won't go) and makes sure it comes back.
    /// `start` guards against PID reuse, as for ending.
    fn restart(&self, _pid: Pid, _start: Option<u64>) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// Whether the process has a window to switch to (checked when the menu opens).
    fn has_window(&self, _pid: Pid) -> bool {
        false
    }

    fn switch_to(&self, _pid: Pid) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    fn set_priority(&self, _pid: Pid, _start: Option<u64>, _p: Priority) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    /// `None` when unknown or unsupported.
    fn efficiency_mode(&self, _pid: Pid) -> Option<bool> {
        None
    }

    fn set_efficiency_mode(&self, _pid: Pid, _start: Option<u64>, _on: bool) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    /// Writes a full memory dump of `name` and returns where.
    fn create_dump(&self, _pid: Pid, _start: Option<u64>, _name: &str) -> Result<std::path::PathBuf, ActionError> {
        Err(ActionError::Unsupported)
    }

    fn properties(&self, _path: &Path) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    /// Opens a web address in the default browser.
    fn open_url(&self, _url: &str) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
}
