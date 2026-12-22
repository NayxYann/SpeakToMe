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
; Mise à jour (installation silencieuse lancée par SpeakToMe) : Inno Setup
; reprend les choix de la première installation. Sans le « Check », une icône
; du bureau supprimée revenait à chaque mise à jour.
Name: "{autodesktop}\SpeakToMe"; Filename: "{app}\speaktome.exe"; Tasks: desktopicon; Check: DesktopIconWanted

[Registry]
; Démarrage avec le système : la valeur est créée par SpeakToMe (Paramètres) ;
; la désinstallation la retire.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "SpeakToMe"; Flags: uninsdeletevalue dontcreatekey

[Code]
var
  WasInstalled: Boolean;

// SpeakToMe déjà installé : c'est une mise à jour (clé lue avant d'installer).
function InitializeSetup(): Boolean;
begin
  // Installation pour l'utilisateur (HKCU) ou pour tous (HKLM).
  WasInstalled :=
    RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B7E3A1D4-5C2F-4E8B-9D61-3A7F0C2E9B55}_is1') or
    RegKeyExists(HKLM, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B7E3A1D4-5C2F-4E8B-9D61-3A7F0C2E9B55}_is1');
  Result := True;
end;

// Icône du bureau : à la première installation, si elle est cochée ; à la
// main (assistant), selon la case ; pendant une mise à jour silencieuse,
// seulement si elle est encore là.
function DesktopIconWanted(): Boolean;
begin
  Result := (not WizardSilent) or (not WasInstalled) or FileExists(ExpandConstant('{autodesktop}\SpeakToMe.lnk'));
end;

// Désinstallation « tout supprimer » lancée depuis SpeakToMe : un fichier repère
// est posé dans le dossier des données ; on supprime alors ce dossier à la
// fin. Sans repère (désinstallation depuis Windows, ou « garder mes réglages »),
// les données restent. Même nom que PURGE_MARKER (crates/speaktome/src/uninstall.rs).
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    Data := ExpandConstant('{userappdata}\SpeakToMe');
    if FileExists(Data + '\desinstallation-complete') then
      DelTree(Data, True, True, True);
  end;
end;

[Run]
; Pas de « skipifsilent » : après une mise à jour silencieuse, SpeakToMe redémarre tout seul.
Filename: "{app}\speaktome.exe"; Description: "{cm:LaunchProgram,SpeakToMe}"; Flags: nowait postinstall
