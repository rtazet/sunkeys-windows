//! sunkeys-helper: runs in the user's session, receives key events from the SunKeys service on
//! the named pipe and turns them into key presses with SendInput.
//!
//! It has no window. It is started at logon (HKLM ...\Run) and reconnects by itself when the
//! service is restarted. What each key does comes from %ProgramData%\SunKeys\sunkeys.conf
//! (read-only for users). Problems are written to %LOCALAPPDATA%\SunKeys\helper.log.
//!
//! Limitations of this version: no auto-repeat while a key is held; key presses are sent only
//! when this session is the active console session; a helper that is not elevated cannot type
//! into elevated windows (Windows UIPI).

#![windows_subsystem = "windows"]

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sunkeys_core::config::{self, Config};
use sunkeys_core::PIPE_NAME;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile};
use windows_sys::Win32::System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
};

const GENERIC_READ: u32 = 0x8000_0000;
const OPEN_EXISTING: u32 = 3;
const ERROR_ALREADY_EXISTS: u32 = 183;
const RETRY: Duration = Duration::from_secs(3);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("SunKeys").join("helper.log")
}

fn log(msg: &str) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let path = log_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path).map(|m| m.len() > 200_000).unwrap_or(false) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[unix {secs}] {msg}");
    }
}

struct Pipe(HANDLE);
impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn connect() -> Result<Pipe, u32> {
    let name = wide(PIPE_NAME);
    let h = unsafe { CreateFileW(name.as_ptr(), GENERIC_READ, 0, null(), OPEN_EXISTING, 0, null_mut()) };
    if h == INVALID_HANDLE_VALUE {
        Err(unsafe { GetLastError() })
    } else {
        Ok(Pipe(h))
    }
}

/// Read exactly two bytes (one event); None when the pipe is closed or broken.
fn read_event(p: &Pipe) -> Option<[u8; 2]> {
    let mut buf = [0u8; 2];
    let mut have = 0usize;
    while have < 2 {
        let mut got: u32 = 0;
        let ok = unsafe { ReadFile(p.0, buf[have..].as_mut_ptr(), (2 - have) as u32, &mut got, null_mut()) };
        if ok == 0 || got == 0 {
            return None;
        }
        have += got as usize;
    }
    Some(buf)
}

fn load_config() -> Config {
    let path = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("SunKeys")
        .join("sunkeys.conf");
    match fs::read_to_string(&path) {
        Ok(text) => match config::parse(&text) {
            Ok(c) => c,
            Err(e) => {
                log(&format!("{}: {e}; using the built-in defaults", path.display()));
                Config::defaults()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::defaults(),
        Err(e) => {
            log(&format!("cannot read {}: {e}; using the built-in defaults", path.display()));
            Config::defaults()
        }
    }
}

/// True when this process runs in the session that is currently on the console.
fn in_active_session() -> bool {
    let mut mine: u32 = 0;
    unsafe {
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut mine) == 0 {
            return true; // cannot tell: do not block the keys
        }
        mine == WTSGetActiveConsoleSessionId()
    }
}

fn is_extended(vk: u16) -> bool {
    // arrows, Insert/Delete/Home/End/PageUp/PageDown, left and right Windows keys
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C)
}

fn send(vks: impl Iterator<Item = u16>, up: bool) {
    let inputs: Vec<INPUT> = vks
        .map(|vk| {
            let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
            if is_extended(vk) {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: unsafe { MapVirtualKeyW(vk as u32, 0) } as u16,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            }
        })
        .collect();
    if inputs.is_empty() {
        return;
    }
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log(&format!("SendInput sent {sent} of {} events (error {})", inputs.len(), unsafe { GetLastError() }));
    }
}

/// Serve one connection to the service until it closes.
fn serve(pipe: Pipe) {
    let cfg = load_config();
    // Keys whose "down" we sent and whose "up" is still owed: HID usage -> virtual keys.
    let mut held: HashMap<u8, Vec<u16>> = HashMap::new();
    while let Some([code, state]) = read_event(&pipe) {
        if state == 1 {
            if held.contains_key(&code) || !in_active_session() {
                continue;
            }
            if let Some(vks) = cfg.map.get(&code) {
                send(vks.iter().copied(), false);
                held.insert(code, vks.clone());
            }
        } else if let Some(vks) = held.remove(&code) {
            send(vks.into_iter().rev(), true);
        }
    }
    // The service went away: never leave a key stuck down.
    for (_, vks) in held.drain() {
        send(vks.into_iter().rev(), true);
    }
}

fn main() {
    // One helper per session.
    let name = wide(r"Local\SunKeysHelper");
    unsafe {
        let m = CreateMutexW(null(), 0, name.as_ptr());
        if m.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
    }
    log("helper started");
    let mut last_err: Option<u32> = None;
    loop {
        match connect() {
            Ok(pipe) => {
                log("connected to the service");
                last_err = None;
                serve(pipe);
                log("disconnected from the service");
            }
            Err(e) => {
                if last_err != Some(e) {
                    log(&format!("cannot connect to {PIPE_NAME} (error {e}); will keep trying"));
                    last_err = Some(e);
                }
            }
        }
        thread::sleep(RETRY);
    }
}
