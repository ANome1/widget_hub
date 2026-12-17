#define AppName "Widget Hub"
#define AppExe "widget-hub.exe"
; Dossier de compilation : celui de CARGO_TARGET_DIR s'il est défini (projet sous OneDrive),
; sinon target\ à la racine du dépôt.
#ifndef TargetDir
  #define TargetDir GetEnv("CARGO_TARGET_DIR")
  #if TargetDir == ""
    #define TargetDir SourcePath + "..\target"
  #endif
#endif
#define AppVersion GetStringFileInfo(TargetDir + "\release\" + AppExe, "ProductVersion")
#if AppVersion == ""
  #error Compile d'abord le hub : cargo build --release
#endif
#define RunValue "widget-hub"

[Setup]
AppId={{89DD7804-F100-4A10-B1D9-24821B8538F0}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Widget-Hub-Setup-{#AppVersion}
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
VersionInfoDescription=Installation de {#AppName}
VersionInfoVersion={#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "french"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "autostart"; Description: "Démarrer avec Windows"; Flags: unchecked

[Files]
Source: "{#TargetDir}\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{group}\Désinstaller {#AppName}"; Filename: "{uninstallexe}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart

[Run]
Filename: "{app}\{#AppExe}"; Description: "Lancer {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
procedure StopWidget();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    StopWidget();
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#RunValue}');
  end;
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent() then
  begin
    if MsgBox('Supprimer aussi tes réglages (position, thème), le journal et les installeurs téléchargés d''erreurs ?',
              mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\widget-hub'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\widget-hub'), True, True, True);
    end;
  end;
end;
