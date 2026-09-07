param([Parameter(Mandatory=$true)][string]$Executable)
$ErrorActionPreference = 'Stop'
$taskExe = (Resolve-Path -LiteralPath $Executable).Path
$taskRoot = Split-Path -Parent $PSScriptRoot
$taskOutput = Join-Path $taskRoot ('artifacts\安装验证记录-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $taskOutput -Force | Out-Null
$taskOldPath = $env:PATH
$taskOldData = $env:AUTO_ROBOT_DATA_DIR
$taskOldPython = $env:AUTO_ROBOT_VISION_PYTHON
$taskOldModels = $env:AUTO_ROBOT_VISION_MODELS
try {
    # Installed binaries must resolve their own bundled runtimes and models.
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $env:AUTO_ROBOT_VISION_PYTHON = $null
    $env:AUTO_ROBOT_VISION_MODELS = $null
    foreach ($taskMode in @('self-check', 'ipc-check')) {
        $env:AUTO_ROBOT_DATA_DIR = Join-Path $taskOutput $taskMode
        New-Item -ItemType Directory -Path $env:AUTO_ROBOT_DATA_DIR -Force | Out-Null
        $taskReport = Join-Path $env:AUTO_ROBOT_DATA_DIR $(if ($taskMode -eq 'ipc-check') { 'ipc-report.json' } else { 'report.json' })
        $taskArgs = "--$taskMode --report `"$taskReport`""
        $taskProcess = Start-Process -FilePath $taskExe -ArgumentList $taskArgs -WorkingDirectory (Split-Path -Parent $taskExe) -WindowStyle Hidden -PassThru
        if (!$taskProcess.WaitForExit(120000)) {
            Stop-Process -Id $taskProcess.Id -ErrorAction SilentlyContinue
            throw "$taskMode timed out. Report directory: $taskOutput"
        }
        $taskProcess.Refresh()
        if (!(Test-Path -LiteralPath $taskReport)) { throw "$taskMode produced no report (exit $($taskProcess.ExitCode))." }
        $taskResult = Get-Content -LiteralPath $taskReport -Raw -Encoding UTF8 | ConvertFrom-Json
        if (!$taskResult.ok -or $taskProcess.ExitCode -ne 0) { throw "$taskMode failed: $(ConvertTo-Json $taskResult -Compress -Depth 8)" }
        Write-Host "$taskMode passed: $taskReport"
    }
    Write-Host "Installed application verified with a system-only PATH: $taskExe"
} finally {
    $env:PATH = $taskOldPath
    $env:AUTO_ROBOT_DATA_DIR = $taskOldData
    $env:AUTO_ROBOT_VISION_PYTHON = $taskOldPython
    $env:AUTO_ROBOT_VISION_MODELS = $taskOldModels
}
