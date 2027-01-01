param([string]$Iscc, [switch]$TestBuild)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    if (-not $Iscc) {
        $localCompiler = Join-Path $root 'out\installer-tools\inno\ISCC.exe'
        $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $localCompiler) { $Iscc = $localCompiler }
        elseif ($command) { $Iscc = $command.Source }
        else {
            $installed = Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'
            if (Test-Path -LiteralPath $installed) { $Iscc = $installed }
            else { throw 'Install Inno Setup 6 or pass -Iscc with the path to ISCC.exe.' }
        }
    }
    $tools = Join-Path $root 'out\installer-tools'
    New-Item -ItemType Directory -Force -Path $tools | Out-Null
    $python = Join-Path $tools 'python-3.12.10-amd64.exe'
    $hash = '67b5635e80ea51072b87941312d00ec8927c4db9ba18938f7ad2d27b328b95fb'
    if (-not (Test-Path -LiteralPath $python)) {
        Invoke-WebRequest 'https://www.python.org/ftp/python/3.12.10/python-3.12.10-amd64.exe' -OutFile $python
    }
    if ((Get-FileHash -LiteralPath $python -Algorithm SHA256).Hash -ne $hash) { throw 'Python installer hash mismatch.' }
    & cargo build --release --locked -p smooth-shell
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
    $arguments = @("/DPythonSetup=$python")
    if ($TestBuild) {
        $testOutput = Join-Path $root 'out\installer-test'
        New-Item -ItemType Directory -Force -Path $testOutput | Out-Null
        $arguments += @('/DTestBuild', "/DOutputPath=$testOutput")
    }
    & $Iscc @arguments (Join-Path $PSScriptRoot 'smooth.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Installer compilation failed.' }
} finally {
    Pop-Location
}
