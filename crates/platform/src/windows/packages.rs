//! App packages (Store apps, and others installed the same way): the installed ones, removing one,
//! and those that start at sign-in. Windows keeps them apart from desktop apps, so they're in neither
//! the Uninstall nor the Run registry keys.
use super::registry::{check, dword, open, subkeys, values, wide};
use procwatch_core::actions::ActionError;
use procwatch_core::installed::{InstallScope, InstalledApp, Uninstall};
use procwatch_core::startup::{Scope, StartupItem, StartupPlace};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::core::{HSTRING, PCWSTR};
use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Registry::{
    RegSetValueExW, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_DWORD, REG_QWORD,
};

/// The Start menu's list of apps, as a shell folder.
pub(super) const START_MENU: &str = r"shell:AppsFolder";

/// The `StartupPlace` id of a package's entry.
pub(super) const PLACE: &str = "package";

/// Where Windows keeps each package's startup entries: `<package family>\<entry>`, value `State`.
const STARTUP: &str =
    r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

/// `State`: turned off by the user, and on. 0 is "off until the app asks"; 3 and 4 are off and on by
/// the organization's policy.
const OFF: u32 = 1;
const ON: u32 = 2;
const OFF_BY_POLICY: u32 = 3;
const ON_BY_POLICY: u32 = 4;

/// What's shown of a package.
struct Info {
    dir: PathBuf,
    manifest: Manifest,
    name: String,
    publisher: Option<String>,
    version: String,
    install_date: Option<String>,
    /// Its place in the Start menu, as `exe_icon` takes it; `None` when it isn't there.
    icon: Option<PathBuf>,
    from_store: bool,
    /// Part of Windows, or shared by other packages: not an app to list or remove.
    system: bool,
}

/// Looks up a package once. Windows takes several milliseconds for each, and there are a hundred or
/// more; what's kept can't go stale, since an update gives the package another full name.
fn info(p: &Package) -> Option<(String, Arc<Info>)> {
    static SEEN: Mutex<BTreeMap<String, Arc<Info>>> = Mutex::new(BTreeMap::new());
    let id = p.Id().ok()?;
    let full_name = id.FullName().ok()?.to_string_lossy();
    if let Some(i) = SEEN.lock().unwrap().get(&full_name) {
        return Some((full_name, i.clone()));
    }
    let i = Arc::new(look_up(p)?);
    SEEN.lock().unwrap().insert(full_name.clone(), i.clone());
    Some((full_name, i))
}

fn look_up(p: &Package) -> Option<Info> {
    let id = p.Id().ok()?;
    let dir = PathBuf::from(p.InstalledPath().ok()?.to_os_string());
    let manifest = parse(&std::fs::read_to_string(dir.join("AppxManifest.xml")).ok()?);
    let family = id.FamilyName().ok()?.to_string_lossy();
    let text = |t: windows::core::Result<HSTRING>| t.ok().map(|t| t.to_string_lossy()).filter(|t| !t.trim().is_empty());
    let v = id.Version().ok()?;
    let signed = p.SignatureKind().ok()?;
    Some(Info {
        // A name whose translation is missing comes back empty.
        name: text(p.DisplayName()).or_else(|| text(id.Name()))?,
        publisher: text(p.PublisherDisplayName()),
        version: format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision),
        install_date: p.InstalledDate().ok().and_then(|d| local_date(d.UniversalTime)),
        // From the manifest: asking Windows, or listing the Start menu, takes about a second.
        icon: manifest.shown.as_ref().map(|app| Path::new(START_MENU).join(format!("{family}!{app}"))),
        from_store: signed == PackageSignatureKind::Store,
        system: signed == PackageSignatureKind::System || p.IsFramework().ok()? || p.IsResourcePackage().ok()?,
        dir,
        manifest,
    })
}

/// Adds this user's app packages: those in the Start menu, without the parts of Windows itself (which
/// it doesn't let anyone remove).
pub(super) fn installed(out: &mut Vec<InstalledApp>) {
    // An empty id is the current user, which needs no administrator rights.
    let Ok(all) = PackageManager::new().and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new())) else { return };
    for (full_name, i) in all.into_iter().filter_map(|p| info(&p)) {
        if i.system || i.icon.is_none() {
            continue;
        }
        out.push(InstalledApp {
            name: i.name.clone(),
            publisher: i.publisher.clone(),
            version: Some(i.version.clone()),
            install_date: i.install_date.clone(),
            size_bytes: None,
            uninstall: Some(Uninstall::Package(full_name)),
            icon: i.icon.clone(),
            scope: if i.from_store { InstallScope::Store } else { InstallScope::User },
        });
    }
}

/// 100 ns since 1601 as YYYY-MM-DD, local time.
fn local_date(ticks: i64) -> Option<String> {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows::Win32::System::Time::FileTimeToSystemTime;
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut local, mut t) = (FILETIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToLocalFileTime(&utc, &mut local).ok()?;
        FileTimeToSystemTime(&local, &mut t).ok()?;
    }
    Some(format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay))
}

/// Removes a package for this user, with its data. Blocks until it's done.
pub(super) fn remove(full_name: &str) -> Result<(), ActionError> {
    let other = |e: windows::core::Error| ActionError::Other(e.message());
    let done = PackageManager::new()
        .and_then(|m| m.RemovePackageAsync(&HSTRING::from(full_name)))
        .and_then(|working| working.join())
        .map_err(other)?;
    done.ExtendedErrorCode().and_then(|code| code.ok()).map_err(|e| {
        let why = done.ErrorText().map(|t| t.to_string_lossy()).unwrap_or_default();
        if why.trim().is_empty() {
            other(e)
        } else {
            ActionError::Other(why)
        }
    })
}

/// Adds the packages' startup entries, named `<package family>\<entry>`.
pub(super) fn startup(out: &mut Vec<StartupItem>) {
    let Ok(root) = open(HKEY_CURRENT_USER, STARTUP, KEY_READ) else { return };
    let Ok(manager) = PackageManager::new() else { return };
    for family in subkeys(&root) {
        let Ok(k) = open(HKEY_CURRENT_USER, &format!(r"{STARTUP}\{family}"), KEY_READ) else { continue };
        let states: Vec<(String, u32)> =
            subkeys(&k).into_iter().filter_map(|entry| state(&family, &entry).map(|s| (entry, s))).collect();
        if states.is_empty() {
            continue;
        }
        let found = manager.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(&family));
        let Some((_, i)) = found.ok().and_then(|l| l.into_iter().next()).and_then(|p| info(&p)) else { continue };
        for (entry, state) in states {
            // Windows keeps the record when an update drops the entry; that one no longer starts.
            let Some((_, exe)) = i.manifest.startup.iter().find(|(id, _)| *id == entry) else { continue };
            let program = exe.as_ref().map(|e| i.dir.join(e));
            out.push(StartupItem {
                name: format!(r"{family}\{entry}"),
                command: program.as_ref().unwrap_or(&i.dir).display().to_string(),
                program: program.filter(|p| p.is_file()),
                icon: i.icon.clone(),
                publisher: i.publisher.clone(),
                app_name: Some(i.name.clone()),
                place: StartupPlace {
                    id: PLACE.into(),
                    label: if i.from_store { "Store app (you)" } else { "App package (you)" }.into(),
                    scope: Scope::User,
                },
                enabled: matches!(state, ON | ON_BY_POLICY),
            });
        }
    }
}

fn state(family: &str, entry: &str) -> Option<u32> {
    let k = open(HKEY_CURRENT_USER, &format!(r"{STARTUP}\{family}\{entry}"), KEY_READ).ok()?;
    values(&k).into_iter().find(|(n, _)| n == "State").and_then(|(_, d)| dword(&d))
}

/// Turns an entry from `startup` on or off, with the same marks Task Manager and Settings leave.
pub(super) fn set_startup(name: &str, on: bool) -> Result<(), ActionError> {
    let (family, entry) = name.split_once('\\').ok_or(ActionError::NotFound)?;
    // Only an entry Windows made: the name may come from a command line.
    match state(family, entry) {
        None => return Err(ActionError::NotFound),
        Some(OFF_BY_POLICY | ON_BY_POLICY) => {
            return Err(ActionError::Other("Your organization decides this one.".into()))
        }
        Some(_) => {}
    }
    let k = open(HKEY_CURRENT_USER, &format!(r"{STARTUP}\{name}"), KEY_SET_VALUE)?;
    let set = |value: &str, kind, data: &[u8]| {
        check(unsafe { RegSetValueExW(k.0, PCWSTR(wide(value).as_ptr()), None, kind, Some(data)) })
    };
    if on {
        set("UserEnabledStartupOnce", REG_DWORD, &1u32.to_le_bytes())?;
    } else {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
        set("LastDisabledTime", REG_QWORD, &now.to_le_bytes())?;
    }
    set("State", REG_DWORD, &if on { ON } else { OFF }.to_le_bytes())
}

/// What's needed of a package's manifest.
#[derive(Debug, Default, PartialEq)]
struct Manifest {
    /// Its first application that's in the Start menu.
    shown: Option<String>,
    /// The startup entries it declares: each one's id and the program it starts (its extension's, else
    /// its application's), relative to the package's folder.
    startup: Vec<(String, Option<String>)>,
}

fn parse(xml: &str) -> Manifest {
    let mut out = Manifest::default();
    let (mut app, mut app_exe, mut extension_exe) = (None, None, None);
    let mut rest = xml;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end..]);
            continue;
        }
        let tag = &rest[1..rest.find('>').unwrap_or(rest.len())];
        rest = &rest[1..];
        // Without its prefix, which depends on the manifest ("uap5:", "desktop:").
        let full = tag.split([' ', '\t', '\r', '\n', '/']).next().unwrap_or("");
        match full.rsplit(':').next().unwrap_or("") {
            "Application" => (app, app_exe) = (attribute(tag, "Id"), attribute(tag, "Executable")),
            "VisualElements" if out.shown.is_none() && attribute(tag, "AppListEntry").as_deref() != Some("none") => {
                out.shown = app.clone();
            }
            "Extension" => extension_exe = attribute(tag, "Executable"),
            "StartupTask" => {
                if let Some(id) = attribute(tag, "TaskId") {
                    out.startup.push((id, extension_exe.clone().or_else(|| app_exe.clone())));
                }
            }
            _ => {}
        }
    }
    out
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let at = rest.find(name)?;
        let after = rest[at + name.len()..].trim_start();
        let whole = rest[..at].ends_with(char::is_whitespace);
        rest = &rest[at + name.len()..];
        let Some(value) = after.strip_prefix('=').filter(|_| whole).map(str::trim_start) else { continue };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        return value[1..].split(quote).next().map(|v| v.replace("&amp;", "&"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Cut from real manifests (Lively, Phone Link). Catches an entry without its own program getting the
    // previous extension's, one that's commented out being listed, and the wrong application (one that
    // isn't in the Start menu) giving the app's icon, or hiding the app.
    #[test]
    fn reads_what_matters_from_a_manifest() {
        let xml = r#"<Package><Identity Name="x" /><Applications>
            <Application Id="Helper" Executable="helper.exe">
              <uap:VisualElements DisplayName="Helper" AppListEntry="none" />
            </Application>
            <Application Id="App" Executable="PhoneExperienceHost.exe" EntryPoint="Windows.FullTrustApplication">
              <uap:VisualElements DisplayName="ms-resource:AppName" Square44x44Logo="a.png">
                <uap:DefaultTile Wide310x150Logo="b.png" />
              </uap:VisualElements>
              <Extensions>
                <desktop:Extension Category="windows.startupTask" Executable="Build\Lively.exe"
                    EntryPoint="Windows.FullTrustApplication">
                  <desktop:StartupTask TaskId="AppStartup" Enabled="false" DisplayName="Lively Wallpaper" />
                </desktop:Extension>
                <!-- <uap5:Extension Executable="old.exe"><uap5:StartupTask TaskId="Old"/></uap5:Extension> -->
                <uap5:Extension Category="windows.startupTask">
                  <uap5:StartupTask TaskId='YourPhone.Start' Enabled="true"/>
                </uap5:Extension>
              </Extensions>
            </Application></Applications></Package>"#;
        let entry = |id: &str, exe: &str| (id.to_string(), Some(exe.to_string()));
        assert_eq!(
            parse(xml),
            Manifest {
                shown: Some("App".into()),
                startup: vec![
                    entry("AppStartup", r"Build\Lively.exe"),
                    entry("YourPhone.Start", "PhoneExperienceHost.exe")
                ],
            }
        );
    }
}
