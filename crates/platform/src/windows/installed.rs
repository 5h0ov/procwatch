//! Installed apps: desktop apps from the Uninstall registry keys, filtered the way "Apps & features"
//! filters them (no system components, updates or sub-entries), and app packages (`packages.rs`).
use super::registry::{dword, open, subkeys, text, values, wide};
use procwatch_core::actions::ActionError;
use procwatch_core::installed::{install_date, split_command, InstallScope, InstalledApp, InstalledSource, Uninstall};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_ELEVATION_REQUIRED;
use windows::Win32::System::ApplicationInstallationAndServicing::MsiGetProductInfoW;
use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

pub fn installed_source() -> Box<dyn InstalledSource> {
    Box::new(WinInstalled)
}

struct WinInstalled;

fn read(root: HKEY, path: &str, scope: InstallScope, out: &mut Vec<InstalledApp>) {
    let Ok(k) = open(root, path, KEY_READ) else { return };
    for sub in subkeys(&k) {
        let Ok(app) = open(root, &format!(r"{path}\{sub}"), KEY_READ) else { continue };
        let v: HashMap<String, Vec<u8>> = values(&app).into_iter().collect();
        let s = |name: &str| v.get(name).map(|d| text(d)).filter(|t| !t.trim().is_empty());
        let d = |name: &str| v.get(name).and_then(|x| dword(x));
        let Some(name) = s("DisplayName") else { continue };
        // What Apps & features hides too.
        if d("SystemComponent") == Some(1)
            || s("ParentKeyName").is_some()
            || s("ReleaseType")
                .is_some_and(|t| ["Update", "Hotfix", "Security Update"].iter().any(|x| t.eq_ignore_ascii_case(x)))
        {
            continue;
        }
        out.push(InstalledApp {
            name: name.trim().to_string(),
            publisher: s("Publisher").map(|t| t.trim().to_string()),
            version: s("DisplayVersion"),
            install_date: s("InstallDate").and_then(|t| install_date(&t)),
            size_bytes: d("EstimatedSize").filter(|&kb| kb > 0).map(|kb| kb as u64 * 1024),
            uninstall: s("UninstallString").map(Uninstall::Command),
            icon: s("DisplayIcon").map(|t| icon_location(&t)).or_else(|| msi_icon(&sub)),
            scope,
        });
    }
}

/// `"%ProgramFiles%\App\app.exe",0` without its quotes and variables, as `exe_icon` takes it. Some
/// installers write `/` for `\`, which the icon calls don't take.
fn icon_location(raw: &str) -> PathBuf {
    expand(raw.replace('"', "").replace('/', "\\").trim()).into()
}

/// `text` with its `%VAR%`s filled in.
fn expand(text: &str) -> String {
    procwatch_core::startup::expand(text, |v| std::env::var(v).ok())
}

/// The icon Windows Installer keeps for a product (`{GUID}`, which is also its registry key's name).
/// Those installers often register no icon of their own.
fn msi_icon(product: &str) -> Option<PathBuf> {
    if !product.starts_with('{') {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let r = unsafe {
        MsiGetProductInfoW(
            PCWSTR(wide(product).as_ptr()),
            w!("ProductIcon"),
            Some(PWSTR(buf.as_mut_ptr())),
            Some(&mut len),
        )
    };
    let path = String::from_utf16_lossy(buf.get(..len as usize)?);
    (r == 0 && !path.trim().is_empty()).then(|| icon_location(&path))
}

impl InstalledSource for WinInstalled {
    fn list(&mut self) -> Result<Vec<InstalledApp>, ActionError> {
        let mut out = Vec::new();
        read(HKEY_LOCAL_MACHINE, UNINSTALL, InstallScope::Machine, &mut out);
        read(HKEY_LOCAL_MACHINE, UNINSTALL32, InstallScope::Machine32, &mut out);
        read(HKEY_CURRENT_USER, UNINSTALL, InstallScope::User, &mut out);
        super::packages::installed(&mut out);
        // Some installers register in both views, or as a program and a package: keep one of each
        // name + version.
        let mut seen = std::collections::HashSet::new();
        out.retain(|a| seen.insert((a.name.to_lowercase(), a.version.clone())));
        Ok(out)
    }

    fn uninstall(&self, app: &InstalledApp) -> Result<(), ActionError> {
        let cmd = match &app.uninstall {
            None => return Err(ActionError::Other("It has no uninstaller registered.".into())),
            Some(Uninstall::Package(id)) => return super::packages::remove(id),
            Some(Uninstall::Command(c)) => expand(c),
        };
        let (program, args) =
            split_command(&cmd).ok_or_else(|| ActionError::Other("Its uninstall command couldn't be read.".into()))?;
        match std::process::Command::new(&program).raw_arg(&args).spawn() {
            Ok(_) => Ok(()),
            // Many uninstallers only run as administrator, and a plain start never asks for that.
            Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED.0 as i32) => {
                super::elevation::start_as_admin(&program, &args)
            }
            Err(e) => Err(ActionError::Other(format!("Couldn't start {program}: {e}"))),
        }
    }
}
