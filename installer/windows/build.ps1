# Genera el MSI de esculpe con WiX (requiere: cargo build --release + WiX tools).
# Uso: powershell -ExecutionPolicy Bypass -File build.ps1 [-ExePath ruta\alt\esculpe.exe]
param(
    [string]$ExePath = "..\..\target\release\esculpe.exe"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot

if (-not (Test-Path $ExePath)) {
    Write-Host "Compilando release..."
    Push-Location $root
    cargo build --release
    Pop-Location
}

# candle + light (WiX v3) o wix build (WiX v4).
if (Get-Command wix -ErrorAction SilentlyContinue) {
    wix build "$PSScriptRoot\esculpe.wxs" -ext WixUIExtension `
        "-dExePath=$ExePath" -o "$root\esculpe-0.1.0.msi"
} else {
    candle "$PSScriptRoot\esculpe.wxs" "-dExePath=$ExePath" -o "$PSScriptRoot\esculpe.wixobj"
    light "$PSScriptRoot\esculpe.wixobj" -ext WixUIExtension -o "$root\esculpe-0.1.0.msi"
}

Write-Host "MSI generado: $root\esculpe-0.1.0.msi (desinstalación desde Panel de control)"