# SunKeys: deployment and administration guide

Version 0.1.0. For the overview and the status of the project (what is and is not tested) see the
[README](../README.md). **Sun Type 6 is not tested on real hardware; Sun Type 7 is.**

## 1. Requirements

* Windows 10 / 11, 64-bit. (Tested: Windows 11 in a virtual machine.)
* Administrator rights for the installation.
* The **USBPcap** driver, <https://desowin.org/usbpcap/> (tested: 1.5.4.0). It is a separate project with its own licence;
  SunKeys does not include it. Install it first and reboot if its installer asks to.
* A Sun / Oracle Type 7 keyboard (`0430:00a2`) or Type 6 (`0430:0005`, untested).
* Nothing else: the SunKeys programs use only components that ship with Windows (no Visual C++ redistributable, no .NET).

## 2. What is in the package

| File | Purpose |
|---|---|
| `sunkeys-service.exe` | The Windows service. Reads the keyboard, writes logs, reacts when the keyboard is missing. |
| `sunkeys-helper.exe` | Per-user program without a window: types the mapped keys. Started at every logon. |
| `sunkeys-finder.exe` | Dialogs shown by the service (keyboard lost / replaced, errors) and the "Start SunKeys" shortcut target. |
| `sunkeys-probe.exe` | Diagnostic tool for administrators (lists USBPcap hubs, shows left-hand keys, finds the keyboard). |
| `install.ps1`, `uninstall.ps1` | Installer and remover. |
| `SHA256SUMS.txt` | Checksums of the files. Verify them: `Get-FileHash .\*.exe` and compare. |

## 3. Install

1. Install USBPcap (reboot if asked).
2. Unpack the package into any folder, open **PowerShell as administrator** in it and run:

   ```powershell
   Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force   # only for this window
   .\install.ps1
   ```

   The scripts are not signed, so the execution policy has to be relaxed for that one window. Read `install.ps1` first;
   it is short and commented.

What `install.ps1` does (and nothing else):

1. Copies the four `.exe` files to `%ProgramFiles%\SunKeys` (default ACL: only administrators can write).
2. Creates `%ProgramData%\SunKeys` for the log and the configuration and sets its ACL: SYSTEM and Administrators full
   control, Users read-only.
3. Writes the default `sunkeys.conf` there if none exists (an existing one is never overwritten).
4. Registers the event log source `SunKeys` in the Application log.
5. Creates the service `SunKeys` (LocalSystem, automatic start) and configures a restart one minute after a crash.
6. Adds the right to **start** (not stop, not change) the service for all authenticated users, so that an ordinary user can
   use the Start menu shortcut after the service has stopped itself (section 6).
7. Creates the shortcut **Start menu > SunKeys > Start SunKeys** for all users.
8. Adds the value `SunKeysHelper` to `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run` so that the helper starts at
   every logon, then starts the service and the helper.

At the end it prints the service status and the last log lines. A healthy start looks like:

```
INFO  keyboard found (0430:00a2, 0430:0005); USBPcap hub(s): [1]
INFO  listening on USBPcap hub 1; key events go to the helpers on the pipe
INFO  helper connected (1 connected)
```

Quick check: press **Undo** in Notepad after typing some text; Ctrl+Z is sent.

**Update:** run `install.ps1` again from the new package (it stops the service and the helper, replaces the files and
keeps the configuration). **Remove:** `uninstall.ps1` (add `-RemoveData` to also delete the log and the configuration).
USBPcap is not removed; uninstall it separately if you do not need it.

## 4. Default key mappings

| Key | Sends | | Key | Sends |
|---|---|---|---|---|
| Open | Ctrl+O | | Copy | Ctrl+C |
| Help | F1 | | Paste | Ctrl+V |
| Props | Alt+Enter | | Find | Ctrl+F |
| Front | Win+D | | Cut | Ctrl+X |
| Stop | Ctrl+C | | Undo | Ctrl+Z |
| Again | Up, Enter | | Power | Sleep |

Mute, Volume Up and Volume Down are sent as the Windows media keys. These are the same defaults as the base
configuration of `usbrawmap`. There is no auto-repeat: a held key acts once (deliberate).

## 5. Configuration

`%ProgramData%\SunKeys\sunkeys.conf`, one `name = value` per line, `#` starts a comment. Only administrators can edit it.
**Restart the service after editing** (`Restart-Service SunKeys`): the service reads the file at start, and the helper
reloads it when it reconnects to the service.

```
vid_pid  = 0430:00a2, 0430:0005   # keyboards to look for: Sun Type 7, Sun Type 6
hub      = 1                      # USBPcap hub; the service writes it itself
log_keys = false                  # true: log every mapped key press (diagnostics only)
undo     = CONTROL, Z             # keys pressed together in this order, released in reverse; 'off' disables the key
```

Setting names for keys: `open help props front stop again undo cut copy paste find sleep mute volume_up volume_down`.
Key names: letters, digits, `F1`-`F24`, `CONTROL`, `SHIFT`, `MENU` (Alt), `LWIN`, `RWIN`, `RETURN`, `ESCAPE`, `TAB`, `SPACE`,
`BACK`, `DELETE`, `INSERT`, `HOME`, `END`, `PRIOR` (Page Up), `NEXT` (Page Down), `UP`, `DOWN`, `LEFT`, `RIGHT`, `SLEEP`,
`VOLUME_MUTE`, `VOLUME_UP`, `VOLUME_DOWN`. The configuration cannot start programs (this is deliberate, unlike `usbrawmap`).

The parser is strict: an unknown setting, key name or value stops the service with the line number in the log.

## 6. When the keyboard is not found

Every time the service starts it checks that a keyboard from `vid_pid` is connected. If none is:

1. If nobody is logged on, the service waits for a logon (and keeps looking for the keyboard; if it appears, work continues).
2. A dialog is shown to the logged-on user: **"Has it been replaced with another Sun / Oracle / Fujitsu keyboard?"**

| Answer | What happens |
|---|---|
| **No** (only disconnected) | The service stops cleanly and switches itself to **manual start**, so it does not ask at every boot. Start it later with **Start menu > SunKeys > Start SunKeys** (works for ordinary users). When the keyboard is found, automatic start is restored. |
| **Yes** (replaced) | A window asks to press the left-hand keys several times. The service listens on all USBPcap hubs; the hub that delivers 3 left-hand key presses is saved to the configuration (`hub`), together with the new keyboard's `VID:PID`. There is no timer; closing the window gives up. |
| **Cancel** / window closed | The service stops with an error (exit code 3), and a message with the reason is shown. It will ask again at the next start. |

How the new keyboard's `VID:PID` is found: it is the single device with vendor ID `0430` on that hub that is not yet
in `vid_pid`. `0430` is certain for Sun Type 6 / 7; for other Sun / Oracle models it is an **assumption**. If the ID cannot
be determined (none or several candidates) the service says so and you add the ID to `vid_pid` by hand
(`sunkeys-probe --list` and `--find` help).

If the keyboard is found but on another USB hub than in the configuration (another port), the service just follows it and
updates `hub`.

Stop the service by hand at any time with `Stop-Service SunKeys`.

## 7. Logs, event log, error codes

Nobody should have to read logs to learn that something is wrong, so every failure is reported three ways:

* a message box for the logged-on user (when somebody is logged on),
* `%ProgramData%\SunKeys\sunkeys.log` (rotated at 1 MB to `sunkeys.log.1`; the helper has its own
  `%LOCALAPPDATA%\SunKeys\helper.log`),
* the Windows **Application** event log, source `SunKeys`.

The service never exits silently. `sc.exe query SunKeys` shows `SERVICE_EXIT_CODE`; the event ID of a failure is 2000 + code.

| Code | Meaning | What to do |
|---|---|---|
| 1 | Configuration error (line number in the log) | Fix `sunkeys.conf`, start the service. |
| 2 | No USBPcap hub found | Install USBPcap; reboot if the installer asked. |
| 3 | Keyboard not found / the question was not answered | Connect the keyboard and start the service, or answer the question. |
| 4 | Keyboard found, but its root hub has no USBPcap hub | Run `sunkeys-probe --list`; report it as an issue. |
| 5 | Cannot capture the hub (often another program holds it: usbrawmap, USBPcapCMD, Wireshark) | Close that program. |
| 6 | Cannot create the pipe to the helper | Another program uses the name `\\.\pipe\SunKeys`; see the log. |

Event IDs: 1000 service started, 1001 service stopped, 1500 warning.

## 8. Troubleshooting

| Symptom | Check |
|---|---|
| Left-hand keys do nothing | `Get-Service SunKeys` is Running? `Get-Process sunkeys-helper` exists? The log says `helper connected`? With `log_keys = true` every mapped press appears in the log: if it does but nothing is typed, look at the helper log; if it does not, the service does not see the keyboard. |
| Works in Notepad, not in some window | The helper is not elevated and cannot type into windows running as administrator (Windows UIPI). |
| `error 2`, `no USBPcap hubs` | USBPcap is not installed or needs a reboot. |
| Keys stopped after another capture tool was used | Only one program can capture a USBPcap hub: close the other one, `Restart-Service SunKeys`. |
| Remote Desktop session | Only the console session is served; remote sessions are not. |

Diagnostics for administrators: `sunkeys-probe --list` (hubs), `--find 0430:00a2` (where the keyboard is), `--all`
(show every key seen on every hub; this shows the keys of ALL keyboards on the hub, run it only for testing).

## 9. Notes for mass deployment (not tested)

The installer is a plain PowerShell script that needs administrator rights and an interactive-free run, so it should work from
a software-distribution tool (SCCM, Intune, GPO startup script) running as SYSTEM after USBPcap is installed. This was **not
tested**; neither was a silent installation of USBPcap. Application-control policies (WDAC, AppLocker, Smart App Control)
will block the unsigned programs unless you allow them by path or hash (`SHA256SUMS.txt`) or sign them yourself.
