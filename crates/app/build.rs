fn main() {
    // The app icon, embedded on Windows builds (the tray and window use it too).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/procwatch.ico");
        #[cfg(windows)]
        embed_resource::compile("assets/procwatch.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
