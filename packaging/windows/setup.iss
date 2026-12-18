[Setup]
AppId={{A24C9673-AF71-4849-B136-BB8A0E458A20}
AppName=Rusterm
AppVersion={#Version}
AppPublisher=Anerson-Auf
AppPublisherURL=https://github.com/Anerson-Auf/Rusterm
DefaultDirName={localappdata}\Programs\Rusterm
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
DisableDirPage=auto
SetupIconFile=..\..\crates\app\assets\rusterm.ico
UninstallDisplayIcon={app}\Rusterm.exe
OutputDir=..\..\target\installer
OutputBaseFilename=Rusterm-{#Version}-windows-x64-setup
Compression=lzma2
WizardStyle=modern
CloseApplications=no
RestartApplications=no
AppMutex=Local\Rusterm.Desktop.A24C9673

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Binary}"; DestDir: "{app}"; DestName: "Rusterm.exe"; Flags: ignoreversion
Source: "{#PublicKey}"; DestDir: "{app}"; DestName: "update-key.der"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Rusterm"; Filename: "{app}\Rusterm.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Rusterm"; Filename: "{app}\Rusterm.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\Rusterm.exe"; Description: "Launch Rusterm"; Flags: postinstall nowait skipifsilent
