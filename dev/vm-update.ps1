<#
.SYNOPSIS
  Test machine helper: downloads the SunKeys files from the development PC, verifies them and runs install.ps1.

.DESCRIPTION
  On the development PC: bash dev/build-release.sh --serve <folder>, then in that folder
    python3 -m http.server 8000 --bind <the PC's address that the VM can reach>
  (a VirtualBox NAT guest cannot reach the host's loopback address).
  In the test machine, PowerShell as administrator:
    Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force
    .\vm-update.ps1 -HostUrl http://<address>:8000
  Stops the service and the helper, downloads sunkeys-*.exe, install.ps1, uninstall.ps1 and SHA256SUMS.txt into
  %TEMP%\sunkeys-update, compares the SHA-256 hashes, then runs install.ps1 (which keeps the configuration).
  Prints the first 12 characters of each hash, to compare with the build output.
#>
param([Parameter(Mandatory)][string]$HostUrl)
$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { Write-Host 'ERROR: run this script as administrator.' -ForegroundColor Red; exit 1 }

$dir = Join-Path $env:TEMP 'sunkeys-update'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$files = 'sunkeys-service.exe', 'sunkeys-helper.exe', 'sunkeys-finder.exe', 'sunkeys-probe.exe', 'install.ps1', 'uninstall.ps1', 'SHA256SUMS.txt'

Stop-Service SunKeys -ErrorAction SilentlyContinue
Get-Process -Name 'sunkeys-helper', 'sunkeys-finder' -ErrorAction SilentlyContinue | Stop-Process -Force

foreach ($f in $files) {
  Invoke-WebRequest -UseBasicParsing "$($HostUrl.TrimEnd('/'))/$f" -OutFile (Join-Path $dir $f)
}

$bad = $false
foreach ($line in Get-Content (Join-Path $dir 'SHA256SUMS.txt')) {
  $hash, $file = $line -split '\s+', 2
  $file = $file.TrimStart('*').Trim()
  $actual = (Get-FileHash (Join-Path $dir $file)).Hash.ToLower()
  if ($actual -eq $hash) { '{0}  {1}' -f $actual.Substring(0, 12), $file }
  else { Write-Host ("MISMATCH {0}: expected {1}, got {2}" -f $file, $hash.Substring(0, 12), $actual.Substring(0, 12)) -ForegroundColor Red; $bad = $true }
}
if ($bad) { Write-Host 'ERROR: files do not match SHA256SUMS.txt; not installing.' -ForegroundColor Red; exit 1 }

& (Join-Path $dir 'install.ps1')
