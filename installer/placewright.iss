; PlaceWright's installer, for Inno Setup 6. It installs for the user alone, with no
; administrator, into %LOCALAPPDATA%\Programs\PlaceWright, adds a Start menu shortcut
; to PlaceWright.exe, and puts that folder on the user's PATH so placewright-cli runs
; in a terminal. The uninstaller, in Apps, takes all three away.
;
; scripts/release.sh compiles it from the release folder it lays out:
;   ISCC /DAppVersion=<version> /DSourceDir=<release folder> /DIconFile=<.ico>
;        /DOutputDir=<folder> /DOutputName=<file name> installer\placewright.iss
;
; The release workflow signs the finished installer; see .claude/docs/release.md.
; Its uninstaller is not signed: that needs a sign tool in ISCC (/S"name=command")
; and SignTool=name in [Setup].

#ifndef AppVersion
  #error Compile with scripts/release.sh, which defines AppVersion and SourceDir
#endif

[Setup]
; Kept the same in every version, so a new one installs over the old.
AppId={{46AFF24F-F37D-4D42-82DD-9C894F1B5B89}
AppName=PlaceWright
AppVersion={#AppVersion}
AppVerName=PlaceWright {#AppVersion}
AppPublisher=PlaceWright
AppPublisherURL=https://github.com/PlaceWright/PlaceWright
AppSupportURL=https://github.com/PlaceWright/PlaceWright/issues
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
; With PrivilegesRequired=lowest, {autopf} is %LOCALAPPDATA%\Programs.
DefaultDirName={autopf}\PlaceWright
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
ChangesEnvironment=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\PlaceWright.exe
UninstallDisplayName=PlaceWright
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: path; Description: "Add placewright-cli to my PATH, for terminals"
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[InstallDelete]
; A new version's runtimes replace the old ones whole.
Type: filesandordirs; Name: "{app}\runtimes"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\PlaceWright"; Filename: "{app}\PlaceWright.exe"
Name: "{autodesktop}\PlaceWright"; Filename: "{app}\PlaceWright.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\PlaceWright.exe"; Description: "{cm:LaunchProgram,PlaceWright}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvironmentKey = 'Environment';

{ Where Dir is in the user's PATH, as the position of the ';' before it in
  ';' + Paths + ';', or 0. }
function PathAt(Paths, Dir: String): Integer;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Paths) + ';');
end;

procedure AddToPath(Dir: String);
var
  Paths: String;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Paths) then
    Paths := '';
  if PathAt(Paths, Dir) > 0 then
    exit;
  if (Paths <> '') and (Copy(Paths, Length(Paths), 1) <> ';') then
    Paths := Paths + ';';
  RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Paths + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Paths: String;
  At: Integer;
begin
  if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Paths) then
    exit;
  At := PathAt(Paths, Dir);
  if At = 0 then
    exit;
  Paths := ';' + Paths + ';';
  Delete(Paths, At, Length(Dir) + 1);
  Paths := Copy(Paths, 2, Length(Paths) - 2);
  RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Paths);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('path') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
