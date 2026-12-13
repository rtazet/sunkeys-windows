//! sunkeys-finder: the part of SunKeys that talks to the user.
//!
//! The service runs in session 0 and has no desktop, so it starts this program in the
//! logged-on user's session. The program shows plain text dialogs and returns the answer as
//! its exit code. It does not read USB and does not change any file or setting itself
//! (the service does that), except `start`, which asks Windows to start the service.
//!
//!   sunkeys-finder ask-lost     "keyboard not found: replaced or disconnected?"
//!                               exit code 11 = replaced, 10 = disconnected, 12 = no answer
//!   sunkeys-finder ask-key      "press a left-hand key"; stays open until the service
//!                               closes it; exit code 12 if the user gives up
//!   sunkeys-finder message TEXT show TEXT
//!   sunkeys-finder start        start the SunKeys service (Start menu shortcut)
#![windows_subsystem = "windows"]

use std::process::exit;
use std::ptr::{null, null_mut};

use sunkeys_core::{FINDER_CANCELLED, FINDER_DISCONNECTED, FINDER_REPLACED, SERVICE_NAME};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, StartServiceW, SC_MANAGER_CONNECT, SERVICE_START,
};
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, MessageBoxW, SetForegroundWindow,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, IDNO, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_OKCANCEL,
    MB_SETFOREGROUND, MB_TOPMOST, MB_YESNOCANCEL,
};

const TITLE: &str = "SunKeys";
const ERROR_SERVICE_ALREADY_RUNNING: u32 = 1056;
const ERROR_ACCESS_DENIED: u32 = 5;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a message box that comes to the front. A program started by the service is not the
/// foreground program, and Windows then leaves its window behind the others. So the box gets an
/// invisible topmost owner window, and this thread briefly shares the input state of the
/// current foreground window, which is what allows SetForegroundWindow to succeed.
fn show(text: &str, style: u32) -> i32 {
    let (t, c) = (wide(text), wide(TITLE));
    unsafe {
        let class = wide("STATIC");
        let owner = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_null() { 0 } else { GetWindowThreadProcessId(fg, null_mut()) };
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, 1) != 0;
        if !owner.is_null() {
            SetForegroundWindow(owner);
        }
        if attached {
            AttachThreadInput(me, fg_thread, 0);
        }
        let r = MessageBoxW(owner, t.as_ptr(), c.as_ptr(), style | MB_TOPMOST | MB_SETFOREGROUND);
        if !owner.is_null() {
            DestroyWindow(owner);
        }
        r
    }
}

fn ask_lost() -> ! {
    let answer = show(
        "SunKeys cannot find the Sun keyboard it was set up for.\n\n\
         Has it been replaced with another Sun / Oracle / Fujitsu keyboard?\n\n\
         Yes - it was replaced with another keyboard\n\
         No - it was only disconnected; SunKeys will stop and will not ask again\n\
         Cancel - decide later\n\n\
         To run SunKeys later: Start menu > SunKeys > Start SunKeys.",
        MB_YESNOCANCEL | MB_ICONQUESTION,
    );
    exit(match answer {
        IDYES => FINDER_REPLACED,
        IDNO => FINDER_DISCONNECTED,
        _ => FINDER_CANCELLED,
    } as i32);
}

fn ask_key() -> ! {
    // The service closes this window when it has recognised the keyboard.
    show(
        "Press the left-hand keys of the new keyboard (Help, Stop, Again, Props, Undo, Front, Copy, Open, Paste, \
         Find, Cut) several times.\n\n\
         This window closes by itself when the keyboard is recognised.\n\
         To give up, close it (OK or Cancel).",
        MB_OKCANCEL | MB_ICONINFORMATION,
    );
    exit(FINDER_CANCELLED as i32);
}

fn start_service() -> ! {
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            fail(GetLastError());
        }
        let name = wide(SERVICE_NAME);
        let svc = OpenServiceW(scm, name.as_ptr(), SERVICE_START);
        if svc.is_null() {
            let e = GetLastError();
            CloseServiceHandle(scm);
            fail(e);
        }
        let ok = StartServiceW(svc, 0, null());
        let e = if ok == 0 { GetLastError() } else { 0 };
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        match e {
            0 => show("The SunKeys service is starting.", MB_OK | MB_ICONINFORMATION),
            ERROR_SERVICE_ALREADY_RUNNING => show("The SunKeys service is already running.", MB_OK | MB_ICONINFORMATION),
            e => fail(e),
        };
    }
    exit(0);
}

fn fail(code: u32) -> ! {
    let extra = if code == ERROR_ACCESS_DENIED {
        "\n\nYour account is not allowed to start the service: ask the administrator."
    } else {
        ""
    };
    show(&format!("Cannot start the SunKeys service (Windows error {code}).{extra}"), MB_OK | MB_ICONERROR);
    exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("ask-lost") => ask_lost(),
        Some("ask-key") => ask_key(),
        Some("start") => start_service(),
        Some("message") => {
            show(args.get(1).map(String::as_str).unwrap_or(""), MB_OK | MB_ICONINFORMATION);
        }
        _ => {
            show("sunkeys-finder is started by the SunKeys service.\nUsage: ask-lost | ask-key | message TEXT | start", MB_OK | MB_ICONINFORMATION);
            exit(2);
        }
    }
}
