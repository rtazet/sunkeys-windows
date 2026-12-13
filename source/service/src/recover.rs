//! What the service does when the registered keyboard is not found.
//!
//! 1. Wait until somebody is logged on (a dialog needs a desktop); meanwhile keep looking
//!    for the keyboard: it may be plugged back in.
//! 2. Ask in the user's session (sunkeys-finder ask-lost): replaced, or only disconnected?
//! 3. Disconnected: the service stops and switches itself to manual start, so that it does
//!    not ask again at every boot. It is started again by hand (Start menu shortcut).
//! 4. Replaced: listen on every USBPcap hub while the user presses left-hand keys
//!    (sunkeys-finder ask-key shows the request and a way to give up). The hub that sends
//!    the keys is written to the configuration, together with the new keyboard's USB ID.
//!    No timer: the user gives up with the Cancel button.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use sunkeys_core::config;
use sunkeys_core::pnp;
use sunkeys_core::usbpcap::{Canceller, Capture, Hub, KeyEvent};
use sunkeys_core::{is_left_key, FINDER_DISCONNECTED, FINDER_EXE, FINDER_REPLACED};

use crate::{data_dir, fail, info, session, warn, Fail, EXIT_CAPTURE, EXIT_NO_KEYBOARD};

/// Left-hand key presses needed on one hub to accept it.
const PRESSES_NEEDED: u32 = 3;
/// Marker: the user said "disconnected", so the service was switched to manual start.
const MANUAL_FLAG: &str = "manual-start.flag";

pub enum Outcome {
    /// The configuration changed or the keyboard is back: look again.
    Retry,
    /// Stop the service now, without an error (the reason is logged).
    Stop(String),
}

fn finder_exe() -> PathBuf {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default();
    dir.join(FINDER_EXE)
}

/// Show a text to the logged-on user (does not wait for it to be closed).
pub fn notify(text: &str) {
    match session::launch(&finder_exe(), &["message", text]) {
        Ok(_) => info("message shown to the user"),
        Err(e) => info(&format!("could not show the message to the user: {e}")),
    }
}

fn keyboard_back(vid_pids: &[String]) -> bool {
    pnp::find_any(vid_pids).map(|f| !f.is_empty()).unwrap_or(false)
}

/// Wait for a dialog to end. `None` if the keyboard came back meanwhile (the dialog is closed).
fn wait_dialog(child: &session::Child, vid_pids: &[String]) -> Option<u32> {
    session::track(child);
    let mut last_check = Instant::now();
    let result = loop {
        if let Some(code) = child.exit_code() {
            break Some(code);
        }
        if last_check.elapsed() > Duration::from_secs(2) {
            last_check = Instant::now();
            if keyboard_back(vid_pids) {
                child.kill();
                break None;
            }
        }
        thread::sleep(Duration::from_millis(250));
    };
    session::untrack();
    result
}

/// Write `key = value` pairs to the configuration (the service is the only writer).
pub fn save_config(values: &[(&str, String)]) -> Result<(), String> {
    let path = data_dir().join("sunkeys.conf");
    let mut text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => config::default_text(),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    for (k, v) in values {
        text = config::set_value(&text, k, v);
    }
    config::parse(&text).map_err(|e| format!("refusing to write a broken configuration: {e}"))?;
    let tmp = path.with_extension("conf.new");
    fs::write(&tmp, &text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

/// Called when the keyboard is found: undo "manual start" if the user had said "disconnected".
pub fn restore_autostart() {
    let flag = data_dir().join(MANUAL_FLAG);
    if flag.exists() {
        match crate::scm::set_automatic_start(true) {
            Ok(()) => {
                let _ = fs::remove_file(&flag);
                info("the keyboard is back: automatic start of the service is restored");
            }
            Err(e) => warn(&format!("cannot restore automatic start: {e}")),
        }
    }
}

pub fn run(vid_pids: &[String], hubs: &[Hub]) -> Result<Outcome, Fail> {
    let finder = finder_exe();
    let keyboards = vid_pids.join(", ");

    let mut said = false;
    while !session::user_present() {
        if !said {
            warn(&format!("keyboard {keyboards} not found and nobody is logged on: waiting for a user to log on"));
            said = true;
        }
        thread::sleep(Duration::from_secs(5));
        if keyboard_back(vid_pids) {
            return Ok(Outcome::Retry);
        }
    }

    info("keyboard not found: asking the user whether it was replaced or disconnected");
    let child = session::launch(&finder, &["ask-lost"])
        .map_err(|e| fail(EXIT_NO_KEYBOARD, format!("keyboard {keyboards} was not found, and the question could not be shown: {e}")))?;
    let Some(answer) = wait_dialog(&child, vid_pids) else {
        info("the keyboard is back while the question was open");
        return Ok(Outcome::Retry);
    };
    match answer {
        FINDER_DISCONNECTED => {
            if let Err(e) = fs::write(data_dir().join(MANUAL_FLAG), "set by the service: the user said the keyboard was disconnected\n") {
                warn(&format!("cannot write {MANUAL_FLAG}: {e}"));
            }
            if let Err(e) = crate::scm::set_automatic_start(false) {
                warn(&format!("cannot switch the service to manual start: {e}"));
            }
            notify("SunKeys has stopped because the keyboard is disconnected, and it will not start by itself.\n\nTo run it again: Start menu > SunKeys > Start SunKeys.");
            Ok(Outcome::Stop("the user said the keyboard is disconnected: service stopped, start type set to manual".into()))
        }
        FINDER_REPLACED => replaced(vid_pids, hubs, &finder),
        other => Err(fail(
            EXIT_NO_KEYBOARD,
            format!("keyboard {keyboards} was not found on any USB port, and the question was not answered (exit code {other})"),
        )),
    }
}

enum Ev {
    Key(KeyEvent),
    Closed(u32, Option<String>),
}

/// The user says the keyboard was replaced: find out on which hub the new one is.
fn replaced(vid_pids: &[String], hubs: &[Hub], finder: &PathBuf) -> Result<Outcome, Fail> {
    info("the user says the keyboard was replaced: listening on all USBPcap hubs for left-hand keys");
    let (tx, rx) = mpsc::channel::<Ev>();
    let mut cancellers: Vec<Canceller> = Vec::new();
    for hub in hubs {
        let n = hub.number;
        match Capture::start(n).and_then(|c| c.canceller().map(|k| (c, k))) {
            Ok((mut cap, canceller)) => {
                cancellers.push(canceller);
                let tx = tx.clone();
                thread::spawn(move || loop {
                    match cap.next_events() {
                        Ok(events) => {
                            for e in events {
                                let _ = tx.send(Ev::Key(e));
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Ev::Closed(n, Some(e.to_string())));
                            return;
                        }
                    }
                });
            }
            Err(e) => warn(&format!("cannot listen on USBPcap hub {n}: {e}")),
        }
    }
    drop(tx);
    let opened = cancellers.len();
    if opened == 0 {
        return Err(fail(EXIT_CAPTURE, "cannot listen on any USBPcap hub to find the new keyboard"));
    }

    let ask = session::launch(finder, &["ask-key"]).ok();
    if ask.is_none() {
        warn("cannot show the request to press the keys; listening anyway");
    }
    if let Some(a) = &ask {
        session::track(a);
    }

    let mut counts: HashMap<u32, u32> = HashMap::new();
    let mut chosen: Option<u32> = None;
    let mut closed = 0;
    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(Ev::Key(k)) => {
                if k.pressed && is_left_key(k.code) {
                    let c = counts.entry(k.hub).or_insert(0);
                    *c += 1;
                    if *c >= PRESSES_NEEDED {
                        chosen = Some(k.hub);
                        break;
                    }
                }
            }
            Ok(Ev::Closed(n, e)) => {
                closed += 1;
                warn(&format!("listening on hub {n} ended: {}", e.unwrap_or_default()));
                if closed == opened {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if ask.as_ref().map(|a| a.exit_code().is_some()).unwrap_or(false) {
            break; // the user gave up
        }
    }

    // Release the hubs: cancel the blocked reads and wait until the captures are closed.
    for c in &cancellers {
        c.cancel();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while closed < opened && Instant::now() < deadline {
        if let Ok(Ev::Closed(..)) = rx.recv_timeout(Duration::from_millis(100)) {
            closed += 1;
        }
    }
    if closed < opened {
        warn("some USBPcap hubs did not close in time");
    }
    if let Some(a) = &ask {
        a.kill();
    }
    session::untrack();

    let Some(hub_no) = chosen else {
        return Err(fail(
            EXIT_NO_KEYBOARD,
            format!("keyboard {} not found: no left-hand key was seen on any USBPcap hub (the user gave up)", vid_pids.join(", ")),
        ));
    };
    info(&format!("left-hand keys were pressed on USBPcap hub {hub_no}"));

    // Which USB ID is the new keyboard? Sun / Oracle / Fujitsu keyboards use vendor ID 0430.
    let hub = hubs.iter().find(|h| h.number == hub_no).expect("the hub is one of the listened hubs");
    let candidates = pnp::vid_pids_under_hub("0430", hub)
        .map_err(|e| fail(EXIT_NO_KEYBOARD, format!("cannot look for the new keyboard on hub {hub_no}: {e}")))?;
    let new: Vec<&String> = candidates.iter().filter(|c| !vid_pids.iter().any(|v| v.eq_ignore_ascii_case(c))).collect();
    if new.len() != 1 {
        return Err(fail(
            EXIT_NO_KEYBOARD,
            format!(
                "left-hand keys were seen on USBPcap hub {hub_no}, but the new keyboard's USB ID could not be determined \
                 (devices with vendor ID 0430 on that hub that are not in the configuration: {new:?}). \
                 Add its VID:PID to vid_pid in the configuration by hand (sunkeys-probe --all shows hubs and keys)"
            ),
        ));
    }
    let mut list: Vec<String> = vid_pids.to_vec();
    list.push(new[0].clone());
    save_config(&[("hub", hub_no.to_string()), ("vid_pid", list.join(", "))])
        .map_err(|e| fail(crate::EXIT_CONFIG, format!("cannot save the new keyboard: {e}")))?;
    info(&format!("new keyboard {} on hub {hub_no} saved to the configuration", new[0]));
    notify(&format!("The new keyboard ({}) is registered on USB hub {hub_no}. SunKeys is working.", new[0]));
    Ok(Outcome::Retry)
}
