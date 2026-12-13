# SunKeys: Sun Type 6 / Type 7 left-hand keys on Windows

Windows delivers nothing to applications when you press the eleven left-hand keys of a Sun / Oracle keyboard
(Help, Stop, Again, Props, Undo, Front, Copy, Open, Paste, Find, Cut). SunKeys reads those keys at USB level and types
a configurable key combination instead (by default the same as in the old
[usbrawmap](https://github.com/zdimension/usbrawmap) tool: Copy = Ctrl+C, Paste = Ctrl+V, Undo = Ctrl+Z, ...).

It works with **any keyboard layout** (US, Russian, Belarusian, ...) because it does not depend on the layout. Layouts
and left-hand keys are two separate parts. For Windows layouts see
[sun-type7-keyboard-linux](https://github.com/rtazet/sun-type7-keyboard-linux) (releases: `SunT7RU`, `SunT7BY`).

Русская версия: [README_RU.md](README_RU.md).

## Status (read this first)

* Tested in a Windows 11 virtual machine with a real **Sun Type 7** (`0430:00a2`).
  What was tested and what was not: [docs/TESTING.md](docs/TESTING.md).
* **Sun Type 6 (`0430:0005`) is in the defaults but has NOT been tested on real hardware** (no device was available).
  Its USB ID comes from the public USB ID database only.
* Not tested: real corporate PCs and application-control policies (Smart App Control, WDAC, AppLocker). **The programs
  are not code-signed.**
* Version 0.1.0. It is a small personal project, provided as is (MIT licence). Review the code before using it
  on machines you are responsible for: that is what [source/SECURITY_REVIEW.md](source/SECURITY_REVIEW.md) is for.

## What is in this repository

| Path | What it is |
|---|---|
| [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md) | Install, configure, manage, what happens when the keyboard is replaced or disconnected, logs, errors. Also in the release package. |
| [docs/TESTING.md](docs/TESTING.md) | What was verified, how, and what was not. |
| [source/](source/) | The source code (Rust, about 2500 lines including tests and scripts). |
| [source/README.md](source/README.md) | What each file is for, how to build. |
| [source/SECURITY_REVIEW.md](source/SECURITY_REVIEW.md) | Notes for information-security staff and administrators who review the code. |
| [dev/](dev/) | The author's build and test environment: build script, test-VM helper, manual test checklist ([dev/README.md](dev/README.md)). |

The release (Releases page) contains the ready-to-install package: four `.exe` files, `install.ps1`, `uninstall.ps1`,
the deployment guide and `SHA256SUMS.txt`.

## In short

* A Windows service (`sunkeys-service.exe`) reads the keyboard through the **USBPcap** driver (the one Wireshark uses).
  USBPcap is the only thing you have to install besides SunKeys.
* A small per-user program (`sunkeys-helper.exe`, no window) types the mapped keys.
* If the registered keyboard is gone, a dialog asks whether it was disconnected or replaced by another one; for a
  replacement the user presses a left-hand key and the service finds the new keyboard itself.
* Everything goes to a log file and to the Windows event log; a failure also shows a message to the logged-on user.

## Licence

MIT, see [LICENSE](LICENSE). USBPcap is a separate project with its own licence and is not included.
