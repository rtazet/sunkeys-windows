//! Starting programs in the logged-on user's session.
//!
//! A service runs in session 0 and has no desktop. To show a dialog it starts a program with
//! the token of the user who is logged on at the console (`WTSQueryUserToken`; needs SYSTEM).

use std::mem::zeroed;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken};
use windows_sys::Win32::System::Threading::{
    CreateProcessAsUserW, GetExitCodeProcess, TerminateProcess, CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION,
    STARTUPINFOW,
};

const NO_SESSION: u32 = 0xFFFF_FFFF;
const STILL_ACTIVE: u32 = 259;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The token of the user logged on at the console, or the Windows error why there is none.
fn user_token() -> Result<HANDLE, String> {
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    if session == NO_SESSION {
        return Err("there is no active console session".to_string());
    }
    let mut token: HANDLE = null_mut();
    if unsafe { WTSQueryUserToken(session, &mut token) } == 0 {
        let e = unsafe { GetLastError() };
        return Err(format!("no user token for session {session} (Windows error {e}; nobody is logged on?)"));
    }
    Ok(token)
}

/// Is somebody logged on at the console (so that a dialog can be shown)?
pub fn user_present() -> bool {
    match user_token() {
        Ok(t) => {
            unsafe { CloseHandle(t) };
            true
        }
        Err(_) => false,
    }
}

/// A program started in the user's session.
pub struct Child(HANDLE);
unsafe impl Send for Child {}

impl Child {
    /// The exit code once the program has ended, `None` while it runs.
    pub fn exit_code(&self) -> Option<u32> {
        let mut code = 0u32;
        if unsafe { GetExitCodeProcess(self.0, &mut code) } == 0 {
            return Some(u32::MAX);
        }
        (code != STILL_ACTIVE).then_some(code)
    }

    pub fn kill(&self) {
        unsafe { TerminateProcess(self.0, 1) };
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Run `exe args...` on the user's desktop. Arguments are quoted; a `"` inside becomes `'`.
pub fn launch(exe: &Path, args: &[&str]) -> Result<Child, String> {
    let token = user_token()?;
    let mut cmd = format!("\"{}\"", exe.display());
    for a in args {
        cmd.push_str(&format!(" \"{}\"", a.replace('"', "'")));
    }
    let mut cmd = wide(&cmd);
    let mut desktop = wide(r"winsta0\default");
    let mut env: *mut std::ffi::c_void = null_mut();
    let have_env = unsafe { CreateEnvironmentBlock(&mut env, token, 0) } != 0;
    let mut si: STARTUPINFOW = unsafe { zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    si.lpDesktop = desktop.as_mut_ptr();
    let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
    let ok = unsafe {
        CreateProcessAsUserW(
            token,
            null(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            0,
            if have_env { CREATE_UNICODE_ENVIRONMENT } else { 0 },
            if have_env { env } else { null() },
            null(),
            &si,
            &mut pi,
        )
    };
    let err = unsafe { GetLastError() };
    if have_env {
        unsafe { DestroyEnvironmentBlock(env) };
    }
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err(format!("cannot start {} in the user's session (Windows error {err})", exe.display()));
    }
    unsafe { CloseHandle(pi.hThread) };
    Ok(Child(pi.hProcess))
}

// The program the service is waiting for, so that stopping the service can close its dialog.
static TRACKED: AtomicUsize = AtomicUsize::new(0);

pub fn track(child: &Child) {
    TRACKED.store(child.0 as usize, Ordering::SeqCst);
}
pub fn untrack() {
    TRACKED.store(0, Ordering::SeqCst);
}
pub fn kill_tracked() {
    let h = TRACKED.swap(0, Ordering::SeqCst);
    if h != 0 {
        unsafe { TerminateProcess(h as HANDLE, 1) };
    }
}
