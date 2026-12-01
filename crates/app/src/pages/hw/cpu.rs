use super::{facts, fill_chart, series, small_charts, HwPane};
use crate::format;
use crate::theme::Palette;
use crate::widgets::chart::fmt;
use egui::Ui;
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;

pub fn header(snap: &Snapshot) -> (String, String) {
    ("CPU".into(), snap.hardware.cpu.name.clone())
}

pub fn pane(ui: &mut Ui, pane: HwPane, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let c = &snap.hardware.cpu;
    match pane {
        HwPane::Facts => {
            let mhz: Vec<u32> = c.cores.iter().filter_map(|x| x.mhz).collect();
            let avg = (!mhz.is_empty()).then(|| mhz.iter().sum::<u32>() / mhz.len() as u32);
            let mb = |k: Option<u32>| k.map_or(format::DASH.into(), |k| format!("{:.1} MB", k as f32 / 1024.0));
            facts(
                ui,
                "cpu-facts",
                &[
                    ("Utilisation", format::percent(Some(snap.system.cpu_busy_percent))),
                    ("Speed (avg)", format::mhz(avg)),
                    ("Base speed", format::mhz(c.base_mhz)),
                    ("Package temperature", format::celsius(c.package_temp_c)),
                    ("Package power", format::watts(snap.power.package_w)),
                    ("Cores power", format::watts(snap.power.cores_w)),
                    ("Sockets", c.sockets.to_string()),
                    ("Cores", c.physical_cores.to_string()),
                    ("Logical processors", c.cores.len().to_string()),
                    ("L1 cache", c.cache_kb[0].map_or(format::DASH.into(), |k| format!("{k} KB"))),
                    ("L2 cache", mb(c.cache_kb[1])),
                    ("L3 cache", mb(c.cache_kb[2])),
                ],
                p,
            );
        }
        HwPane::Utilisation => fill_chart(
            ui,
            &format::percent(Some(snap.system.cpu_busy_percent)),
            series(h, "cpu/total"),
            Some(100.0),
            fmt::percent,
            p,
        ),
        HwPane::PerfCores | HwPane::EffCores | HwPane::AllCores => {
            // On non-hybrid CPUs every core is a "performance" core; the efficiency group is empty.
            let hi = c.cores.iter().map(|x| x.efficiency_class).max().unwrap_or(0);
            let items: Vec<_> = c
                .cores
                .iter()
                .enumerate()
                .filter(|(_, core)| match pane {
                    HwPane::PerfCores => core.efficiency_class == hi,
                    HwPane::EffCores => c.is_hybrid() && core.efficiency_class != hi,
                    _ => true,
                })
                .map(|(i, core)| {
                    let pct = snap.system.per_cpu_percent.get(i).copied();
                    (
                        format!("CPU {i}"),
                        format!("{} · {}", format::percent(pct), format::mhz(core.mhz)),
                        series(h, &format!("cpu/{i}")),
                    )
                })
                .collect();
            if items.is_empty() {
                ui.label(egui::RichText::new("This CPU has no efficiency cores.").color(p.muted));
            }
            small_charts(ui, &items, 100.0, fmt::percent, p);
        }
        _ => {}
    }
}
