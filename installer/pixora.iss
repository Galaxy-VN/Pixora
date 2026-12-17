; Pixora installer (Inno Setup 6.3+). Build with installer\build.ps1.
; Setup asks "Install for me only" (no admin, %LOCALAPPDATA%\Programs) or
; "Install for all users" (relaunches elevated through UAC, Program Files).

#ifndef AppVersion
  #error Pass the version: ISCC /DAppVersion=x.y.z pixora.iss
#endif

[Setup]
; Never change AppId: upgrades and the uninstaller find earlier installs through it.
AppId={{178B20EC-428A-4DCD-8569-5FFDA5BCF364}
AppName=Pixora
AppVersion={#AppVersion}
AppVerName=Pixora {#AppVersion}
AppPublisher=Galaxy-VN
AppPublisherURL=https://github.com/Galaxy-VN/Pixora
AppSupportURL=https://github.com/Galaxy-VN/Pixora/issues
AppUpdatesURL=https://github.com/Galaxy-VN/Pixora/releases
DefaultDirName={autopf}\Pixora
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
ChangesAssociations=yes
CloseApplications=yes
SetupIconFile=..\assets\pixora.ico
UninstallDisplayIcon={app}\pixora.exe
UninstallDisplayName=Pixora
OutputDir=..\dist
OutputBaseFilename=Pixora-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dark
WizardImageFile=..\assets\installer-wizard.png
WizardSmallImageFile=..\assets\installer-small.png

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\target\release\pixora.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Pixora"; Filename: "{app}\pixora.exe"
Name: "{autodesktop}\Pixora"; Filename: "{app}\pixora.exe"; Tasks: desktopicon

[Run]
; File associations live in the app (--register); --system writes HKLM for every user.
Filename: "{app}\pixora.exe"; Parameters: "--register"; Flags: runhidden waituntilterminated; Check: not IsAdminInstallMode
Filename: "{app}\pixora.exe"; Parameters: "--register --system"; Flags: runhidden waituntilterminated; Check: IsAdminInstallMode
Filename: "{app}\pixora.exe"; Description: "{cm:LaunchProgram,Pixora}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{app}\pixora.exe"; Parameters: "--unregister"; Flags: runhidden waituntilterminated; RunOnceId: "UnregisterUser"; Check: not IsAdminInstallMode
Filename: "{app}\pixora.exe"; Parameters: "--unregister --system"; Flags: runhidden waituntilterminated; RunOnceId: "UnregisterSystem"; Check: IsAdminInstallMode

[UninstallDelete]
Type: files; Name: "{app}\pixora.exe.old*"
Type: files; Name: "{app}\pixora.exe.new"
