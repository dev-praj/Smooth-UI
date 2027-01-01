param([string]$PythonExe)
$ErrorActionPreference = 'Stop'
$assistantRoot = $PSScriptRoot
if ($PythonExe) {
    & $PythonExe -m venv (Join-Path $assistantRoot '.venv')
} else {
    & py -3.12 -m venv (Join-Path $assistantRoot '.venv')
}
if ($LASTEXITCODE -ne 0) { throw 'Python 3.12 is required.' }
$assistantPython = Join-Path $assistantRoot '.venv\Scripts\python.exe'
& $assistantPython -m pip install -r (Join-Path $assistantRoot 'requirements.txt')
if ($LASTEXITCODE -ne 0) { throw 'Dependency installation failed.' }
& $assistantPython -c "from openwakeword.utils import download_models; download_models(['hey_jarvis'])"
if ($LASTEXITCODE -ne 0) { throw 'Wake word model installation failed.' }
& $assistantPython -c "from faster_whisper import WhisperModel; WhisperModel('small.en', device='cpu', compute_type='int8')"
if ($LASTEXITCODE -ne 0) { throw 'Speech recognition model installation failed.' }
Write-Host 'Assistant dependencies installed. Ollama must be running with qwen3.5:4b.'
