; Installeur Windows de SpeakToMe (Inno Setup 6).
; Construit par .github/workflows/release.yml :
;   ISCC.exe /DAppVersion=0.2.0 /DNumVersion=0.2.0.0 packaging\windows\speaktome.iss
; Installation par utilisateur (pas de droits administrateur) : les mises à jour
; se font en un clic, sans fenêtre de contrôle de compte.

#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif
#ifndef NumVersion
  #define NumVersion "0.0.0.0"
#endif

[Setup]
AppId={{B7E3A1D4-5C2F-4E8B-9D61-3A7F0C2E9B55}
AppName=SpeakToMe
AppVersion={#AppVersion}
AppVerName=SpeakToMe {#AppVersion}
AppPublisher=NayxYann
AppPublisherURL=https://github.com/NayxYann/SpeakToMe
AppSupportURL=https://github.com/NayxYann/SpeakToMe/issues
AppUpdatesURL=https://github.com/NayxYann/SpeakToMe/releases
VersionInfoVersion={#NumVersion}
DefaultDirName={autopf}\SpeakToMe
DefaultGroupName=SpeakToMe
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=SpeakToMe-{#AppVersion}-windows-setup
SetupIconFile=..\..\assets\icons\speaktome.ico
UninstallDisplayIcon={app}\speaktome.exe
UninstallDisplayName=SpeakToMe
LicenseFile=..\..\LICENSE
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no
ShowLanguageDialog=auto

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\target\release\speaktome.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\SpeakToMe"; Filename: "{app}\speaktome.exe"
Name: "{autodesktop}\SpeakToMe"; Filename: "{app}\speaktome.exe"; Tasks: desktopicon

[Registry]
; Démarrage avec le système : la valeur est créée par SpeakToMe (Paramètres) ;
; la désinstallation la retire.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "SpeakToMe"; Flags: uninsdeletevalue dontcreatekey

[Run]
; Pas de « skipifsilent » : après une mise à jour silencieuse, SpeakToMe redémarre tout seul.
Filename: "{app}\speaktome.exe"; Description: "{cm:LaunchProgram,SpeakToMe}"; Flags: nowait postinstall
