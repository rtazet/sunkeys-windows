//! Named pipe server: broadcasts key events from the service to the helpers in the user sessions.
//!
//! The pipe is one-way (service -> helper). Remote clients are rejected, and only SYSTEM,
//! administrators and local interactive users may open it (interactive users read only).
//! Every connected helper has its own writer thread, so a stuck helper cannot block the service.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use sunkeys_core::PIPE_NAME;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, LocalFree, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe};

const PIPE_ACCESS_OUTBOUND: u32 = 0x0000_0002;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const PIPE_TYPE_BYTE: u32 = 0;
const PIPE_WAIT: u32 = 0;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
const ERROR_PIPE_CONNECTED: u32 = 535;
const SDDL_REVISION_1: u32 = 1;

/// D: deny network; allow SYSTEM and Administrators everything; interactive users read.
const PIPE_SDDL: &str = "D:(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;GR;;;IU)";

struct PipeHandle(HANDLE);
unsafe impl Send for PipeHandle {}
impl Drop for PipeHandle {
    fn drop(&mut self) {
        unsafe {
            DisconnectNamedPipe(self.0);
            CloseHandle(self.0);
        }
    }
}

struct SecurityDescriptor(*mut c_void);
unsafe impl Send for SecurityDescriptor {}
impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn security_descriptor() -> Result<SecurityDescriptor, String> {
    let sddl = wide(PIPE_SDDL);
    let mut sd: *mut c_void = null_mut();
    let ok = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut sd, null_mut()) };
    if ok == 0 {
        return Err(format!("building the pipe security descriptor failed (error {})", unsafe { GetLastError() }));
    }
    Ok(SecurityDescriptor(sd))
}

fn create_instance(sd: &SecurityDescriptor, first: bool) -> Result<PipeHandle, String> {
    let name = wide(PIPE_NAME);
    let sa = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: 0 };
    let open_mode = PIPE_ACCESS_OUTBOUND | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    let h = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            512,
            0,
            0,
            &sa,
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(format!("creating the pipe {PIPE_NAME} failed (error {})", unsafe { GetLastError() }));
    }
    Ok(PipeHandle(h))
}

type Clients = Arc<Mutex<Vec<SyncSender<[u8; 2]>>>>;

pub struct Broadcaster {
    clients: Clients,
}

impl Broadcaster {
    /// Create the pipe (fails if another program already owns the name) and start accepting helpers.
    pub fn start() -> Result<Broadcaster, String> {
        let sd = security_descriptor()?;
        let first = create_instance(&sd, true)?;
        let clients: Clients = Arc::new(Mutex::new(Vec::new()));
        let shared = clients.clone();
        thread::spawn(move || accept_loop(sd, first, shared));
        Ok(Broadcaster { clients })
    }

    /// Send one key event to every connected helper. Never blocks.
    pub fn send(&self, code: u8, pressed: bool) {
        let msg = [code, pressed as u8];
        if let Ok(mut list) = self.clients.lock() {
            list.retain(|tx| !matches!(tx.try_send(msg), Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_))));
        }
    }
}

fn accept_loop(sd: SecurityDescriptor, first: PipeHandle, clients: Clients) {
    let mut next = Some(first);
    loop {
        let handle = match next.take() {
            Some(h) => h,
            None => match create_instance(&sd, false) {
                Ok(h) => h,
                Err(e) => {
                    crate::warn(&e);
                    thread::sleep(Duration::from_secs(5));
                    continue;
                }
            },
        };
        let ok = unsafe { ConnectNamedPipe(handle.0, null_mut()) };
        if ok == 0 && unsafe { GetLastError() } != ERROR_PIPE_CONNECTED {
            thread::sleep(Duration::from_secs(1));
            continue; // `handle` is dropped and closed; a new instance is created
        }
        let (tx, rx) = sync_channel::<[u8; 2]>(64);
        if let Ok(mut list) = clients.lock() {
            list.push(tx);
            crate::info(&format!("helper connected ({} connected)", list.len()));
        }
        thread::spawn(move || writer(handle, rx));
    }
}

fn writer(handle: PipeHandle, rx: Receiver<[u8; 2]>) {
    while let Ok(msg) = rx.recv() {
        let mut written: u32 = 0;
        let ok = unsafe { WriteFile(handle.0, msg.as_ptr(), 2, &mut written, null_mut()) };
        if ok == 0 || written != 2 {
            break;
        }
    }
    crate::info("helper disconnected");
}
