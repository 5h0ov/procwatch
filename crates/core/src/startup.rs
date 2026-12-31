//! Apps that start with the OS: Windows Run keys, Startup folders and Store apps (as Task Manager
//! shows them),
//! XDG autostart on Linux, Login Items and LaunchAgents on macOS. The platform crate reads and
//! toggles them; the Startup apps page shows them.
use crate::actions::ActionError;

/// Who an entry starts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Only the signed-in user: they can change it themselves.
    User,
    /// Every user: changing it needs administrator rights.
    AllUsers,
}

/// Where an entry lives, described so core and the UI need no OS knowledge: only the platform
/// reads `id` (a Run key, a Startup folder, an autostart directory, a LaunchAgents folder…).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StartupPlace {
    /// Stable key the platform understands ("user-run"); it travels through `--elevated startup`,
    /// so it must be one word that survives a command line.
    pub id: String,
    /// Shown in the UI ("Registry (you)").
    pub label: String,
    pub scope: Scope,
}

impl StartupPlace {
    /// Changing it needs administrator rights.
    pub fn machine_wide(&self) -> bool {
        self.scope == Scope::AllUsers
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartupItem {
    /// The entry's name: the registry value name, or the file name in a Startup folder.
    pub name: String,
    /// What starts: the registry command, or the shortcut's target with its arguments.
    pub command: String,
    pub program: Option<std::path::PathBuf>,
    /// Where its icon is when that isn't `program`, in the form the platform's `exe_icon` takes.
    pub icon: Option<std::path::PathBuf>,
    /// From the program's version information.
    pub publisher: Option<String>,
    /// The program's own name ("Discord"), from its version information; entry names are often
    /// cryptic ("com.todesktop.220930m1ahpjvoh").
    pub app_name: Option<String>,
    pub place: StartupPlace,
    pub enabled: bool,
}

pub trait StartupManager: Send {
    fn list(&mut self) -> Result<Vec<StartupItem>, ActionError>;

    /// `place` is a `StartupPlace::id` from `list`.
    fn set_enabled(&self, _place: &str, _name: &str, _on: bool) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
}

/// The program a startup command runs: `"C:\Program Files\App\app.exe" --min` → the quoted path;
/// unquoted paths with spaces end at `.exe`; `%VAR%` is expanded with `env`.
pub fn program_of(command: &str, env: impl Fn(&str) -> Option<String>) -> Option<String> {
    let c = command.trim();
    let raw = if let Some(rest) = c.strip_prefix('"') {
        rest.split('"').next()?.to_string()
    } else if let Some(i) = c.to_ascii_lowercase().find(".exe") {
        c[..i + 4].to_string()
    } else {
        c.split_whitespace().next()?.to_string()
    };
    // Run keys often use %ProgramFiles%, %LocalAppData%.
    let out = expand(&raw, env);
    (!out.is_empty()).then_some(out)
}

/// `text` with every `%VAR%` replaced; one that `env` doesn't know stays as it is.
pub fn expand(text: &str, env: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match env(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::program_of;

    fn env(name: &str) -> Option<String> {
        match name {
            "ProgramFiles" => Some(r"C:\Program Files".into()),
            "LOCALAPPDATA" => Some(r"C:\Users\u\AppData\Local".into()),
            _ => None,
        }
    }

    // Shapes seen in real Run keys. A wrong split would show the wrong publisher or none.
    #[test]
    fn finds_the_program_in_real_run_commands() {
        let cases = [
            (
                r#""C:\Program Files\Discord\Update.exe" --processStart Discord.exe"#,
                r"C:\Program Files\Discord\Update.exe",
            ),
            (
                r"C:\Program Files\Realtek\Audio\RtkAudUService64.exe -background",
                r"C:\Program Files\Realtek\Audio\RtkAudUService64.exe",
            ),
            (r"%ProgramFiles%\Windows Defender\MSASCuiL.exe", r"C:\Program Files\Windows Defender\MSASCuiL.exe"),
            (
                r#""%LOCALAPPDATA%\Microsoft\OneDrive\OneDrive.exe" /background"#,
                r"C:\Users\u\AppData\Local\Microsoft\OneDrive\OneDrive.exe",
            ),
            ("rundll32.exe shell32.dll,Control_RunDLL", "rundll32.exe"),
            (r"C:\Tools\APP.EXE", r"C:\Tools\APP.EXE"),
        ];
        for (cmd, want) in cases {
            assert_eq!(program_of(cmd, env).as_deref(), Some(want), "{cmd}");
        }
    }

    // Catches an unknown %VARIABLE% expanding to nothing, which would show a wrong, rootless path.
    #[test]
    fn unknown_variables_stay_visible() {
        assert_eq!(program_of(r"%NOPE%\a.exe", env).as_deref(), Some(r"%NOPE%\a.exe"));
    }
}
