//! ACPI thermal zones from the "Thermal Zone Information" counters. These are firmware sensors
//! (often board or chassis), so they're labelled as thermal zones, never as the CPU temperature.
use super::pdh::Query;
use procwatch_core::hardware::{Sensor, SensorKind};

pub struct ThermalReader {
    q: Option<Query>,
}

impl ThermalReader {
    pub fn new() -> Self {
        Self { q: Query::open(&[r"\Thermal Zone Information(*)\High Precision Temperature"]) }
    }

    pub fn sample(&mut self) -> Vec<Sensor> {
        let Some(q) = self.q.as_ref().filter(|q| q.collect()) else { return Vec::new() };
        q.read(0)
            .into_iter()
            .map(|(name, v)| Sensor {
                id: format!("acpi:{name}"),
                label: format!("ACPI thermal zone {}", name.trim_start_matches(r"\_TZ.")),
                source: "ACPI",
                kind: SensorKind::TemperatureC,
                value: tenths_kelvin_to_celsius(v),
                max: None,
                note: None,
            })
            .collect()
    }
}

/// The counter reports tenths of a kelvin. Implausible readings (sensor not populated) → `None`.
pub fn tenths_kelvin_to_celsius(v: f64) -> Option<f32> {
    let c = (v / 10.0 - 273.15) as f32;
    (-40.0..150.0).contains(&c).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ACPI reports tenths of a kelvin and 0 for "no reading"; catches a wrong scale and a 0 shown
    // as -273 °C.
    #[test]
    fn tenths_kelvin_conversion() {
        assert!((tenths_kelvin_to_celsius(3332.0).unwrap() - 60.05).abs() < 0.01);
        assert_eq!(tenths_kelvin_to_celsius(0.0), None);
    }
}
