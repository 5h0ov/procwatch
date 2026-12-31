//! Startup apps the way Task Manager lists them: the Run registry keys and the Startup folders,
//! with enabled / disabled kept in the same "StartupApproved" place Task Manager uses, so a change
//! here shows there and the other way round. App packages declare theirs (`packages.rs`).
use super::registry::{check, open, text, values, wide, Key};
use procwatch_core::actions::ActionError;
use procwatch_core::startup::{program_of, Scope, StartupItem, StartupManager, StartupPlace};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCreateKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_BINARY, REG_OPTION_NON_VOLATILE,
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

pub fn startup_manager() -> Box<dyn StartupManager> {
    Box::new(WinStartup)
}

struct WinStartup;

/// The places Task Manager reads. Core only sees their id, label and scope.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Registry Run key for this user.
    UserRun,
    /// Registry Run key for every user (64-bit view).
    MachineRun,
    /// Registry Run key for every user (32-bit programs).
    MachineRun32,
    /// This user's Startup folder.
    UserFolder,
    /// The Startup folder for every user.
    CommonFolder,
}

impl Place {
    const ALL: [Place; 5] =
        [Place::UserRun, Place::MachineRun, Place::MachineRun32, Place::UserFolder, Place::CommonFolder];

    /// The id `--elevated startup` carries.
    fn id(self) -> &'static str {
        match self {
            Place::UserRun => "user-run",
            Place::MachineRun => "machine-run",
            Place::MachineRun32 => "machine-run32",
            Place::UserFolder => "user-folder",
            Place::CommonFolder => "common-folder",
        }
    }

    fn from_id(s: &str) -> Option<Self> {
        Place::ALL.into_iter().find(|p| p.id() == s)
    }

    fn describe(self) -> StartupPlace {
        let (label, scope) = match self {
            Place::UserRun => ("Registry (you)", Scope::User),
            Place::MachineRun | Place::MachineRun32 => ("Registry (all users)", Scope::AllUsers),
            Place::UserFolder => ("Startup folder (you)", Scope::User),
            Place::CommonFolder => ("Startup folder (all users)", Scope::AllUsers),
        };
        StartupPlace { id: self.id().into(), label: label.into(), scope }
    }
}

fn approved_key(place: Place) -> (HKEY, String) {
    let (root, sub) = match place {
        Place::UserRun => (HKEY_CURRENT_USER, "Run"),
        Place::MachineRun => (HKEY_LOCAL_MACHINE, "Run"),
        Place::MachineRun32 => (HKEY_LOCAL_MACHINE, "Run32"),
        Place::UserFolder => (HKEY_CURRENT_USER, "StartupFolder"),
        Place::CommonFolder => (HKEY_LOCAL_MACHINE, "StartupFolder"),
    };
    (root, format!(r"{APPROVED}\{sub}"))
}

/// Task Manager's flag: the first byte is even when enabled (2, 6), odd when disabled (3, 7).
/// No entry means enabled.
fn enabled(place: Place, name: &str) -> bool {
    let (root, path) = approved_key(place);
    let Ok(k) = open(root, &path, KEY_READ) else { return true };
    let n = wide(name);
    let mut data = [0u8; 16];
    let mut len = data.len() as u32;
    let r = unsafe { RegQueryValueExW(k.0, PCWSTR(n.as_ptr()), None, None, Some(data.as_mut_ptr()), Some(&mut len)) };
    r != ERROR_SUCCESS || len == 0 || data[0] % 2 == 0
}

fn startup_folder(place: Place) -> Option<PathBuf> {
    let base = match place {
        Place::UserFolder => std::env::var_os("APPDATA")?,
        Place::CommonFolder => std::env::var_os("ProgramData")?,
        _ => return None,
    };
    Some(Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

/// A shortcut's target and arguments, through the shell's own shortcut reader.
fn shortcut(path: &Path) -> Option<(String, String)> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let p = wide(&path.to_string_lossy());
        link.cast::<IPersistFile>().ok()?.Load(PCWSTR(p.as_ptr()), STGM_READ).ok()?;
        let mut target = vec![0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut args = vec![0u16; 1024];
        let _ = link.GetArguments(&mut args);
        let s = |v: &[u16]| String::from_utf16_lossy(&v[..v.iter().position(|&c| c == 0).unwrap_or(v.len())]);
        Some((s(&target), s(&args)))
    }
}

fn item(name: String, command: String, program: Option<String>, place: Place) -> StartupItem {
    // Only a program that exists: a broken entry (an installer that wrote a folder, or an
    // uninstalled app) shows as "file not found" rather than a made-up path.
    let program = program.map(PathBuf::from).filter(|p| p.is_file());
    let publisher = program.as_deref().and_then(|p| super::details::version_string(p, "CompanyName"));
    let app_name = program.as_deref().and_then(|p| super::details::version_string(p, "FileDescription"));
    StartupItem {
        enabled: enabled(place, &name),
        name,
        command,
        program,
        icon: None,
        publisher,
        app_name,
        place: place.describe(),
    }
}

impl StartupManager for WinStartup {
    fn list(&mut self) -> Result<Vec<StartupItem>, ActionError> {
        let env = |v: &str| std::env::var(v).ok();
        let mut out = Vec::new();
        for (root, path, place) in [
            (HKEY_CURRENT_USER, RUN, Place::UserRun),
            (HKEY_LOCAL_MACHINE, RUN, Place::MachineRun),
            (HKEY_LOCAL_MACHINE, RUN32, Place::MachineRun32),
        ] {
            let Ok(k) = open(root, path, KEY_READ) else { continue };
            for (name, data) in values(&k) {
                let command = text(&data);
                if command.is_empty() {
                    continue;
                }
                let program = program_of(&command, env);
                out.push(item(name, command, program, place));
            }
        }
        for place in [Place::UserFolder, Place::CommonFolder] {
            let Some(dir) = startup_folder(place) else { continue };
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let path = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                if name.eq_ignore_ascii_case("desktop.ini") || !path.is_file() {
                    continue;
                }
                let is_link = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"));
                let (program, command) = match is_link.then(|| shortcut(&path)).flatten() {
                    Some((t, a)) if !t.is_empty() => {
                        (Some(t.clone()), if a.is_empty() { t } else { format!("{t} {a}") })
                    }
                    _ => (Some(path.to_string_lossy().into_owned()), path.to_string_lossy().into_owned()),
                };
                out.push(item(name, command, program, place));
            }
        }
        super::packages::startup(&mut out);
        Ok(out)
    }

    /// Writes Task Manager's flag: 02 (enabled) or 03 (disabled) followed by the time it was
    /// disabled, 12 bytes in all.
    fn set_enabled(&self, place: &str, name: &str, on: bool) -> Result<(), ActionError> {
        if place == super::packages::PLACE {
            return super::packages::set_startup(name, on);
        }
        // The id may come from the command line (`--elevated startup`): unknown ones are refused.
        let place = Place::from_id(place).ok_or(ActionError::NotFound)?;
        let (root, path) = approved_key(place);
        let p = wide(&path);
        let mut k = HKEY::default();
        check(unsafe {
            RegCreateKeyExW(
                root,
                PCWSTR(p.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                None,
                &mut k,
                None,
            )
        })?;
        let k = Key(k);
        let mut data = [0u8; 12];
        if on {
            data[0] = 2;
        } else {
            data[0] = 3;
            // FILETIME: 100 ns since 1601.
            let since_1601 =
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() / 100
                    + 116_444_736_000_000_000;
            data[4..].copy_from_slice(&(since_1601 as u64).to_le_bytes());
        }
        let n = wide(name);
        check(unsafe { RegSetValueExW(k.0, PCWSTR(n.as_ptr()), None, REG_BINARY, Some(&data)) })
    }
}

/// The value name procwatch uses in the user's Run key.
const AUTOSTART_NAME: &str = "procwatch";

/// Starts procwatch when the user signs in (`--minimized` to open minimised), or stops it. Uses
/// the user's Run key, so it shows (and can be turned off) in Startup apps and Task Manager too.
pub fn set_autostart(on: bool, minimized: bool) -> Result<(), ActionError> {
    use windows::Win32::System::Registry::{RegDeleteValueW, REG_SZ};
    let k = open(HKEY_CURRENT_USER, RUN, KEY_SET_VALUE)?;
    let name = wide(AUTOSTART_NAME);
    if !on {
        // Windows' on/off mark for the entry goes too, or it stays behind after uninstalling.
        let (root, path) = approved_key(Place::UserRun);
        if let Ok(k) = open(root, &path, KEY_SET_VALUE) {
            let _ = unsafe { RegDeleteValueW(k.0, PCWSTR(name.as_ptr())) };
        }
        let r = unsafe { RegDeleteValueW(k.0, PCWSTR(name.as_ptr())) };
        return if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { Ok(()) } else { check(r) };
    }
    let exe = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    let cmd = format!("\"{}\"{}", exe.display(), if minimized { " --minimized" } else { "" });
    let data: Vec<u8> = cmd.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
    check(unsafe { RegSetValueExW(k.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) })?;
    // An entry disabled earlier in Task Manager would keep it from starting: mark it enabled.
    WinStartup.set_enabled(Place::UserRun.id(), AUTOSTART_NAME, true)
}
