//! Turns snapshots and platform lists into text or JSON for each CLI command.
use crate::args::{Command, Options, Sort};
use crate::format::{bits, clip, dash, disk_gb, gb, mb, pct, rate};
use procwatch_core::hardware::SensorKind;
use procwatch_core::model::Snapshot;
use procwatch_core::tree::{group_by_app, TreeNode};
use serde_json::json;
use std::collections::HashMap;
use std::fmt::Write;

/// One line of the process table: an app (totals of its processes) or a single process.
struct Entry {
    name: String,
    pid: u32,
    /// Processes in the app, 1 for a single process.
    count: usize,
    role: Option<String>,
    mem: Option<u64>,
    cpu: Option<f32>,
    power: Option<f32>,
    disk: Option<f64>,
    /// Network bytes/s (sent, received); `None` without per-process network.
    net: (Option<f64>, Option<f64>),
    depth: usize,
}

fn app_entry(n: &TreeNode, depth: usize) -> Entry {
    Entry {
        name: n.row.name.clone(),
        pid: n.row.pid,
        count: 1 + descendants(n),
        role: n.row.role.clone(),
        mem: n.totals.private_bytes,
        cpu: n.totals.cpu_percent,
        power: n.totals.power_watts,
        disk: n.totals.disk_bps,
        net: (n.totals.net_send_bps, n.totals.net_recv_bps),
        depth,
    }
}

fn descendants(n: &TreeNode) -> usize {
    n.children.iter().map(|c| 1 + descendants(c)).sum()
}

pub fn render(o: &Options, snap: &Snapshot) -> String {
    match o.command {
        Command::Sys => sys(o, snap),
        Command::Find => find(o, snap),
        Command::Sensors => sensors(o, snap),
        Command::Connections => connections(o, snap),
        Command::Services => services(o),
        Command::Startup => startup(o),
        Command::Users => users(o, snap),
        Command::Drivers => drivers(o),
        Command::Installed => installed(o),
        _ => top(o, snap),
    }
}

fn format_json(v: &serde_json::Value, stream: bool) -> String {
    let mut s = if stream {
        serde_json::to_string(v).unwrap_or_default()
    } else {
        serde_json::to_string_pretty(v).unwrap_or_default()
    };
    s.push('\n');
    s
}

fn sort_key(e: &Entry, s: Sort) -> f64 {
    match s {
        Sort::Cpu => e.cpu.unwrap_or(0.0) as f64,
        Sort::Mem => e.mem.unwrap_or(0) as f64,
        Sort::Power => e.power.unwrap_or(0.0) as f64,
        Sort::Disk => e.disk.unwrap_or(0.0),
        Sort::Net => e.net.0.unwrap_or(0.0) + e.net.1.unwrap_or(0.0),
    }
}

fn top(o: &Options, snap: &Snapshot) -> String {
    // System Idle Process (PID 0) is idle time, not a program; it would always top the CPU sort.
    let mut entries: Vec<Entry> = if o.flat {
        snap.processes
            .iter()
            .filter(|r| r.pid != 0)
            .map(|r| Entry {
                name: r.name.clone(),
                pid: r.pid,
                count: 1,
                role: r.role.clone(),
                mem: r.private_bytes,
                cpu: r.cpu_percent,
                power: r.power_watts,
                disk: r.disk_bps,
                net: (r.net_send_bps, r.net_recv_bps),
                depth: 0,
            })
            .collect()
    } else {
        group_by_app(&snap.processes).iter().filter(|n| n.row.pid != 0).map(|n| app_entry(n, 0)).collect()
    };
    entries.sort_by(|a, b| sort_key(b, o.sort).total_cmp(&sort_key(a, o.sort)));
    entries.truncate(o.top);
    if o.json {
        return json_entries(&entries, snap, o.stream);
    }
    let mut out = summary_line(snap);
    table(&mut out, &entries);
    out
}

fn find(o: &Options, snap: &Snapshot) -> String {
    // Not pw itself: its own command line contains the search text, so it would always match.
    let me = std::process::id();
    let others: Vec<_> = snap.processes.iter().filter(|r| r.pid != me).cloned().collect();
    let apps: Vec<TreeNode> = group_by_app(&others).into_iter().filter(|n| n.row.pid != 0).collect();
    let found = procwatch_core::view::search(&apps, &o.query);
    // Each matching app, then its processes indented under it (up to --top lines in all).
    let mut entries = Vec::new();
    fn walk(n: &TreeNode, depth: usize, out: &mut Vec<Entry>) {
        out.push(app_entry(n, depth));
        for c in &n.children {
            walk(c, depth + 1, out);
        }
    }
    for n in &found.nodes {
        walk(n, 0, &mut entries);
    }
    let more = entries.len().saturating_sub(o.top);
    entries.truncate(o.top);
    if o.json {
        return json_entries(&entries, snap, o.stream);
    }
    if entries.is_empty() {
        return format!("No process matches \"{}\".\n", o.query);
    }
    let mut out = String::new();
    table(&mut out, &entries);
    if more > 0 {
        let _ = writeln!(out, "… {more} more (use -n to show more)");
    }
    out
}

fn summary_line(snap: &Snapshot) -> String {
    let s = &snap.system;
    let mut line = format!(
        "CPU {:.0}%   Memory {} / {} ({:.0}%)",
        s.cpu_busy_percent,
        gb(s.mem_used),
        gb(s.mem_total),
        pct(s.mem_used, s.mem_total)
    );
    if let Some(w) = snap.power.package_w {
        let _ = write!(line, "   CPU power {w:.1} W");
    }
    line + "\n\n"
}

fn table(out: &mut String, entries: &[Entry]) {
    // Network only where it's measured (administrator on Windows), never a column of dashes.
    let net = procwatch_platform::caps().process_network;
    let _ = write!(out, "{:<42} {:>7} {:>11} {:>7} {:>9} {:>11}", "NAME", "PID", "MEMORY", "CPU", "POWER", "DISK");
    let _ = writeln!(out, "{}", if net { format!(" {:>11}", "NETWORK") } else { String::new() });
    for e in entries {
        let mut name = format!("{}{}", "  ".repeat(e.depth), e.name);
        if e.count > 1 && e.depth == 0 {
            let _ = write!(name, " ({})", e.count);
        }
        if let Some(r) = &e.role {
            let _ = write!(name, " · {r}");
        }
        let _ = write!(
            out,
            "{:<42} {:>7} {:>11} {:>7} {:>9} {:>11}",
            clip(&name, 42),
            e.pid,
            e.mem.map(mb).unwrap_or_else(dash),
            e.cpu.map(|v| format!("{v:.1}%")).unwrap_or_else(dash),
            e.power.map(|v| format!("{v:.1} W")).unwrap_or_else(dash),
            e.disk.map(rate).unwrap_or_else(dash),
        );
        let total = e.net.0.zip(e.net.1).map(|(s, r)| s + r);
        let _ = writeln!(
            out,
            "{}",
            if net { format!(" {:>11}", total.map(bits).unwrap_or_else(dash)) } else { String::new() }
        );
    }
}

fn json_entries(entries: &[Entry], snap: &Snapshot, stream: bool) -> String {
    let rows: Vec<_> = entries
        .iter()
        .map(|e| {
            let mut row = json!({
                "name": e.name, "pid": e.pid, "processes": e.count, "depth": e.depth, "role": e.role,
                "memory_bytes": e.mem, "cpu_percent": e.cpu, "power_watts": e.power, "disk_bytes_per_s": e.disk,
            });
            // Only where it can be measured, so a script never reads "no traffic" for "unknown".
            if procwatch_platform::caps().process_network {
                row["network_send_bytes_per_s"] = json!(e.net.0);
                row["network_receive_bytes_per_s"] = json!(e.net.1);
            }
            row
        })
        .collect();
    let v = json!({ "system": system_json(snap), "rows": rows });
    format_json(&v, stream)
}

fn system_json(snap: &Snapshot) -> serde_json::Value {
    let s = &snap.system;
    let hw = &snap.hardware;
    let m = procwatch_platform::memory_hardware();
    json!({
        "cpu_percent": s.cpu_busy_percent,
        "memory_used_bytes": s.mem_used,
        "memory_total_bytes": s.mem_total,
        "memory_cached_bytes": s.mem_cached,
        "memory_paged_pool_bytes": s.mem_paged_pool,
        "memory_nonpaged_pool_bytes": s.mem_nonpaged_pool,
        "memory_hardware": json!({"installed_bytes": m.installed, "type": m.kind, "speed_mts": m.speed_mts, "slots_used": m.slots_used, "slots_total": m.slots_total, "form_factor": m.form_factor}),
        "cpu_package_watts": snap.power.package_w,
        "cpu_temp_c": hw.cpu.package_temp_c,
        "gpus": hw.gpus.iter().map(|g| json!({"name": g.label(), "busy_percent": g.busy_percent, "power_watts": g.power_w, "temp_c": g.temp_c})).collect::<Vec<_>>(),
        "disks": hw.disks.iter().map(|d| json!({"id": d.id, "name": d.name, "active_percent": d.active_percent, "read_bytes_per_s": d.read_bps, "write_bytes_per_s": d.write_bps,
            "response_ms": d.response_ms, "capacity_bytes": d.capacity, "formatted_bytes": d.formatted, "system_disk": d.system_disk, "page_file": d.page_file,
            "type": d.media, "bus": d.bus, "external": d.external, "life_used_percent": d.life_used_percent,
            "written_bytes": d.written_bytes, "power_on_hours": d.power_on_hours, "firmware": d.firmware, "temp_c": d.temp_c})).collect::<Vec<_>>(),
        "network": hw.nics.iter().map(|n| json!({"name": n.name, "receive_bytes_per_s": n.recv_bps, "send_bytes_per_s": n.send_bps})).collect::<Vec<_>>(),
        "battery": hw.battery.as_ref().map(|b| json!({"percent": b.percent, "charging": b.charging, "rate_watts": b.rate_w, "ups": b.ups})),
    })
}

fn sys(o: &Options, snap: &Snapshot) -> String {
    if o.json {
        return format_json(&system_json(snap), o.stream);
    }
    let s = &snap.system;
    let hw = &snap.hardware;
    let mut out = String::new();
    let _ = writeln!(out, "CPU       {}", hw.cpu.name);
    let mut cpu = format!("          {:.0}% busy · {} logical processors", s.cpu_busy_percent, s.logical_cpus);
    if let Some(t) = hw.cpu.package_temp_c {
        let _ = write!(cpu, " · {t:.0} °C");
    }
    if let Some(w) = snap.power.package_w {
        let _ = write!(cpu, " · {w:.1} W CPU package");
    }
    let _ = writeln!(out, "{cpu}");
    let _ = writeln!(out, "Memory    {} / {} ({:.0}%)", gb(s.mem_used), gb(s.mem_total), pct(s.mem_used, s.mem_total));
    let m = procwatch_platform::memory_hardware();
    let mut sticks = vec![m.installed.map(|i| format!("{} installed", gb(i))).unwrap_or_else(dash)];
    sticks.extend(m.kind.map(String::from));
    sticks.extend(m.speed_mts.map(|v| format!("{v} MT/s")));
    sticks.extend(m.slots_used.zip(m.slots_total).map(|(u, t)| format!("{u} of {t} slots")));
    sticks.extend(m.form_factor.map(String::from));
    sticks.extend(m.installed.map(|i| format!("{} reserved", mb(i.saturating_sub(s.mem_total)))));
    let _ = writeln!(out, "          {}", sticks.join(" · "));
    let _ = writeln!(
        out,
        "          cached {} · paged pool {} · non-paged pool {}",
        gb(s.mem_cached),
        gb(s.mem_paged_pool),
        gb(s.mem_nonpaged_pool)
    );
    for g in &hw.gpus {
        let mut line = format!("{:<9} {}", format!("GPU {}", g.index), g.name);
        if let Some(b) = g.busy_percent {
            let _ = write!(line, " · {b:.0}%");
        }
        if let Some(w) = g.power_w {
            let _ = write!(line, " · {w:.1} W");
        }
        if let Some(t) = g.temp_c {
            let _ = write!(line, " · {t:.0} °C");
        }
        let _ = writeln!(out, "{line}");
    }
    for d in &hw.disks {
        let _ = writeln!(
            out,
            "{:<9} {} · {} active · read {} · write {}",
            format!("Disk {}", d.id.trim_start_matches("disk")),
            d.name,
            d.active_percent.map(|v| format!("{v:.0}%")).unwrap_or_else(dash),
            d.read_bps.map(rate).unwrap_or_else(dash),
            d.write_bps.map(rate).unwrap_or_else(dash),
        );
        let mut facts: Vec<String> = Vec::new();
        facts.extend(d.response_ms.map(|v| format!("{v:.1} ms response")));
        facts.extend(d.capacity.map(|c| format!("{} capacity", disk_gb(c))));
        facts.extend(d.formatted.filter(|&f| f > 0).map(|f| format!("{} formatted", disk_gb(f))));
        facts.extend(d.media.map(String::from));
        facts.extend(d.bus.map(String::from));
        facts.extend(d.system_disk.filter(|&v| v).map(|_| "system disk".to_string()));
        facts.extend(d.page_file.filter(|&v| v).map(|_| "page file".to_string()));
        facts.extend(d.external.filter(|&v| v).map(|_| "external".to_string()));
        facts.extend(d.life_used_percent.map(|u| format!("{}% life left", 100u8.saturating_sub(u))));
        facts.extend(d.health_gap.map(|g| format!("health: {}", g.label().to_lowercase().replace("usb", "USB"))));
        facts.extend(d.written_bytes.map(|w| format!("{:.1} TB written", w as f64 / 1e12)));
        facts.extend(d.firmware.as_ref().map(|f| format!("firmware {f}")));
        facts.extend(d.temp_c.map(|t| format!("{t:.0} °C")));
        if !facts.is_empty() {
            let _ = writeln!(out, "          {}", facts.join(" · "));
        }
    }
    for n in &hw.nics {
        let _ = writeln!(
            out,
            "Network   {} · down {} · up {}",
            n.name,
            n.recv_bps.map(rate).unwrap_or_else(dash),
            n.send_bps.map(rate).unwrap_or_else(dash)
        );
    }
    if let Some(b) = &hw.battery {
        let state = match b.rate_w {
            Some(r) if r < 0.0 => format!(" · on battery, {:.1} W", -r),
            Some(r) if r > 0.0 => format!(" · charging, {r:.1} W"),
            _ => " · plugged in".to_string(),
        };
        let label = if b.ups { "UPS      " } else { "Battery  " };
        let _ = writeln!(out, "{label} {}{state}", b.percent.map(|v| format!("{v:.0}%")).unwrap_or_else(dash));
    }
    out
}

fn sensor_val(kind: SensorKind, v: f32) -> String {
    match kind {
        SensorKind::TemperatureC => format!("{v:.0} °C"),
        SensorKind::Watts => format!("{v:.1} W"),
        SensorKind::Mhz => format!("{v:.0} MHz"),
        SensorKind::Percent => format!("{v:.0}%"),
        SensorKind::Rpm => format!("{v:.0} RPM"),
    }
}

fn sensors(o: &Options, snap: &Snapshot) -> String {
    let hw = &snap.hardware;
    if o.json {
        let items: Vec<_> = hw
            .sensors
            .iter()
            .map(|s| json!({"id": s.id, "label": s.label, "source": s.source, "value": s.value, "max": s.max}))
            .collect();
        return format_json(
            &json!({
                "cpu_temp_c": hw.cpu.package_temp_c,
                "cpu_package_watts": snap.power.package_w,
                "cpu_cores_watts": snap.power.cores_w,
                "sensors": items,
                "fans_need_admin": hw.fans_need_admin,
            }),
            o.stream,
        );
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<32} {:<22} {:>12}", "SENSOR", "SOURCE", "VALUE");
    if let Some(t) = hw.cpu.package_temp_c {
        let _ = writeln!(out, "{:<32} {:<22} {:>12}", "CPU package temperature", "CPU", format!("{t:.0} °C"));
    }
    if let Some(w) = snap.power.package_w {
        let _ = writeln!(out, "{:<32} {:<22} {:>12}", "CPU package power", "CPU", format!("{w:.1} W"));
    }
    for s in &hw.sensors {
        let val = s.value.map(|v| sensor_val(s.kind, v)).unwrap_or_else(dash);
        let _ = writeln!(out, "{:<32} {:<22} {:>12}", clip(&s.label, 32), clip(s.source, 22), val);
    }
    if hw.fans_need_admin {
        let _ = writeln!(out, "\nNote: fan speeds require administrator rights.");
    }
    out
}

fn matches_query(q: &str, fields: &[&str]) -> bool {
    let q = q.trim().to_ascii_lowercase();
    q.is_empty() || fields.iter().any(|f| f.to_ascii_lowercase().contains(&q))
}

fn connections(o: &Options, snap: &Snapshot) -> String {
    let mut src = procwatch_platform::connection_source();
    let list = match src.list() {
        Ok(v) => v,
        Err(e) => return format!("pw: {e}\n"),
    };
    let names: HashMap<u32, &str> = snap.processes.iter().map(|p| (p.pid, p.name.as_str())).collect();
    let rows: Vec<_> = list
        .into_iter()
        .filter(|c| {
            let pname = names.get(&c.pid).copied().unwrap_or("-");
            let local = c.local.to_string();
            let remote = c.remote.map(|r| r.to_string()).unwrap_or_default();
            let state = c.state.map(|s| s.label()).unwrap_or("UDP");
            let pid = c.pid.to_string();
            matches_query(&o.query, &[pname, &local, &remote, state, &pid])
        })
        .take(o.top)
        .collect();
    if o.json {
        let j: Vec<_> = rows
            .iter()
            .map(|c| {
                json!({
                    "protocol": format!("{:?}", c.protocol),
                    "local": c.local.to_string(),
                    "remote": c.remote.map(|r| r.to_string()),
                    "state": c.state.map(|s| s.label()),
                    "pid": c.pid,
                    "process": names.get(&c.pid).copied(),
                })
            })
            .collect();
        return format_json(&json!({ "connections": j }), o.stream);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<5} {:<24} {:<24} {:<12} {:>7} PROCESS", "PROTO", "LOCAL", "REMOTE", "STATE", "PID");
    for c in &rows {
        let proto = match c.protocol {
            procwatch_core::connections::Protocol::Tcp => "TCP",
            procwatch_core::connections::Protocol::Udp => "UDP",
        };
        let remote = c.remote.map(|r| r.to_string()).unwrap_or_else(dash);
        let state = c.state.map(|s| s.label()).unwrap_or("-");
        let pname = names.get(&c.pid).copied().unwrap_or("-");
        let _ = writeln!(
            out,
            "{:<5} {:<24} {:<24} {:<12} {:>7} {}",
            proto,
            clip(&c.local.to_string(), 24),
            clip(&remote, 24),
            state,
            c.pid,
            clip(pname, 28)
        );
    }
    out
}

fn services(o: &Options) -> String {
    let mut mgr = procwatch_platform::service_manager();
    let list = match mgr.list() {
        Ok(v) => v,
        Err(e) => return format!("pw: {e}\n"),
    };
    let rows: Vec<_> = list
        .into_iter()
        .filter(|s| matches_query(&o.query, &[&s.name, &s.display_name, s.state.label()]))
        .take(o.top)
        .collect();
    if o.json {
        let j: Vec<_> = rows
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "display_name": s.display_name,
                    "state": s.state.label(),
                    "start_type": s.start_type.map(|t| t.label()),
                    "pid": s.pid,
                })
            })
            .collect();
        return format_json(&json!({ "services": j }), o.stream);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<26} {:<10} {:<20} {:>7} DISPLAY NAME", "NAME", "STATE", "START", "PID");
    for s in &rows {
        let _ = writeln!(
            out,
            "{:<26} {:<10} {:<20} {:>7} {}",
            clip(&s.name, 26),
            s.state.label(),
            s.start_type.map(|t| t.label()).unwrap_or("-"),
            s.pid.map(|p| p.to_string()).unwrap_or_else(dash),
            clip(&s.display_name, 40)
        );
    }
    out
}

fn startup(o: &Options) -> String {
    let mut mgr = procwatch_platform::startup_manager();
    let list = match mgr.list() {
        Ok(v) => v,
        Err(e) => return format!("pw: {e}\n"),
    };
    let rows: Vec<_> = list
        .into_iter()
        .filter(|s| {
            matches_query(
                &o.query,
                &[&s.name, s.app_name.as_deref().unwrap_or(""), s.publisher.as_deref().unwrap_or(""), &s.command],
            )
        })
        .take(o.top)
        .collect();
    if o.json {
        let j: Vec<_> = rows
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "app_name": s.app_name,
                    "publisher": s.publisher,
                    "enabled": s.enabled,
                    "place": s.place.label,
                    "command": s.command,
                })
            })
            .collect();
        return format_json(&json!({ "startup": j }), o.stream);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<28} {:<8} {:<18} PUBLISHER", "APP / ENTRY", "ENABLED", "SCOPE");
    for s in &rows {
        let label = s.app_name.as_deref().unwrap_or(&s.name);
        let _ = writeln!(
            out,
            "{:<28} {:<8} {:<18} {}",
            clip(label, 28),
            if s.enabled { "Yes" } else { "No" },
            clip(&s.place.label, 18),
            clip(s.publisher.as_deref().unwrap_or("-"), 30),
        );
    }
    out
}

fn users(o: &Options, snap: &Snapshot) -> String {
    let sessions = procwatch_platform::user_sessions();
    if o.json {
        let j: Vec<_> = sessions
            .iter()
            .map(|u| {
                let procs: Vec<_> = snap.processes.iter().filter(|p| p.session_id == Some(u.session_id)).collect();
                let mem: u64 = procs.iter().filter_map(|p| p.private_bytes).sum();
                let cpu: f32 = procs.iter().filter_map(|p| p.cpu_percent).sum();
                json!({
                    "user": u.user,
                    "domain": u.domain,
                    "session_id": u.session_id,
                    "active": u.active,
                    "processes": procs.len(),
                    "memory_bytes": mem,
                    "cpu_percent": cpu,
                })
            })
            .collect();
        return format_json(&json!({ "users": j }), o.stream);
    }
    let mut out = String::new();
    let _ =
        writeln!(out, "{:<24} {:>7} {:<8} {:>6} {:>11} {:>7}", "USER", "SESSION", "ACTIVE", "PROCS", "MEMORY", "CPU");
    for u in &sessions {
        let procs: Vec<_> = snap.processes.iter().filter(|p| p.session_id == Some(u.session_id)).collect();
        let mem: u64 = procs.iter().filter_map(|p| p.private_bytes).sum();
        let cpu: f32 = procs.iter().filter_map(|p| p.cpu_percent).sum();
        let name = match &u.domain {
            Some(d) if !d.is_empty() => format!("{d}\\{}", u.user),
            _ => u.user.clone(),
        };
        let _ = writeln!(
            out,
            "{:<24} {:>7} {:<8} {:>6} {:>11} {:>6.1}%",
            clip(&name, 24),
            u.session_id,
            if u.active { "Yes" } else { "No" },
            procs.len(),
            mb(mem),
            cpu
        );
    }
    out
}

fn drivers(o: &Options) -> String {
    let rows: Vec<_> = procwatch_platform::drivers()
        .into_iter()
        .filter(|d| {
            matches_query(
                &o.query,
                &[&d.name, d.provider.as_deref().unwrap_or(""), d.description.as_deref().unwrap_or("")],
            )
        })
        .take(o.top)
        .collect();
    if o.json {
        let j: Vec<_> = rows
            .iter()
            .map(|d| {
                json!({
                    "name": d.name,
                    "provider": d.provider,
                    "version": d.version,
                    "description": d.description,
                    "path": d.path,
                })
            })
            .collect();
        return format_json(&json!({ "drivers": j }), o.stream);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<24} {:<16} {:<24} DESCRIPTION", "DRIVER", "VERSION", "PROVIDER");
    for d in &rows {
        let _ = writeln!(
            out,
            "{:<24} {:<16} {:<24} {}",
            clip(&d.name, 24),
            clip(d.version.as_deref().unwrap_or("-"), 16),
            clip(d.provider.as_deref().unwrap_or("-"), 24),
            clip(d.description.as_deref().unwrap_or("-"), 36),
        );
    }
    out
}

fn installed(o: &Options) -> String {
    let mut src = procwatch_platform::installed_source();
    let list = match src.list() {
        Ok(v) => v,
        Err(e) => return format!("pw: {e}\n"),
    };
    let rows: Vec<_> = list
        .into_iter()
        .filter(|a| {
            matches_query(
                &o.query,
                &[&a.name, a.publisher.as_deref().unwrap_or(""), a.version.as_deref().unwrap_or("")],
            )
        })
        .take(o.top)
        .collect();
    if o.json {
        let j: Vec<_> = rows
            .iter()
            .map(|a| {
                json!({
                    "name": a.name,
                    "publisher": a.publisher,
                    "version": a.version,
                    "install_date": a.install_date,
                    "size_bytes": a.size_bytes,
                    "scope": a.scope.label(),
                })
            })
            .collect();
        return format_json(&json!({ "installed": j }), o.stream);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{:<36} {:<16} {:<12} {:>10} PUBLISHER", "NAME", "VERSION", "INSTALLED", "SIZE");
    for a in &rows {
        let _ = writeln!(
            out,
            "{:<36} {:<16} {:<12} {:>10} {}",
            clip(&a.name, 36),
            clip(a.version.as_deref().unwrap_or("-"), 16),
            a.install_date.as_deref().unwrap_or("-"),
            a.size_bytes.map(mb).unwrap_or_else(dash),
            clip(a.publisher.as_deref().unwrap_or("-"), 28),
        );
    }
    out
}
