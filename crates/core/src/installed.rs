//! Installed apps: name, publisher, version, install date, size, and their own uninstaller.
//! Windows: the Uninstall registry keys and the app packages (Store apps), as Settings lists them.
use crate::actions::ActionError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallScope {
    /// For every user (64-bit registry view).
    Machine,
    /// For every user, a 32-bit program.
    Machine32,
    /// Only for this user.
    User,
    /// Only for this user, from the system's app store.
    Store,
}

impl InstallScope {
    pub fn label(self) -> &'static str {
        match self {
            InstallScope::Machine | InstallScope::Machine32 => "All users",
            InstallScope::User => "You",
            InstallScope::Store => "You (Store)",
        }
    }
}

/// How an app is removed.
#[derive(Clone, Debug, PartialEq)]
pub enum Uninstall {
    /// By running its own uninstaller, which asks its own questions.
    Command(String),
    /// By the system, which removes the package with this id without asking anything.
    Package(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledApp {
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// YYYY-MM-DD.
    pub install_date: Option<String>,
    /// As the installer reported it (often missing or approximate).
    pub size_bytes: Option<u64>,
    pub uninstall: Option<Uninstall>,
    /// Where its icon is, in the form the platform's `exe_icon` takes.
    pub icon: Option<std::path::PathBuf>,
    pub scope: InstallScope,
}

pub trait InstalledSource: Send {
    fn list(&mut self) -> Result<Vec<InstalledApp>, ActionError>;

    /// Starts the app's own uninstaller, or has the system remove its package. Blocks while a
    /// permission prompt is up or a package is being removed: call off the UI thread.
    fn uninstall(&self, _app: &InstalledApp) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
}

/// Splits a command line into the program and the rest, the way Windows does for an unquoted
/// path with spaces: quoted program, else up to `.exe`, else the first word.
pub fn split_command(cmd: &str) -> Option<(String, String)> {
    let c = cmd.trim();
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    if let Some(i) = c.to_ascii_lowercase().find(".exe") {
        let (prog, rest) = c.split_at(i + 4);
        return Some((prog.to_string(), rest.trim().to_string()));
    }
    let mut parts = c.splitn(2, char::is_whitespace);
    let prog = parts.next()?.to_string();
    Some((prog, parts.next().unwrap_or("").trim().to_string())).filter(|(p, _)| !p.is_empty())
}

/// "20250312" → "2025-03-12"; anything else isn't a date we can trust.
pub fn install_date(raw: &str) -> Option<String> {
    let r = raw.trim();
    (r.len() == 8 && r.bytes().all(|b| b.is_ascii_digit())).then(|| format!("{}-{}-{}", &r[..4], &r[4..6], &r[6..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The uninstaller is run with exactly these parts; a wrong split runs the wrong program or
    // drops the product id.
    #[test]
    fn splits_real_uninstall_commands() {
        let cases = [
            (
                "MsiExec.exe /X{90160000-008C-0000-1000-0000000FF1CE}",
                ("MsiExec.exe", "/X{90160000-008C-0000-1000-0000000FF1CE}"),
            ),
            (
                r#""C:\Program Files\Mozilla Firefox\uninstall\helper.exe""#,
                (r"C:\Program Files\Mozilla Firefox\uninstall\helper.exe", ""),
            ),
            (
                r#""C:\Users\u\AppData\Local\Discord\Update.exe" --uninstall"#,
                (r"C:\Users\u\AppData\Local\Discord\Update.exe", "--uninstall"),
            ),
            (
                r"C:\Program Files (x86)\Epic Pen\unins000.exe /SILENT",
                (r"C:\Program Files (x86)\Epic Pen\unins000.exe", "/SILENT"),
            ),
            (
                r"rundll32.exe dfshim.dll,ShArpMaintain App.application",
                ("rundll32.exe", "dfshim.dll,ShArpMaintain App.application"),
            ),
        ];
        for (cmd, (prog, args)) in cases {
            assert_eq!(split_command(cmd), Some((prog.to_string(), args.to_string())), "{cmd}");
        }
    }

    // The registry's InstallDate is meant to be YYYYMMDD but some installers write other formats;
    // catches those being shown as a wrong date instead of none.
    #[test]
    fn install_dates() {
        assert_eq!(install_date("20250312").as_deref(), Some("2025-03-12"));
        assert_eq!(install_date("3/12/2025"), None);
        assert_eq!(install_date(""), None);
    }
}
