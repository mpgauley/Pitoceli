#define AppName "PyCell"
#ifndef AppVersion
#define AppVersion "0.1.0"
#endif

[Setup]
AppId={{E68A53DC-7224-4B75-A6C8-1E77A49A6DD9}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Matthew Gauley
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64
OutputDir=..\dist\installer
OutputBaseFilename=PyCell-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName={#AppName}
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\dist\package\pycell.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\package\pycell-worker\*"; DestDir: "{app}\pycell-worker"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\PyCell"; Filename: "{app}\pycell.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\PyCell"; Filename: "{app}\pycell.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\pycell.exe"; Description: "Launch PyCell"; Flags: postinstall nowait skipifsilent
