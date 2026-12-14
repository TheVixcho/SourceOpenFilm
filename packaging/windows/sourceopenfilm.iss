; Windows installer for SourceOpenFilm (Inno Setup 6).
;
; Built by .github/workflows/ci.yml from the staged portable folder:
;   ISCC /DAppVersion=<x.y.z> /DStageDir=<dist\SourceOpenFilm-windows-x64> /DOutDir=<out> sourceopenfilm.iss
;
; SourceOpenFilm keeps its data (assets/, scenes/, renders/, logs/, the VPK
; clone, config/paths.json) next to the executable, so it installs per user
; into %LOCALAPPDATA%\Programs where it can write without admin rights.
; The stage carries Python and ffmpeg in tools\ (packaging/bundle_tools.py).
; Uninstalling removes the installed program files and tools\ (bundled or
; downloaded by the program); everything the user created or extracted stays.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef StageDir
  #define StageDir "..\..\dist\SourceOpenFilm-windows-x64"
#endif
#ifndef OutDir
  #define OutDir "..\..\out"
#endif

[Setup]
AppId={{8E4C2B7A-5F1D-4C3E-9A6B-2D7F0E1A9C54}
AppName=SourceOpenFilm
AppVersion={#AppVersion}
AppVerName=SourceOpenFilm {#AppVersion}
AppPublisher=SourceOpenFilm contributors
AppPublisherURL=https://github.com/TheVixcho/SourceOpenFilm
DefaultDirName={localappdata}\Programs\SourceOpenFilm
DefaultGroupName=SourceOpenFilm
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#StageDir}\LICENSE
SetupIconFile=..\..\icon\SOF.ico
UninstallDisplayIcon={app}\sourceopenfilm.exe
OutputDir={#OutDir}
OutputBaseFilename=SourceOpenFilm-windows-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

; A new bundled tool replaces the old folder whole, so files of two versions
; never mix.
[InstallDelete]
#if DirExists(StageDir + "\tools\python")
Type: filesandordirs; Name: "{app}\tools\python"
#endif
#if DirExists(StageDir + "\tools\ffmpeg")
Type: filesandordirs; Name: "{app}\tools\ffmpeg"
#endif

[Files]
; The whole portable folder. The empty data folders carry a .gitkeep so they
; are created too.
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\SourceOpenFilm"; Filename: "{app}\sourceopenfilm.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\SourceOpenFilm"; Filename: "{app}\sourceopenfilm.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[UninstallDelete]
; The bundled tools and those the program downloaded (Source2Viewer-CLI, Blender).
Type: filesandordirs; Name: "{app}\tools"

[Run]
Filename: "{app}\sourceopenfilm.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,SourceOpenFilm}"; Flags: nowait postinstall skipifsilent
