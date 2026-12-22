; Loopforge Inno Setup 6 Script (Windows 11 x64 Installer)
; Defaults to non-admin installation and prefers D:\Loopforge / E:\Loopforge when available.

#define MyAppName "Loopforge"
#ifndef MyAppVersion
#define MyAppVersion "0.1.3"
#endif
#ifndef MyAppNumericVersion
#define MyAppNumericVersion "0.1.3.0"
#endif
#define MyAppPublisher "Loopforge Contributors"
#define MyAppURL "https://github.com/Ceph-learner/Loopforge"
#define MyAppExeName "Loopforge.exe"
#define MySourceDir "..\dist\Loopforge"

[Setup]
AppId={{6D2A739C-4E15-4D28-9B41-3C8F7E5A9012}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
VersionInfoVersion={#MyAppNumericVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
DefaultDirName={code:GetDefaultInstallDir}
DisableDirPage=no
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir=..\dist\release
OutputBaseFilename=Loopforge-v{#MyAppVersion}-Setup-Windows-x64
SetupIconFile=..\assets\brand\loopforge.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/normal
SolidCompression=no
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式 (Create a desktop shortcut)"; GroupDescription: "附加选项:"

[Files]
Source: "{#MySourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{group}\卸载 {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "立即启动 Loopforge"; Flags: nowait postinstall skipifsilent

[Code]
function GetDefaultInstallDir(Param: string): string;
begin
  if DirExists('D:\') then
    Result := 'D:\Loopforge'
  else if DirExists('E:\') then
    Result := 'E:\Loopforge'
  else
    Result := ExpandConstant('{userpf}\Loopforge');
end;
