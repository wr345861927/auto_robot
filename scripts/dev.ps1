param([switch]$SkipInstall)
. "$PSScriptRoot\environment.ps1"
if (!$SkipInstall) { Invoke-Npm ci }
& "$PSScriptRoot\prepare-adb.ps1"
if (!(Test-Path -LiteralPath 'src-tauri\binaries\vision-worker-x86_64-pc-windows-msvc.exe')) {
    & "$PSScriptRoot\build-vision.ps1" -Prepare
}
if (Test-Path -LiteralPath '.venv\Scripts\python.exe') {
    $env:AUTO_ROBOT_VISION_PYTHON = (Resolve-Path -LiteralPath '.venv\Scripts\python.exe').Path
}
& $script:NodeExe (Join-Path $script:ProjectRoot 'node_modules\@tauri-apps\cli\tauri.js') dev
if ($LASTEXITCODE -ne 0) { throw "Tauri dev failed with exit code $LASTEXITCODE" }
