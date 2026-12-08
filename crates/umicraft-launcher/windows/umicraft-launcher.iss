; SPDX-License-Identifier: MIT OR Apache-2.0
;
; The Windows installer of the Umicraft launcher (ADR-0101), built with Inno
; Setup 6 by launcher-release.yml:
;
;   ISCC /DVersion=0.1.0 /DStageDir=<staged files> /DOutputDir=<dir> umicraft-launcher.iss
;
; StageDir holds the files of the zip archive: umicraft-launcher.exe,
; LICENSE-MIT, LICENSE-APACHE and OFL-Inter.txt.
;
; Per-user install, no administrator rights: the launcher lives in
; %LOCALAPPDATA%\Programs\Umicraft launcher and writes only to %APPDATA%\umicraft.
; The uninstaller removes the launcher, not that data folder (the installed
; clients, the Mojang assets, the options), as reinstalling would download it
; all again.

#ifndef Version
  #error Pass the launcher version: ISCC /DVersion=X.Y.Z
#endif
#ifndef StageDir
  #error Pass the staged files: ISCC /DStageDir=<dir>
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif

[Setup]
; Never change the AppId: Windows recognises an upgrade by it.
AppId={{176AFA9F-DF25-46D3-BBE9-6F6C03152C37}
AppName=Umicraft launcher
AppVersion={#Version}
AppVerName=Umicraft launcher {#Version}
AppPublisher=Umicraft
AppPublisherURL=https://github.com/MATHIP6/umicraft
AppSupportURL=https://github.com/MATHIP6/umicraft/issues
AppUpdatesURL=https://github.com/MATHIP6/umicraft/releases/tag/launcher
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Umicraft launcher
DisableProgramGroupPage=yes
DisableDirPage=auto
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\app-icon.ico
UninstallDisplayIcon={app}\umicraft-launcher.exe
UninstallDisplayName=Umicraft launcher
OutputDir={#OutputDir}
OutputBaseFilename=umicraft-launcher-{#Version}-windows-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Closes a running launcher before replacing it, and restarts nothing.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#StageDir}\umicraft-launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\OFL-Inter.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Umicraft"; Filename: "{app}\umicraft-launcher.exe"
Name: "{autodesktop}\Umicraft"; Filename: "{app}\umicraft-launcher.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\umicraft-launcher.exe"; Description: "{cm:LaunchProgram,Umicraft}"; Flags: nowait postinstall skipifsilent
