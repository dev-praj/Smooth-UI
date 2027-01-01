#ifndef PythonSetup
  #error "Pass /DPythonSetup=path to the verified Python 3.12 installer"
#endif
#ifndef OutputPath
  #define OutputPath "..\dist"
#endif

[Setup]
AppId=SmoothVoiceSetup
AppName=Smooth
AppVersion=0.6.0
AppPublisher=Smooth contributors
DefaultDirName={localappdata}\Programs\Smooth
DefaultGroupName=Smooth
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputPath}
OutputBaseFilename=Smooth-0.6.0-Voice-Rev4-Setup
Compression=lzma2/fast
SolidCompression=yes
CloseApplications=no
UninstallDisplayIcon={app}\smooth.exe
WizardStyle=modern
#ifdef TestBuild
Uninstallable=no
CreateUninstallRegKey=no
#endif

[Tasks]
Name: "voice"; Description: "Set up the voice assistant, Ollama and its model (internet required)"; GroupDescription: "Optional components:"
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\target\release\smooth.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assistant\wake.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\assistant.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\events.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\media.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\system.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\ducking.py"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\requirements.txt"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\setup.ps1"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\README.md"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\en_US-lessac-medium.onnx"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\en_US-lessac-medium.onnx.json"; DestDir: "{app}\assistant"; Flags: ignoreversion
Source: "..\assistant\character\moods.json"; DestDir: "{app}\assistant\character"; Flags: onlyifdoesntexist uninsneveruninstall
Source: "prepare-voice.ps1"; Flags: dontcopy
Source: "prepare-ollama.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PythonSetup}"; DestName: "python-3.12.10-amd64.exe"; Flags: dontcopy

[Icons]
#ifndef TestBuild
Name: "{group}\Smooth"; Filename: "{app}\smooth.exe"
Name: "{autodesktop}\Smooth"; Filename: "{app}\smooth.exe"; Tasks: desktopicon
#endif

[Run]
#ifndef TestBuild
Filename: "{app}\smooth.exe"; Description: "Launch Smooth"; Flags: nowait postinstall skipifsilent
#endif

[UninstallDelete]
Type: filesandordirs; Name: "{app}\assistant\.venv"

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
#ifndef TestBuild
  if FileExists(ExpandConstant('{app}\smooth.exe')) then
  begin
    if not Exec(ExpandConstant('{app}\smooth.exe'), '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
      Result := 'Smooth could not be stopped. Close it and try again.';
  end;
#endif
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
  Args: String;
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('voice') then
    begin
      ExtractTemporaryFile('prepare-voice.ps1');
      ExtractTemporaryFile('python-3.12.10-amd64.exe');
#ifdef TestBuild
      if not FileExists(ExpandConstant('{tmp}\prepare-voice.ps1')) or
         not FileExists(ExpandConstant('{tmp}\python-3.12.10-amd64.exe')) or
         not FileExists(ExpandConstant('{app}\prepare-ollama.ps1')) then
        RaiseException('Voice setup payload extraction failed.');
#else
      WizardForm.StatusLabel.Caption := 'Preparing the voice assistant. This may take several minutes.';
      Args := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + ExpandConstant('{tmp}\prepare-voice.ps1') +
        '" -AssistantDir "' + ExpandConstant('{app}\assistant') + '" -PythonSetup "' + ExpandConstant('{tmp}\python-3.12.10-amd64.exe') + '"';
      if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), Args, '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
        MsgBox('Smooth was installed, but voice setup failed. Run assistant\setup.ps1 from the Smooth installation folder. See %LOCALAPPDATA%\Smooth\voice-setup.log for details.', mbError, MB_OK);
      WizardForm.StatusLabel.Caption := 'Checking Ollama and qwen3.5:4b. Any required downloads may take a long time.';
      Args := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + ExpandConstant('{app}\prepare-ollama.ps1') + '"';
      if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), Args, '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
        MsgBox('Smooth was installed, but Ollama or its model could not be prepared. Run prepare-ollama.ps1 from the Smooth installation folder. See %LOCALAPPDATA%\Smooth\ollama-setup.log for details.', mbError, MB_OK);
#endif
    end;
  end;
end;
