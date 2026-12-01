//! Right-click "Copy" entries shared by every table, so each page lists only what can be copied.

/// Draws copy entries for `labels` and returns the index clicked. One label is a single
/// "Copy <label>" button; several go in a "Copy" submenu. Use this when copying needs more than
/// the clipboard (the process list copies through its own action); otherwise use `copy_menu`.
pub fn pick_copy(ui: &mut egui::Ui, labels: &[&str]) -> Option<usize> {
    let mut picked = None;
    match labels {
        [] => {}
        [one] => {
            if super::access::button(ui, &format!("Copy {}", one.to_lowercase())).clicked() {
                picked = Some(0);
            }
        }
        _ => {
            super::access::menu_button(ui, "Copy", |ui| {
                for (i, label) in labels.iter().enumerate() {
                    if super::access::button(ui, label).clicked() {
                        picked = Some(i);
                    }
                }
            });
        }
    }
    picked
}

/// Copy entries for `(label, value)` pairs; clicking one puts its value on the clipboard.
/// The menu closes on its own, as for any button in an egui menu.
pub fn copy_menu(ui: &mut egui::Ui, items: &[(&str, String)]) {
    let labels: Vec<&str> = items.iter().map(|(l, _)| *l).collect();
    if let Some(i) = pick_copy(ui, &labels) {
        ui.ctx().copy_text(items[i].1.clone());
    }
}
