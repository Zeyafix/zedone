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
DefaultDirName={src}
UsePreviousAppDir=no
DisableDirPage=yes
CreateUninstallRegKey=no
UpdateUninstallLogAppName=no
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir={#OutputDirectory}
OutputBaseFilename=zedone-setup-payload
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupMutex=ZeDone.Setup.{#PackageChannel}
CloseApplications=no
RestartApplications=no
AlwaysRestart=no
SetupIconFile={#SourceRoot}\packaging\icons\ZeDone.ico
UninstallDisplayIcon={app}\zedone-desktop.exe
UninstallDisplayName={#PackageName}
LicenseFile={#SourceRoot}\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[CustomMessages]
english.CleanupTitle=Data for this installation
english.CleanupIntro=Choose independently what to remove. Both choices are off initially. Manual exports, unrelated files and other installations and devices are preserved.
english.CleanupWorking=Remove this installation's working data and settings
english.CleanupCopies=Remove this installation's automatic backup copies
english.CleanupContinue=Continue
english.CleanupCancel=Cancel uninstall
english.CleanupReview=Review the cleanup contents
english.CleanupWarning=The listed files will be removed only after you confirm uninstall. This is final: ZeDone will not force retention of the last copy. Without another source, recovery will be impossible.
english.CleanupAcknowledge=I understand the risk of losing the last copy and confirm the listed contents
english.CleanupConfirm=Confirm cleanup selection
english.CleanupFailure=Cleanup was not confirmed. The program has been kept. Open ZeDone to inspect, cancel preparation or continue the saved cleanup plan.
english.CleanupPending=There is an unfinished cleanup plan. Complete it or cancel its preparation in ZeDone before uninstalling without cleanup.
english.CleanupSummary=Files: %1. Total file bytes: %2.
english.CleanupUnknown=Unattributed members found during preparation: %1. They are not included in cleanup.
russian.CleanupTitle=Данные этой установки
russian.CleanupIntro=Выберите независимо, что удалить. Первоначально оба выбора выключены. Ручные экспорты, посторонние файлы, другие установки и устройства сохраняются.
russian.CleanupWorking=Удалить рабочие данные и настройки этой установки
russian.CleanupCopies=Удалить автоматические копии этой установки
russian.CleanupContinue=Продолжить
russian.CleanupCancel=Отменить удаление программы
russian.CleanupReview=Проверьте состав очистки
russian.CleanupWarning=Показанные файлы будут удалены только после подтверждения удаления программы. Это окончательное действие: последняя копия принудительно не сохраняется. Если другого источника нет, восстановление станет невозможным.
russian.CleanupAcknowledge=Понимаю риск потери последней копии и подтверждаю показанный состав
russian.CleanupConfirm=Подтвердить выбор очистки
russian.CleanupFailure=Очистка не подтверждена. Программа сохранена. Откройте ZeDone, чтобы проверить результат, отменить подготовку или продолжить сохранённый план очистки.
russian.CleanupPending=Есть незавершённый план очистки. Завершите его или отмените подготовку в ZeDone перед удалением программы без очистки.
russian.CleanupSummary=Файлов: %1. Всего байтов в файлах: %2.
russian.CleanupUnknown=Неучтённые члены, обнаруженные при подготовке: %1. Они не включены в очистку.

[Dirs]
Name: "{app}\Backups"
Name: "{app}\Temp"

[Files]
Source: "{#PayloadDirectory}\zedone-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion notimestamp
Source: "{#SourceRoot}\LICENSE"; DestDir: "{app}"; Flags: notimestamp
Source: "{#SourceRoot}\packaging\legal\CC-BY-NC-SA-4.0.txt"; DestDir: "{app}\legal"; Flags: notimestamp
Source: "{#SourceRoot}\packaging\legal\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}\legal"; Flags: notimestamp
Source: "{#SourceRoot}\packaging\legal\ANDROID-SERVICES.txt"; DestDir: "{app}\legal"; Flags: notimestamp
Source: "{#SourceRoot}\packaging\windows\Uninstall.cmd"; DestDir: "{app}"; Flags: ignoreversion notimestamp uninsneveruninstall

[INI]
Filename: "{app}\installation.ini"; Section: "Package"; Key: "Channel"; String: "{#PackageChannel}"; Flags: uninsdeleteentry uninsdeletesectionifempty
Filename: "{app}\installation.ini"; Section: "Package"; Key: "Version"; String: "{#PackageVersion}"; Flags: uninsdeleteentry uninsdeletesectionifempty

[UninstallDelete]
Type: files; Name: "{app}\installation.ini"

[Run]
Filename: "{app}\zedone-desktop.exe"; Description: "{cm:LaunchProgram,{#PackageName}}"; Flags: nowait postinstall skipifsilent unchecked

[Code]
var
  UpdateHandle: THandle;
  CleanupPreview: String;
  CleanupConfirmed, CleanupStarted, CleanupPending: Boolean;
  CleanupAcknowledge: TNewCheckBox;
  CleanupConfirmButton: TNewButton;
  CleanupSequence: Integer;

function CreateFileW(Name: String; Access, Share: LongWord; Security: LongWord;
  Creation, Flags: LongWord; Template: THandle): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function InstallDirectory: String;
begin
  Result := ExpandConstant('{app}');
end;

function DataDirectory: String;
begin
  Result := InstallDirectory + '\Data';
end;

function IsChosenDirectory(EnvironmentName: String): Boolean;
var
  Expected: String;
begin
  Expected := GetEnv(EnvironmentName);
  Result := (Expected <> '') and (CompareText(
    RemoveBackslashUnlessRoot(ExpandFileName(InstallDirectory)),
    RemoveBackslashUnlessRoot(ExpandFileName(Expected))) = 0);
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
  if not IsChosenDirectory('ZEDONE_INSTALL_ROOT') then begin
    Result := 'Start the ZeDone installer and choose the installation directory.';
    exit;
  end;
  Marker := DataDirectory + '\zedone.package.ini';
  if FileExists(InstallDirectory + '\zedone-desktop.exe') and not FileExists(Marker) then begin
    Result := 'This installation uses a different data layout. Choose a new directory and restore an explicitly selected backup.';
    exit;
  end;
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

function CleanupTempFile: String;
begin
  repeat
    CleanupSequence := CleanupSequence + 1;
    if CleanupSequence > 100000 then RaiseException('Cleanup temporary files are unavailable.');
    Result := ExpandConstant('{tmp}') + '\zedone-cleanup-' + IntToStr(CleanupSequence) + '.ini';
  until not FileExists(Result) and not DirExists(Result);
end;

function RunCleanupHelper(Params, OutputFile: String): Boolean;
var
  ExitCode: Integer;
begin
  Result := Exec(InstallDirectory + '\zedone-desktop.exe',
    Params + ' --result "' + OutputFile + '"', InstallDirectory, SW_HIDE,
    ewWaitUntilTerminated, ExitCode);
  Result := Result and (ExitCode = 0) and FileExists(OutputFile);
end;

function CancelCleanupPreparation: Boolean;
var
  OutputFile: String;
begin
  Result := True;
  if (CleanupPreview = '') or CleanupStarted then exit;
  if GetIniString('Cleanup', 'Phase', '', CleanupPreview) = 'applying' then begin
    CleanupPreview := '';
    exit;
  end;
  OutputFile := CleanupTempFile;
  Result := RunCleanupHelper('--cleanup-cancel "' + CleanupPreview + '"', OutputFile);
  if Result then begin
    Result := GetIniString('Cleanup', 'Phase', '', OutputFile) = 'cancelled';
    if Result then CleanupPreview := '';
  end;
end;

procedure CleanupAcknowledged(Sender: TObject);
begin
  CleanupConfirmButton.Enabled := CleanupAcknowledge.Checked;
end;

function ReviewCleanup: Boolean;
var
  Form: TSetupForm;
  Warning: TNewStaticText;
  Contents: TNewMemo;
  CancelButton: TNewButton;
  Count, Index: Integer;
begin
  Result := False;
  Count := StrToIntDef(GetIniString('Cleanup', 'Items', '-1', CleanupPreview), -1);
  if (Count < 0) or (Count > 10000) then exit;
  Form := CreateCustomForm(720, 520, False, False);
  try
    Form.Caption := CustomMessage('CleanupReview') + ' — {#PackageName}';
    Form.Position := poScreenCenter;
    Warning := TNewStaticText.Create(Form);
    Warning.Parent := Form;
    Warning.SetBounds(ScaleX(16), ScaleY(16), ScaleX(688), ScaleY(100));
    Warning.AutoSize := False;
    Warning.WordWrap := True;
    Warning.Caption := CustomMessage('CleanupWarning');
    Contents := TNewMemo.Create(Form);
    Contents.Parent := Form;
    Contents.SetBounds(ScaleX(16), ScaleY(124), ScaleX(688), ScaleY(260));
    Contents.ReadOnly := True;
    Contents.WordWrap := False;
    Contents.ScrollBars := ssBoth;
    Contents.Lines.Add(FmtMessage(CustomMessage('CleanupSummary'), [
       GetIniString('Cleanup', 'Files', '', CleanupPreview),
       GetIniString('Cleanup', 'Bytes', '', CleanupPreview)]));
    Contents.Lines.Add(FmtMessage(CustomMessage('CleanupUnknown'), [
       GetIniString('Cleanup', 'Unknown', '', CleanupPreview)]));
    for Index := 0 to Count - 1 do
      Contents.Lines.Add(GetIniString('Items', IntToStr(Index), '', CleanupPreview));
    CleanupAcknowledge := TNewCheckBox.Create(Form);
    CleanupAcknowledge.Parent := Form;
    CleanupAcknowledge.SetBounds(ScaleX(16), ScaleY(394), ScaleX(688), ScaleY(64));
    CleanupAcknowledge.Caption := CustomMessage('CleanupAcknowledge');
    CleanupAcknowledge.Checked := False;
    CleanupAcknowledge.OnClick := @CleanupAcknowledged;
    CleanupConfirmButton := TNewButton.Create(Form);
    CleanupConfirmButton.Parent := Form;
    CleanupConfirmButton.SetBounds(ScaleX(288), ScaleY(478), ScaleX(250), ScaleY(28));
    CleanupConfirmButton.Caption := CustomMessage('CleanupConfirm');
    CleanupConfirmButton.Enabled := False;
    CleanupConfirmButton.ModalResult := mrOk;
    CancelButton := TNewButton.Create(Form);
    CancelButton.Parent := Form;
    CancelButton.SetBounds(ScaleX(546), ScaleY(478), ScaleX(158), ScaleY(28));
    CancelButton.Caption := CustomMessage('CleanupCancel');
    CancelButton.Cancel := True;
    CancelButton.ModalResult := mrCancel;
    Result := Form.ShowModal = mrOk;
  finally
    Form.Free;
  end;
end;

function ChooseUninstallCleanup: Boolean;
var
  Form: TSetupForm;
  Intro: TNewStaticText;
  Working, Copies: TNewCheckBox;
  ContinueButton, CancelButton: TNewButton;
  WorkingArg, CopiesArg, Phase: String;
  SelectedWorking, SelectedCopies: Boolean;
begin
  Result := False;
  Form := CreateCustomForm(640, 240, False, False);
  try
    Form.Caption := CustomMessage('CleanupTitle') + ' — {#PackageName}';
    Form.Position := poScreenCenter;
    Intro := TNewStaticText.Create(Form);
    Intro.Parent := Form;
    Intro.SetBounds(ScaleX(16), ScaleY(16), ScaleX(608), ScaleY(64));
    Intro.AutoSize := False;
    Intro.WordWrap := True;
    Intro.Caption := CustomMessage('CleanupIntro');
    Working := TNewCheckBox.Create(Form);
    Working.Parent := Form;
    Working.SetBounds(ScaleX(16), ScaleY(84), ScaleX(608), ScaleY(40));
    Working.Caption := CustomMessage('CleanupWorking');
    Working.Checked := False;
    Copies := TNewCheckBox.Create(Form);
    Copies.Parent := Form;
    Copies.SetBounds(ScaleX(16), ScaleY(126), ScaleX(608), ScaleY(40));
    Copies.Caption := CustomMessage('CleanupCopies');
    Copies.Checked := False;
    ContinueButton := TNewButton.Create(Form);
    ContinueButton.Parent := Form;
    ContinueButton.SetBounds(ScaleX(288), ScaleY(196), ScaleX(140), ScaleY(28));
    ContinueButton.Caption := CustomMessage('CleanupContinue');
    ContinueButton.Default := True;
    ContinueButton.ModalResult := mrOk;
    CancelButton := TNewButton.Create(Form);
    CancelButton.Parent := Form;
    CancelButton.SetBounds(ScaleX(436), ScaleY(196), ScaleX(188), ScaleY(28));
    CancelButton.Caption := CustomMessage('CleanupCancel');
    CancelButton.Cancel := True;
    CancelButton.ModalResult := mrCancel;
    if Form.ShowModal <> mrOk then exit;
    SelectedWorking := Working.Checked;
    SelectedCopies := Copies.Checked;
  finally
    Form.Free;
  end;
  if not SelectedWorking and not SelectedCopies then begin
    if CleanupPending then MsgBox(CustomMessage('CleanupPending'), mbError, MB_OK)
    else Result := True;
    exit;
  end;
  WorkingArg := '0';
  CopiesArg := '0';
  if SelectedWorking then WorkingArg := '1';
  if SelectedCopies then CopiesArg := '1';
  CleanupPreview := CleanupTempFile;
  if not RunCleanupHelper('--cleanup-preview ' + WorkingArg + ' ' + CopiesArg, CleanupPreview) then begin
    CleanupPreview := '';
    MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
    exit;
  end;
  Phase := GetIniString('Cleanup', 'Phase', '', CleanupPreview);
  if (Phase <> 'prepared') and (Phase <> 'applying') then begin
    MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
    exit;
  end;
  CleanupConfirmed := ReviewCleanup;
  Result := CleanupConfirmed;
  if not Result and not CancelCleanupPreparation then
    MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
end;

function InitializeUninstall: Boolean;
var
  Error, StatusFile, Phase: String;
begin
  if not IsChosenDirectory('ZEDONE_UNINSTALL_ROOT') then begin
    Result := False;
    if not UninstallSilent then
      MsgBox('Start Uninstall.cmd in this installation directory.', mbError, MB_OK);
    exit;
  end;
  Error := LockForUpdate;
  Result := Error = '';
  if not Result and not UninstallSilent then
    MsgBox(Error, mbError, MB_OK);
  if not Result then exit;
  if FileExists(DataDirectory + '\zedone.sqlite.maintenance\state.json') then begin
    StatusFile := CleanupTempFile;
    Result := RunCleanupHelper('--cleanup-inspect', StatusFile);
    if not Result then begin
      if not UninstallSilent then MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
      exit;
    end;
    Phase := GetIniString('Cleanup', 'Phase', '', StatusFile);
    CleanupPending := (Phase = 'preparing') or (Phase = 'prepared') or (Phase = 'applying');
  end;
  if UninstallSilent then Result := not CleanupPending
  else Result := ChooseUninstallCleanup;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  OutputFile: String;
begin
  if (CurUninstallStep = usUninstall) and CleanupConfirmed and not CleanupStarted then begin
    CleanupStarted := True;
    OutputFile := CleanupTempFile;
    if not RunCleanupHelper('--cleanup-confirm "' + CleanupPreview +
      '" --acknowledge-final-loss', OutputFile) or
      (GetIniString('Cleanup', 'Phase', '', OutputFile) <> 'completed') then begin
      if not UninstallSilent then MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
      Abort;
    end;
  end;
end;

procedure DeinitializeUninstall;
begin
  if (CleanupPreview <> '') and not CleanupStarted then
    if not CancelCleanupPreparation and not UninstallSilent then
      MsgBox(CustomMessage('CleanupFailure'), mbError, MB_OK);
  ReleaseUpdateLock;
end;
