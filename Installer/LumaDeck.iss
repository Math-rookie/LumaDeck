#define MyVersion "0.2.0"

[Setup]
AppId=LumaDeck
AppName=LumaDeck
AppVersion={#MyVersion}
AppVerName=LumaDeck {#MyVersion}
AppPublisher=LumaDeck
VersionInfoVersion={#MyVersion}.0
VersionInfoProductName=LumaDeck
VersionInfoDescription=LumaDeck 安装程序
DefaultDirName={localappdata}\Programs\LumaDeck
DefaultGroupName=LumaDeck
DisableDirPage=yes
UsePreviousAppDir=no
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableReadyPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\LumaDeck.exe
UninstallDisplayName=LumaDeck
SetupIconFile=..\Dock\crates\shell\res\lumadeck.ico
OutputDir=..\outputs
OutputBaseFilename=LumaDeck-Setup
WizardStyle=modern dynamic
Compression=lzma2/normal
SolidCompression=yes
CloseApplications=no
RestartApplications=no
SetupLogging=no
AllowUNCPath=no
AllowRootDirectory=no

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Messages]
zhcn.WelcomeLabel1=欢迎安装 LumaDeck
zhcn.WelcomeLabel2=为当前 Windows 用户安装 LumaDeck {#MyVersion}。%n%n已有安装版的布局与个人设置会继续保留。你可以随时在常规设置中开启开机自启动，或在 Dock 右键菜单中切换智能沉浸模式。%n%n安装程序不会替换 BrimDeck 或其他目录中的便携版。

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "payload\LumaDeck.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\LumaGuard.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\LumaDeck.install"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\Island\*.dll"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\createdump.exe"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\LICENSE"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\LumaIsland.deps.json"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\LumaIsland.exe"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\LumaIsland.runtimeconfig.json"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\NOTICE.txt"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\ThirdPartyNotices.txt"; DestDir: "{app}\Island"; Flags: ignoreversion
Source: "payload\Island\en\*.resources.dll"; DestDir: "{app}\Island\en"; Flags: ignoreversion skipifsourcedoesntexist
Source: "payload\Island\zh-Hans\*.resources.dll"; DestDir: "{app}\Island\zh-Hans"; Flags: ignoreversion skipifsourcedoesntexist
Source: "payload\Island\zh-Hant\*.resources.dll"; DestDir: "{app}\Island\zh-Hant"; Flags: ignoreversion skipifsourcedoesntexist
Source: "payload\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\使用说明.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\LumaDeck"; Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; IconFilename: "{app}\LumaDeck.exe"; AppUserModelID: "LumaDeck.Desktop"
Name: "{userdesktop}\LumaDeck"; Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; IconFilename: "{app}\LumaDeck.exe"; Tasks: desktopicon; AppUserModelID: "LumaDeck.Desktop"

[Run]
Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,LumaDeck}"; Flags: postinstall nowait skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function StopOwnCopy(): Boolean;
var
  Exe, Home: String;
  Code, N: Integer;
begin
  Exe := ExpandConstant('{app}\LumaDeck.exe');
  Home := ExpandConstant('{app}\LumaDeck.data');
  Result := True;
  if FindWindowByWindowName(Home) = 0 then exit;
  Result := False;
  if not FileExists(ExpandConstant('{app}\LumaDeck.install')) then exit;
  if not Exec(Exe, '--quit', ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) then exit;
  if Code <> 0 then exit;
  for N := 0 to 60 do begin
    if FindWindowByWindowName(Home) = 0 then begin
      Sleep(400);
      Result := True;
      exit;
    end;
    Sleep(100);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CompareText(ExpandConstant('{app}'), ExpandConstant('{localappdata}\Programs\LumaDeck')) <> 0 then begin
    Result := '请使用当前用户的 LumaDeck 安装目录。';
    exit;
  end;
  if (FileExists(ExpandConstant('{app}\LumaDeck.exe')) or FileExists(ExpandConstant('{app}\LumaGuard.exe'))) and
     not FileExists(ExpandConstant('{app}\LumaDeck.install')) then begin
    Result := '目标目录中已有其他版本的程序。为保留原文件，安装已停止。';
    exit;
  end;
  if not StopOwnCopy() then
    Result := '请从 Dock 右键菜单退出已安装的 LumaDeck 后再试。';
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Current, Own: String;
begin
  if Step = usUninstall then begin
    if not StopOwnCopy() then
      RaiseException('请先退出 LumaDeck 后再卸载。');
    Own := '"' + ExpandConstant('{app}\LumaDeck.exe') + '" --startup';
    if RegQueryStringValue(HKCU, RunKey, 'LumaDeck', Current) and (CompareText(Current, Own) = 0) then
      RegDeleteValue(HKCU, RunKey, 'LumaDeck');
  end;
end;
