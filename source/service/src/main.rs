//! sunkeys-service: Windows service for the Sun Type 7 left-hand keys.
//!
//! The service reads its configuration, checks that the registered keyboard is present,
//! listens on its USBPcap hub and sends the left-hand key events to the per-user helper over
//! a named pipe (the helper types the mapped keys; a service cannot, it has no desktop).
//!
//! Every problem is written to the log file (`%ProgramData%\SunKeys\sunkeys.log`) and to the
//! Windows Application event log (source "SunKeys"), together with the reason. The service
//! never exits silently.
//!
//! If the registered keyboard is not found, the service starts the keyboard-finder
//! application (sunkeys-finder.exe) in the user's session; see recover.rs.
//!
//! Run with `--console` to run the same logic in a console window for testing.
//!
//! Configuration file `%ProgramData%\SunKeys\sunkeys.conf`, lines `key = value`, `#` starts a comment:
//!   vid_pid  = 0430:00a2, 0430:0005   keyboards to look for (default: Sun Type 7 and Type 6)
//!   hub      = 1           USBPcap hub number (optional; if missing the detected hub is used)
//!   log_keys = true        log every left-hand key press (default false)

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

mod pipe;
mod recover;
mod scm;
mod session;

use sunkeys_core::config::{self, Config};
use sunkeys_core::pnp;
use sunkeys_core::usbpcap::{scan_hubs, Capture};
use sunkeys_core::SERVICE_NAME;
use sunkeys_core::key_name;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::EventLog::{
    DeregisterEventSource, RegisterEventSourceW, ReportEventW, EVENTLOG_ERROR_TYPE, EVENTLOG_INFORMATION_TYPE,
    EVENTLOG_WARNING_TYPE,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW, SERVICE_ACCEPT_SHUTDOWN,
    SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};

const LOG_ROTATE_BYTES: u64 = 1_000_000;

const ERROR_SERVICE_SPECIFIC_ERROR: u32 = 1066;
const ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: u32 = 1063;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

// Service-specific exit codes (shown by `sc query SunKeys`) and event IDs for the failures.
const EXIT_CONFIG: u32 = 1;
const EXIT_NO_USBPCAP: u32 = 2;
const EXIT_NO_KEYBOARD: u32 = 3;
const EXIT_HUB_MISMATCH: u32 = 4;
const EXIT_CAPTURE: u32 = 5;
const EXIT_PIPE: u32 = 6;

const EVENT_STARTED: u32 = 1000;
const EVENT_STOPPED: u32 = 1001;
const EVENT_FAILURE_BASE: u32 = 2000; // + exit code

// ------------------------------------------------------------------ logging

static ECHO: AtomicBool = AtomicBool::new(false);

fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("SunKeys")
}

/// Days since 1970-01-01 -> (year, month, day), proleptic Gregorian calendar.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let t = secs.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}Z", t / 3600, t % 3600 / 60, t % 60)
}

fn log_line(level: &str, msg: &str) {
    let line = format!("{} {level:5} {msg}", timestamp());
    if ECHO.load(Ordering::Relaxed) {
        println!("{line}");
    }
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("sunkeys.log");
    if fs::metadata(&path).map(|m| m.len() > LOG_ROTATE_BYTES).unwrap_or(false) {
        let _ = fs::rename(&path, dir.join("sunkeys.log.1"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Write one entry to the Windows Application event log (source "SunKeys").
fn event(kind: u16, id: u32, msg: &str) {
    unsafe {
        let src = wide(SERVICE_NAME);
        let h = RegisterEventSourceW(null(), src.as_ptr());
        if h.is_null() {
            return;
        }
        let text = wide(msg);
        let strings = [text.as_ptr()];
        ReportEventW(h, kind, 0, id, null_mut(), 1, 0, strings.as_ptr(), null());
        DeregisterEventSource(h);
    }
}

fn info(msg: &str) {
    log_line("INFO", msg);
}
fn warn(msg: &str) {
    log_line("WARN", msg);
    event(EVENTLOG_WARNING_TYPE, 1500, msg);
}

// ------------------------------------------------------------------ configuration

fn load_config() -> Result<Config, String> {
    let path = data_dir().join("sunkeys.conf");
    match fs::read_to_string(&path) {
        Ok(text) => config::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            info(&format!("{} not found, using defaults", path.display()));
            Ok(Config::defaults())
        }
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

// ------------------------------------------------------------------ the work

/// A failure that stops the service: the exit code and the reason (always logged).
struct Fail {
    code: u32,
    msg: String,
}

fn fail(code: u32, msg: impl Into<String>) -> Fail {
    Fail { code, msg: msg.into() }
}

/// Check the configuration and the keyboard, then listen on the hub. Calls `running`
/// once the service is up. Returns `Ok` only when the service stops by itself on purpose
/// (the user said the keyboard is disconnected); otherwise only on failure.
fn work(running: &dyn Fn()) -> Result<(), Fail> {
    let announced = std::cell::Cell::new(false);
    let announce = || {
        if !announced.replace(true) {
            running();
        }
    };
    for _ in 0..3 {
        let cfg = load_config().map_err(|e| fail(EXIT_CONFIG, format!("configuration error: {e}")))?;
        let keyboards = cfg.vid_pids.join(", ");
        info(&format!("configuration: vid_pid={keyboards} hub={:?} log_keys={}", cfg.hub, cfg.log_keys));

        let scan = scan_hubs();
        for (_, e) in &scan.problems {
            warn(&format!("{e}"));
        }
        if scan.hubs.is_empty() {
            return Err(fail(
                EXIT_NO_USBPCAP,
                "no USBPcap hubs found: the USBPcap driver is not installed, or a reboot is needed after installing it",
            ));
        }

        let found = pnp::find_any(&cfg.vid_pids).map_err(|e| fail(EXIT_CAPTURE, format!("device lookup failed: {e}")))?;
        if found.is_empty() {
            announce();
            match recover::run(&cfg.vid_pids, &scan.hubs)? {
                recover::Outcome::Retry => continue,
                recover::Outcome::Stop(why) => {
                    info(&why);
                    return Ok(());
                }
            }
        }
        recover::restore_autostart();
        return listen(&cfg, &keyboards, &found, &scan.hubs, &announce);
    }
    Err(fail(EXIT_NO_KEYBOARD, "the keyboard is still not found after it was registered; see the log above"))
}

fn listen(
    cfg: &Config,
    keyboards: &str,
    found: &[pnp::Found],
    hubs: &[sunkeys_core::usbpcap::Hub],
    announce: &dyn Fn(),
) -> Result<(), Fail> {
    let detected: Vec<u32> = found.iter().filter_map(|f| f.hub_number(hubs)).collect();
    info(&format!("keyboard found ({keyboards}); USBPcap hub(s): {detected:?}"));

    let hub = match (detected.first(), cfg.hub) {
        (Some(_), Some(c)) if detected.contains(&c) => c,
        (Some(&h), Some(c)) => {
            // The keyboard is visible, only on another hub (another port or root hub): just follow it.
            warn(&format!("the configuration says hub {c}, but the keyboard is on hub {h}: using hub {h} and saving it"));
            if let Err(e) = recover::save_config(&[("hub", h.to_string())]) {
                warn(&format!("cannot save the new hub number: {e}"));
            }
            h
        }
        (Some(&h), None) => {
            info(&format!("hub is not set in the configuration, using the detected hub {h}"));
            h
        }
        (None, _) => {
            return Err(fail(
                EXIT_HUB_MISMATCH,
                format!("keyboard {keyboards} was found but its root hub has no USBPcap hub"),
            ))
        }
    };

    let broadcaster = pipe::Broadcaster::start().map_err(|e| fail(EXIT_PIPE, format!("cannot start the helper pipe: {e}")))?;
    let mut cap = Capture::start(hub).map_err(|e| fail(EXIT_CAPTURE, format!("cannot start capture on hub {hub}: {e}")))?;
    info(&format!("listening on USBPcap hub {hub}; key events go to the helpers on the pipe"));
    announce();
    loop {
        let events = cap.next_events().map_err(|e| fail(EXIT_CAPTURE, format!("capture on hub {hub} stopped: {e}")))?;
        // Only keys that have a mapping are interesting (so ordinary typing is never forwarded).
        for ev in events.into_iter().filter(|e| cfg.map.contains_key(&e.code)) {
            broadcaster.send(ev.code, ev.pressed);
            if cfg.log_keys {
                info(&format!(
                    "key {} {} (HID 0x{:02X}) on device {}",
                    key_name(ev.code).unwrap_or("?"),
                    if ev.pressed { "pressed" } else { "released" },
                    ev.code,
                    ev.device
                ));
            }
        }
    }
}

fn report_failure(f: &Fail) {
    let msg = format!("service failed (code {}): {}", f.code, f.msg);
    log_line("ERROR", &msg);
    event(EVENTLOG_ERROR_TYPE, EVENT_FAILURE_BASE + f.code, &msg);
}

// ------------------------------------------------------------------ Windows service plumbing

enum Msg {
    Stop,
    Done(Result<(), Fail>),
}

static STATUS: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static CONTROL_TX: Mutex<Option<Sender<Msg>>> = Mutex::new(None);

fn set_status(state: u32, win32_exit: u32, specific: u32) {
    let h = STATUS.load(Ordering::SeqCst);
    if h.is_null() {
        return;
    }
    let accept = if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accept,
        dwWin32ExitCode: win32_exit,
        dwServiceSpecificExitCode: specific,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING { 10_000 } else { 0 },
    };
    unsafe {
        SetServiceStatus(h as _, &status);
    }
}

unsafe extern "system" fn control_handler(control: u32, _event_type: u32, _data: *mut c_void, _ctx: *mut c_void) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            set_status(SERVICE_STOP_PENDING, 0, 0);
            if let Ok(guard) = CONTROL_TX.lock() {
                if let Some(tx) = guard.as_ref() {
                    let _ = tx.send(Msg::Stop);
                }
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = wide(SERVICE_NAME);
    let handle = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control_handler), null());
    if handle.is_null() {
        let msg = format!("RegisterServiceCtrlHandlerEx failed (error {})", GetLastError());
        log_line("ERROR", &msg);
        event(EVENTLOG_ERROR_TYPE, EVENT_FAILURE_BASE, &msg);
        return;
    }
    STATUS.store(handle as *mut c_void, Ordering::SeqCst);
    set_status(SERVICE_START_PENDING, 0, 0);

    let (tx, rx) = mpsc::channel::<Msg>();
    if let Ok(mut g) = CONTROL_TX.lock() {
        *g = Some(tx.clone());
    }
    let msg = format!("service starting, version {}", env!("CARGO_PKG_VERSION"));
    log_line("INFO", &msg);
    event(EVENTLOG_INFORMATION_TYPE, EVENT_STARTED, &msg);

    thread::spawn(move || {
        let result = work(&|| set_status(SERVICE_RUNNING, 0, 0));
        let _ = tx.send(Msg::Done(result));
    });

    match rx.recv() {
        Ok(Msg::Stop) => {
            session::kill_tracked();
            let msg = "service stopped by the service control manager";
            log_line("INFO", msg);
            event(EVENTLOG_INFORMATION_TYPE, EVENT_STOPPED, msg);
            set_status(SERVICE_STOPPED, 0, 0);
        }
        Ok(Msg::Done(Err(f))) => {
            report_failure(&f);
            // Nobody reads logs: also tell the logged-on user (if there is one). This must happen
            // BEFORE the service reports STOPPED, after which Windows may end the process at any time.
            set_status(SERVICE_STOP_PENDING, 0, 0);
            if session::user_present() {
                recover::notify(&format!(
                    "SunKeys has stopped: {}\n\nDetails are in the log: {}",
                    f.msg,
                    data_dir().join("sunkeys.log").display()
                ));
            } else {
                info("nobody is logged on: no message shown to the user");
            }
            set_status(SERVICE_STOPPED, ERROR_SERVICE_SPECIFIC_ERROR, f.code);
        }
        Ok(Msg::Done(Ok(()))) => {
            let msg = "service stopped by itself on purpose (reason above)";
            log_line("INFO", msg);
            event(EVENTLOG_INFORMATION_TYPE, EVENT_STOPPED, msg);
            set_status(SERVICE_STOPPED, 0, 0);
        }
        Err(_) => {
            log_line("WARN", "worker ended unexpectedly without an error");
            set_status(SERVICE_STOPPED, 0, 0);
        }
    }
}

fn run_console() -> i32 {
    ECHO.store(true, Ordering::Relaxed);
    info(&format!("console mode, version {}", env!("CARGO_PKG_VERSION")));
    match work(&|| info("running; press Ctrl+C to exit")) {
        Err(f) => {
            report_failure(&f);
            f.code as i32
        }
        Ok(()) => 0,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "sunkeys-service [--console | --print-default-config]\n  \
             (no arguments)          run as a Windows service (started by the service control manager)\n  \
             --console               run the same logic in this console, for testing (needs administrator)\n  \
             --print-default-config  print the default configuration file and exit\n\
             Log: %ProgramData%\\SunKeys\\sunkeys.log; config: %ProgramData%\\SunKeys\\sunkeys.conf"
        );
        return;
    }
    if args.iter().any(|a| a == "--print-default-config") {
        print!("{}", config::default_text());
        return;
    }
    if args.iter().any(|a| a == "--console") {
        std::process::exit(run_console());
    }

    let name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: name.as_ptr() as *mut u16, lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW { lpServiceName: null_mut(), lpServiceProc: None },
    ];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        let e = unsafe { GetLastError() };
        if e == ERROR_FAILED_SERVICE_CONTROLLER_CONNECT {
            eprintln!("This program is a Windows service. Install it with install.ps1, or run it with --console to test.");
        } else {
            let msg = format!("StartServiceCtrlDispatcher failed (error {e})");
            log_line("ERROR", &msg);
            event(EVENTLOG_ERROR_TYPE, EVENT_FAILURE_BASE, &msg);
            eprintln!("{msg}");
        }
        std::process::exit(1);
    }
}
