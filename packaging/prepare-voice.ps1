param(
    [Parameter(Mandatory = $true)][string]$AssistantDir,
    [Parameter(Mandatory = $true)][string]$PythonSetup
)
$ErrorActionPreference = 'Stop'
$logDir = Join-Path $env:LOCALAPPDATA 'Smooth'
New-Item -ItemType Directory -Force -Path $logDir | Out-Null
Start-Transcript -Path (Join-Path $logDir 'voice-setup.log') -Force | Out-Null
try {
    function Find-Python312 {
        $launcher = Get-Command py.exe -ErrorAction SilentlyContinue
        if ($launcher) {
            try {
                $candidate = & $launcher.Source -3.12 -c 'import sys; print(sys.executable)' 2>$null
                if ($LASTEXITCODE -eq 0 -and $candidate -and (Test-Path -LiteralPath $candidate)) { return $candidate }
            } catch {
                # The launcher can exist without Python 3.12 installed.
            }
        }
        foreach ($key in @('HKCU:\Software\Python\PythonCore\3.12\InstallPath', 'HKLM:\Software\Python\PythonCore\3.12\InstallPath')) {
            if (Test-Path $key) {
                $dir = (Get-Item $key).GetValue('')
                if ($dir) {
                    $candidate = Join-Path $dir 'python.exe'
                    if (Test-Path -LiteralPath $candidate) { return $candidate }
                }
            }
        }
        return $null
    }
    $python = Find-Python312
    if (-not $python) {
        $installer = Start-Process -FilePath $PythonSetup -ArgumentList @('/quiet', 'InstallAllUsers=0', 'PrependPath=0', 'Include_launcher=0', 'Include_test=0', 'Include_pip=1') -Wait -PassThru
        if ($installer.ExitCode -notin @(0, 3010)) { throw "Python installation failed with exit code $($installer.ExitCode)." }
        $python = Find-Python312
    }
    if (-not $python) { throw 'Python 3.12 could not be located.' }
    & (Join-Path $AssistantDir 'setup.ps1') -PythonExe $python
    if ($LASTEXITCODE -ne 0) { throw "Voice setup failed with exit code $LASTEXITCODE." }
    Stop-Transcript | Out-Null
    exit 0
} catch {
    Write-Error -ErrorAction Continue $_
    Stop-Transcript | Out-Null
    exit 1
}
