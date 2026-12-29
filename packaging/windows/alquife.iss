; Inno Setup 6.5.2+ script for the Windows installer (needs the "download" and
; "extractarchive" flags). Built by build-installer.ps1 after cargo build --release.
; Installs for the current user, without administrator rights.

#ifndef AppVersion
  #error Define the version: ISCC.exe /DAppVersion=1.2.3 packaging\windows\alquife.iss
#endif
#define Root "..\.."

; To update FFmpeg change the version, the SHA-256 of the .7z and its unpacked size
#define FfmpegVersion "9.1"
#define FfmpegSha256 "835b9a733445ba7a56a37a26cf7bde84e2f3ce7da2a8ec984276bb2abb1b922c"
#define FfmpegSize "345175907"
#define FfmpegName "ffmpeg-" + FfmpegVersion + "-essentials_build"
#define FfmpegUrl "https://github.com/GyanD/codexffmpeg/releases/download/" + FfmpegVersion + "/" + FfmpegName + ".7z"

[Setup]
; Identifies the program between versions: never change it
AppId={{940548A7-4D2C-4E39-A339-25268A9D50F6}
AppName=Alquife
AppVersion={#AppVersion}
AppVerName=Alquife {#AppVersion}
AppPublisher=José Miguel Manzano
AppPublisherURL=https://github.com/jmmanzano/alquife
AppSupportURL=https://github.com/jmmanzano/alquife/issues
AppUpdatesURL=https://github.com/jmmanzano/alquife/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Alquife
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ArchiveExtraction=enhanced/nopassword
ChangesEnvironment=yes
OutputDir={#Root}\dist
OutputBaseFilename=alquife-windows-x86_64-setup
SetupIconFile={#Root}\icons\alquife.ico
UninstallDisplayIcon={app}\alquife.ico
UninstallDisplayName=Alquife
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
english.FfmpegTask=Download and install FFmpeg {#FfmpegVersion}, needed to play music (35 MB)
spanish.FfmpegTask=Descargar e instalar FFmpeg {#FfmpegVersion}, necesario para reproducir música (35 MB)
english.PathTask=Add Alquife to the PATH, to open it by typing "alquife" in a terminal
spanish.PathTask=Añadir Alquife al PATH, para abrirlo escribiendo «alquife» en una terminal

[Tasks]
; Not offered when FFmpeg is already in the PATH
Name: "ffmpeg"; Description: "{cm:FfmpegTask}"; Check: not FfmpegInPath
Name: "addtopath"; Description: "{cm:PathTask}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; Program and shortcut left by the old install.bat. The settings in that folder stay.
Type: files; Name: "{localappdata}\Alquife\alquife.exe"
Type: files; Name: "{localappdata}\Alquife\alquife.ico"
Type: files; Name: "{userdesktop}\Alquife.lnk"

[Files]
Source: "{#Root}\target\release\alquife.exe"; DestDir: "{app}"; Flags: ignoreversion
; Opens the window without a console
Source: "{#Root}\target\release\alquife-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\icons\alquife.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
; Windows looks for ffmpeg.exe next to alquife.exe before looking in the PATH
Source: "{#FfmpegUrl}"; DestName: "ffmpeg.7z"; DestDir: "{tmp}\ffmpeg"; Hash: "{#FfmpegSha256}"; ExternalSize: {#FfmpegSize}; Tasks: ffmpeg; Flags: external download extractarchive recursesubdirs createallsubdirs ignoreversion deleteafterinstall
Source: "{tmp}\ffmpeg\{#FfmpegName}\bin\ffmpeg.exe"; DestDir: "{app}"; Tasks: ffmpeg; Flags: external ignoreversion
Source: "{tmp}\ffmpeg\{#FfmpegName}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE-FFmpeg.txt"; Tasks: ffmpeg; Flags: external ignoreversion

[Icons]
Name: "{autoprograms}\Alquife"; Filename: "{app}\alquife-gui.exe"; IconFilename: "{app}\alquife.ico"
Name: "{autoprograms}\Alquife (terminal)"; Filename: "{app}\alquife.exe"; IconFilename: "{app}\alquife.ico"
Name: "{autodesktop}\Alquife"; Filename: "{app}\alquife-gui.exe"; IconFilename: "{app}\alquife.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\alquife-gui.exe"; Description: "{cm:LaunchProgram,Alquife}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvironmentKey = 'Environment';

function FfmpegInPath: Boolean;
begin
  Result := FileSearch('ffmpeg.exe', GetEnv('PATH')) <> '';
end;

{ The user's PATH without the installation folder }
function PathWithoutApp(Path: String): String;
begin
  Result := ';' + Path + ';';
  StringChangeEx(Result, ';' + ExpandConstant('{app}') + ';', ';', True);
  while (Result <> '') and (Result[1] = ';') do
    Delete(Result, 1, 1);
  while (Result <> '') and (Result[Length(Result)] = ';') do
    Delete(Result, Length(Result), 1);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Path: String;
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
  begin
    if not RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
      Path := '';
    Path := PathWithoutApp(Path);
    if Path <> '' then
      Path := Path + ';';
    RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', Path + ExpandConstant('{app}'));
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Path: String;
begin
  if (CurUninstallStep = usPostUninstall) and RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Path) then
    if Pos(';' + ExpandConstant('{app}') + ';', ';' + Path + ';') > 0 then
      RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', PathWithoutApp(Path));
end;
