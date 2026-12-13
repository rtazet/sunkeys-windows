//! sunkeys-core: USBPcap and PnP helpers shared by the SunKeys programs.
//!
//! * `usbpcap`: enumerate USBPcap hubs, capture a hub and turn the pcap stream into key events.
//! * `pnp`: find a USB device by VID:PID and the root hub it hangs under.
//!
//! Nothing here sends key presses or changes the system.

use std::fmt;

pub mod config;
pub mod pnp;
pub mod usbpcap;

/// Named pipe on which the service sends key events to the helpers in the user sessions.
/// Each event is 2 bytes: HID usage code, then 1 (pressed) or 0 (released).
pub const PIPE_NAME: &str = r"\\.\pipe\SunKeys";

/// Name of the Windows service.
pub const SERVICE_NAME: &str = "SunKeys";

/// File name of the finder application (dialogs in the user's session), next to the service.
pub const FINDER_EXE: &str = "sunkeys-finder.exe";

/// Exit codes of `sunkeys-finder ask-lost` / `ask-key`: the answer the service reads.
pub const FINDER_DISCONNECTED: u32 = 10;
pub const FINDER_REPLACED: u32 = 11;
pub const FINDER_CANCELLED: u32 = 12;

/// First and last HID usage of the Sun left-hand keys (Open .. Find).
pub const LEFT_KEYS_FIRST: u8 = 0x74;
pub const LEFT_KEYS_LAST: u8 = 0x7E;

pub fn is_left_key(code: u8) -> bool {
    (LEFT_KEYS_FIRST..=LEFT_KEYS_LAST).contains(&code)
}

/// Names of the Sun left-hand keys (HID Keyboard/Keypad page usages) and some neighbours.
pub fn key_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0x66 => "Power",
        0x74 => "Open",
        0x75 => "Help",
        0x76 => "Props",
        0x77 => "Front",
        0x78 => "Stop",
        0x79 => "Again",
        0x7A => "Undo",
        0x7B => "Cut",
        0x7C => "Copy",
        0x7D => "Paste",
        0x7E => "Find",
        0x7F => "Mute",
        0x80 => "Volume Up",
        0x81 => "Volume Down",
        _ => return None,
    })
}

/// What a Windows error code usually means when talking to USBPcap.
pub fn hint(code: u32) -> &'static str {
    match code {
        2 | 3 => "no such hub (USBPcap is not installed, or a reboot is needed after installing it)",
        5 => "access denied: run as administrator",
        32 => "the hub is in use by another program (usbrawmap, USBPcapCMD, Wireshark): close it",
        _ => "",
    }
}

#[derive(Debug)]
pub enum Error {
    /// A Windows API call failed: what we were doing, and the error code.
    Win { what: String, code: u32 },
    Msg(String),
}

impl Error {
    pub(crate) fn win(what: impl Into<String>, code: u32) -> Error {
        Error::Win { what: what.into(), code }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Win { what, code } => {
                write!(f, "{what} failed (error {code})")?;
                let h = hint(*code);
                if !h.is_empty() {
                    write!(f, ": {h}")?;
                }
                Ok(())
            }
            Error::Msg(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub(crate) fn wstr(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
