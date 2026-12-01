//! Turns Start with Windows on, then off, printing the Run key entry in between.
fn main() {
    println!("on  -> {:?}", procwatch_platform::set_autostart(true, true));
    let on = procwatch_platform::startup_manager().list().unwrap().into_iter().find(|s| s.name == "procwatch");
    println!("entry: {:?}", on.as_ref().map(|s| (&s.command, s.enabled)));
    println!("off -> {:?}", procwatch_platform::set_autostart(false, true));
    let gone = procwatch_platform::startup_manager().list().unwrap().into_iter().all(|s| s.name != "procwatch");
    println!("removed: {gone}");
}
