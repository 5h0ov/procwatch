; procwatch's Windows installer (Inno Setup 6). Built by .github/workflows/release.yml; to build it
; by hand, set the variables below in the environment and run ISCC.exe on this file.
;
; Installs for the current user (no administrator rights), into %LOCALAPPDATA%\Programs\procwatch
; unless another folder is chosen. Updates go to the same folder (Inno remembers it), so "start
; at sign-in" and the Task Manager redirect, which remember the exe's path, keep working.

#define AppName "procwatch"
#define AppVersion GetEnv("PROCWATCH_VERSION")
; Folder holding the built procwatch.exe and pw.exe, and THIRD-PARTY-LICENSES.txt (licenses.py).
#define BuildDir GetEnv("PROCWATCH_BUILD")
#define OutputDir GetEnv("PROCWATCH_DIST")

[Setup]
; Identifies procwatch to Windows across versions (updates replace, uninstall finds it). Never change.
AppId={{3B9B4F0C-8E3A-4C61-9D5B-6A2E7F1C0D84}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Shuvadipta Das
; {autopf}: %LOCALAPPDATA%\Programs when installing just for you, Program Files for everyone.
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Asked on a first install; an update reuses the folder without asking.
DisableDirPage=auto
PrivilegesRequired=lowest
; First page: "Install for me only (recommended)" or "for all users" (asks for administrator
; rights, installs to Program Files). Just for you needs no rights at all.
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename=procwatch-{#AppVersion}-setup
SetupIconFile=..\crates\app\assets\procwatch.ico
UninstallDisplayIcon={app}\procwatch.exe
; "procwatch" in Installed apps, not "procwatch version 0.1.0" (the version has its own column).
UninstallDisplayName={#AppName}
; pw goes on the PATH (below): tell open windows so a new terminal finds it without signing out.
ChangesEnvironment=yes
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; A running procwatch is asked to quit first (`--quit`, see [Code]): it saves and exits normally,
; even when elevated, and is started again after. Closing by force stays only as a fallback.
CloseApplications=force
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked
Name: "path"; Description: "Add pw (procwatch in the terminal) to PATH"; GroupDescription: "Shortcuts:"
; Only on a first install: on an update procwatch's own Settings already hold these, and boxes that
; don't show them would look like they reset them.
Name: "autostart"; Description: "Start procwatch when I sign in"; GroupDescription: "Options (also in Settings):"; Flags: unchecked; Check: not IsUpdate
Name: "admin"; Description: "Always start as administrator (shows per-app network and fan speeds; asks permission each start)"; GroupDescription: "Options (also in Settings):"; Flags: unchecked; Check: not IsUpdate

[Files]
Source: "{#BuildDir}\procwatch.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\pw.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
; `pw` from any terminal: the install folder on the user's PATH, added once, removed on uninstall.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: path; Check: NotOnPath

[Code]
var
  WasRunning: Boolean;

// Before files are replaced: ask the installed procwatch to quit (it saves and exits, even when
// elevated, which this installer couldn't close otherwise). Exit code 0: one was running.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
  Exe: String;
begin
  Result := '';
  Exe := ExpandConstant('{app}\procwatch.exe');
  if FileExists(Exe) then
    WasRunning := Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

// procwatch is already installed (for this user or for everyone): this run is an update.
function IsUpdate: Boolean;
var
  Key: String;
begin
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{3B9B4F0C-8E3A-4C61-9D5B-6A2E7F1C0D84}_is1';
  Result := RegKeyExists(HKCU, Key) or RegKeyExists(HKLM, Key);
end;

function ReopenAfter: Boolean;
begin
  Result := WasRunning;
end;

function NotOnPath: Boolean;
var
  Path: string;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    Path := '';
  Result := Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', ';' + Lowercase(Path) + ';') = 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Path, App, Data: string;
  P: Integer;
begin
  if CurUninstallStep <> usPostUninstall then
    exit;
  // Settings, app history and recordings: kept unless asked otherwise, so reinstalling picks up
  // where it left off. A silent uninstall (winget) can't ask, so it keeps them.
  Data := ExpandConstant('{userappdata}\procwatch');
  if DirExists(Data) and not UninstallSilent then
    if MsgBox('Also delete your procwatch settings, app history and recordings?' + #13#10#13#10 +
        'Choose No to keep them for the next time you install procwatch.',
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      DelTree(Data, True, True, True);
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    exit;
  App := ExpandConstant('{app}');
  // Whole entries only: a folder inside this one, or one whose name starts the same, stays.
  Path := ';' + Path + ';';
  P := Pos(';' + Lowercase(App) + ';', Lowercase(Path));
  if P > 0 then begin
    Delete(Path, P, Length(App) + 1);
    // Without the two separators added above.
    Path := Copy(Path, 2, Length(Path) - 2);
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
  end;
end;

[Icons]
; Straight in the Start menu's list (one app, one shortcut: no folder around it).
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\procwatch.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\procwatch.exe"; Tasks: desktopicon
; In the install folder, for whoever looks there: unins000.exe says little.
Name: "{app}\Uninstall {#AppName}"; Filename: "{uninstallexe}"

[Run]
; The ticked options, applied by procwatch itself (same code as its Settings page).
Filename: "{app}\procwatch.exe"; Parameters: "--install autostart"; Tasks: autostart and not admin; Flags: waituntilterminated runhidden
Filename: "{app}\procwatch.exe"; Parameters: "--install admin"; Tasks: admin and not autostart; Flags: waituntilterminated runhidden
Filename: "{app}\procwatch.exe"; Parameters: "--install autostart admin"; Tasks: autostart and admin; Flags: waituntilterminated runhidden
; The last page offers (ticked) "Restart procwatch" when it was open before an update, otherwise
; "Open procwatch". A silent update reopens it by itself, since nobody is there to tick the box.
Filename: "{app}\procwatch.exe"; Description: "Restart procwatch"; Check: ReopenAfter; Flags: nowait postinstall skipifsilent
Filename: "{app}\procwatch.exe"; Description: "Open procwatch"; Check: not ReopenAfter; Flags: nowait postinstall skipifsilent
Filename: "{app}\procwatch.exe"; Check: ReopenAfter and WizardSilent; Flags: nowait

[UninstallRun]
; Before the files go: stop starting with Windows and undo the Task Manager redirect if it points
; here (it may ask for permission), so nothing is left pointing at a deleted exe.
Filename: "{app}\procwatch.exe"; Parameters: "--uninstall"; Flags: waituntilterminated; RunOnceId: "procwatch-cleanup"
