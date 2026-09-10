param([string]$PythonPath = 'D:\dev\python-3.13\python.exe')
$ErrorActionPreference = 'Stop'
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$streamPython = Join-Path $projectRoot '.venv-stream\Scripts\python.exe'
if (-not (Test-Path -LiteralPath $streamPython)) {
    & $PythonPath -m venv (Join-Path $projectRoot '.venv-stream')
    if ($LASTEXITCODE -ne 0) { throw 'Failed to create stream build environment' }
}
& $streamPython -m pip install --disable-pip-version-check -r (Join-Path $projectRoot 'stream\requirements.txt')
if ($LASTEXITCODE -ne 0) { throw 'Failed to install stream dependencies' }
$streamResources = Join-Path $projectRoot 'resources\stream'
New-Item -ItemType Directory -Force -Path $streamResources | Out-Null
$serverPath = Join-Path $streamResources 'scrcpy-server-v3.3.4'
$serverHash = '8588238c9a5a00aa542906b6ec7e6d5541d9ffb9b5d0f6e1bc0e365e2303079e'
if (-not (Test-Path -LiteralPath $serverPath) -or (Get-FileHash -LiteralPath $serverPath -Algorithm SHA256).Hash -ne $serverHash) {
    Invoke-WebRequest 'https://github.com/Genymobile/scrcpy/releases/download/v3.3.4/scrcpy-server-v3.3.4' -OutFile $serverPath
}
if ((Get-FileHash -LiteralPath $serverPath -Algorithm SHA256).Hash -ne $serverHash) { throw 'scrcpy server checksum mismatch' }
$licensePath = Join-Path $streamResources 'scrcpy-LICENSE'
if (-not (Test-Path -LiteralPath $licensePath)) {
    Invoke-WebRequest 'https://raw.githubusercontent.com/Genymobile/scrcpy/v3.3.4/LICENSE' -OutFile $licensePath
}
$streamLicenseDir = Join-Path $streamResources 'licenses'
New-Item -ItemType Directory -Force -Path $streamLicenseDir | Out-Null
foreach ($licenseName in @('COPYING.LGPLv3', 'COPYING.GPLv3', 'LICENSE.md')) {
    $licenseTarget = Join-Path $streamLicenseDir $licenseName
    if (-not (Test-Path -LiteralPath $licenseTarget)) {
        Invoke-WebRequest "https://raw.githubusercontent.com/FFmpeg/FFmpeg/n8.0/$licenseName" -OutFile $licenseTarget
    }
}
# Use Python single quotes so Windows PowerShell preserves them in native arguments.
& $streamPython -c 'import json,sys; from av._core import library_meta; from pathlib import Path; Path(sys.argv[1]).write_text(json.dumps(library_meta,indent=2),encoding=''utf-8'')' (Join-Path $streamLicenseDir 'ffmpeg-build.json')
if ($LASTEXITCODE -ne 0) { throw 'Failed to record FFmpeg build metadata' }
Copy-Item -LiteralPath (Join-Path $projectRoot 'stream\THIRD_PARTY_NOTICES.md') -Destination $streamResources -Force
& $streamPython -m PyInstaller --noconfirm --distpath (Join-Path $projectRoot 'stream\dist') --workpath (Join-Path $projectRoot 'stream\build') (Join-Path $projectRoot 'stream\worker.spec')
if ($LASTEXITCODE -ne 0) { throw 'Failed to freeze stream helper' }
$frozenRoot = Join-Path $projectRoot 'stream\dist\stream-worker'
$frozenExe = Join-Path $frozenRoot 'stream-worker-x86_64-pc-windows-msvc.exe'
& $frozenExe --self-check
if ($LASTEXITCODE -ne 0) { throw 'Frozen stream transport/decode smoke check failed' }
Copy-Item -Path (Join-Path $frozenRoot 'stream\*') -Destination $streamResources -Recurse -Force
Copy-Item -LiteralPath $serverPath -Destination (Join-Path $frozenRoot 'stream\scrcpy-server-v3.3.4') -Force
New-Item -ItemType Directory -Force -Path (Join-Path $projectRoot 'src-tauri\binaries') | Out-Null
Copy-Item -LiteralPath $frozenExe -Destination (Join-Path $projectRoot 'src-tauri\binaries\stream-worker-x86_64-pc-windows-msvc.exe') -Force
Write-Host 'Built pinned scrcpy server and video decoder with bundled license metadata.'
