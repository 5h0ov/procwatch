//! Lists startup apps as the Startup apps page will.
//! `cargo run --release -p procwatch-platform --example startup_check`
fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("toggle") {
        let name = &args[2];
        let m = procwatch_platform::startup_manager();
        let find = || procwatch_platform::startup_manager().list().unwrap().into_iter().find(|s| &s.name == name);
        let state = || find().map(|s| s.enabled);
        let Some(item) = find() else {
            println!("no startup entry named {name}");
            return;
        };
        println!("before: {:?}", state());
        println!("disable -> {:?}, now {:?}", m.set_enabled(&item.place.id, name, false), state());
        println!("enable  -> {:?}, now {:?}", m.set_enabled(&item.place.id, name, true), state());
        return;
    }
    let t = std::time::Instant::now();
    let list = procwatch_platform::startup_manager().list().expect("list startup apps");
    println!("{} entries in {:.0} ms", list.len(), t.elapsed().as_secs_f64() * 1000.0);
    for s in &list {
        println!(
            "{:<9} {:<26} {:<30} {:<24} {}",
            if s.enabled { "enabled" } else { "DISABLED" },
            s.place.label,
            s.name.chars().take(30).collect::<String>(),
            s.publisher.as_deref().unwrap_or("-").chars().take(24).collect::<String>(),
            s.program.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
        );
    }
}
