param([switch]$SkipInstall,[switch]$SkipVision)
. "$PSScriptRoot\environment.ps1"
if (!$SkipInstall) { Invoke-Npm ci }
& "$PSScriptRoot\prepare-adb.ps1"
& "$PSScriptRoot\prepare-prerequisites.ps1"
& "$PSScriptRoot\build-stream.ps1"
if (!$SkipVision) { & "$PSScriptRoot\build-vision.ps1" -Prepare }
Invoke-Npm run typecheck
Invoke-Npm run build
& cargo check --manifest-path src-tauri\Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'Rust check failed.' }
& $script:NodeExe scripts\collect-notices.mjs
if ($LASTEXITCODE -ne 0) { throw 'Collecting third-party notices failed.' }
& $script:NodeExe (Join-Path $script:ProjectRoot 'node_modules\@tauri-apps\cli\tauri.js') build --bundles nsis
if ($LASTEXITCODE -ne 0) { throw "Tauri build failed with exit code $LASTEXITCODE" }
$taskArtifacts = Join-Path $script:ProjectRoot 'artifacts'
New-Item -ItemType Directory -Force -Path $taskArtifacts | Out-Null
Get-ChildItem -LiteralPath 'src-tauri\target\release\bundle\nsis' -Filter '*.exe' |
    Copy-Item -Destination $taskArtifacts -Force
Get-ChildItem -LiteralPath $taskArtifacts -Filter '*.exe' | ForEach-Object {
    Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256
}
