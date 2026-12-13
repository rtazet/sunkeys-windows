# SunKeys: notes for information-security staff and administrators

This file is written for the people who have to decide whether SunKeys may run on their machines. It says what the
software does, what it can see, which privileged operations it performs and **where in the code**, and which weaknesses
are known. Everything here was written by the author and has **not been independently audited**. Verify the statements
against the code; the commands in section 9 make that quick. The code is about 2500 lines (tests and scripts included).

Status of the project and what was tested: [../docs/TESTING.md](../docs/TESTING.md).

## 1. What it does in one paragraph

A Windows service (LocalSystem) opens the **USBPcap** capture device of a USB root hub, parses the captured USB
traffic and picks out the "key pressed / released" events of the eleven Sun left-hand keys (HID usages 0x74-0x7E, plus
Power and the media keys). It sends them over a one-way named pipe to a small program running as the logged-on user,
which turns them into keyboard input with `SendInput` according to a configuration file that only administrators can
change. When the registered keyboard is missing, the service shows dialogs to the user (through a third program) and
may update its own configuration.

## 2. Components, privileges, what each may do

| Program | Runs as | May do (by design) | Does NOT do |
|---|---|---|---|
| `sunkeys-service.exe` (`service/`) | LocalSystem, Windows service | Open `\\.\USBPcapN`; read PnP device list; write the log and `sunkeys.conf` in `%ProgramData%\SunKeys`; create the pipe; write to the event log; start `sunkeys-finder.exe` in the user's session; change its own start type (auto/manual) | Open network connections; start any other program; load plugins; read files outside its own directories (it reads only `sunkeys.conf`) |
| `sunkeys-helper.exe` (`helper/`) | The logged-on user, started from `HKLM\...\Run` | Connect to the pipe (read-only); read `sunkeys.conf`; call `SendInput`; write `%LOCALAPPDATA%\SunKeys\helper.log` | Open USB; write the configuration; start programs; use the network |
| `sunkeys-finder.exe` (`finder/`) | The logged-on user (started by the service with the user's token, or by the Start menu shortcut) | Show message boxes; return the answer as exit code; ask the service control manager to **start** the service (`start`) | Read or write any file; read USB; anything with elevated rights |
| `sunkeys-probe.exe` (`probe/`) | Whoever runs it (needs administrator rights for USBPcap) | Diagnostics: lists hubs, prints keys | Not installed as a service, not started by anything; changes nothing |
| `install.ps1` / `uninstall.ps1` (`scripts/`) | Administrator | See section 6 | |

There is **no network code**: no sockets, no HTTP, no `std::net`, no Winsock/WinHTTP features in any `Cargo.toml`.
The programs do not start other programs except as described in this table (no `Command::new`, no `ShellExecute`; the only
process creation is `CreateProcessAsUserW` in `service/src/session.rs`, and it starts `sunkeys-finder.exe` from the service's own directory).
The configuration cannot start programs (unlike the old `usbrawmap` tool, which can).

## 3. What the software can see, and what it keeps

**Important:** USBPcap delivers *all* USB traffic of the captured root hub, so for the lifetime of the service it technically
sees every key pressed on **every USB keyboard on that hub**, not only the Sun keyboard (including text typed on them).
How the code treats it:

* `core/src/usbpcap.rs`, `Parser::record`: takes only boot-protocol keyboard reports (interrupt IN, exactly 8 bytes),
  keeps the previous report of each device in memory (6 bytes per device) to work out "pressed" and "released" and
  emits events.
* `service/src/main.rs`, function `listen`: **drops every event whose HID code has no mapping** (`cfg.map.contains_key`)
  before anything is sent or logged. Ordinary typing never leaves the parser.
* Nothing is written to disk except: the mapped key names when `log_keys = true` (default `false`), and service
  messages. No keystroke buffers, no history.
* While the user answers "keyboard replaced" (`service/src/recover.rs`, function `replaced`) the service listens on
  **all** hubs, but it only counts left-hand key codes; the rest is dropped the same way.
* `sunkeys-probe --all` (diagnostic tool, run by hand) prints ordinary keys too. Do not run it while someone types
  passwords.

Anyone who can read the pipe `\\.\pipe\SunKeys` (every interactive user, section 5) receives the mapped left-hand key
events (a 2-byte message: HID code, pressed/released). That is all the pipe carries.

## 4. Where the privileged operations are

Reading order suggestion: `core/src/usbpcap.rs` -> `service/src/main.rs` -> `service/src/pipe.rs` ->
`helper/src/main.rs` -> `service/src/recover.rs` -> `service/src/session.rs` -> `scripts/install.ps1`.

| Operation | Where |
|---|---|
| Open USBPcap hub (exclusive), set buffer, start capture | `core/src/usbpcap.rs`: `Capture::start` (`DeviceIoControl`) |
| Parse captured packets, filter | `core/src/usbpcap.rs`: `Parser` |
| Enumerate USB devices and their parents (PnP) | `core/src/pnp.rs` |
| Strict configuration parser (the only input from files) | `core/src/config.rs`: `parse` (with unit tests) |
| Service plumbing, log file, event log | `service/src/main.rs` |
| Forward only mapped keys | `service/src/main.rs`: `listen` |
| Create the named pipe with its ACL | `service/src/pipe.rs`: `PIPE_SDDL`, `create_instance` |
| Write `sunkeys.conf` (keys `hub`, `vid_pid` only) via temp file and rename; refuses to write what the parser would reject | `service/src/recover.rs`: `save_config` |
| Manual-start marker file | `service/src/recover.rs`: `MANUAL_FLAG` |
| Change own start type | `service/src/scm.rs`: `set_automatic_start` (needs `SERVICE_CHANGE_CONFIG`, held by SYSTEM) |
| Start a program in the user's session | `service/src/session.rs`: `launch` (`WTSQueryUserToken`, `CreateProcessAsUserW`) |
| Type keys | `helper/src/main.rs`: `send` (`SendInput`), only for events from the pipe, only for keys in the configuration |
| Start the service from the shortcut | `finder/src/main.rs`: `start_service` (`StartServiceW`) |

`unsafe` is used only for Windows API calls (FFI) and for `Send` markers on handle wrappers; see the counts in section 9.

## 5. Trust boundaries and access control

| Asset | Who can write | Who can read | Notes |
|---|---|---|---|
| `%ProgramFiles%\SunKeys\*.exe` | Administrators, SYSTEM (default Program Files ACL, not changed by the installer) | Everyone | The service starts the finder from its own directory. |
| `%ProgramData%\SunKeys` (log, `sunkeys.conf`, `manual-start.flag`) | SYSTEM, Administrators | Users (read, execute) | Set by `icacls` in `install.ps1`, inheritance removed. The log is readable by all users: it contains device IDs and hub numbers, and mapped key names only when `log_keys = true`. |
| Pipe `\\.\pipe\SunKeys` | Only the service writes (outbound pipe) | SYSTEM, Administrators, interactive users (read) | SDDL `D:(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)`: network logons denied, `PIPE_REJECT_REMOTE_CLIENTS` set, `FILE_FLAG_FIRST_PIPE_INSTANCE` (the service fails to start if the name is already taken). |
| Service control | Administrators (full); **all authenticated users may start it** (`(A;;LCRP;;;AU)` added by `install.ps1`) | | Starting an already configured service is the only right granted. Users cannot stop or reconfigure it. |
| Event log source `SunKeys` | the service | Application log readers | |
| `HKLM\...\Run\SunKeysHelper` | Administrators | | Starts the helper at logon. |

Configuration contents determine what the helper types: an administrator can map a left-hand key to any key
combination (for example Win+R followed by letters). That is the intended power of the administrator, and a normal
user cannot change it. The configuration cannot run programs.

## 6. What the scripts change on the machine

`install.ps1` (read it, it is short): copies four `.exe` files to `%ProgramFiles%\SunKeys`; creates and sets the ACL
of `%ProgramData%\SunKeys`; writes the default `sunkeys.conf` if none exists; registers the event log source;
creates the service (LocalSystem, automatic) and failure actions; adds the `(A;;RPLC;;;AU)` entry to the service
security descriptor; creates the Start menu shortcut for all users; adds the `Run` value; starts the service and the
helper. `uninstall.ps1` reverses all of this (the configuration is kept unless `-RemoveData` is given). USBPcap
is neither installed nor removed by these scripts.

## 7. Known weaknesses and limitations (honest list)

1. **Not signed**, neither the programs nor the scripts. Application control (WDAC, AppLocker, Smart App Control)
   needs an allow rule by path or hash, or your own signature. `SHA256SUMS.txt` in the release lists the hashes. Builds
   are not verified to be bit-for-bit reproducible.
2. **The helper does not verify who owns the pipe.** If the service is not running yet and a malicious local process
   creates `\\.\pipe\SunKeys` first, the helper connects to it and will type the key combinations of the configuration
   when told to. The impact is limited to the combinations already in the configuration (default: Ctrl+C/V/Z/X/O/F, F1,
   Alt+Enter, Win+D, Up+Enter, Sleep, volume) in that user's own session, and the service reports error 6 if it finds the
   name taken. A possible fix is to check the server process with `GetNamedPipeServerProcessId`; it is not done.
3. **The service runs as LocalSystem.** It needs SYSTEM for `WTSQueryUserToken` and for the USBPcap device; reducing its
   rights (a restricted token or a virtual service account) was not attempted.
4. **USBPcap itself** is a kernel capture driver with its own risks and licence. The access control of the
   `\\.\USBPcapN` device was not verified by the author: check that ordinary users cannot open it. All of the author's
   tests ran as SYSTEM or as an administrator; opening the device as an ordinary user was not tried.
5. **No integrity protection of the log**; it is plain text, writable only by SYSTEM and administrators.
6. **Limited testing**: unit tests exist only for the configuration parser; the rest was tested by hand in one virtual
   machine (see TESTING.md). No fuzzing of the pcap parser (`core/src/usbpcap.rs`) was done: it handles lengths
   defensively (bounds are checked before slicing), but this is the author's claim to be checked by a reader.
7. The helper types only into the **active console session** and cannot type into elevated windows (UIPI). That is a
   limitation, not a bypass.
8. Dependencies are pinned in `Cargo.lock`; the only third-party crate is `windows-sys` (Microsoft's FFI bindings,
   MIT or Apache-2.0). Cargo downloads it from crates.io at build time: for a closed environment use `cargo vendor` and
   review the vendored copy.

## 8. What a reviewer may decide

* Accept as is, with the program files allowed by hash.
* Accept after you build it yourself from the source (instructions: [README.md](README.md)) and sign the result.
* Reject, for example because of item 3 or 4 in section 7. Any solution for these keys has to read USB traffic below
  the level Windows exposes to applications, so it needs a driver like USBPcap; there is no way around that.

## 9. Quick checks for a reviewer

```sh
# process creation and loading code (expected: only CreateProcessAsUserW in service/src/session.rs)
grep -rn "CreateProcess\|Command::new\|ShellExecute\|LoadLibrary" --include=*.rs .
# network code (expected: nothing)
grep -rniE "TcpStream|UdpSocket|std::net|winsock|winhttp|wininet|reqwest" --include=*.rs --include=Cargo.toml .
# every file write (expected: service log/config/flag, helper log)
grep -rn "fs::write\|fs::rename\|fs::remove_file\|OpenOptions\|File::create" --include=*.rs .
# unsafe blocks (FFI only)
grep -rc "unsafe" --include=*.rs .
# third-party dependencies
cargo tree --target x86_64-pc-windows-gnu --workspace
```

Corrections and findings are welcome as GitHub issues.
