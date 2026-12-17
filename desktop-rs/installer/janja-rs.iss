; The Janja (Rust) installer: per user, no admin, one click like the Electron app's NSIS
; one. build.ps1 passes AppVersion from Cargo.toml. The app updates itself by running a
; newer copy of this installer quietly (/VERYSILENT), which reopens it when done.
;
; It also replaces the Electron Janja: that app's updater runs this installer with its
; NSIS switches ("--updated /S --force-run"), taken here as a quiet install; before
; installing, the Electron copy is closed and uninstalled. Its data folder stays, for the
; app to bring the login and settings over on its first start.

#ifndef AppVersion
  #error Pass /DAppVersion=x.y.z (build.ps1 does)
#endif

#define AppName "Janja"
#define ShortcutName "Janja"
#define AppExe "janja.exe"
; Must match desktop::install::APP_USER_MODEL_ID: notifications need it on the shortcut.
#define AppUserModelId "dev.iagofreire.janja-rs"

[Setup]
AppId={{6E3C1B7A-52D4-4E0F-9A86-3F1D2C7B9E41}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Iago Freire
DefaultDirName={localappdata}\Programs\Janja-rs
PrivilegesRequired=lowest
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=yes
OutputDir=..\target\installer
OutputBaseFilename=Janja-rs-Setup-{#AppVersion}
SetupIconFile=janja.ico
UninstallDisplayIcon={app}\janja.ico
UninstallDisplayName={#ShortcutName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; An update runs while the app is still closing: wait for it rather than fail.
CloseApplications=force
RestartApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Files]
Source: "..\target\release\janja.exe"; DestDir: "{app}"; Flags: ignoreversion
; The per-app sound for lives (desktop/native/audio-helper), beside the app.
Source: "..\..\desktop\native\audio-helper\target\release\audio-helper.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "janja.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#ShortcutName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\janja.ico"; AppUserModelID: "{#AppUserModelId}"
Name: "{userdesktop}\{#ShortcutName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{app}\janja.ico"; AppUserModelID: "{#AppUserModelId}"

[Registry]
; janja:// links ("Compartilhar tela" in the Discord Activity) open this app.
Root: HKCU; Subkey: "Software\Classes\janja"; ValueType: string; ValueName: ""; ValueData: "URL:Janja"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\janja"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\janja\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\janja.ico"
Root: HKCU; Subkey: "Software\Classes\janja\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""

[Code]
const
  ElectronFolder = '{localappdata}\Programs\@screenshare-botdesktop';
  ElectronUninstaller = 'Uninstall Janja.exe';

function CalledByElectronUpdater(): Boolean;
var
  Index: Integer;
begin
  Result := False;
  for Index := 1 to ParamCount do
    if (ParamStr(Index) = '/S') or (ParamStr(Index) = '--updated') then
      Result := True;
end;

{ The Electron updater asks for a quiet install the NSIS way: start again the Inno way. }
function InitializeSetup(): Boolean;
var
  Code: Integer;
begin
  Result := True;
  if CalledByElectronUpdater() and not WizardSilent() then
  begin
    Exec(ExpandConstant('{srcexe}'), '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '',
      SW_HIDE, ewNoWait, Code);
    Result := False;
  end;
end;

procedure RemoveElectronJanja();
var
  Folder: String;
  Code: Integer;
begin
  Folder := ExpandConstant(ElectronFolder);
  if not FileExists(Folder + '\' + ElectronUninstaller) then
    Exit;
  { Close it first: only the copy from that folder, never this app (also janja.exe). }
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process | Where-Object { $_.Path -like ''' +
    Folder + '\*'' } | Stop-Process -Force"', '', SW_HIDE, ewWaitUntilTerminated, Code);
  { _?= keeps NSIS from copying itself elsewhere, so this waits for the real work. }
  Exec(Folder + '\' + ElectronUninstaller, '/S _?=' + Folder, Folder, SW_HIDE,
    ewWaitUntilTerminated, Code);
  DelTree(Folder, True, True, True);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    RemoveElectronJanja();
end;

[Run]
; Also after a quiet update, so the new version opens by itself.
Filename: "{app}\{#AppExe}"; Description: "Abrir a Janja"; Flags: nowait postinstall
