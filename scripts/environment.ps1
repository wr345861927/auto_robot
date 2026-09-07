$ErrorActionPreference = 'Stop'
$script:ProjectRoot = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $script:ProjectRoot

if ($env:AUTO_ROBOT_NODE) {
    $script:NodeExe = $env:AUTO_ROBOT_NODE
} else {
    $script:NodeExe = (Get-Command node -ErrorAction Stop).Source
}
$taskNodeMajor = [int]((& $script:NodeExe --version).TrimStart('v').Split('.')[0])
if ($taskNodeMajor -lt 22) { throw 'Node.js 22+ is required. Set AUTO_ROBOT_NODE to a modern node.exe.' }
$env:PATH = "$(Split-Path -Parent $script:NodeExe);$env:PATH"
$taskNpmCommand = Get-Command npm.cmd -ErrorAction Stop
$script:NpmCli = Join-Path (Split-Path -Parent $taskNpmCommand.Source) 'node_modules\npm\bin\npm-cli.js'
if (!(Test-Path -LiteralPath $script:NpmCli)) { throw 'npm CLI not found beside npm.cmd.' }
if (Test-Path -LiteralPath (Join-Path $script:ProjectRoot '.tools\cargo\bin\cargo.exe')) {
    $env:CARGO_HOME = Join-Path $script:ProjectRoot '.tools\cargo'
    $env:RUSTUP_HOME = Join-Path $script:ProjectRoot '.tools\rustup'
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
function Invoke-Npm {
    & $script:NodeExe $script:NpmCli @args
    if ($LASTEXITCODE -ne 0) { throw "npm failed with exit code $LASTEXITCODE" }
}

