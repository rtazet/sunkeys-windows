<#
.SYNOPSIS
  Removes the SunKeys service installed by install.ps1.

.DESCRIPTION
  Run as administrator:  powershell -ExecutionPolicy Bypass -File .\uninstall.ps1
  Add -RemoveData to also delete the log and the configuration in %ProgramData%\SunKeys.
  USBPcap is not touched (uninstall it separately if you no longer need it).
#>
param([switch]$RemoveData)
$ErrorActionPreference = 'Stop'

function Fail($msg) { Write-Host "ERROR: $msg" -ForegroundColor Red; exit 1 }

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { Fail 'Run this script as administrator.' }

$name    = 'SunKeys'
$progDir = Join-Path $env:ProgramFiles 'SunKeys'
$dataDir = Join-Path $env:ProgramData 'SunKeys'

Write-Host 'Stopping the helper and removing its autostart...'
Get-Process -Name 'sunkeys-helper', 'sunkeys-finder' -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name 'SunKeysHelper' -ErrorAction SilentlyContinue

$svc = Get-Service -Name $name -ErrorAction SilentlyContinue
if ($svc) {
  if ($svc.Status -ne 'Stopped') {
    Write-Host 'Stopping the service...'
    Stop-Service -Name $name -Force
    $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
  }
  Write-Host 'Deleting the service...'
  & sc.exe delete $name | Out-Null
  if ($LASTEXITCODE -ne 0) { Fail "sc.exe delete failed (exit code $LASTEXITCODE)." }
} else {
  Write-Host 'The service is not installed.'
}

if ([System.Diagnostics.EventLog]::SourceExists($name)) {
  Write-Host "Removing event log source '$name'"
  Remove-EventLog -Source $name
}

$menu = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'SunKeys'
if (Test-Path $menu) { Remove-Item -Recurse -Force $menu }

if (Test-Path $progDir) {
  Write-Host "Removing $progDir"
  Remove-Item -Recurse -Force $progDir
}

if ($RemoveData -and (Test-Path $dataDir)) {
  Write-Host "Removing $dataDir"
  Remove-Item -Recurse -Force $dataDir
} elseif (Test-Path $dataDir) {
  Write-Host "Kept $dataDir (log and configuration). Use -RemoveData to delete it."
}
Write-Host 'Done.'
