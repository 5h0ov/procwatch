use super::{facts, fill_chart, series, HwPane};
use crate::format;
use crate::theme::Palette;
use crate::widgets::chart::fmt;
use egui::Ui;
use procwatch_core::hardware::Nic;
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;

fn find<'a>(id: &str, snap: &'a Snapshot) -> Option<&'a Nic> {
    snap.hardware.nics.iter().find(|n| n.id == id)
}

pub fn header(id: &str, snap: &Snapshot) -> (String, String) {
    (find(id, snap).map_or_else(|| "Network".into(), |n| n.name.clone()), "Network adapter".into())
}

pub fn pane(ui: &mut Ui, pane: HwPane, id: &str, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let Some(n) = find(id, snap) else { return };
    let list = |v: &[String]| if v.is_empty() { format::DASH.to_string() } else { v.join(", ") };
    match pane {
        HwPane::Facts => facts(
            ui,
            "net-facts",
            &[
                ("Send", format::bits(n.send_bps)),
                ("Receive", format::bits(n.recv_bps)),
                ("Link speed", n.link_bps.map_or(format::DASH.into(), |b| format::bits(Some(b as f64 / 8.0)))),
                ("IPv4", list(&n.ipv4)),
                ("IPv6", list(&n.ipv6)),
            ],
            p,
        ),
        HwPane::NetRecv => {
            fill_chart(ui, &format::bits(n.recv_bps), series(h, &format!("nic:{id}/recv")), None, fmt::bits, p)
        }
        HwPane::NetSend => {
            fill_chart(ui, &format::bits(n.send_bps), series(h, &format!("nic:{id}/send")), None, fmt::bits, p)
        }
        _ => {}
    }
}
