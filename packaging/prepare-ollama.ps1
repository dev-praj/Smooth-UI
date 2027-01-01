param([switch]$CheckOnly)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$model = 'qwen3.5:4b'
$endpoint = 'http://127.0.0.1:11434'
$download = $null
$transcribing = $false

function Find-Ollama {
    $default = Join-Path $env:LOCALAPPDATA 'Programs\Ollama\ollama.exe'
    if (Test-Path -LiteralPath $default -PathType Leaf) { return $default }
    $command = Get-Command ollama.exe -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    foreach ($entry in Get-OllamaRegistration) {
        if ($entry.InstallLocation) {
            $candidate = Join-Path $entry.InstallLocation 'ollama.exe'
            if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
        }
    }
    # A running copy may have been installed outside the default folder or PATH.
    try {
        $processes = Get-CimInstance Win32_Process -Filter "Name = 'ollama.exe' OR Name = 'ollama app.exe'" -ErrorAction Stop
        foreach ($process in $processes) {
            if ($process.ExecutablePath) {
                $candidate = Join-Path (Split-Path $process.ExecutablePath -Parent) 'ollama.exe'
                if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
            }
        }
    } catch {
        # Process details may be unavailable to a standard user.
    }
    return $null
}

function Get-OllamaRegistration {
    foreach ($root in @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )) {
        if (Test-Path -LiteralPath $root) {
            Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue |
                ForEach-Object { Get-ItemProperty -LiteralPath $_.PSPath -ErrorAction SilentlyContinue } |
                Where-Object { $_.DisplayName -eq 'Ollama' }
        }
    }
}

function Test-OllamaServer {
    try {
        $version = Invoke-RestMethod -Uri "$endpoint/api/version" -TimeoutSec 3
        return [bool]$version.version
    } catch {
        return $false
    }
}

function Test-OllamaModel {
    $tags = Invoke-RestMethod -Uri "$endpoint/api/tags" -TimeoutSec 15
    return [bool]($tags.models | Where-Object { $_.name -eq $model -or $_.model -eq $model } | Select-Object -First 1)
}

try {
    if (-not $CheckOnly) {
        $logDir = Join-Path $env:LOCALAPPDATA 'Smooth'
        New-Item -ItemType Directory -Force -Path $logDir | Out-Null
        Start-Transcript -Path (Join-Path $logDir 'ollama-setup.log') -Force | Out-Null
        $transcribing = $true
    }

    $serverReady = Test-OllamaServer
    $ollama = if ($serverReady) { $null } else { Find-Ollama }
    if ($CheckOnly) {
        if (-not $serverReady) { throw 'Ollama is not running on the local default address.' }
        if (-not (Test-OllamaModel)) { throw "Model $model is not installed." }
        Write-Host "Ollama and $model are available."
        return
    }

    # Leave an existing installation and its models untouched.
    if ($serverReady -or $ollama) {
        Write-Host 'Existing Ollama detected. Skipping Ollama installation.'
    } elseif (@(Get-OllamaRegistration).Count -gt 0) {
        throw 'Ollama is registered as installed, but its executable could not be found. Start or repair the existing installation, then retry.'
    } else {
        Write-Host 'Downloading the official Ollama Windows installer.'
        [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
        $download = Join-Path ([IO.Path]::GetTempPath()) ("OllamaSetup-{0}.exe" -f [guid]::NewGuid())
        Invoke-WebRequest -UseBasicParsing -Uri 'https://ollama.com/download/OllamaSetup.exe' -OutFile $download -TimeoutSec 7200
        $signature = Get-AuthenticodeSignature -LiteralPath $download
        if ($signature.Status -ne 'Valid' -or
            $signature.SignerCertificate.GetNameInfo([System.Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false) -ne 'Ollama Inc.') {
            throw 'The downloaded Ollama installer does not have a valid Ollama Inc. signature.'
        }
        $installer = Start-Process -FilePath $download -ArgumentList @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') -Wait -PassThru
        if ($installer.ExitCode -ne 0) { throw "Ollama setup failed with exit code $($installer.ExitCode)." }
        $ollama = Find-Ollama
        if (-not $ollama) { throw 'Ollama was installed but its executable could not be found.' }
    }

    if (-not $serverReady -and -not (Test-OllamaServer)) {
        if (-not $ollama) { throw 'Ollama executable was not found.' }
        $app = Join-Path (Split-Path $ollama -Parent) 'ollama app.exe'
        $env:OLLAMA_HOST = '127.0.0.1:11434'
        if (Test-Path -LiteralPath $app -PathType Leaf) {
            Start-Process -FilePath $app -WindowStyle Hidden
        } else {
            Start-Process -FilePath $ollama -ArgumentList 'serve' -WindowStyle Hidden
        }
        $ready = $false
        for ($attempt = 0; $attempt -lt 90; $attempt++) {
            if (Test-OllamaServer) { $ready = $true; break }
            Start-Sleep -Seconds 1
        }
        if (-not $ready) { throw 'Ollama did not start on the local default address.' }
    }

    if (Test-OllamaModel) {
        Write-Host "Model $model is already installed. Skipping download."
    } else {
        Write-Host "Downloading $model. This can take several minutes."
        $body = @{ model = $model; stream = $false } | ConvertTo-Json -Compress
        $result = Invoke-RestMethod -Method Post -Uri "$endpoint/api/pull" -ContentType 'application/json' -Body $body -TimeoutSec 7200
        if ($result.status -ne 'success' -or -not (Test-OllamaModel)) {
            throw "Ollama did not finish installing $model."
        }
    }
    Write-Host "Ollama and $model are ready."
} catch {
    Write-Error -ErrorAction Continue $_
    if ($CheckOnly) { throw }
    exit 1
} finally {
    if ($download -and (Test-Path -LiteralPath $download)) {
        Remove-Item -LiteralPath $download -Force -ErrorAction SilentlyContinue
    }
    if ($transcribing) { Stop-Transcript | Out-Null }
}
