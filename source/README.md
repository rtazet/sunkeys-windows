# SunKeys source code: what is what

Rust workspace, five programs and one library, about 2500 lines including tests and the two PowerShell scripts.
The only third-party crate is `windows-sys` (Microsoft's bindings for the Windows API). For the security view
see [SECURITY_REVIEW.md](SECURITY_REVIEW.md); for installation and administration see [../docs/DEPLOYMENT.md](../docs/DEPLOYMENT.md).

## Why it is built this way

* Windows gives applications nothing when a Sun left-hand key is pressed, so the keys must be read from the USB bus.
  That is done through the **USBPcap** capture driver (`core/src/usbpcap.rs`).
* Reading USB needs high rights and must survive logoff, so it is a **service** (`service/`). A service has no desktop
  and cannot type into the user's session, so a small **helper** per user types the keys (`helper/`); the two talk over a
  one-way named pipe.
* The keyboard can be unplugged or replaced; the service must not just die silently. It asks the user through a third
  program, the **finder** (`finder/`), which runs in the user's session.
* Plain text configuration, strict parser, every failure logged to a file and to the event log: the point is that an
  administrator can read and check everything.

## Layout

| Path | What it is for |
|---|---|
| `core/` (`sunkeys-core`, library) | Code shared by the programs. |
| `core/src/lib.rs` | Constants (service name, pipe name, finder exit codes), names of the left-hand keys, error type. |
| `core/src/usbpcap.rs` | Finds USBPcap hubs; opens a hub exclusively; turns the captured pcap stream into key press/release events (`Parser`). `Canceller` lets another thread stop a blocked read. |
| `core/src/pnp.rs` | Finds USB devices by `VID:PID` through Plug and Play and says which root hub they hang under; matches it to a USBPcap hub. |
| `core/src/config.rs` | The configuration: defaults, strict parser, `set_value` for the service to update `hub` / `vid_pid`. Has the only unit tests. |
| `service/` (`sunkeys-service.exe`) | The Windows service. |
| `service/src/main.rs` | Service plumbing (start/stop/status), log file, event log, the main loop: check the keyboard, listen on the hub, forward mapped keys. |
| `service/src/pipe.rs` | The named pipe server (one-way, access list, one writer thread per helper so a stuck helper cannot block the service). |
| `service/src/recover.rs` | What happens when the keyboard is not found: wait for a user, ask, handle "disconnected" / "replaced", write the configuration. |
| `service/src/session.rs` | Starts `sunkeys-finder.exe` in the logged-on user's session. |
| `service/src/scm.rs` | Switches the service itself between automatic and manual start. |
| `helper/` (`sunkeys-helper.exe`) | Per-user program without a window: receives events from the pipe and types the mapped keys with `SendInput`. |
| `finder/` (`sunkeys-finder.exe`) | Text dialogs ("keyboard lost", "press a left-hand key", messages) and the "Start SunKeys" action. |
| `probe/` (`sunkeys-probe.exe`) | Diagnostic tool for administrators; changes nothing. |
| `scripts/install.ps1`, `uninstall.ps1` | Installer and remover. |
| `Cargo.lock` | Pinned dependency versions. |
| `.cargo/config.toml` | Default build target: `x86_64-pc-windows-gnu`. |

## Build

The author builds on Linux (Arch), cross-compiling for 64-bit Windows:

```sh
rustup target add x86_64-pc-windows-gnu          # plus the mingw-w64 gcc toolchain from your distribution
cargo build --release                            # target is set in .cargo/config.toml
# results: target/x86_64-pc-windows-gnu/release/sunkeys-{service,helper,finder,probe}.exe
cargo test -p sunkeys-core --target x86_64-unknown-linux-gnu   # configuration parser tests, run natively
```

Release used: Rust 1.100.1 with the `x86_64-pc-windows-gnu` target and GCC (mingw-w64) 16.2.0. The programs depend only on system DLLs
(`kernel32`, `advapi32`, `user32`, `cfgmgr32`, the Universal CRT and similar): no Visual C++ redistributable is needed.
Release profile: `opt-level = "s"`, LTO, stripped. Builds are not reproducible bit for bit: a rebuild in a different directory gives different bytes
(checked: the build embeds paths), so compare behaviour, not hashes, when you rebuild. The release ships the exact binaries that were tested. An MSVC build on Windows (`x86_64-pc-windows-msvc`) should also work but was
not tried.

## Conventions in the code

* Windows API calls are the only `unsafe`; each is wrapped so that handles are closed by `Drop`.
* Every failure path ends in `fail(code, message)` in the service: the message goes to the log and to the event log, and
  the exit code is visible to `sc query` (see the table in the deployment guide).
* Messages and comments are in English.
