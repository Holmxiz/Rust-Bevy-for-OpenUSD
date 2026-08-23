param(
    [string]$Source = "assets\source\Go2\usd\configuration\go2_description_physics.usd",
    [string]$Output = "assets\generated\go2.bevyusd",
    [string]$OpenUsdRoot = $env:OPENUSD_ROOT,
    [string]$CargoExecutable = "",
    [switch]$SkipImport
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot
if ($OpenUsdRoot) {
    $openUsdPython = Join-Path $OpenUsdRoot "lib\python"
    $openUsdBin = Join-Path $OpenUsdRoot "bin"
    $openUsdLib = Join-Path $OpenUsdRoot "lib"
    if (-not (Test-Path -LiteralPath $openUsdPython)) {
        throw "OpenUSD Python bindings were not found at $openUsdPython"
    }
    $env:PYTHONPATH = $openUsdPython
    $env:PATH = "$openUsdBin;$openUsdLib;$env:PATH"
}

if (-not $CargoExecutable) {
    $cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cargoCommand) {
        $CargoExecutable = $cargoCommand.Source
    }
    else {
        $userProfile = [Environment]::GetFolderPath("UserProfile")
        $CargoExecutable = Join-Path $userProfile ".cargo\bin\cargo.exe"
    }
}
if (-not (Test-Path -LiteralPath $CargoExecutable)) {
    throw "Cargo executable was not found at $CargoExecutable"
}

Push-Location $projectRoot
try {
    if (-not $SkipImport) {
        if (-not (Test-Path -LiteralPath $Source)) {
            throw "USD source was not found at $Source. Run: python tools/download_model.py"
        }
        python tools\import_usd.py $Source $Output --strict
        if ($LASTEXITCODE -ne 0) {
            throw "USD strict import diagnostics failed with exit code $LASTEXITCODE"
        }
    }

    python -m unittest tools/test_import_usd.py -v
    if ($LASTEXITCODE -ne 0) {
        throw "Python diagnostics tests failed with exit code $LASTEXITCODE"
    }

    & $CargoExecutable fmt -- --check
    if ($LASTEXITCODE -ne 0) {
        throw "Rust formatting check failed with exit code $LASTEXITCODE"
    }

    & $CargoExecutable test --offline
    if ($LASTEXITCODE -ne 0) {
        throw "Rust tests failed with exit code $LASTEXITCODE"
    }

    Write-Host "All USD import and runtime diagnostics checks passed."
}
finally {
    Pop-Location
}
