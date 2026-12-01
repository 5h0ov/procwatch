//! What the platform crate implements for each OS. UI and core only talk to these traits.
use crate::model::{PowerSample, ProcessSample, SystemSample};

pub trait ProcessSource: Send {
    fn sample(&mut self) -> anyhow::Result<Vec<ProcessSample>>;
}

pub trait SystemSource: Send {
    fn sample(&mut self) -> anyhow::Result<SystemSample>;
}

/// Never fails: an unreadable sensor is reported as `None` fields.
pub trait PowerSource: Send {
    fn sample(&mut self) -> PowerSample;
}

/// Devices, sensors and per-process GPU use. Never fails: unreadable parts are empty or `None`.
pub trait HardwareSource: Send {
    fn sample(&mut self) -> crate::hardware::HardwareSample;
}
