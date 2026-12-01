//! Lists services the way the Services page will, with timings.
//! `cargo run --release -p procwatch-platform --example services_check`
fn main() {
    let mut m = procwatch_platform::service_manager();
    for round in 1..=2 {
        let t = std::time::Instant::now();
        let list = m.list().expect("list services");
        let running = list.iter().filter(|s| s.state == procwatch_core::services::ServiceState::Running).count();
        println!(
            "round {round}: {} services, {running} running, {:.0} ms",
            list.len(),
            t.elapsed().as_secs_f64() * 1000.0
        );
        if round == 1 {
            for s in list.iter().filter(|s| ["wuauserv", "Spooler", "WSearch", "Audiosrv"].contains(&s.name.as_str())) {
                println!(
                    "  {:<10} {:<28} {:<8} {:<20} pid {:?}  {}",
                    s.name,
                    s.display_name,
                    s.state.label(),
                    s.start_type.map_or("?", |t| t.label()),
                    s.pid,
                    s.description.as_deref().unwrap_or("-").chars().take(50).collect::<String>()
                );
            }
        }
    }
}
