//! Readable labels for processes whose name says little ("TypeScript server" instead of a 7th
//! "Code.exe", "Next.js dev" instead of "node.exe"). Checked in this order, first match wins:
//!
//! 1. `RULES` below: helper processes of apps (Chromium/Electron types, editors' servers).
//! 2. `known.rs`: well-known tools, by a piece of their command line. Add a tool there.
//! 3. `script.rs`: the generic fallback, naming the script or file a runtime runs.
//!
//! `cmdline.rs` splits command lines into arguments (also used by the process tooltip).

mod cmdline;
mod known;
mod script;

pub use cmdline::split;

type Rule = (fn(&str, &str) -> bool, &'static str);

const RULES: &[Rule] = &[
    (|_, c| c.contains("tsserver.js"), "TypeScript server"),
    (|_, c| c.contains("tailwindcss-language-server"), "Tailwind CSS server"),
    (|_, c| c.contains("vscode-pylance") || (c.contains("ms-python") && c.contains("server.bundle.js")), "Pylance"),
    (|n, c| c.contains("ptyHost") || eq(n, "OpenConsole.exe") || eq(n, "conpty.exe"), "Terminal host"),
    (|_, c| c.contains("--type=renderer"), "Window (renderer)"),
    (|_, c| c.contains("--type=gpu-process"), "GPU process"),
    (|_, c| c.contains("--type=crashpad-handler"), "Crash reporter"),
    (|_, c| c.contains("--type=utility") && c.contains("node.mojom.NodeService"), "Extension host"),
    (|_, c| c.contains("--type=utility") && c.contains("network.mojom.NetworkService"), "Network service"),
    (|_, c| c.contains("--type=utility"), "Utility process"),
];

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Labels worked out once per process: a process's command line never changes, and matching
/// ~500 lowercased command lines against the tool list every second was most of the per-tick
/// "roles" cost. Keyed by PID and start time, so a reused PID never inherits an old label.
#[derive(Default)]
pub struct RoleCache {
    seen: std::collections::HashMap<(u32, Option<u64>), Option<String>>,
}

impl RoleCache {
    /// The label for a process, from the cache when it was worked out before. A process whose
    /// command line couldn't be read yet isn't cached, so it gets a label once it can be.
    pub fn get(&mut self, pid: u32, start: Option<u64>, name: &str, cmdline: Option<&str>) -> Option<String> {
        if cmdline.is_none() {
            return detect_role(name, None);
        }
        self.seen.entry((pid, start)).or_insert_with(|| detect_role(name, cmdline)).clone()
    }

    /// Forgets processes that have exited (call once per update with the live ones).
    pub fn keep(&mut self, live: impl Fn(u32, Option<u64>) -> bool) {
        self.seen.retain(|&(pid, start), _| live(pid, start));
    }
}

pub fn detect_role(name: &str, cmdline: Option<&str>) -> Option<String> {
    let c = cmdline.unwrap_or("");
    RULES
        .iter()
        .find(|(m, _)| m(name, c))
        .map(|&(_, r)| r.to_string())
        .or_else(|| known::label(c))
        .or_else(|| script::label(name, c))
}

#[cfg(test)]
mod tests {
    use super::detect_role;

    // Real-world command lines: quoted paths with spaces must not split the script
    // name, and scoped packages keep their scope.
    #[test]
    fn labels_from_real_command_lines() {
        let n = |name, c| detect_role(name, Some(c));
        assert_eq!(
            n(
                "node.exe",
                r#""C:\Program Files\nodejs\node.exe" "C:\My Apps\site\node_modules\next\dist\bin\next" dev"#
            ),
            Some("Next.js dev".into())
        );
        assert_eq!(n("node.exe", r#"node C:\x\node_modules\@angular\cli\bin\ng.js serve"#), Some("Angular CLI".into()));
        assert_eq!(n("node.exe", r#"node --max-old-space-size=4096 "D:\a b\server.js""#), Some("server.js".into()));
        assert_eq!(n("python.exe", r#"python -m http.server 8000"#), Some("http.server".into()));
        assert_eq!(
            n("cmd.exe", r#"C:\WINDOWS\system32\cmd.exe /d /s /c "vite --port 3000""#),
            Some("vite --port 3000".into())
        );
        assert_eq!(n("node.exe", r#""C:\Program Files\nodejs\node.exe""#), None);
        // Unlisted runtimes are found by the file they run; switch-only programs stay unlabelled.
        assert_eq!(
            n("dotnet.exe", r#""C:\Program Files\dotnet\dotnet.exe" D:\api\bin\Api.dll"#),
            Some("Api.dll".into())
        );
        assert_eq!(n("php.exe", r#"php -S localhost:8000 router.php"#), Some("router.php".into()));
        assert_eq!(n("svchost.exe", r#"C:\WINDOWS\system32\svchost.exe -k netsvcs -p"#), None);
        assert_eq!(
            n("explorer.exe", r#"C:\WINDOWS\explorer.exe /factory,{75dff2b7-6936-4c06-a8bb-676a7b00b24b}"#),
            None
        );
    }
}
