use procwatch_core::roles::detect_role;

const CODE: &str = r#""C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe""#;

fn role(name: &str, args: &str) -> Option<String> {
    detect_role(name, Some(&format!("{CODE} {args}")))
}

// The script name sits after a quoted exe path containing spaces, followed by switches with `=`;
// catches the quoted path or the switches being taken as the script.
#[test]
fn typescript_server() {
    assert_eq!(
        role("Code.exe", r#""c:\...\tsserver.js" --serverMode partialSemantic --max-old-space-size=3072"#),
        Some("TypeScript server".into())
    );
}

// Electron utility processes differ only by `--utility-sub-type`; catches every one of them
// collapsing into the same label (or the wrong one).
#[test]
fn utility_sub_types() {
    assert_eq!(
        role("Code.exe", "--type=utility --utility-sub-type=node.mojom.NodeService --lang=en-US"),
        Some("Extension host".into())
    );
    assert_eq!(
        role("Code.exe", "--type=utility --utility-sub-type=network.mojom.NetworkService"),
        Some("Network service".into())
    );
    assert_eq!(
        role("Code.exe", "--type=utility --utility-sub-type=storage.mojom.StorageService"),
        Some("Utility process".into())
    );
}

// The terminal host is found three ways (a VS Code switch, or by exe name with no command line);
// catches the name-only path being skipped when the command line can't be read.
#[test]
fn terminal_host() {
    assert_eq!(role("Code.exe", r#"c:\...\out\bootstrap-fork --type=ptyHost"#), Some("Terminal host".into()));
    assert_eq!(detect_role("OpenConsole.exe", None), Some("Terminal host".into()));
    assert_eq!(detect_role("conpty.exe", None), Some("Terminal host".into()));
}

// Catches labels invented for ordinary programs, and the main VS Code window (no switches) being
// mistaken for a helper.
#[test]
fn plain_process_has_no_role() {
    assert_eq!(detect_role("notepad.exe", Some(r"notepad.exe C:.txt")), None);
    assert_eq!(detect_role("Code.exe", None), None);
}
