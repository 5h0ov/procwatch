//! Starts a hidden PowerShell through the desktop shell (`shell_open_unelevated`) that writes its
//! own integrity level to a file. Run from an elevated prompt, the file must say "Medium" (normal
//! rights), not "High" (administrator).
//! `cargo run --release -p procwatch-platform --example unelevated_check`
fn main() {
    let out = std::env::temp_dir().join("procwatch-unelevated-check.txt");
    let _ = std::fs::remove_file(&out);
    let cmd = format!(
        "-NoProfile -WindowStyle Hidden -Command \"(whoami /groups | Select-String 'Mandatory Label').ToString() | Set-Content -Encoding utf8 '{}'\"",
        out.display()
    );
    println!("procwatch elevated: {}", procwatch_platform::caps().elevated);
    println!("launch: {:?}", procwatch_platform::shell_open_unelevated("powershell.exe", &cmd));
    for _ in 0..50 {
        if let Ok(s) = std::fs::read_to_string(&out) {
            if !s.trim().is_empty() {
                let level = if s.contains("High") {
                    "High (administrator)"
                } else if s.contains("Medium") {
                    "Medium (normal rights)"
                } else {
                    s.trim()
                };
                println!("child runs at: {level}");
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    println!("child didn't report within 10 s");
}
