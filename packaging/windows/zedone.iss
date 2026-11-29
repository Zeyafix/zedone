#if VER != EncodeVer(6, 7, 4)
  #error Inno Setup 6.7.4 is required
#endif

[Setup]
AppId={#PackageId}
AppName={#PackageName}
AppVersion={#PackageVersion}
AppVerName={#PackageName} {#PackageVersion}
AppPublisher=ZeDone
AppPublisherURL=https://github.com/Zeyafix/zedone
DefaultDirName={localappdata}\Programs\ZeDone\{#ChannelDirectory}
UsePreviousAppDir=no
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDirectory}
OutputBaseFilename=ZeDone-{#PackageChannel}-{#PackageVersion}-windows-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupMutex=ZeDone.Setup.{#PackageChannel}
CloseApplications=no
RestartApplications=no
AlwaysRestart=no
UninstallDisplayIcon={app}\zedone-desktop.exe
UninstallDisplayName={#PackageName}
LicenseFile={#SourceRoot}\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Files]
Source: "{#PayloadDirectory}\zedone-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\LICENSE"; DestDir: "{app}"

[Icons]
Name: "{userprograms}\{#PackageName}"; Filename: "{app}\zedone-desktop.exe"; WorkingDir: "{app}"

[INI]
Filename: "{app}\installation.ini"; Section: "Package"; Key: "Channel"; String: "{#PackageChannel}"; Flags: uninsdeleteentry uninsdeletesectionifempty
Filename: "{app}\installation.ini"; Section: "Package"; Key: "Version"; String: "{#PackageVersion}"; Flags: uninsdeleteentry uninsdeletesectionifempty

[UninstallDelete]
Type: files; Name: "{app}\installation.ini"

[Run]
Filename: "{app}\zedone-desktop.exe"; Description: "{cm:LaunchProgram,{#PackageName}}"; Flags: nowait postinstall skipifsilent

[Code]
var
  UpdateHandle: THandle;

function CreateFileW(Name: String; Access, Share: LongWord; Security: LongWord;
  Creation, Flags: LongWord; Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function DataDirectory: String;
begin
  Result := ExpandConstant('{localappdata}\ZeDone\{#ChannelDirectory}');
end;

function InstallDirectory: String;
begin
  Result := ExpandConstant('{localappdata}\Programs\ZeDone\{#ChannelDirectory}');
end;

procedure ReleaseUpdateLock;
begin
  if UpdateHandle <> 0 then begin
    CloseHandle(UpdateHandle);
    UpdateHandle := 0;
  end;
end;

function LockForUpdate: String;
var
  ExitCode: Integer;
  ProgramPath: String;
begin
  Result := '';
  if UpdateHandle <> 0 then exit;
  ProgramPath := InstallDirectory + '\zedone-desktop.exe';
  if FileExists(ProgramPath) then begin
    if GetIniString('Package', 'Channel', '', InstallDirectory + '\installation.ini') <>
      '{#PackageChannel}' then begin
      Result := 'The existing program belongs to another or unknown installation. Retain it and restore the matching channel.';
      exit;
    end;
    if not Exec(ProgramPath, '--prepare-update', InstallDirectory, SW_HIDE,
      ewWaitUntilTerminated, ExitCode) then begin
      Result := 'Could not request safe shutdown. Stop ZeDone and retry.';
      exit;
    end;
    if ExitCode <> 0 then begin
      Result := 'ZeDone could not finish safe shutdown. No files were replaced. Stop it and retry.';
      exit;
    end;
  end;
  if not ForceDirectories(DataDirectory) then begin
    Result := 'The channel data directory is unavailable.';
    exit;
  end;
  UpdateHandle := CreateFileW(DataDirectory + '\zedone.update.lock',
    $C0000000, 0, 0, 4, $80, 0);
  if UpdateHandle = THandle(-1) then begin
    UpdateHandle := 0;
    Result := 'ZeDone is running or the channel is unavailable. Stop it and retry.';
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Marker, PreviousChannel, PreviousVersion: String;
  InstalledVersion, NewVersion: Int64;
begin
  Result := '';
  if CompareText(RemoveBackslashUnlessRoot(ExpandFileName(ExpandConstant('{app}'))),
    RemoveBackslashUnlessRoot(ExpandFileName(InstallDirectory))) <> 0 then begin
    Result := 'This channel must use its own per-user installation directory.';
    exit;
  end;
  Marker := DataDirectory + '\zedone.package.ini';
  if FileExists(Marker) then begin
    PreviousChannel := GetIniString('Package', 'Channel', '', Marker);
    PreviousVersion := GetIniString('Package', 'Version', '', Marker);
    if (PreviousChannel <> '{#PackageChannel}') or
      not StrToVersion(PreviousVersion, InstalledVersion) then begin
      Result := 'Channel metadata is invalid. Retain the data and restore the matching installation.';
      exit;
    end;
    if not StrToVersion('{#PackageVersion}', NewVersion) then begin
      Result := 'Invalid package version.';
      exit;
    end;
    if ComparePackedVersion(NewVersion, InstalledVersion) < 0 then begin
      Result := 'An older version cannot replace this channel. Install the same or a newer version.';
      exit;
    end;
  end;
  Result := LockForUpdate;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Marker: String;
begin
  if CurStep = ssPostInstall then begin
    Marker := DataDirectory + '\zedone.package.ini';
    if not SetIniString('Package', 'Channel', '{#PackageChannel}', Marker) or
      not SetIniString('Package', 'Version', '{#PackageVersion}', Marker) then
      RaiseException('Could not retain channel version metadata. Retain the data and retry installation.');
    ReleaseUpdateLock;
  end;
end;

procedure DeinitializeSetup;
begin
  ReleaseUpdateLock;
end;

function InitializeUninstall: Boolean;
var
  Error: String;
begin
  Error := LockForUpdate;
  Result := Error = '';
  if not Result and not UninstallSilent then
    MsgBox(Error, mbError, MB_OK);
end;

procedure DeinitializeUninstall;
begin
  ReleaseUpdateLock;
end;
