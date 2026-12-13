//! sunkeys-probe: an "xev" for the Sun Type 7 left-hand keys on Windows.
//!
//! Listens on every USBPcap root hub (`\\.\USBPcapN`) and prints which key was
//! pressed, on which hub and on which device. For each hub it also prints the
//! hub's symbolic link name, which is used to match a hub with the PnP device tree.
//!
//! It changes nothing in the system and sends no key presses. Needs administrator
//! rights and an installed USBPcap. A hub is opened exclusively, so usbrawmap,
//! USBPcapCMD and Wireshark cannot use the same hub at the same time.
//!
//! Options:
//!   --list           only list the hubs
//!   --all            also print ordinary keys
//!   --find VID:PID   find a device and report which USBPcap hub it is on

use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use sunkeys_core::pnp;
use sunkeys_core::usbpcap::{scan_hubs, Capture, Hub};
use sunkeys_core::key_name;

/// Find a device by VID:PID and report which USBPcap hub it is under.
/// Exit code: 0 found and matched, 1 bad arguments or API error, 3 device not present,
/// 4 device found but its hub was not matched.
fn find_device(vid_pid: &str, hubs: &[Hub]) -> i32 {
    let wanted: Vec<String> = vid_pid.split(',').map(|v| v.trim().to_string()).collect();
    let found = match pnp::find_any(&wanted) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if found.is_empty() {
        println!("Device {vid_pid} is not among the connected USB devices.");
        return 3;
    }
    let mut code = 4;
    for f in &found {
        println!("found: {}", f.instance_id);
        for (i, c) in f.chain.iter().enumerate().skip(1) {
            println!("  {}parent: {c}", "  ".repeat(i - 1));
        }
        match (&f.root_hub, f.hub_number(hubs)) {
            (None, _) => println!("  no USB root hub in the parent chain"),
            (Some(root), Some(n)) => {
                println!("  => root hub {root} = \\\\.\\USBPcap{n}");
                code = 0;
            }
            (Some(root), None) => println!("  => root hub {root}, but no USBPcap hub matches it"),
        }
    }
    code
}

fn listen(hub: u32, show_all: bool, t0: Instant, tx: mpsc::Sender<String>) {
    let mut cap = match Capture::start(hub) {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(format!("hub {hub}: {e}"));
            return;
        }
    };
    loop {
        match cap.next_events() {
            Ok(events) => {
                for ev in events {
                    let name = key_name(ev.code);
                    if name.is_none() && !show_all {
                        continue;
                    }
                    let what = if ev.pressed { "PRESSED " } else { "released" };
                    let t = t0.elapsed().as_secs_f32();
                    let line = format!(
                        "[{t:7.1} s] hub {}, device {}: {what} {} (HID 0x{:02X}, usbrawmap config key: {})",
                        ev.hub,
                        ev.device,
                        name.unwrap_or("key"),
                        ev.code,
                        ev.code
                    );
                    if tx.send(line).is_err() {
                        return;
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(format!("hub {hub}: {e}; no longer listening on this hub"));
                return;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let list_only = args.iter().any(|a| a == "--list");
    let show_all = args.iter().any(|a| a == "--all");
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "sunkeys-probe [--list] [--all] [--find VID:PID]\n  \
             --list          only list the USBPcap hubs\n  \
             --all           also print ordinary keys\n  \
             --find VID:PID  find a device and report which USBPcap hub it is on (e.g. 0430:00a2)\n\
             Run as administrator."
        );
        return;
    }

    let scan = scan_hubs();
    for h in &scan.hubs {
        println!("hub {}: {}", h.number, h.symlink);
    }
    for (_, e) in &scan.problems {
        println!("{e}");
    }
    if scan.hubs.is_empty() {
        eprintln!("No \\\\.\\USBPcapN found: the USBPcap driver is not installed, or a reboot is needed after installing it.");
        std::process::exit(2);
    }
    if let Some(i) = args.iter().position(|a| a == "--find") {
        let Some(vp) = args.get(i + 1) else {
            eprintln!("--find needs VID:PID, for example --find 0430:00a2");
            std::process::exit(1);
        };
        std::process::exit(find_device(vp, &scan.hubs));
    }
    if list_only {
        return;
    }

    let numbers: Vec<u32> = scan.hubs.iter().map(|h| h.number).collect();
    println!("Listening on hubs {numbers:?}. Press the Sun left-hand keys. Exit: Ctrl+C.");
    let t0 = Instant::now();
    let (tx, rx) = mpsc::channel();
    for &n in &numbers {
        let tx = tx.clone();
        thread::spawn(move || listen(n, show_all, t0, tx));
    }
    drop(tx);
    for line in rx {
        println!("{line}");
    }
    eprintln!("All hubs stopped.");
    std::process::exit(1);
}
