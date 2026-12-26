; Inno Setup script. Build from the repository root after `cargo build --release`:
;   iscc /DVersion=0.1.0 scripts\install\windows.iss
#ifndef Version
  #define Version "0.1.0"
#endif

[Setup]
AppId=dev.camp.CAMP
AppName=CAMP
AppVersion={#Version}
AppPublisher=CptChangotra
AppPublisherURL=https://github.com/CptChangotra/CAMP
DefaultDirName={autopf}\CAMP
DisableProgramGroupPage=yes
; For this user only, so no administrator prompt.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
CloseApplications=yes
SourceDir=..\..
LicenseFile=LICENSE
OutputDir=dist
OutputBaseFilename=camp-{#Version}-windows-x86_64-setup
SetupIconFile=assets\icon.ico
UninstallDisplayName=CAMP
UninstallDisplayIcon={app}\camp-app.exe
WizardStyle=modern

[Files]
Source: "target\release\camp-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\camp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"
Source: "NOTICE.md"; DestDir: "{app}"
Source: "crates\camp-app\ui\fonts\OFL.txt"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\CAMP"; Filename: "{app}\camp-app.exe"; AppUserModelID: "dev.camp.CAMP"

[Registry]
; The camp command, in new terminals.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: NotOnPath
; What CAMP itself may have written.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\dev.camp.CAMP"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "CAMP"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\camp-app.exe"; Description: "Open CAMP"; Flags: nowait postinstall skipifsilent
; CAMP updating itself runs this installer silently and wants to be opened again.
Filename: "{app}\camp-app.exe"; Flags: nowait; Check: Relaunch

[Code]
function Relaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|0}') = '1');
end;

function NotOnPath: Boolean;
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    Path := '';
  Result := Pos(';' + Uppercase(ExpandConstant('{app}')) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

// CAMP is built with Microsoft's compiler and needs its runtime. winget installs
// that by itself; anyone running this installer directly may have to add it.
function RuntimeMissing: Boolean;
var
  Installed: Cardinal;
begin
  Result := not (RegQueryDWordValue(HKLM64, 'SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64', 'Installed', Installed) and (Installed = 1))
    and not FileExists(ExpandConstant('{sysnative}\msvcp140.dll'));
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Code: Integer;
begin
  if (Step = ssPostInstall) and RuntimeMissing then
    if SuppressibleMsgBox('CAMP needs the Microsoft Visual C++ runtime, which this PC does not have.' + #13#10#13#10 + 'Download it from Microsoft now?', mbConfirmation, MB_YESNO, IDNO) = IDYES then
      ShellExec('open', 'https://aka.ms/vs/17/release/vc_redist.x64.exe', '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Path: String;
begin
  if (Step = usPostUninstall) and RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
  begin
    StringChangeEx(Path, ';' + ExpandConstant('{app}'), '', True);
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
  end;
end;
