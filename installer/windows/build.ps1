# Genera el MSI de esculpe con WiX v3 o WiX v4+.
# Uso: pwsh -ExecutionPolicy Bypass -File build.ps1 [-ExePath ruta\alt\esculpe.exe]
param(
    [string]$ExePath = ""
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $ExePath = Join-Path $root "target\release\esculpe.exe"
} elseif (-not [System.IO.Path]::IsPathRooted($ExePath)) {
    $ExePath = Join-Path (Get-Location) $ExePath
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    Write-Host "Compilando release..."
    Push-Location $root
    cargo build --release
    Pop-Location
}

$outMsi = Join-Path $root "esculpe-0.1.0.msi"

if (Get-Command wix -ErrorAction SilentlyContinue) {
    wix build (Join-Path $PSScriptRoot "esculpe.v4.wxs") `
        -ext WixToolset.UI.wixext `
        -arch x64 `
        -d "ExePath=$ExePath" `
        -o $outMsi
    if ($LASTEXITCODE -ne 0) {
        throw "wix build falló con código $LASTEXITCODE."
    }
} elseif ((Get-Command candle -ErrorAction SilentlyContinue) -and (Get-Command light -ErrorAction SilentlyContinue)) {
    $obj = Join-Path $PSScriptRoot "esculpe.wixobj"
    candle (Join-Path $PSScriptRoot "esculpe.wxs") -arch x64 "-dExePath=$ExePath" -o $obj
    if ($LASTEXITCODE -ne 0) {
        throw "candle falló con código $LASTEXITCODE."
    }
    light $obj -ext WixUIExtension -o $outMsi
    if ($LASTEXITCODE -ne 0) {
        throw "light falló con código $LASTEXITCODE."
    }
} else {
    throw "No se encontró WiX Toolset (ni 'wix' v4+ ni 'candle'/'light' v3) en PATH."
}

Write-Host "MSI generado: $outMsi (desinstalación desde Configuración / Panel de control)"
