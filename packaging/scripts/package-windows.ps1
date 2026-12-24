param(
    [string]$Version = "0.0.10",
    [string]$Arch = "x64",
    [string]$BinPath = ""
)

$ErrorActionPreference = "Stop"
$RootDir = (Resolve-Path "$PSScriptRoot\..\..").Path
if (-not $BinPath) {
    $BinPath = Join-Path $RootDir "target\release\verre-remote.exe"
}
$OutDir = Join-Path $RootDir "dist"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# Portable ZIP
$ZipPath = Join-Path $OutDir "Verre-Remote-$Version-windows-$Arch-portable.zip"
if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
Compress-Archive -Path $BinPath -DestinationPath $ZipPath
Write-Host "Built $ZipPath"

# MSI Installer via WiX CLI
$DotnetTools = Join-Path $env:USERPROFILE ".dotnet\tools"
if (Test-Path $DotnetTools) {
    $env:PATH = "$DotnetTools;$env:PATH"
}
if (-not (Get-Command wix -ErrorAction SilentlyContinue)) {
    Write-Host "Installing WiX Toolset CLI..."
    dotnet tool install --global wix --version 5.0.2
    $env:PATH = "$DotnetTools;$env:PATH"
}

$WxsPath = Join-Path $RootDir "packaging\windows\verre-remote.wxs"
$IconPath = Join-Path $RootDir "packaging\icons\icon.ico"
$MsiPath = Join-Path $OutDir "Verre-Remote-$Version-windows-$Arch.msi"

wix build $WxsPath `
    -arch $Arch `
    -d "ProductVersion=$Version" `
    -d "BinPath=$BinPath" `
    -d "IconPath=$IconPath" `
    -o $MsiPath

Write-Host "Built $MsiPath"
