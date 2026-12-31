//! Vertical navigation: Overview, Hardware (built from what the machine has), Tools, Settings.
//! Each entry has a Lucide icon; the ☰ button collapses it to icons only.
use crate::format;
use crate::theme::Palette;
use egui::{Align, Layout, RichText, Sense, Ui};
use procwatch_core::model::Snapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Overview,
    Cpu,
    Memory,
    /// Device pages carry the device's stable id.
    Gpu(String),
    Disk(String),
    Nic(String),
    Battery,
    Tool(Tool),
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Power,
    Sensors,
    Connections,
    Recorder,
    Benchmark,
    AppHistory,
    StartupApps,
    Users,
    Services,
    InstalledApps,
    Drivers,
    DiskSpace,
}

impl Tool {
    pub const ALL: [Tool; 12] = [
        Tool::Power,
        Tool::Sensors,
        Tool::Connections,
        Tool::Benchmark,
        Tool::Recorder,
        Tool::AppHistory,
        Tool::StartupApps,
        Tool::Users,
        Tool::Services,
        Tool::InstalledApps,
        Tool::Drivers,
        Tool::DiskSpace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Power => "Power",
            Tool::Sensors => "Sensors",
            Tool::Connections => "Connections",
            Tool::Recorder => "Recorder",
            Tool::Benchmark => "Benchmark",
            Tool::AppHistory => "App history",
            Tool::StartupApps => "Startup apps",
            Tool::Users => "Users",
            Tool::Services => "Services",
            Tool::InstalledApps => "Installed apps",
            Tool::Drivers => "Drivers",
            Tool::DiskSpace => "Disk space",
        }
    }

    /// Whether this tool can show anything here: OS features follow `caps` (fixed for the
    /// session), hardware-driven ones follow the latest readings. Recorder, App history, Disk space
    /// and Benchmark are built on core alone and work everywhere.
    pub fn available(self, caps: &procwatch_platform::Caps, snap: &Snapshot) -> bool {
        let hw = &snap.hardware;
        match self {
            // GPU power comes from vendor libraries loaded only while a page needs them, so a GPU
            // counts as a possible source before its first reading.
            Tool::Power => snap.power.package_w.is_some() || hw.battery.is_some() || !hw.gpus.is_empty(),
            Tool::Sensors => crate::pages::sensors::has_readings(snap),
            Tool::Connections => caps.connections,
            Tool::StartupApps => caps.startup_apps,
            Tool::Users => caps.users,
            Tool::Services => caps.services,
            Tool::InstalledApps => caps.installed_apps,
            Tool::Drivers => caps.drivers,
            Tool::Recorder | Tool::Benchmark | Tool::AppHistory | Tool::DiskSpace => true,
        }
    }

    pub fn glyph(self) -> char {
        use crate::theme::icons::*;
        match self {
            Tool::Power => ZAP,
            Tool::Sensors => THERMOMETER,
            Tool::Connections => NETWORK,
            Tool::Recorder => CIRCLE_DOT,
            Tool::Benchmark => GAUGE,
            Tool::AppHistory => HISTORY,
            Tool::StartupApps => ROCKET,
            Tool::Users => USERS,
            Tool::Services => PUZZLE,
            Tool::InstalledApps => PACKAGE,
            Tool::Drivers => COG,
            Tool::DiskSpace => CHART_PIE,
        }
    }
}

impl Page {
    /// Whether the sidebar lists this page now; the one place that decides it (`--open` asks
    /// too). Devices come and go with the readings; CPU, Memory, Overview and Settings are always
    /// there.
    pub fn available(&self, snap: &Snapshot) -> bool {
        let hw = &snap.hardware;
        match self {
            Page::Overview | Page::Cpu | Page::Memory | Page::Settings => true,
            Page::Gpu(id) => hw.gpus.iter().any(|g| &g.id == id),
            Page::Disk(id) => hw.disks.iter().any(|d| &d.id == id),
            Page::Nic(id) => hw.nics.iter().any(|n| &n.id == id),
            Page::Battery => hw.battery.is_some(),
            Page::Tool(t) => t.available(procwatch_platform::caps(), snap),
        }
    }
}

/// Width of the sidebar: full, or icons only.
pub fn width(collapsed: bool) -> f32 {
    if collapsed {
        52.0
    } else {
        210.0
    }
}

/// Every page the sidebar lists, top to bottom: Overview, the hardware this machine has (NPUs and
/// the rest only if present), the tools this system supports, Settings. The one list both the
/// sidebar and Ctrl+Tab follow.
pub fn order(snap: &Snapshot) -> Vec<Page> {
    let hw = &snap.hardware;
    let mut v = vec![Page::Overview, Page::Cpu, Page::Memory];
    v.extend(hw.gpus.iter().map(|g| Page::Gpu(g.id.clone())));
    v.extend(hw.disks.iter().map(|d| Page::Disk(d.id.clone())));
    v.extend(hw.nics.iter().map(|n| Page::Nic(n.id.clone())));
    if hw.battery.is_some() {
        v.push(Page::Battery);
    }
    let caps = procwatch_platform::caps();
    v.extend(Tool::ALL.into_iter().filter(|t| t.available(caps, snap)).map(Page::Tool));
    v.push(Page::Settings);
    v
}

/// The page after (or before) `current` in `order`, wrapping round. A page that has just gone
/// (a GPU or disk removed while it was open) isn't in the list: start from the top (or bottom).
fn step(order: &[Page], current: &Page, forward: bool) -> Option<Page> {
    let n = order.len();
    let i = match order.iter().position(|p| p == current) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n.checked_sub(1)?,
    };
    order.get(i).cloned()
}

/// Ctrl+Tab / Ctrl+Page Down: the next page in the sidebar; Ctrl+Shift+Tab / Ctrl+Page Up: the
/// one before, as for tabs in a browser. Not while a dialog is open.
pub fn switch_keys(ctx: &egui::Context, page: &Page, snap: &Snapshot) -> Option<Page> {
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        return None;
    }
    use egui::{Key, Modifiers as M};
    let (next, prev) = ctx.input_mut(|i| {
        // Shift first: a key check without Shift also matches with it held.
        let prev = i.consume_key(M::COMMAND | M::SHIFT, Key::Tab) || i.consume_key(M::COMMAND, Key::PageUp);
        let next = !prev && (i.consume_key(M::COMMAND, Key::Tab) || i.consume_key(M::COMMAND, Key::PageDown));
        (next, prev)
    });
    if !next && !prev {
        return None;
    }
    step(&order(snap), page, next)
}

/// A page's sidebar label, live value (if any) and icon.
fn entry(page: &Page, snap: &Snapshot) -> (String, Option<String>, char) {
    use crate::theme::icons::*;
    let (s, hw) = (&snap.system, &snap.hardware);
    match page {
        Page::Overview => ("Overview".into(), None, ACTIVITY),
        Page::Cpu => ("CPU".into(), (s.logical_cpus > 0).then(|| format::percent(Some(s.cpu_busy_percent))), CPU),
        Page::Memory => ("Memory".into(), (s.mem_total > 0).then(|| format::gigabytes(s.mem_used)), MEMORY_STICK),
        Page::Gpu(id) => match hw.gpus.iter().find(|g| &g.id == id) {
            Some(g) => (g.label(), Some(format::percent(g.busy_percent)), GPU),
            None => ("GPU".into(), None, GPU),
        },
        Page::Disk(id) => {
            let label = format!("Disk {}", id.trim_start_matches("disk"));
            (label, hw.disks.iter().find(|d| &d.id == id).map(|d| format::percent(d.active_percent)), HARD_DRIVE)
        }
        Page::Nic(id) => match hw.nics.iter().find(|n| &n.id == id) {
            Some(n) => (n.name.clone(), Some(format::bits(n.recv_bps)), nic_glyph(&n.name)),
            None => ("Network".into(), None, ETHERNET_PORT),
        },
        Page::Battery => {
            let label = if hw.battery.as_ref().is_some_and(|b| b.ups) { "UPS" } else { "Battery" };
            (label.into(), hw.battery.as_ref().map(|b| format::percent(b.percent)), BATTERY_FULL)
        }
        Page::Tool(t) => (t.label().into(), None, t.glyph()),
        Page::Settings => ("Settings".into(), None, SETTINGS),
    }
}

pub fn show(ui: &mut Ui, page: &mut Page, snap: &Snapshot, collapsed: &mut bool, p: Palette) {
    use crate::theme::icons::*;
    let narrow = *collapsed;
    // Settings stays at the bottom with its own padding; everything else scrolls above it. Drawn
    // top first, then Settings, so Tab goes through them in the order they're seen.
    let full = ui.available_rect_before_wrap();
    let settings_h = 44.0;
    let split = full.max.y - settings_h;
    let top = egui::Rect::from_min_max(full.min, egui::pos2(full.max.x, split));
    let bottom = egui::Rect::from_min_max(egui::pos2(full.min.x, split), full.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(top).layout(Layout::top_down(Align::Min)), |ui| {
        ui.add_space(6.0);
        {
            // ☰: icons only, or icons and names.
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), Sense::hover());
            let b = egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 1.0), egui::vec2(36.0, 28.0));
            // The button only, not the whole row: its tooltip is placed against this rect, and the
            // row's right edge put it out over the page.
            let resp = ui.interact(b, ui.scope_id().with("sidebar-toggle"), Sense::click());
            crate::widgets::controls::icon_button(ui, b, &resp, MENU, 16.0, Some(p.text), p);
            crate::widgets::access::nav(ui, &resp, "Names");
            let resp = crate::widgets::tip::tip(
                resp,
                if narrow {
                    "Show names · Ctrl+Tab: next page · Alt shows shortcut keys"
                } else {
                    "Icons only · Ctrl+Tab: next page · Alt shows shortcut keys"
                },
            );
            if resp.clicked() {
                *collapsed = !*collapsed;
            }
            ui.add_space(4.0);
        }
        // The shared scroll area: when the window is too short for every page, its arrow and faded
        // edge show there's more below, instead of a half-cut last entry.
        let h = ui.available_height();
        crate::widgets::scroll::scroll(ui, "sidebar", h, p, crate::widgets::scroll::Arrows::Off, |ui| {
            ui.set_min_width(ui.available_width());
            // Rows already carry their own padding; egui's extra gap between them only made the
            // list just too tall and scroll for nothing.
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut tools_heading = false;
            for target in order(snap).into_iter().filter(|t| *t != Page::Settings) {
                if target == Page::Cpu {
                    heading(ui, "Hardware", narrow, p);
                }
                if matches!(target, Page::Tool(_)) && !tools_heading {
                    tools_heading = true;
                    heading(ui, "Tools", narrow, p);
                }
                let (label, value, glyph) = entry(&target, snap);
                item(ui, page, target, &label, value, glyph, narrow, p);
            }
        });
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(bottom).layout(Layout::top_down(Align::Min)), |ui| {
        ui.add_space(6.0);
        item(ui, page, Page::Settings, "Settings", None, SETTINGS, narrow, p);
    });
}

fn heading(ui: &mut Ui, text: &str, narrow: bool, p: Palette) {
    if narrow {
        // No room for the word: a short rule marks the group instead.
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(r.x_range().shrink(14.0), r.center().y, egui::Stroke::new(1.0, p.border));
        ui.add_space(9.0);
        return;
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(RichText::new(text).size(11.5).color(p.muted));
    });
    ui.add_space(2.0);
}

#[allow(clippy::too_many_arguments)]
fn item(
    ui: &mut Ui,
    page: &mut Page,
    target: Page,
    label: &str,
    value: Option<String>,
    glyph: char,
    narrow: bool,
    p: Palette,
) {
    let selected = *page == target;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), Sense::click());
    crate::widgets::access::nav(ui, &resp, label);
    let rect = rect.shrink2(egui::vec2(6.0, 1.0));
    // Selected: a plain filled row. Hover (or keyboard focus, Tab): the same, lighter. Enter or
    // Space on a focused row opens its page (egui reports them as a click).
    crate::widgets::controls::hover_fill(ui, rect, &resp, selected, p);
    let icon_color = if selected { p.text } else { p.muted };
    if narrow {
        crate::theme::paint_icon(ui.painter(), glyph, 16.0, rect.center(), icon_color);
        // The name (and its live value) on hover, since there's no room to show them.
        let tip = match &value {
            Some(v) => format!("{label} · {v}"),
            None => label.to_string(),
        };
        if resp.on_hover_text(tip).clicked() {
            *page = target;
        }
        return;
    }
    let mut inner = rect.shrink2(egui::vec2(10.0, 0.0));
    // Lined up with the middle of the label's capitals, not the label's box.
    let y = crate::theme::cap_center_y(ui.painter(), egui::FontId::proportional(13.5), inner.center().y);
    crate::theme::paint_icon(ui.painter(), glyph, 16.0, egui::pos2(inner.left() + 8.0, y), icon_color);
    inner.min.x += 26.0;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    child.label(RichText::new(label).size(13.5).color(p.text));
    if let Some(v) = value {
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(v).size(12.5).color(p.muted));
        });
    }
    if resp.clicked() {
        *page = target;
    }
}

/// Wi-Fi adapters get the Wi-Fi icon, everything else the network port.
fn nic_glyph(name: &str) -> char {
    let n = name.to_lowercase();
    if ["wi-fi", "wifi", "wireless", "wlan", "802.11"].iter().any(|w| n.contains(w)) {
        crate::theme::icons::WIFI
    } else {
        crate::theme::icons::ETHERNET_PORT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ctrl+Tab on a page that has just left the sidebar (its GPU or disk was removed while it was
    // open) must still go somewhere, not stop working; and both ends wrap round.
    #[test]
    fn step_from_a_page_that_went_away() {
        let order = [Page::Overview, Page::Cpu, Page::Settings];
        let gone = Page::Gpu("gpu0".into());
        assert_eq!(step(&order, &gone, true), Some(Page::Overview));
        assert_eq!(step(&order, &gone, false), Some(Page::Settings));
        assert_eq!(step(&order, &Page::Settings, true), Some(Page::Overview));
        assert_eq!(step(&order, &Page::Overview, false), Some(Page::Settings));
    }
}
