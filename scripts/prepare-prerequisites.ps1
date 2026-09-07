$ErrorActionPreference = 'Stop'
$taskRoot = Split-Path -Parent $PSScriptRoot
$taskDestination = Join-Path $taskRoot 'resources\prerequisites'
New-Item -ItemType Directory -Force -Path $taskDestination | Out-Null
$taskRuntime = Join-Path $taskDestination 'VC_redist.x64.exe'
if (!(Test-Path -LiteralPath $taskRuntime)) {
    Invoke-WebRequest -Uri 'https://aka.ms/vs/17/release/vc_redist.x64.exe' -OutFile $taskRuntime
}
$taskSignature = Get-AuthenticodeSignature -LiteralPath $taskRuntime
if ($taskSignature.Status -ne 'Valid' -or $taskSignature.SignerCertificate.Subject -notlike '*Microsoft*') {
    throw 'Visual C++ runtime signature validation failed.'
}
@{file='VC_redist.x64.exe';version=(Get-Item -LiteralPath $taskRuntime).VersionInfo.FileVersion;sha256=(Get-FileHash -LiteralPath $taskRuntime -Algorithm SHA256).Hash.ToLowerInvariant();source='https://aka.ms/vs/17/release/vc_redist.x64.exe'} |
    ConvertTo-Json | Set-Content -LiteralPath (Join-Path $taskDestination 'manifest.json') -Encoding utf8

