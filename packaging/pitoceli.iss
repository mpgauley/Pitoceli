#define AppName "Pitoceli"
#ifndef AppVersion
#define AppVersion "0.1.1"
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
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist\installer
OutputBaseFilename=Pitoceli-Setup-{#AppVersion}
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
Source: "..\dist\package\pitoceli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\package\pitoceli-worker\*"; DestDir: "{app}\pitoceli-worker"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
Type: files; Name: "{autoprograms}\PyCell.lnk"
Type: files; Name: "{autodesktop}\PyCell.lnk"
Type: files; Name: "{app}\pycell.exe"
Type: filesandordirs; Name: "{app}\pycell-worker"

[Icons]
Name: "{autoprograms}\Pitoceli"; Filename: "{app}\pitoceli.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Pitoceli"; Filename: "{app}\pitoceli.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\pitoceli.exe"; Description: "Launch Pitoceli"; Flags: postinstall nowait skipifsilent
