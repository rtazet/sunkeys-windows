<#
.SYNOPSIS
  Installs SunKeys: a service that watches the Sun left-hand keys and a per-user helper that turns them into key presses.

.DESCRIPTION
  Run from the folder that contains sunkeys-service.exe, sunkeys-helper.exe, sunkeys-finder.exe and sunkeys-probe.exe, as administrator:
    powershell -ExecutionPolicy Bypass -File .\install.ps1
  Running it again updates the installed files and restarts the service.

  What it does:
    - copies the programs to %ProgramFiles%\SunKeys
    - creates %ProgramData%\SunKeys (log + configuration; only administrators can change it)
    - writes a default configuration sunkeys.conf if there is none
    - registers the event log source "SunKeys" in the Application log
    - creates and starts the Windows service "SunKeys" (automatic start, restarted after a crash)
    - makes the helper start at every logon (HKLM Run) and starts it now
    - lets every user START (not stop or change) the service, and adds the Start menu shortcut
      "SunKeys > Start SunKeys" (needed after the user says the keyboard is disconnected: the service
      then stops and starts only by hand)
  Undo everything with uninstall.ps1.
#>
$ErrorActionPreference = 'Stop'

function Fail($msg) { Write-Host "ERROR: $msg" -ForegroundColor Red; exit 1 }

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) { Fail 'Run this script as administrator.' }

$name    = 'SunKeys'
$here    = Split-Path -Parent $MyInvocation.MyCommand.Path
$files   = 'sunkeys-service.exe', 'sunkeys-helper.exe', 'sunkeys-finder.exe', 'sunkeys-probe.exe'
$progDir = Join-Path $env:ProgramFiles 'SunKeys'
$dataDir = Join-Path $env:ProgramData 'SunKeys'
$exe     = Join-Path $progDir 'sunkeys-service.exe'

foreach ($f in $files) {
  if (-not (Test-Path (Join-Path $here $f))) { Fail "$f is not next to install.ps1 ($here)." }
}

# USBPcap is required. The registry key name is a guess, so only warn.
if (-not (Test-Path 'HKLM:\SYSTEM\CurrentControlSet\Services\USBPcap')) {
  Write-Warning 'The USBPcap driver service was not found. Install USBPcap (and reboot if asked) or the service will report that it cannot find any USBPcap hub.'
}

# Stop the helper and an existing service before replacing their files.
Get-Process -Name 'sunkeys-helper', 'sunkeys-finder' -ErrorAction SilentlyContinue | Stop-Process -Force
$svc = Get-Service -Name $name -ErrorAction SilentlyContinue
if ($svc -and $svc.Status -ne 'Stopped') {
  Write-Host 'Stopping the existing service...'
  Stop-Service -Name $name -Force
  $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(20))
}

Write-Host "Copying programs to $progDir"
New-Item -ItemType Directory -Force -Path $progDir | Out-Null
foreach ($f in $files) { Copy-Item -Force (Join-Path $here $f) $progDir }

Write-Host "Preparing $dataDir"
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
# SYSTEM and Administrators: full control; Users: read only.
& icacls.exe $dataDir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F' '*S-1-5-32-545:(OI)(CI)RX' | Out-Null
if ($LASTEXITCODE -ne 0) { Fail "icacls failed on $dataDir (exit code $LASTEXITCODE)." }

$conf = Join-Path $dataDir 'sunkeys.conf'
if (-not (Test-Path $conf)) {
  Write-Host "Writing default configuration $conf"
  & $exe --print-default-config | Set-Content -Path $conf -Encoding Ascii
  if ($LASTEXITCODE -ne 0) { Fail 'sunkeys-service.exe --print-default-config failed.' }
}

if (-not [System.Diagnostics.EventLog]::SourceExists($name)) {
  Write-Host "Registering event log source '$name' (Application log)"
  New-EventLog -LogName Application -Source $name
}

if (-not (Get-Service -Name $name -ErrorAction SilentlyContinue)) {
  Write-Host "Creating service '$name'"
  New-Service -Name $name -BinaryPathName "`"$exe`"" -DisplayName 'SunKeys (Sun left-hand keys)' `
    -Description 'Watches the Sun Type 7 left-hand keys through USBPcap.' -StartupType Automatic | Out-Null
}
# Restart one minute after a crash (not after an ordinary stop or an error the service reports itself).
& sc.exe failure $name reset= 86400 actions= restart/60000/restart/60000 | Out-Null

# Every logged-on user may start the service (right "start" = RP, "query status" = LC for Authenticated Users).
$sd = (& sc.exe sdshow $name | Where-Object { $_ -match '^D:' }) -join ''
if ($sd -and $sd -notmatch ';;;AU\)') {
  $i = $sd.IndexOf('S:')
  $ace = '(A;;RPLC;;;AU)'
  $sd = if ($i -ge 0) { $sd.Insert($i, $ace) } else { $sd + $ace }
  & sc.exe sdset $name $sd | Out-Null
  if ($LASTEXITCODE -ne 0) { Write-Warning "sc sdset failed (exit code $LASTEXITCODE): only administrators will be able to start the service." }
}

# Start menu shortcut for all users: starts the service through sunkeys-finder (no console window).
$menu = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'SunKeys'
New-Item -ItemType Directory -Force -Path $menu | Out-Null
$lnk = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $menu 'Start SunKeys.lnk'))
$lnk.TargetPath = Join-Path $progDir 'sunkeys-finder.exe'
$lnk.Arguments = 'start'
$lnk.Description = 'Start the SunKeys service (Sun left-hand keys)'
$lnk.Save()

Write-Host 'Starting the service...'
try { Start-Service -Name $name } catch { Write-Host "Start failed: $($_.Exception.Message)" -ForegroundColor Yellow }
Start-Sleep -Seconds 2

$helper = Join-Path $progDir 'sunkeys-helper.exe'
Write-Host 'Making the helper start at every logon and starting it now'
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -Name 'SunKeysHelper' -Value "`"$helper`""
Start-Process -FilePath $helper
Start-Sleep -Seconds 2

Write-Host ''
Write-Host '--- service status ---'
& sc.exe query $name
Write-Host '--- last log lines ---'
$log = Join-Path $dataDir 'sunkeys.log'
if (Test-Path $log) { Get-Content $log -Tail 12 } else { Write-Host '(no log yet)' }
Write-Host ''
Write-Host "Log file: $log"
Write-Host "Event log: Event Viewer -> Windows Logs -> Application, source '$name'"
