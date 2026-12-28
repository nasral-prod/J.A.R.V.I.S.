; J.A.R.V.I.S. by Heyxi — Inno Setup script
#define MyAppName "J.A.R.V.I.S."
#define MyAppVersion "2.0.0"
#define MyAppPublisher "Heyxi"
#define MyAppExeName "JARVIS.exe"
#define MyAppId "{{8F3C2A6E-5B7D-4E1F-9A2B-7C4D6E8F1A3B}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName} by Heyxi
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion} by Heyxi
AppPublisher={#MyAppPublisher}
AppCopyright=Copyright (c) 2026 Heyxi
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup by Heyxi
VersionInfoProductName={#MyAppName} by Heyxi
VersionInfoProductVersion=2.0.0.0
VersionInfoVersion=2.0.0.0
DefaultDirName={localappdata}\Programs\JARVIS
DefaultGroupName=J.A.R.V.I.S
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=JARVIS-Setup-2.0.0
SetupIconFile=..\assets\jarvis.ico
UninstallDisplayIcon={app}\JARVIS.exe
UninstallDisplayName={#MyAppName} by Heyxi
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
DisableWelcomePage=no
ShowLanguageDialog=no
WizardSmallImageFile=wizard-small.png
WizardImageFile=wizard-image.bmp
WizardImageStretch=no
LicenseFile=..\LICENSE.md
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
CloseApplications=yes
RestartApplications=no
SetupLogging=yes

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Запускать J.A.R.V.I.S. при входе в Windows"; GroupDescription: "Дополнительно:"; Languages: russian
Name: "autostart"; Description: "Launch J.A.R.V.I.S. at Windows startup"; GroupDescription: "Additional:"; Languages: english

[Files]
Source: "..\dist\JARVIS.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\J.A.R.V.I.S"; Filename: "{app}\JARVIS.exe"; WorkingDir: "{app}"
Name: "{autoprograms}\Удалить J.A.R.V.I.S"; Filename: "{uninstallexe}"; Languages: russian
Name: "{autoprograms}\Uninstall J.A.R.V.I.S"; Filename: "{uninstallexe}"; Languages: english

[InstallDelete]
; Ярлык на рабочем столе не создаётся; удаляем оставшийся от старых версий.
Type: files; Name: "{userdesktop}\J.A.R.V.I.S.lnk"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "JARVIS"; ValueData: """{app}\JARVIS.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\JARVIS.exe"; Description: "Запустить J.A.R.V.I.S."; Flags: nowait postinstall skipifsilent; Languages: russian
Filename: "{app}\JARVIS.exe"; Description: "Launch J.A.R.V.I.S."; Flags: nowait postinstall skipifsilent; Languages: english

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{userappdata}\JARVIS');
    if DirExists(DataDir) and (not UninstallSilent) then
    begin
      if MsgBox('Удалить настройки, заметки и напоминания J.A.R.V.I.S.?' + #13#10 +
                'Delete J.A.R.V.I.S. settings, notes and reminders?',
                mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
    end;
  end;
end;

