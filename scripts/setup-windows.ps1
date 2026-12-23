<#
.SYNOPSIS
    Bootstraps Windows 10/11 Rust development prerequisites for Qwikr.
.DESCRIPTION
    Configures RUSTUP_HOME and CARGO_HOME on a chosen drive (default R:\) so C:\ is not
    filled by toolchains or build caches, and checks for MSVC Build Tools and optional Servo deps.
#>
param(
    [string]$ToolDrive = "R",
    [switch]$InstallRustup,
    [switch]$InstallMsvc,
    [switch]$InstallServoDeps
)

$ErrorActionPreference = "Stop"
$rustRoot = "${ToolDrive}:\Rust"
$rustupHome = Join-Path $rustRoot ".rustup"
$cargoHome = Join-Path $rustRoot ".cargo"

Write-Host "=== Qwikr Windows 10/11 Setup ===" -ForegroundColor Cyan
Write-Host "Toolchain root: $rustRoot"

New-Item -ItemType Directory -Force -Path $rustupHome, $cargoHome | Out-Null
[Environment]::SetEnvironmentVariable("RUSTUP_HOME", $rustupHome, "User")
[Environment]::SetEnvironmentVariable("CARGO_HOME", $cargoHome, "User")
$env:RUSTUP_HOME = $rustupHome
$env:CARGO_HOME = $cargoHome

$cargoBin = Join-Path $cargoHome "bin"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$cargoBin*") {
    [Environment]::SetEnvironmentVariable("Path", "$cargoBin;$userPath", "User")
}
$env:Path = "$cargoBin;$env:Path"

if ($InstallRustup) {
    Write-Host "Installing rustup (x86_64-pc-windows-msvc)..." -ForegroundColor Yellow
    winget install --id Rustlang.Rustup -e --source winget
    rustup default stable-x86_64-pc-windows-msvc
}

if ($InstallMsvc) {
    Write-Host "Installing Visual Studio 2022 Build Tools (VC++ x64 + Windows 11 SDK)..." -ForegroundColor Yellow
    winget install --id Microsoft.VisualStudio.2022.BuildTools --source winget --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
}

if ($InstallServoDeps) {
    Write-Host "Installing optional Servo native dependencies (LLVM, CMake, Ninja)..." -ForegroundColor Yellow
    winget install --id LLVM.LLVM -e --source winget
    winget install --id Kitware.CMake -e --source winget
    winget install --id Ninja-build.Ninja -e --source winget
    Write-Host "Note: For Servo media playback, also install GStreamer MSVC x86_64 runtime + devel packages." -ForegroundColor DarkYellow
}

Write-Host "`nDone. Open a new terminal and run: cargo test --workspace" -ForegroundColor Green
