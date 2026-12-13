//! The service changes its own start type: manual after the user said "keyboard disconnected"
//! (so that it does not ask again at every boot), automatic again once the keyboard is back.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, SERVICE_AUTO_START,
    SERVICE_CHANGE_CONFIG, SERVICE_DEMAND_START, SERVICE_NO_CHANGE,
};

pub fn set_automatic_start(automatic: bool) -> Result<(), String> {
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err(format!("OpenSCManager failed (Windows error {})", GetLastError()));
        }
        let name: Vec<u16> = sunkeys_core::SERVICE_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        let svc = OpenServiceW(scm, name.as_ptr(), SERVICE_CHANGE_CONFIG);
        if svc.is_null() {
            let e = GetLastError();
            CloseServiceHandle(scm);
            return Err(format!("OpenService failed (Windows error {e})"));
        }
        let start = if automatic { SERVICE_AUTO_START } else { SERVICE_DEMAND_START };
        let ok = ChangeServiceConfigW(svc, SERVICE_NO_CHANGE, start, SERVICE_NO_CHANGE, null(), null(), null_mut(), null(), null(), null(), null());
        let e = GetLastError();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if ok == 0 {
            return Err(format!("ChangeServiceConfig failed (Windows error {e})"));
        }
    }
    Ok(())
}
