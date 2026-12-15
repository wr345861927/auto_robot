param([switch]$SkipInstall)
. "$PSScriptRoot\environment.ps1"
if (!$SkipInstall) { Invoke-Npm ci }
& "$PSScriptRoot\prepare-adb.ps1"
$visionHelper = Get-Item -LiteralPath 'src-tauri\binaries\vision-worker-x86_64-pc-windows-msvc.exe' -ErrorAction SilentlyContinue
$visionChanged = Get-Item -Path 'vision\*.py','vision\worker.spec' | Where-Object {
    $visionHelper -and $_.LastWriteTimeUtc -gt $visionHelper.LastWriteTimeUtc
}
if (!$visionHelper -or ($visionChanged -and !(Test-Path -LiteralPath '.venv\Scripts\python.exe'))) {
    & "$PSScriptRoot\build-vision.ps1" -Prepare
}
# The bundled helper must understand the verification protocol after an upgrade.
$streamHelper = Get-Item -LiteralPath 'src-tauri\binaries\stream-worker-x86_64-pc-windows-msvc.exe' -ErrorAction SilentlyContinue
$streamSources = Get-Item -Path 'stream\*.py','stream\worker.spec','stream\requirements.txt','vision\template_matching.py','vision\scale_search.py','vision\stability.py'
$streamChanged = $streamSources | Where-Object {
    $streamHelper -and $_.LastWriteTimeUtc -gt $streamHelper.LastWriteTimeUtc
}
if (!$streamHelper -or $streamChanged -or !(Test-Path -LiteralPath 'resources\stream\scrcpy-server-v3.3.4')) {
    & "$PSScriptRoot\build-stream.ps1"
}
if (Test-Path -LiteralPath '.venv\Scripts\python.exe') {
    $env:AUTO_ROBOT_VISION_PYTHON = (Resolve-Path -LiteralPath '.venv\Scripts\python.exe').Path
}
& $script:NodeExe (Join-Path $script:ProjectRoot 'node_modules\@tauri-apps\cli\tauri.js') dev
if ($LASTEXITCODE -ne 0) { throw "Tauri dev failed with exit code $LASTEXITCODE" }
