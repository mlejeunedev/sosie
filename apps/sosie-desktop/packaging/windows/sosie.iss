; Windows installer (Inno Setup 6). Built by bundle.sh, which passes AppVersion.
; Installs for the current user only: no administrator rights needed.

#ifndef AppVersion
  #error AppVersion is not defined
#endif
#define Root "..\..\..\.."

[Setup]
AppId={{6E1C0A52-5B0E-4C0B-9D53-3B0E5C1F7A41}
AppName=Sosie
AppVersion={#AppVersion}
AppPublisher=Sosie
DefaultDirName={autopf}\Sosie
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#Root}\LICENSE.md
SetupIconFile=..\icons\sosie.ico
UninstallDisplayIcon={app}\sosie-desktop.exe
OutputDir={#Root}\target\dist
OutputBaseFilename=Sosie-{#AppVersion}-windows-x86_64-setup
; Weights barely compress: no need to spend minutes on them.
Compression=lzma2/fast
WizardStyle=modern

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Root}\target\x86_64-pc-windows-msvc\release\sosie-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\models\xlmr-ner-hrl\config.json"; DestDir: "{app}\ner-model"; Flags: ignoreversion
Source: "{#Root}\models\xlmr-ner-hrl\model.safetensors"; DestDir: "{app}\ner-model"; Flags: ignoreversion
Source: "{#Root}\models\xlmr-ner-hrl\tokenizer.json"; DestDir: "{app}\ner-model"; Flags: ignoreversion
Source: "..\MODEL_NOTICE.txt"; DestDir: "{app}\ner-model"; DestName: "NOTICE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Sosie"; Filename: "{app}\sosie-desktop.exe"
Name: "{autodesktop}\Sosie"; Filename: "{app}\sosie-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\sosie-desktop.exe"; Description: "{cm:LaunchProgram,Sosie}"; Flags: nowait postinstall skipifsilent
