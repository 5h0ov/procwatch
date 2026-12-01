//! The generic fallback: what a runtime or shell is running ("server.js", "Api.dll",
//! "pnpm run dev"), read from the command line when no named tool matched.
use super::cmdline::{short, split};
use super::eq;

/// Runtimes whose process name says nothing: what they run is in the command line.
const HOSTS: &[&str] = &[
    "node.exe",
    "pnpm.exe",
    "bun.exe",
    "deno.exe",
    "python.exe",
    "pythonw.exe",
    "py.exe",
    "ruby.exe",
    "java.exe",
    "javaw.exe",
];
/// File types a program is handed to run: scripts, and apps that need a runtime.
const SCRIPTS: &[&str] = &[
    "js", "mjs", "cjs", "ts", "mts", "py", "pyw", "rb", "php", "pl", "lua", "jar", "dll", "ps1", "bat", "cmd", "go",
    "r",
];
/// Launchers that run a command line given after a switch.
const SHELLS: &[(&str, &str)] = &[
    ("cmd.exe", "/c"),
    ("cmd.exe", "/k"),
    ("pwsh.exe", "-c"),
    ("pwsh.exe", "-command"),
    ("powershell.exe", "-c"),
    ("powershell.exe", "-command"),
];

pub fn label(name: &str, c: &str) -> Option<String> {
    let args = split(c);
    let rest = args.get(1..)?;
    if let Some(&(_, sw)) = SHELLS.iter().find(|(n, _)| eq(n, name)) {
        let i = rest.iter().position(|a| a.eq_ignore_ascii_case(sw))?;
        // npm escapes every character cmd treats specially with ^ (npx ^-y^ ...).
        let cmd = rest[i + 1..].join(" ").replace('^', "");
        return (!cmd.is_empty()).then(|| short(&cmd));
    }
    // Any other program counts as a runtime when it's given a script or app file (php site.php,
    // dotnet app.dll, a runtime not listed above), and that file is the label. Other programs'
    // arguments are switches (chrome --type=renderer, svchost -k netsvcs) and get no label.
    let is_script = |a: &str| {
        !a.starts_with(['-', '/'])
            && a.rsplit_once('.').is_some_and(|(_, e)| SCRIPTS.contains(&e.to_ascii_lowercase().as_str()))
    };
    let host = HOSTS.iter().any(|h| eq(h, name));
    if !host && !rest.iter().any(|a| is_script(a)) {
        return None;
    }
    // The first argument that isn't a switch is the script; `-m pkg` (python) names a module.
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "-m" {
            return it.next().map(|m| m.to_string());
        }
        // Unlisted programs: skip switch values (php -S localhost:8000) until the file.
        if a.starts_with('-') || (!host && !is_script(a)) {
            continue;
        }
        let label = file_label(&a.replace('/', "\\"));
        // Only for listed runtimes: an app that runs a bundled script (an Electron app) passes its
        // own words after it, not a subcommand.
        let sub = it.next().filter(|s| host && !s.starts_with('-') && !s.contains(['\\', '/', '.']));
        return Some(match sub {
            Some(s) => format!("{label} {s}"),
            None => label,
        });
    }
    None
}

/// A package's bin script is named after the package; any other file by its name.
fn file_label(path: &str) -> String {
    if let Some(k) = path.rfind("node_modules\\") {
        let mut parts = path[k + 13..].split('\\');
        let first = parts.next().unwrap_or("");
        return if first.starts_with('@') { format!("{first}/{}", parts.next().unwrap_or("")) } else { first.into() };
    }
    let mut parts = path.rsplit('\\');
    let file = parts.next().unwrap_or(path);
    // "index.js" alone says nothing; its folder is usually the project's name.
    let stem = file.split('.').next().unwrap_or("").to_ascii_lowercase();
    match parts.next().filter(|d| !d.is_empty() && ["index", "main", "cli"].contains(&stem.as_str())) {
        Some(dir) => format!("{dir}\\{file}"),
        None => file.to_string(),
    }
}
