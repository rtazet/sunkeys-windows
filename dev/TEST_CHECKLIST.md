# Manual test checklist (test VM, administrator PowerShell)

Run after every change to the service, helper or finder. Mark what was run in the release notes. "Log" is
`Get-Content "$env:ProgramData\SunKeys\sunkeys.log" -Tail 8`.

| # | Test | Steps | Expected |
|---|---|---|---|
| 1 | Install / update | `.\vm-update.ps1 -HostUrl ...` | Hashes match the build output; service `Running`, `Automatic`; log: `keyboard found`, `listening on USBPcap hub N`, `helper connected` |
| 2 | Left-hand keys | In Notepad type text, press Undo, Copy, Paste, Help | Ctrl+Z, Ctrl+C, Ctrl+V, F1 take effect. Repeat with the US layout and with SunT7RU / SunT7BY |
| 3 | Restart | `Restart-Service SunKeys` | Back to Running, helper reconnects (log: `helper connected`) |
| 4 | Reboot | Restart the VM, do not start anything | Service and helper are running, keys work |
| 5 | Not found: disconnected | Set `vid_pid = 0430:ffff` (keep a copy), `Restart-Service SunKeys`; in the dialog press **No** | Service `Stopped`, `Manual`; log: `the user said the keyboard is disconnected`. Restore the file; **Start menu > SunKeys > Start SunKeys** (not elevated) -> `Running`, `Automatic`; log: `automatic start of the service is restored` |
| 6 | Not found: replaced | `vid_pid = 0430:0005` only, restart; press **Yes**, press a left-hand key 3 times | Window closes, a message about the registered keyboard appears; config has `vid_pid = 0430:0005, 0430:00a2` and `hub = N`; service Running |
| 7 | Not found: cancel | `vid_pid = 0430:ffff`, restart; press **Cancel** | Message "SunKeys has stopped: ..." appears; `sc.exe query SunKeys` shows `SERVICE_EXIT_CODE : 3`; log: ERROR code 3 |
| 8 | Dialog in front | In tests 5-7 | The dialog is on top of the PowerShell window |
| 9 | Bad configuration | Put `bogus = 1` in the config, start the service | Stops with exit code 1; the log names the line; a message box appears |
| 10 | No USBPcap hub (optional) | Run in a machine without USBPcap | Exit code 2 with the reason |
| 11 | Uninstall | `.\uninstall.ps1` | Service, Run value, shortcut, program folder gone; configuration kept (without `-RemoveData`) |

Restore the configuration after tests 5-9 (`Copy-Item "$c.bak" $c -Force`), and remember that tests 5-7 stop the service.

Not covered by this list (see ../docs/TESTING.md): Sun Type 6 hardware, other keyboard models, a standard (non-admin) user account,
corporate application-control policies, several hubs.
