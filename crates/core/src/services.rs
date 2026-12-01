//! Background services: Windows services, systemd units on Linux, launchd jobs on macOS. The
//! platform crate lists and controls them; the Services page shows them.
use crate::actions::ActionError;
use crate::model::Pid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ServiceState {
    Running,
    /// Starting, stopping, pausing or resuming.
    Changing,
    Paused,
    Stopped,
}

impl ServiceState {
    pub fn label(self) -> &'static str {
        match self {
            ServiceState::Running => "Running",
            ServiceState::Changing => "Changing",
            ServiceState::Paused => "Paused",
            ServiceState::Stopped => "Stopped",
        }
    }
}

/// When the service starts. Windows names; Linux and macOS map onto the closest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StartType {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
    /// Started by the OS loader or kernel (drivers), not the service manager.
    System,
}

impl StartType {
    pub fn label(self) -> &'static str {
        match self {
            StartType::Automatic => "Automatic",
            StartType::AutomaticDelayed => "Automatic (delayed)",
            StartType::Manual => "Manual",
            StartType::Disabled => "Disabled",
            StartType::System => "System",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    /// The service's key name ("wuauserv"); what commands use.
    pub name: String,
    /// What people see ("Windows Update").
    pub display_name: String,
    pub description: Option<String>,
    pub state: ServiceState,
    pub start_type: Option<StartType>,
    /// The process running it, while running.
    pub pid: Option<Pid>,
}

/// What the service manager here can do, so the page offers only that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceCapabilities {
    pub control: bool,
    /// The OS has its own services tool to open (Windows: services.msc).
    pub open_manager: bool,
}

pub trait ServiceManager: Send {
    fn list(&mut self) -> Result<Vec<Service>, ActionError>;

    fn capabilities(&self) -> ServiceCapabilities {
        ServiceCapabilities::default()
    }

    fn start(&self, _name: &str) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    fn stop(&self, _name: &str) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }

    /// Stops, waits until stopped, then starts. Blocks: call off the UI thread.
    fn restart(&self, name: &str) -> Result<(), ActionError> {
        self.stop(name)?;
        self.start(name)
    }

    fn open_manager(&self) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
}
