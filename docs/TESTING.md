# What was tested, and what was not

Everything below was checked by hand by the author in **one** environment: a Windows 11 virtual machine (VirtualBox on an
Arch Linux host), with a real **Sun Type 7** (`0430:00a2`) passed through by USB, USBPcap 1.5.4.0. Results are from
logs and screenshots of that machine. Unit tests exist only for the configuration parser.

## Tested (worked as described)

* Windows really ignores the left-hand keys: a console key-reading test showed ordinary keys but nothing for them.
* `sunkeys-probe` sees all eleven left-hand keys with the correct HID codes, on the right USBPcap hub, and `--find`
  finds the keyboard and maps its root hub to the USBPcap hub.
* The service runs as SYSTEM, reads USBPcap, logs to the file and to the event log; stop/start/restart; failure shown
  as service-specific exit code.
* The service + helper type the default mappings; the left-hand keys work in the **US** layout and in the **SunT7RU**
  and **SunT7BY** layouts (reported as "works in all layouts", not tested key by key).
* Automatic start after a reboot (service and helper without any manual action).
* `vid_pid` as a list (`0430:00a2, 0430:0005`).
* "Keyboard not found" dialogs shown in the user's session by the service, in front of other windows:
  * **disconnected** -> service stops without an error, start type becomes manual; the Start menu shortcut starts it
    again and automatic start is restored when the keyboard is found;
  * **replaced** -> left-hand key presses select the hub, the new keyboard's ID and the hub are written to the
    configuration, the hub is released and reopened by the service. This was tested by removing the Type 7 from
    `vid_pid` so that it counted as "new", **not** with a different keyboard model;
  * **cancel** -> service stops with exit code 3, the log has the reason, and the final message box with the reason appears.
* Starting the stopped service from the Start menu shortcut without elevation (an administrator account, started
  without elevation; the service ACL contains the entry for authenticated users).

## NOT tested

* **Sun Type 6 (`0430:0005`) on real hardware.** No device available; the ID is from the USB ID database.
* Oracle-branded or other Sun keyboard models; the assumption that they use vendor ID `0430`.
* Real PCs, domain environments, application-control policies (Smart App Control, WDAC, AppLocker), antivirus reactions to
  unsigned programs.
* A separate **standard (non-administrator) user account**; several USB hubs or several Sun keyboards at once;
  Remote Desktop sessions; fast user switching.
* Silent installation of USBPcap; deployment by SCCM / Intune / GPO.
* Key auto-repeat (deliberately not implemented), elevated windows (not supported).
* Any security testing: no fuzzing of the USB packet parser, no review by a third party.

## An observation that is not a SunKeys problem (as far as known)

In the VirtualBox test machine, disconnecting the USB keyboard from the machine while typing produced a stuck Ctrl
(letters came out as `^D`, `^K`). SunKeys only reacts to events of the left-hand keys and does not type anything else; the
author believes it is VirtualBox's USB detach behaviour, but did not prove it (the test with SunKeys stopped was not done).
For the tests above the "not found" situation was therefore also produced by changing `vid_pid` instead of detaching the keyboard.
