; Tonfeder — Inno-Setup-Skript für Windows (x86_64).
;
; Vorbereitung:
;   cargo build --release --target x86_64-pc-windows-msvc -p tonfeder-fenster
;   python3 Scripts/make-ico.py
;
; Baut den Installer nach target/windows-installer/.

#define AppName "Tonfeder"
#ifndef AppVersion
#define AppVersion "0.6.3"
#endif
#define AppPublisher "Patrick Weppelmann"
#define AppExeName "tonfeder.exe"

[Setup]
; Eindeutige Kennung (die Bündel-ID von Tonfeder, als GUID für Windows).
AppId={{9E1E1B6B-3C7C-4B6E-9B2D-3F0B5A2C1D2E}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\Tonfeder
DefaultGroupName=Tonfeder
DisableProgramGroupPage=yes
OutputDir=..\..\target\windows-installer
OutputBaseFilename=Tonfeder-{#AppVersion}-Windows-x64-Setup
SetupIconFile=..\icons\tonfeder.ico
UninstallDisplayIcon={app}\{#AppExeName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; Nur 64-Bit; Installation nach „Programme“.
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Der Autostart (HKCU\…\Run) braucht keine Admin-Rechte; die Installation nach
; {autopf} schon. Für den Ordner „Programme“ sind Admin-Rechte nötig.
PrivilegesRequired=admin

[Languages]
Name: "german"; MessagesFile: "compiler:Languages\German.isl"

[Tasks]
Name: "desktopicon"; Description: "Verknüpfung auf dem Desktop"; GroupDescription: "Zusätzliche Verknüpfungen:"

[Files]
Source: "..\..\target\x86_64-pc-windows-msvc\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Tonfeder"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Tonfeder deinstallieren"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Tonfeder"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Tonfeder starten"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Einstellungen und Modelle liegen unter %APPDATA%\Tonfeder und bleiben
; absichtlich erhalten, damit ein Update nichts verliert.
