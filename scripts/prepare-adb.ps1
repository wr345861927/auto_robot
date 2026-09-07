param([string]$SourceDirectory)
$ErrorActionPreference = 'Stop'
$taskRoot = Split-Path -Parent $PSScriptRoot
$taskDestination = Join-Path $taskRoot 'resources\adb'
New-Item -ItemType Directory -Force -Path $taskDestination | Out-Null
if (!(Test-Path -LiteralPath (Join-Path $taskDestination 'adb.exe'))) {
    if (!$SourceDirectory) {
        $taskCache = Join-Path $taskRoot '.tools\downloads'
        New-Item -ItemType Directory -Force -Path $taskCache | Out-Null
        $taskZip = Join-Path $taskCache 'platform-tools-latest-windows.zip'
        if (!(Test-Path -LiteralPath $taskZip)) {
            Invoke-WebRequest -Uri 'https://dl.google.com/android/repository/platform-tools-latest-windows.zip' -OutFile $taskZip
        }
        Expand-Archive -LiteralPath $taskZip -DestinationPath (Join-Path $taskCache 'adb-35.0.1') -Force
        $SourceDirectory = Join-Path $taskCache 'adb-35.0.1\platform-tools'
    }
    foreach ($taskName in @('adb.exe','AdbWinApi.dll','AdbWinUsbApi.dll','NOTICE.txt','source.properties')) {
        Copy-Item -LiteralPath (Join-Path $SourceDirectory $taskName) -Destination $taskDestination -Force
    }
}
$taskManifest = Join-Path $taskDestination 'manifest.json'
echo "$taskManifest"
if (Test-Path -LiteralPath $taskManifest) {
    $taskExpected = Get-Content -LiteralPath $taskManifest -Raw | ConvertFrom-Json
    foreach ($taskFile in $taskExpected.files) {
        $taskActual = (Get-FileHash -LiteralPath (Join-Path $taskDestination $taskFile.name) -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($taskActual -ne $taskFile.sha256) { throw "ADB checksum mismatch: $($taskFile.name)" }
    }
}
& (Join-Path $taskDestination 'adb.exe') version
if ($LASTEXITCODE -ne 0) { throw 'Bundled ADB cannot start.' }

