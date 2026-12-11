//! Key codes. On the network a key is a Linux evdev code (`KEY_A` = 30), because those
//! name physical keys and Linux uses them as they are. Windows works with PC "set 1"
//! scan codes, translated here. The receiving computer's own keyboard layout decides
//! which letter a key types, as with a keyboard plugged into it.

/// evdev codes we pass on: real keys, not mouse buttons (0x110 and up).
pub fn valid(code: u16) -> bool {
    (1..=248).contains(&code)
}

/// The Pause key: Windows has no ordinary scan code for it.
pub const KEY_PAUSE: u16 = 119;

/// Keys that Windows marks "extended" (scan code prefixed with 0xE0), and their evdev
/// codes. NumLock is 0x45 *with* the extended flag in Windows' keyboard hook.
const EXTENDED: &[(u16, u16)] = &[
    (0x10, 165), // previous track
    (0x19, 163), // next track
    (0x1C, 96),  // keypad Enter
    (0x1D, 97),  // right Ctrl
    (0x20, 113), // mute
    (0x22, 164), // play/pause
    (0x24, 166), // stop
    (0x2E, 114), // volume down
    (0x30, 115), // volume up
    (0x35, 98),  // keypad /
    (0x37, 99),  // Print Screen
    (0x38, 100), // right Alt (AltGr)
    (0x45, 69),  // NumLock
    (0x47, 102), // Home
    (0x48, 103), // Up
    (0x49, 104), // Page Up
    (0x4B, 105), // Left
    (0x4D, 106), // Right
    (0x4F, 107), // End
    (0x50, 108), // Down
    (0x51, 109), // Page Down
    (0x52, 110), // Insert
    (0x53, 111), // Delete
    (0x5B, 125), // left Windows
    (0x5C, 126), // right Windows
    (0x5D, 127), // menu
];

/// A Windows scan code (and its extended flag) as an evdev code.
#[cfg_attr(not(windows), allow(dead_code))] // used by the sending side on Windows
pub fn from_windows(scan: u16, extended: bool) -> Option<u16> {
    if extended {
        return EXTENDED.iter().find(|(s, _)| *s == scan).map(|(_, k)| *k);
    }
    match scan {
        // Windows' keyboard hook shows Pause as a plain 0x45 (NumLock is the extended one).
        0x45 => Some(KEY_PAUSE),
        // Set 1 and evdev agree on the main block: Esc = 1 … keypad . = 83, F11, F12.
        0x01..=0x53 | 0x56..=0x58 => Some(scan),
        _ => None,
    }
}

/// An evdev code as a Windows scan code and extended flag. `None` for keys Windows
/// can't take as a scan code (see [`KEY_PAUSE`]).
#[cfg_attr(not(windows), allow(dead_code))] // used by the receiving side on Windows
pub fn to_windows(code: u16) -> Option<(u16, bool)> {
    match code {
        69 => Some((0x45, true)),
        1..=83 | 86..=88 => Some((code, false)),
        _ => EXTENDED
            .iter()
            .find(|(_, k)| *k == code)
            .map(|(s, _)| (*s, true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_codes_roundtrip() {
        for scan in (0x01..=0x58).filter(|s| !(0x54..=0x55).contains(s) && *s != 0x45) {
            let code = from_windows(scan, false).unwrap();
            assert_eq!(to_windows(code), Some((scan, false)), "{scan:#x}");
        }
        for (scan, code) in EXTENDED {
            assert_eq!(from_windows(*scan, true), Some(*code));
            assert_eq!(to_windows(*code), Some((*scan, true)));
            assert!(valid(*code));
        }
        // A = 30, right Alt = 100, Up = 103 (Linux's KEY_A, KEY_RIGHTALT, KEY_UP).
        assert_eq!(from_windows(0x1E, false), Some(30));
        assert_eq!(from_windows(0x38, true), Some(100));
        assert_eq!(from_windows(0x48, true), Some(103));
        assert_eq!(from_windows(0x45, false), Some(KEY_PAUSE));
        assert_eq!(to_windows(KEY_PAUSE), None);
        assert!(!valid(0) && !valid(0x110));
    }
}
