#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef BinaryPath
  #define BinaryPath "..\..\windows\target\release\wrenaudio.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist\v" + AppVersion
#endif
#ifndef AppVersionNumeric
  #define AppVersionWithoutPrerelease Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)
  #define AppVersionNumeric Copy(AppVersionWithoutPrerelease, 1, Pos("+", AppVersionWithoutPrerelease + "+") - 1) + ".0"
#endif
#define AppName "WrenAudio"
#define AppPublisher "WrenAudio"

[Setup]
AppId={{7E8A1D54-9C3B-4B56-8F41-5D12E8C4A9B0}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/rubenssc/wrenaudio
AppSupportURL=https://github.com/rubenssc/wrenaudio/issues
DefaultDirName={autopf}\WrenAudio
DefaultGroupName=WrenAudio
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\..\windows\crates\wrenaudio-app\assets\wrenaudio.ico
UninstallDisplayIcon={app}\wrenaudio.exe
UninstallDisplayName=WrenAudio
AppMutex=Local\WrenAudioSingleInstance
CloseApplications=yes
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename=WrenAudio-Setup-{#AppVersion}-x64
VersionInfoVersion={#AppVersionNumeric}
VersionInfoTextVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
VersionInfoProductName={#AppName}
#if Pos("-", AppVersion) == 0 && Pos("+", AppVersion) == 0
VersionInfoProductVersion={#AppVersion}
#else
; The binary VERSIONINFO field cannot contain a SemVer suffix.
VersionInfoProductVersion={#AppVersionNumeric}
#endif
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription={#AppName} Installer
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "autostart"; Description: "Start WrenAudio automatically when Windows starts"

[Files]
Source: "{#BinaryPath}"; DestDir: "{app}"; DestName: "wrenaudio.exe"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"
Source: "..\..\README.md"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\WrenAudio"; Filename: "{app}\wrenaudio.exe"
Name: "{autodesktop}\WrenAudio"; Filename: "{app}\wrenaudio.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WrenAudio"; ValueData: """{app}\wrenaudio.exe"" --minimized"; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\wrenaudio.exe"; Description: "Launch WrenAudio"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WrenAudio');
end;
