# Development and test environment

How the author builds and tests SunKeys. Nothing here is needed to *use* SunKeys (see [../docs/DEPLOYMENT.md](../docs/DEPLOYMENT.md)).

## Build machine (Linux, Arch)

| Step | Command |
|---|---|
| Install the toolchain (rustup, mingw-w64 gcc, the Windows target; asks for sudo) | `bash dev/install-build-deps.sh` (undo: `bash dev/remove-build-deps.sh`) |
| Build, run the unit tests, make the release package | `bash dev/build-release.sh [--out DIR] [--serve DIR]` |
| Only the parser tests | `cd source && cargo test -p sunkeys-core --target x86_64-unknown-linux-gnu` |
| Only the Windows programs | `cd source && cargo build --release` (target comes from `source/.cargo/config.toml`) |

`build-release.sh` writes `dist/sunkeys-windows-<version>/` and `.zip` (git-ignored), with `SHA256SUMS.txt`, and with `--serve DIR` also
copies the files to the folder that serves the test machine. It never uploads anything. Publishing is a manual step: `git tag`, then
`gh release create vX.Y.Z <zip> <SHA256SUMS.txt>`. Publish the binaries you actually tested: a rebuild has different bytes.

## Test machine

* Windows 11 in VirtualBox on the Linux host. The Sun keyboard is passed to the VM by USB (Devices > USB); on the host the user must be in
  the `vboxusers` group. A second keyboard stays with the host.
* USBPcap 1.5.4.0 installed in the VM (reboot after installing). **Take a snapshot** of the VM after this and use it to go back to a clean
  state (the author's VM has no snapshot recorded in this repository; this is a recommendation).
* The VM (NAT) cannot reach the host's loopback address, so the host serves files on a LAN address:
  `cd <serve folder> && python3 -m http.server 8000 --bind <host LAN address>`.
* In the VM, as administrator: `Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass -Force` then
  `.\vm-update.ps1 -HostUrl http://<host LAN address>:8000` (copy `dev/vm-update.ps1` into the VM once). It stops the service, downloads the
  files, verifies their hashes against `SHA256SUMS.txt` and runs `install.ps1`. Compare the printed hash prefixes with the build output.
* To remove everything in the VM: `uninstall.ps1 -RemoveData`.

## Tips learned the hard way

* **Do not detach the USB keyboard from the VM to simulate "keyboard not found".** VirtualBox can leave a modifier stuck (typed letters came
  out as `^D`, `^K`). Change `vid_pid` in `%ProgramData%\SunKeys\sunkeys.conf` to something that does not exist (for example
  `0430:ffff`), keep a copy of the file first, restart the service, and restore the file afterwards.
* The log times are UTC (`...Z`); the VM shows local time.
* Only one program can capture a USBPcap hub: close `sunkeys-probe`, `usbrawmap`, `USBPcapCMD` and Wireshark before starting the service.
* Pasting commands into the VM with the keyboard can fail while the keyboard is detached: use the mouse (copy/paste in the console).

The manual test list with expected results: [TEST_CHECKLIST.md](TEST_CHECKLIST.md).
