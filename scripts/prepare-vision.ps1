param([string]$PythonPath = 'D:\dev\python-3.13\python.exe')
$ErrorActionPreference = 'Stop'
$projectRoot = [System.IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$venvPython = Join-Path $projectRoot '.venv\Scripts\python.exe'
if (-not (Test-Path -LiteralPath $venvPython)) {
    if (-not (Test-Path -LiteralPath $PythonPath)) { throw "Python 3.11 build interpreter not found: $PythonPath" }
    & $PythonPath -m venv (Join-Path $projectRoot '.venv')
    if ($LASTEXITCODE -ne 0) { throw 'Failed to create vision build environment' }
}
$requirements = Join-Path $projectRoot 'vision\requirements.lock.txt'
if (-not (Test-Path -LiteralPath $requirements)) { $requirements = Join-Path $projectRoot 'vision\requirements.txt' }
& $venvPython -m pip install --disable-pip-version-check -r $requirements
if ($LASTEXITCODE -ne 0) { throw 'Failed to install pinned vision dependencies' }
& $venvPython -m pip check
if ($LASTEXITCODE -ne 0) { throw 'Vision dependency conflict' }
& $venvPython (Join-Path $projectRoot 'vision\prepare_models.py')
if ($LASTEXITCODE -ne 0) { throw 'Failed to prepare offline OCR models' }
Write-Host 'Offline vision models are prepared. Run scripts/build-vision.ps1 to freeze the worker.'
