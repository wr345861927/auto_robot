param([switch]$Prepare)
$ErrorActionPreference = 'Stop'
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$venvPython = Join-Path $projectRoot '.venv\Scripts\python.exe'
$manifest = Join-Path $projectRoot 'resources\vision\models\manifest.json'
if ($Prepare -or -not (Test-Path -LiteralPath $venvPython) -or -not (Test-Path -LiteralPath $manifest)) {
    & (Join-Path $PSScriptRoot 'prepare-vision.ps1')
}
if (-not (Test-Path -LiteralPath $venvPython)) { throw 'Run scripts/prepare-vision.ps1 first' }
if (-not (Test-Path -LiteralPath $manifest)) { throw 'Offline model manifest missing; run scripts/prepare-vision.ps1' }
$distribution = Join-Path $projectRoot 'vision\dist'
& $venvPython -m PyInstaller --noconfirm --distpath $distribution --workpath (Join-Path $projectRoot 'vision\build') (Join-Path $projectRoot 'vision\worker.spec')
if ($LASTEXITCODE -ne 0) { throw 'Failed to freeze vision worker' }
$frozenRoot = Join-Path $distribution 'vision-worker'
$frozenExe = Join-Path $frozenRoot 'vision-worker-x86_64-pc-windows-msvc.exe'
$frozenSupport = Join-Path $frozenRoot 'vision'
if (-not (Test-Path -LiteralPath $frozenExe) -or -not (Test-Path -LiteralPath (Join-Path $frozenSupport 'models\manifest.json'))) {
    throw 'Frozen vision bundle is incomplete'
}
$supportDestination = [System.IO.Path]::GetFullPath((Join-Path $projectRoot 'resources\vision'))
$expectedDestination = [System.IO.Path]::GetFullPath((Join-Path $projectRoot 'resources\vision'))
if ($supportDestination -ne $expectedDestination -or -not $supportDestination.StartsWith($projectRoot + [System.IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw 'Refusing to replace support files outside the project resources directory'
}
# Replace only this generated directory after the complete new snapshot exists.
if (Test-Path -LiteralPath $supportDestination) { Remove-Item -LiteralPath $supportDestination -Recurse -Force }
Copy-Item -LiteralPath $frozenSupport -Destination $supportDestination -Recurse
$binaryDirectory = Join-Path $projectRoot 'src-tauri\binaries'
New-Item -ItemType Directory -Path $binaryDirectory -Force | Out-Null
Copy-Item -LiteralPath $frozenExe -Destination (Join-Path $binaryDirectory 'vision-worker-x86_64-pc-windows-msvc.exe') -Force
Write-Host 'Built vision worker and support directory. Tauri must map resources/vision to vision/ beside the executable.'
