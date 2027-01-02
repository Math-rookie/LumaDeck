#define MyVersion "0.2.20"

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
Source: "payload\Music\*"; DestDir: "{app}\Music"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "payload\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\使用说明.txt"; DestDir: "{app}"; Flags: ignoreversion

Source: "..\Integrations\DeepSeekHarness\index.js"; DestDir: "{app}\Integrations\DeepSeekHarness"; Flags: ignoreversion
Source: "..\Integrations\DeepSeekHarness\package.json"; DestDir: "{app}\Integrations\DeepSeekHarness"; Flags: ignoreversion
Source: "..\Integrations\DeepSeekHarness\cordis.patch.yml"; DestDir: "{app}\Integrations\DeepSeekHarness"; Flags: ignoreversion

[Icons]
; In-app upgrades leave existing shortcuts as the user configured them.
Name: "{userprograms}\LumaDeck"; Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; IconFilename: "{app}\LumaDeck.exe"; AppUserModelID: "LumaDeck.Desktop"; Check: not IsLumaUpdate
Name: "{userdesktop}\LumaDeck"; Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; IconFilename: "{app}\LumaDeck.exe"; Tasks: desktopicon; AppUserModelID: "LumaDeck.Desktop"; Check: not IsLumaUpdate

[Run]
Filename: "{app}\LumaDeck.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,LumaDeck}"; Flags: postinstall nowait skipifsilent

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  InstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\LumaDeck_is1';

var
  ResumeOnFailure: Boolean;

function IsLumaUpdate(): Boolean;
begin
  Result := ExpandConstant('{param:LUMAUPDATE|}') = '1';
end;

function CanUpgrade(): Boolean;
var
  AppDir, Location, Previous: String;
  Marker: AnsiString;
  OldVersion, FileVersion, TargetVersion: Int64;
begin
  Result := False;
  AppDir := ExpandConstant('{app}');
  if not RegQueryStringValue(HKCU, InstallKey, 'InstallLocation', Location) then exit;
  if CompareText(RemoveBackslashUnlessRoot(Location), AppDir) <> 0 then exit;
  if not LoadStringFromFile(AppDir + '\LumaDeck.install', Marker) then exit;
  if Trim(String(Marker)) <> 'LumaDeck per-user v1' then exit;
  if not RegQueryStringValue(HKCU, InstallKey, 'DisplayVersion', Previous) then exit;
  if not StrToVersion(Previous, OldVersion) then exit;
  { StrToVersion also accepts partial versions and ignores extra fields. }
  if VersionToStr(OldVersion) <> Previous + '.0' then exit;
  if not GetPackedVersion(AppDir + '\LumaDeck.exe', FileVersion) then exit;
  if not SamePackedVersion(OldVersion, FileVersion) then exit;
  if not StrToVersion('{#MyVersion}', TargetVersion) then exit;
  Result := ComparePackedVersion(OldVersion, TargetVersion) < 0;
end;

function BackupIfPresent(const Source, Dest: String): Boolean;
begin
  Result := False;
  if DirExists(Source) then exit;
  if not FileExists(Source) then begin
    Result := True;
    exit;
  end;
  if not CopyFile(Source, Dest, True) then exit;
  Result := GetSHA256OfFile(Source) = GetSHA256OfFile(Dest);
end;

function BackupPreferences(): Boolean;
var
  Home, Backups, Snapshot: String;
begin
  Result := False;
  Home := ExpandConstant('{app}\LumaDeck.data');
  Backups := Home + '\Backups';
  Snapshot := Backups + '\pre-{#MyVersion}-' + GetDateTimeString('yyyymmdd-hhnnss', '-', '-');
  try
    if not ForceDirectories(Backups) then exit;
    if not CreateDir(Snapshot) then exit;
    if not BackupIfPresent(Home + '\config.toml', Snapshot + '\config.toml') then exit;
    if not BackupIfPresent(Home + '\ai-reminders.json', Snapshot + '\ai-reminders.json') then exit;
    if not BackupIfPresent(Home + '\Island\settings.json', Snapshot + '\settings.json') then exit;
    Result := True;
  except
    Log('Unable to verify the LumaDeck settings backup.');
  end;
end;

procedure ResumeLumaDeck();
var
  Code: Integer;
begin
  if FindWindowByWindowName(ExpandConstant('{app}\LumaDeck.data')) <> 0 then exit;
  if not Exec(ExpandConstant('{app}\LumaDeck.exe'), '', ExpandConstant('{app}'),
              SW_SHOWNORMAL, ewNoWait, Code) then Log('Could not restart LumaDeck.');
end;

function WaitWorkAreaReleased(): Boolean;
var
  N: Integer;
begin
  Result := False;
  for N := 0 to 60 do begin
    if not CheckForMutexes('Local\LumaDeck-WorkArea') then begin
      Result := True;
      exit;
    end;
    Sleep(100);
  end;
end;

function StopOwnCopy(): Boolean;
var
  Exe, Home: String;
  Code, N: Integer;
begin
  Exe := ExpandConstant('{app}\LumaDeck.exe');
  Home := ExpandConstant('{app}\LumaDeck.data');
  Result := False;
  if FindWindowByWindowName(Home) <> 0 then begin
    if not FileExists(ExpandConstant('{app}\LumaDeck.install')) then exit;
    if not Exec(Exe, '--quit', ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) then exit;
    if Code <> 0 then exit;
    for N := 0 to 100 do begin
      if FindWindowByWindowName(Home) = 0 then break;
      Sleep(100);
    end;
    if FindWindowByWindowName(Home) <> 0 then exit;
  end;
  if not WaitWorkAreaReleased() then exit;
  Sleep(250);
  Result := True;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  WasRunning: Boolean;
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
  if IsLumaUpdate() then begin
    if not WizardSilent or not CanUpgrade() then begin
      Result := '仅支持从已安装的旧版 LumaDeck 更新，请检查当前版本和安装目录。';
      exit;
    end;
  end;
  WasRunning := FindWindowByWindowName(ExpandConstant('{app}\LumaDeck.data')) <> 0;
  if not StopOwnCopy() then begin
    Result := '请从 Dock 右键菜单退出已安装的 LumaDeck 后再试。';
    exit;
  end;
  if IsLumaUpdate() then begin
    ResumeOnFailure := ResumeOnFailure or WasRunning;
    if not BackupPreferences() then
      Result := '个人设置备份失败，已停止更新。请检查磁盘空间及目录权限。';
  end;
end;

procedure CurStepChanged(Step: TSetupStep);
begin
  if (Step = ssDone) and IsLumaUpdate() then begin
    ResumeOnFailure := False;
    ResumeLumaDeck();
  end;
end;

procedure DeinitializeSetup();
begin
  { Resume only a copy we stopped if Setup failed and the old version remains. }
  if ResumeOnFailure then begin
    if CanUpgrade() then ResumeLumaDeck();
  end;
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
