//! USBPcap hubs: enumeration and capture.
//!
//! Protocol details come from USBPcapDriver/include/USBPcap.h (IOCTL codes, packet header).

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, DuplicateHandle, GetLastError, DUPLICATE_SAME_ACCESS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile};
use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::{wide, wstr, Error};

// USBPcap IOCTL codes: CTL_CODE(FILE_DEVICE_UNKNOWN = 0x22, function, METHOD_BUFFERED, access).
const IOCTL_SETUP_BUFFER: u32 = 0x0022_6000; // function 0x800, FILE_READ_ACCESS
const IOCTL_START_FILTERING: u32 = 0x0022_E004; // function 0x801, READ | WRITE
const IOCTL_GET_HUB_SYMLINK: u32 = 0x0022_200C; // function 0x803, FILE_ANY_ACCESS

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;

const DLT_USBPCAP: u32 = 249;
const PCAP_GLOBAL_HEADER_LEN: usize = 24;
const PCAP_RECORD_HEADER_LEN: usize = 16;
const USBPCAP_HEADER_MIN_LEN: usize = 27;
const MAX_HUBS: u32 = 32;

struct Handle(HANDLE);
// A file handle may be used from another thread.
unsafe impl Send for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn open(path: &str, access: u32) -> Result<Handle, u32> {
    let w = wide(path);
    // share mode 0 = exclusive, like USBPcapCMD and usbrawmap.
    let h = unsafe { CreateFileW(w.as_ptr(), access, 0, null(), OPEN_EXISTING, 0, null_mut()) };
    if h == INVALID_HANDLE_VALUE {
        Err(unsafe { GetLastError() })
    } else {
        Ok(Handle(h))
    }
}

/// A USBPcap root hub: `\\.\USBPcap<number>` and the symbolic link of the root hub behind it.
#[derive(Clone, Debug)]
pub struct Hub {
    pub number: u32,
    pub symlink: String,
}

/// Result of scanning for hubs: the hubs found and the ones that failed with an error.
#[derive(Debug, Default)]
pub struct HubScan {
    pub hubs: Vec<Hub>,
    pub problems: Vec<(u32, Error)>,
}

fn hub_symlink(n: u32) -> Result<String, u32> {
    let h = open(&format!(r"\\.\USBPcap{n}"), 0)?;
    let mut buf = [0u16; 1024];
    let mut ret: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            IOCTL_GET_HUB_SYMLINK,
            null(),
            0,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * 2) as u32,
            &mut ret,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(unsafe { GetLastError() });
    }
    Ok(wstr(&buf))
}

/// Enumerate `\\.\USBPcap1..` and read each hub's symbolic link name.
pub fn scan_hubs() -> HubScan {
    let mut scan = HubScan::default();
    for n in 1..=MAX_HUBS {
        match hub_symlink(n) {
            Ok(symlink) => scan.hubs.push(Hub { number: n, symlink }),
            Err(2) | Err(3) => {} // there is no such \\.\USBPcapN
            Err(e) => scan.problems.push((n, Error::win(format!("reading the name of hub {n}"), e))),
        }
    }
    scan
}

/// `\??\USB#ROOT_HUB30#4&24054718&0&0#{guid}` -> `USB\ROOT_HUB30\4&24054718&0&0`
pub fn symlink_to_instance(s: &str) -> String {
    let t = s.trim_start_matches(r"\??\");
    let t = match t.rfind("#{") {
        Some(i) => &t[..i],
        None => t,
    };
    t.replace('#', "\\")
}

/// One key press or release seen on a hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub hub: u32,
    /// USB device address on the bus.
    pub device: u16,
    /// HID usage code (Keyboard/Keypad page).
    pub code: u8,
    pub pressed: bool,
}

fn u16le(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Parsing state of one hub's capture stream.
struct Parser {
    hub: u32,
    got_header: bool,
    acc: Vec<u8>,
    /// Pressed keys per device address (state is kept separately for every device).
    pressed: HashMap<u16, [u8; 6]>,
}

impl Parser {
    fn feed(&mut self, data: &[u8], out: &mut Vec<KeyEvent>) -> Result<(), Error> {
        self.acc.extend_from_slice(data);
        let mut pos = 0;
        if !self.got_header {
            if self.acc.len() < PCAP_GLOBAL_HEADER_LEN {
                return Ok(());
            }
            let network = u32le(&self.acc, 20);
            if network != DLT_USBPCAP {
                return Err(Error::Msg(format!("unexpected pcap link type {network} (expected {DLT_USBPCAP})")));
            }
            pos = PCAP_GLOBAL_HEADER_LEN;
            self.got_header = true;
        }
        while self.acc.len() - pos >= PCAP_RECORD_HEADER_LEN {
            let incl = u32le(&self.acc, pos + 8) as usize;
            let start = pos + PCAP_RECORD_HEADER_LEN;
            if self.acc.len() - start < incl {
                break;
            }
            let rec = self.acc[start..start + incl].to_vec();
            self.record(&rec, out);
            pos = start + incl;
        }
        self.acc.drain(..pos);
        Ok(())
    }

    fn record(&mut self, rec: &[u8], out: &mut Vec<KeyEvent>) {
        if rec.len() < USBPCAP_HEADER_MIN_LEN {
            return;
        }
        let header_len = u16le(rec, 0) as usize;
        let device = u16le(rec, 19);
        let endpoint = rec[21];
        let transfer = rec[22];
        let data_len = u32le(rec, 23) as usize;
        if header_len < USBPCAP_HEADER_MIN_LEN || rec.len() < header_len + data_len {
            return;
        }
        // Boot keyboard report: interrupt transfer (1), IN direction (bit 0x80), exactly 8 bytes.
        if transfer != 1 || endpoint & 0x80 == 0 || data_len != 8 {
            return;
        }
        let report = &rec[header_len..header_len + 8];
        let mut now = [0u8; 6];
        now.copy_from_slice(&report[2..8]);
        let prev = self.pressed.insert(device, now).unwrap_or([0; 6]);
        let hub = self.hub;
        // Codes 0 (no key) and 1 (rollover error) are not keys.
        for &code in now.iter().filter(|&&c| c > 1 && !prev.contains(&c)) {
            out.push(KeyEvent { hub, device, code, pressed: true });
        }
        for &code in prev.iter().filter(|&&c| c > 1 && !now.contains(&c)) {
            out.push(KeyEvent { hub, device, code, pressed: false });
        }
    }
}

/// A second handle to an open capture. `cancel()` makes a `next_events()` that is blocked in
/// another thread fail, so that the capture can be closed and the hub released.
pub struct Canceller(Handle);

impl Canceller {
    pub fn cancel(&self) {
        unsafe {
            CancelIoEx(self.0 .0, null());
        }
    }
}

/// An open capture of one hub (exclusive).
pub struct Capture {
    handle: Handle,
    parser: Parser,
    buf: Vec<u8>,
}

impl Capture {
    /// Open `\\.\USBPcap<hub>` and start capturing every device on it.
    pub fn start(hub: u32) -> Result<Capture, Error> {
        let path = format!(r"\\.\USBPcap{hub}");
        let handle = open(&path, GENERIC_READ | GENERIC_WRITE)
            .map_err(|e| Error::win(format!("opening {path}"), e))?;
        let mut ret: u32 = 0;
        let size: u32 = 1 << 20; // 1 MiB kernel buffer, as USBPcapCMD uses
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_SETUP_BUFFER,
                &size as *const u32 as *const c_void,
                4,
                null_mut(),
                0,
                &mut ret,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(Error::win(format!("USBPcap SETUP_BUFFER on hub {hub}"), unsafe { GetLastError() }));
        }
        // USBPCAP_ADDRESS_FILTER: addresses[4] (16 zero bytes) + filterAll (1 byte, = 1)
        let mut filter = [0u8; 17];
        filter[16] = 1;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_START_FILTERING,
                filter.as_ptr() as *const c_void,
                17,
                null_mut(),
                0,
                &mut ret,
                null_mut(),
            )
        };
        if ok == 0 {
            return Err(Error::win(format!("USBPcap START_FILTERING on hub {hub}"), unsafe { GetLastError() }));
        }
        Ok(Capture {
            handle,
            parser: Parser { hub, got_header: false, acc: Vec::new(), pressed: HashMap::new() },
            buf: vec![0u8; 65536],
        })
    }

    /// A handle that can cancel a blocked `next_events()` from another thread.
    pub fn canceller(&self) -> Result<Canceller, Error> {
        let mut dup: HANDLE = null_mut();
        let me = unsafe { GetCurrentProcess() };
        let ok = unsafe { DuplicateHandle(me, self.handle.0, me, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS) };
        if ok == 0 {
            return Err(Error::win(format!("duplicating the handle of hub {}", self.parser.hub), unsafe { GetLastError() }));
        }
        Ok(Canceller(Handle(dup)))
    }

    /// Block until the hub delivers data; return the key events found in it (may be empty).
    pub fn next_events(&mut self) -> Result<Vec<KeyEvent>, Error> {
        let mut got: u32 = 0;
        let ok = unsafe {
            ReadFile(self.handle.0, self.buf.as_mut_ptr(), self.buf.len() as u32, &mut got, null_mut())
        };
        if ok == 0 {
            return Err(Error::win(format!("reading hub {}", self.parser.hub), unsafe { GetLastError() }));
        }
        let mut out = Vec::new();
        if got > 0 {
            self.parser.feed(&self.buf[..got as usize], &mut out)?;
        }
        Ok(out)
    }
}
