<#
.SYNOPSIS
    Installs or uninstalls Qwikr Browser per-user on Windows 10 and Windows 11.
.DESCRIPTION
    Copies qwikr.exe into %LOCALAPPDATA%\Programs\Qwikr, registers Start Menu & Desktop
    shortcuts with its embedded icon, and registers Windows Apps & Features uninstall metadata.
#>
param(
    [switch]$Build,
    [switch]$Uninstall,
    [switch]$Launch,
    [bool]$DesktopShortcut = $true,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA "Programs\Qwikr")
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$exeDest = Join-Path $InstallDir "qwikr.exe"
$uninstallScriptDest = Join-Path $InstallDir "uninstall.ps1"
$startMenuLnk = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Qwikr.lnk"
$desktopLnk = Join-Path ([Environment]::GetFolderPath("Desktop")) "Qwikr.lnk"
$uninstallReg = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Qwikr"
$clientReg = "HKCU:\Software\Clients\StartMenuInternet\Qwikr"

function Stop-RunningQwikr {
    Get-Process qwikr -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 300
}

if ($Uninstall) {
    Write-Host "=== Uninstalling Qwikr ===" -ForegroundColor Yellow
    Stop-RunningQwikr

    Remove-Item $startMenuLnk -Force -ErrorAction SilentlyContinue
    Remove-Item $desktopLnk -Force -ErrorAction SilentlyContinue
    Remove-Item $uninstallReg -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item $clientReg -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item $InstallDir -Recurse -Force -ErrorAction SilentlyContinue

    Write-Host "Qwikr removed from $InstallDir (user profile data in $env:LOCALAPPDATA\Qwikr was preserved)." -ForegroundColor Green
    exit 0
}

$sourceExe = Join-Path $repoRoot "target\release\qwikr.exe"
if ($Build -or (-not (Test-Path $sourceExe))) {
    Write-Host "Building Qwikr release binary..." -ForegroundColor Cyan
    Push-Location $repoRoot
    try {
        cargo build --release
        if (-not $?) { throw "cargo build --release failed" }
    } finally {
        Pop-Location
    }
}

if (-not (Test-Path $sourceExe)) {
    throw "Release binary not found at $sourceExe. Run with -Build or cargo build --release first."
}

Write-Host "=== Installing Qwikr to $InstallDir ===" -ForegroundColor Cyan
Stop-RunningQwikr

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item $sourceExe $exeDest -Force
Copy-Item $PSCommandPath $uninstallScriptDest -Force

$wsh = New-Object -ComObject WScript.Shell

$sm = $wsh.CreateShortcut($startMenuLnk)
$sm.TargetPath = $exeDest
$sm.WorkingDirectory = $InstallDir
$sm.IconLocation = "$exeDest,0"
$sm.Description = "Qwikr Privacy-First Web Browser"
$sm.Save()

if ($DesktopShortcut) {
    $dk = $wsh.CreateShortcut($desktopLnk)
    $dk.TargetPath = $exeDest
    $dk.WorkingDirectory = $InstallDir
    $dk.IconLocation = "$exeDest,0"
    $dk.Description = "Qwikr Privacy-First Web Browser"
    $dk.Save()
}

# Register in Apps & Features + Start Menu Internet
$fileVer = (Get-Item $exeDest).VersionInfo.ProductVersion
if ([string]::IsNullOrWhiteSpace($fileVer)) { $fileVer = "0.2.0" }
$approxSizeKb = [int][Math]::Ceiling((Get-Item $exeDest).Length / 1KB)

New-Item -Path $uninstallReg -Force | Out-Null
Set-ItemProperty -Path $uninstallReg -Name "DisplayName" -Value "Qwikr"
Set-ItemProperty -Path $uninstallReg -Name "DisplayVersion" -Value $fileVer
Set-ItemProperty -Path $uninstallReg -Name "Publisher" -Value "Qwikr"
Set-ItemProperty -Path $uninstallReg -Name "DisplayIcon" -Value "$exeDest,0"
Set-ItemProperty -Path $uninstallReg -Name "InstallLocation" -Value $InstallDir
Set-ItemProperty -Path $uninstallReg -Name "EstimatedSize" -Type DWord -Value $approxSizeKb
Set-ItemProperty -Path $uninstallReg -Name "NoModify" -Type DWord -Value 1
Set-ItemProperty -Path $uninstallReg -Name "NoRepair" -Type DWord -Value 1
Set-ItemProperty -Path $uninstallReg -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstallScriptDest`" -Uninstall"

New-Item -Path "$clientReg\DefaultIcon" -Force | Out-Null
New-Item -Path "$clientReg\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path $clientReg -Name "(Default)" -Value "Qwikr"
Set-ItemProperty -Path "$clientReg\DefaultIcon" -Name "(Default)" -Value "$exeDest,0"
Set-ItemProperty -Path "$clientReg\shell\open\command" -Name "(Default)" -Value "`"$exeDest`" `"%1`""

# Notify Windows shell so taskbar / Start Menu / Explorer icon caches refresh immediately
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class ShellNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@
[ShellNotify]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)

Write-Host "Installed Qwikr ($fileVer) -> $exeDest" -ForegroundColor Green
Write-Host "Start Menu shortcut: $startMenuLnk"
if ($DesktopShortcut) { Write-Host "Desktop shortcut:    $desktopLnk" }

if ($Launch) {
    Start-Process -FilePath $exeDest
}
