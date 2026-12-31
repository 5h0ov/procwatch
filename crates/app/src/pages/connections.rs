//! Connections: every TCP and UDP socket with its process, like TCPView. Search by process,
//! address or port; sort by any column; close a TCP connection where the OS allows it. Addresses
//! are never looked up in DNS (that would be a network call).
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::actions::ActionError;
use procwatch_core::connections::{Connection, ConnectionSource, Protocol, TcpState};
use procwatch_core::model::Snapshot;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(2);
const SORT: crate::widgets::columns::SortState = crate::widgets::columns::SortState { col: 0, asc: true };

pub struct ConnectionsPage {
    /// For what can be closed; the list is read on its own thread.
    source: Box<dyn ConnectionSource>,
    list: Loader<Result<Vec<Connection>, ActionError>>,
    search: String,
    /// Hide sockets only waiting for connections (listening TCP, unconnected UDP).
    connected_only: bool,
    error: Arc<Mutex<Option<String>>>,
}

impl Default for ConnectionsPage {
    fn default() -> Self {
        Self {
            source: procwatch_platform::connection_source(),
            list: Default::default(),
            search: String::new(),
            connected_only: false,
            error: Default::default(),
        }
    }
}

fn proto(c: &Connection) -> &'static str {
    match (c.protocol, c.local.is_ipv6()) {
        (Protocol::Tcp, false) => "TCP",
        (Protocol::Tcp, true) => "TCPv6",
        (Protocol::Udp, false) => "UDP",
        (Protocol::Udp, true) => "UDPv6",
    }
}

fn state(c: &Connection) -> &'static str {
    match (c.protocol, c.state) {
        (Protocol::Udp, _) => "Open",
        (_, Some(s)) => s.label(),
        _ => "",
    }
}

impl ConnectionsPage {
    pub fn leave(&mut self) {
        self.list.leave();
    }

    pub fn ui(&mut self, ui: &mut Ui, snap: &Snapshot, p: Palette) {
        self.list.ensure(ui.ctx(), "procwatch-connections", REFRESH, || {
            let mut source = procwatch_platform::connection_source();
            move || source.list()
        });
        let names: HashMap<u32, &str> = snap.processes.iter().map(|r| (r.pid, r.name.as_str())).collect();
        let name = |pid: u32| -> String {
            match pid {
                0 => "System Idle Process".into(),
                4 => "System".into(),
                _ => names.get(&pid).map_or_else(|| format!("PID {pid}"), |n| n.to_string()),
            }
        };

        ui.horizontal(|ui| {
            text::title(ui, "Connections", p);
            ui.add_space(16.0);
            crate::widgets::search::search(ui, &mut self.search, "Search process, address or port", 260.0, p);
            crate::widgets::access::checkbox(ui, &mut self.connected_only, "Connected only");
        });
        ui.add_space(8.0);
        let all = match self.list.get() {
            Some(Ok(l)) => l,
            Some(Err(ActionError::Unsupported)) => {
                crate::widgets::text::unsupported(ui, "Connections", p);
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Couldn't read connections. {e}")).color(p.muted));
                return;
            }
            None => {
                text::busy(ui, "Reading connections…", p);
                return;
            }
        };
        let q = self.search.to_lowercase();
        let mut rows: Vec<(Connection, String)> = all
            .into_iter()
            .filter(|c| {
                !self.connected_only
                    || (c.protocol == Protocol::Tcp && c.state != Some(TcpState::Listen) && c.remote.is_some())
            })
            .map(|c| {
                let n = name(c.pid);
                (c, n)
            })
            .filter(|(c, n)| {
                q.is_empty()
                    || n.to_lowercase().contains(&q)
                    || c.pid.to_string() == q
                    || c.local.to_string().contains(&q)
                    || c.remote.is_some_and(|r| r.to_string().contains(&q))
            })
            .collect();
        use crate::widgets::columns::{by, text_key};
        // Process A→Z by default; ties by process name (the sort is stable, so then as read).
        let sort = crate::widgets::columns::sort("connections", SORT);
        let asc = sort.asc;
        rows.sort_by(|(a, an), (b, bn)| {
            match sort.col {
                0 => by(text_key(an), text_key(bn), asc),
                1 => by(Some(a.pid), Some(b.pid), asc),
                2 => by(text_key(proto(a)), text_key(proto(b)), asc),
                // Addresses by number (IP, then port), not as text.
                3 => by(Some(a.local), Some(b.local), asc),
                4 => by(a.remote, b.remote, asc),
                _ => by(text_key(state(a)), text_key(state(b)), asc),
            }
            .then_with(|| an.to_lowercase().cmp(&bn.to_lowercase()))
        });
        let established = rows.iter().filter(|(c, _)| c.state == Some(TcpState::Established)).count();
        text::hint(ui, format!("{} shown, {established} established", rows.len()), p);
        ui.add_space(4.0);
        let exes = snap.processes.iter().filter_map(|r| Some((r.pid, r.exe_path.as_deref()?))).collect();
        self.table(ui, &rows, &exes, sort, p);
        self.error_modal(ui.ctx(), p);
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        rows: &[(Connection, String)],
        exes: &HashMap<u32, &std::path::Path>,
        sort: crate::widgets::columns::SortState,
        p: Palette,
    ) {
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        let mut close: Vec<Connection> = Vec::new();
        let cols = [
            columns::Col::text("Process", Column::initial(200.0).at_least(110.0).clip(true)),
            columns::Col::num("PID", Column::initial(64.0).at_least(48.0)),
            columns::Col::text("Protocol", Column::initial(70.0).at_least(56.0)),
            columns::Col::text("Local address", Column::initial(240.0).at_least(120.0).clip(true)),
            columns::Col::text("Remote address", Column::remainder().at_least(120.0).clip(true)),
            columns::Col::text("State", Column::initial(110.0).at_least(90.0)),
        ];
        let cell = |ui: &mut Ui, r: usize, i: usize| {
            let (c, name) = &rows[r];
            let live = c.state == Some(TcpState::Established);
            let color = if live { p.text } else { p.muted };
            match i {
                0 => {
                    crate::widgets::icons::cell(ui, exes.get(&c.pid).copied(), RichText::new(name).color(p.text));
                }
                1 => {
                    columns::text(ui, RichText::new(c.pid.to_string()).color(p.muted));
                }
                2 => {
                    columns::text(ui, RichText::new(proto(c)).color(p.muted));
                }
                3 => {
                    columns::text(ui, RichText::new(c.local.to_string()).color(color));
                }
                4 => {
                    ui.label(RichText::new(c.remote.map(|r| r.to_string()).unwrap_or_default()).color(color));
                }
                _ => {
                    columns::text(ui, RichText::new(state(c)).color(color));
                }
            }
        };
        let id = |r: usize| egui::Id::unique((rows[r].0.local, rows[r].0.remote, rows[r].0.pid));
        let on_row = |r: usize, resp: egui::Response| {
            let (c, name) = &rows[r];
            let targets = columns::targets(&resp.ctx, "connections", r, rows.len(), &id);
            crate::widgets::keys::row_menu(&resp, |ui| {
                if targets.len() > 1 {
                    ui.label(RichText::new(format!("{} connections selected", targets.len())).weak());
                    ui.separator();
                    let closable: Vec<&Connection> =
                        targets.iter().map(|&i| &rows[i].0).filter(|c| self.source.can_close(c)).collect();
                    if !closable.is_empty()
                        && crate::widgets::access::button(ui, &format!("Close connections ({})", closable.len()))
                            .clicked()
                    {
                        close.extend(closable.into_iter().cloned());
                    }
                    let lines = |f: &dyn Fn(&(Connection, String)) -> String| {
                        targets.iter().map(|&i| f(&rows[i])).collect::<Vec<_>>().join("\n")
                    };
                    crate::widgets::menu::copy_menu(
                        ui,
                        &[
                            ("Local addresses", lines(&|r| r.0.local.to_string())),
                            ("Remote addresses", lines(&|r| r.0.remote.map(|a| a.to_string()).unwrap_or_default())),
                            ("Process names", lines(&|r| r.1.clone())),
                        ],
                    );
                    return;
                }
                if self.source.can_close(c) && crate::widgets::access::button(ui, "Close connection").clicked() {
                    close.push(c.clone());
                }
                let mut items = vec![("Local address", c.local.to_string())];
                if let Some(r) = c.remote {
                    items.push(("Remote address", r.to_string()));
                }
                items.push(("Process name", name.clone()));
                crate::widgets::menu::copy_menu(ui, &items);
            });
        };
        columns::Table::new("connections", &cols).keyboard(&id).show(ui, sort, p, rows.len(), cell, on_row);
        if !close.is_empty() {
            // Needs administrator rights; asks on a background thread so the window stays responsive.
            // One after another, so a declined permission prompt stops the rest.
            let (err, reload, ctx) = (self.error.clone(), self.list.reload(), ui.ctx().clone());
            std::thread::spawn(move || {
                for c in close {
                    let r = procwatch_platform::connection_source().close(&c);
                    let r = match c.remote {
                        Some(remote) => crate::elevate::or_elevate(
                            r,
                            procwatch_core::elevated::ElevatedAction::TcpClose(c.local, remote),
                        ),
                        None => r,
                    };
                    match r {
                        Ok(()) => {}
                        Err(ActionError::Cancelled) => break,
                        Err(e) => *err.lock().unwrap() = Some(format!("Couldn't close the connection. {e}")),
                    }
                }
                reload.request();
                ctx.request_repaint();
            });
        }
    }

    fn error_modal(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(msg) = self.error.lock().unwrap().clone() else { return };
        if crate::widgets::dialog::notice(ctx, "connections-error", p, None, &msg, None).is_some() {
            *self.error.lock().unwrap() = None;
        }
    }
}
