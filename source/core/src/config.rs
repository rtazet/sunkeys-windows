//! Configuration shared by the service and the helper.
//!
//! File format: lines `name = value`, `#` starts a comment. Settings:
//!   vid_pid  = 0430:00a2, 0430:0005   keyboards to look for (Sun Type 7, Sun Type 6)
//!   hub      = 1           USBPcap hub number (optional)
//!   log_keys = true        log every mapped key press in the service log
//! and one line per key with what it does, e.g. `undo = CONTROL, Z` (keys pressed together in
//! this order and released in reverse order; `off` disables the key).

use std::collections::BTreeMap;

use crate::pnp::parse_vid_pid;

/// Sun Type 7 (0430:00a2) and Sun Type 6 (0430:0005); the names come from the USB ID database.
pub const DEFAULT_VID_PIDS: &[&str] = &["0430:00a2", "0430:0005"];

/// Default mappings: (name in the config, HID usage, keys). Same as the base configuration
/// of usbrawmap.
pub const DEFAULT_MAP: &[(&str, u8, &str)] = &[
    ("sleep", 0x66, "SLEEP"),
    ("open", 0x74, "CONTROL, O"),
    ("help", 0x75, "F1"),
    ("props", 0x76, "MENU, RETURN"),
    ("front", 0x77, "LWIN, D"),
    ("stop", 0x78, "CONTROL, C"),
    ("again", 0x79, "UP, RETURN"),
    ("undo", 0x7A, "CONTROL, Z"),
    ("cut", 0x7B, "CONTROL, X"),
    ("copy", 0x7C, "CONTROL, C"),
    ("paste", 0x7D, "CONTROL, V"),
    ("find", 0x7E, "CONTROL, F"),
    ("mute", 0x7F, "VOLUME_MUTE"),
    ("volume_up", 0x80, "VOLUME_UP"),
    ("volume_down", 0x81, "VOLUME_DOWN"),
];

#[derive(Clone, Debug)]
pub struct Config {
    /// Keyboards to look for, each `VID:PID`.
    pub vid_pids: Vec<String>,
    pub hub: Option<u32>,
    pub log_keys: bool,
    /// HID usage -> virtual-key codes to press (a key that is disabled is absent).
    pub map: BTreeMap<u8, Vec<u16>>,
}

/// Virtual-key code for a key name used in the configuration.
pub fn vk_code(name: &str) -> Option<u16> {
    let n = name.trim().to_ascii_uppercase();
    let b = n.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        return Some(b[0] as u16); // VK_A..VK_Z = 0x41.., VK_0..VK_9 = 0x30..
    }
    if let Some(num) = n.strip_prefix('F') {
        if let Ok(k) = num.parse::<u16>() {
            if (1..=24).contains(&k) {
                return Some(0x6F + k); // VK_F1 = 0x70
            }
        }
    }
    Some(match n.as_str() {
        "BACK" | "BACKSPACE" => 0x08,
        "TAB" => 0x09,
        "RETURN" | "ENTER" => 0x0D,
        "SHIFT" => 0x10,
        "CONTROL" | "CTRL" => 0x11,
        "MENU" | "ALT" => 0x12,
        "ESCAPE" | "ESC" => 0x1B,
        "SPACE" => 0x20,
        "PRIOR" | "PGUP" => 0x21,
        "NEXT" | "PGDN" => 0x22,
        "END" => 0x23,
        "HOME" => 0x24,
        "LEFT" => 0x25,
        "UP" => 0x26,
        "RIGHT" => 0x27,
        "DOWN" => 0x28,
        "INSERT" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "LWIN" | "WIN" => 0x5B,
        "RWIN" => 0x5C,
        "SLEEP" => 0x5F,
        "VOLUME_MUTE" => 0xAD,
        "VOLUME_DOWN" => 0xAE,
        "VOLUME_UP" => 0xAF,
        _ => return None,
    })
}

fn parse_keys(value: &str) -> Result<Vec<u16>, String> {
    if value.eq_ignore_ascii_case("off") {
        return Ok(Vec::new());
    }
    value
        .split(',')
        .map(|k| vk_code(k).ok_or_else(|| format!("unknown key name '{}'", k.trim())))
        .collect()
}

impl Config {
    pub fn defaults() -> Config {
        let mut map = BTreeMap::new();
        for (_, usage, keys) in DEFAULT_MAP {
            map.insert(*usage, parse_keys(keys).expect("built-in default mapping is valid"));
        }
        Config { vid_pids: DEFAULT_VID_PIDS.iter().map(|s| s.to_string()).collect(), hub: None, log_keys: false, map }
    }
}

/// Parse a configuration file. Strict: an unknown setting, key name or value is an error.
pub fn parse(text: &str) -> Result<Config, String> {
    let mut cfg = Config::defaults();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let n = i + 1;
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("line {n}: expected 'name = value', got '{line}'"));
        };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim());
        match key.as_str() {
            "vid_pid" => {
                let list: Vec<String> = value.split(',').map(|v| v.trim().to_string()).collect();
                for v in &list {
                    parse_vid_pid(v).map_err(|e| format!("line {n}: {e}"))?;
                }
                cfg.vid_pids = list;
            }
            "hub" => {
                cfg.hub = Some(value.parse().map_err(|_| format!("line {n}: hub must be a number, got '{value}'"))?);
            }
            "log_keys" => {
                cfg.log_keys = match value {
                    "true" => true,
                    "false" => false,
                    _ => return Err(format!("line {n}: log_keys must be true or false, got '{value}'")),
                };
            }
            name => {
                let Some((_, usage, _)) = DEFAULT_MAP.iter().find(|(nm, _, _)| *nm == name) else {
                    return Err(format!("line {n}: unknown setting or key '{name}'"));
                };
                let keys = parse_keys(value).map_err(|e| format!("line {n}: {e}"))?;
                if keys.is_empty() {
                    cfg.map.remove(usage);
                } else {
                    cfg.map.insert(*usage, keys);
                }
            }
        }
    }
    Ok(cfg)
}

/// Set `key = value` in configuration text: replaces the first active line of that key
/// (keeping everything else, comments included), or appends a new line.
pub fn set_value(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for line in text.lines() {
        let active = line.split('#').next().unwrap_or("");
        let is_key = active.split_once('=').map(|(k, _)| k.trim().eq_ignore_ascii_case(key)).unwrap_or(false);
        if is_key && !done {
            out.push_str(&format!("{key} = {value}\n"));
            done = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !done {
        out.push_str(&format!("{key} = {value}\n"));
    }
    out
}

/// The full default configuration as text (what the installer writes).
pub fn default_text() -> String {
    let mut s = String::new();
    s.push_str(
        "# SunKeys configuration. One 'name = value' per line, '#' starts a comment.\n\
         #\n\
         # vid_pid  - keyboards to look for, comma separated (USB vendor:product ID):\n\
         #            0430:00a2 = Sun Type 7, 0430:0005 = Sun Type 6\n\
         # hub      - USBPcap hub number; leave it out to use the hub where the keyboard is found\n\
         # log_keys - write every mapped key press to the service log\n\
         vid_pid = 0430:00a2, 0430:0005\n\
         # hub = 1\n\
         log_keys = false\n\
         \n\
         # What each key does: keys pressed together in this order, released in reverse order.\n\
         # 'off' disables a key. Key names: letters, digits, F1-F24, CONTROL, SHIFT, MENU (Alt), LWIN, RWIN,\n\
         # RETURN, ESCAPE, TAB, SPACE, BACK, DELETE, INSERT, HOME, END, PRIOR (Page Up), NEXT (Page Down),\n\
         # UP, DOWN, LEFT, RIGHT, SLEEP, VOLUME_MUTE, VOLUME_UP, VOLUME_DOWN.\n\
         # The defaults are the same as in the base configuration of usbrawmap.\n",
    );
    for (name, _, keys) in DEFAULT_MAP {
        s.push_str(&format!("{name} = {keys}\n"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_parse_and_roundtrip() {
        let cfg = parse(&default_text()).unwrap();
        assert_eq!(cfg.map.len(), DEFAULT_MAP.len());
        assert_eq!(cfg.map[&0x7A], vec![0x11, 0x5A]); // undo = CONTROL, Z
        assert_eq!(cfg.map[&0x79], vec![0x26, 0x0D]); // again = UP, RETURN
    }

    #[test]
    fn override_and_off() {
        let cfg = parse("undo = CONTROL, SHIFT, Z\nhelp = off\nhub = 3\nlog_keys = true").unwrap();
        assert_eq!(cfg.map[&0x7A], vec![0x11, 0x10, 0x5A]);
        assert!(!cfg.map.contains_key(&0x75));
        assert_eq!(cfg.hub, Some(3));
        assert!(cfg.log_keys);
    }

    #[test]
    fn errors_are_reported_with_line_numbers() {
        assert!(parse("undo = CONTROL, Q2").unwrap_err().contains("line 1"));
        assert!(parse("\nbogus = 1").unwrap_err().contains("line 2"));
        assert!(parse("hub = x").is_err());
        assert!(parse("vid_pid = nonsense").is_err());
        assert!(parse("vid_pid = 0430:00a2, nonsense").is_err());
    }

    #[test]
    fn set_value_replaces_or_appends() {
        let t = "# comment\nvid_pid = a:b\n# hub = 1\nlog_keys = false\n";
        let r = set_value(t, "hub", "2");
        assert!(r.contains("# hub = 1\n") && r.ends_with("hub = 2\n"));
        let r = set_value(&r, "hub", "3");
        assert!(r.contains("hub = 3\n") && !r.contains("hub = 2"));
        let r = set_value(&r, "vid_pid", "0430:00a2, 0430:1234");
        assert_eq!(parse(&r).unwrap().vid_pids, vec!["0430:00a2", "0430:1234"]);
        assert_eq!(parse(&r).unwrap().hub, Some(3));
    }

    #[test]
    fn vid_pid_list() {
        let cfg = parse("vid_pid = 0430:00a2, 0430:0005").unwrap();
        assert_eq!(cfg.vid_pids, vec!["0430:00a2", "0430:0005"]);
        assert_eq!(parse("").unwrap().vid_pids, vec!["0430:00a2", "0430:0005"]);
    }
}
