//! This computer's battery: how full it is and whether it is plugged in.
//!
//! Paired devices tell each other this ([`crate::wire::Msg::Battery`]) so the Devices
//! page and agents can show every device's battery. A computer without a battery (a
//! desktop) reads `None` and shows nothing.
//!
//! Reading is cheap on every OS (a few small files in `/sys` on Linux, one call on
//! Windows, one IOKit query on macOS), and the service only reads it every
//! [`crate::service::BATTERY_CHECK`].

use serde::{Deserialize, Serialize};

/// The battery's charge and whether the computer is on power.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// 0 to 100.
    pub percent: u8,
    /// Plugged in: charging, or full and on power.
    pub charging: bool,
}

/// Below this (and not plugged in) a battery shows red on the Devices page.
pub const LOW: u8 = 20;

impl Battery {
    /// Running low: under [`LOW`] percent and not plugged in.
    pub fn is_low(self) -> bool {
        self.percent < LOW && !self.charging
    }

    /// A battery from another device, if its numbers make sense.
    pub fn checked(self) -> Option<Battery> {
        (self.percent <= 100).then_some(self)
    }
}

/// Tests on a computer without a battery pretend to have this one.
#[cfg(test)]
pub static FAKE: std::sync::Mutex<Option<Battery>> = std::sync::Mutex::new(None);

/// This computer's battery right now. `None`: there is none (or it can't be read).
pub fn read() -> Option<Battery> {
    #[cfg(test)]
    if let Some(b) = *FAKE.lock().unwrap() {
        return Some(b);
    }
    #[cfg(feature = "phone")]
    return crate::phone::battery();
    #[cfg(all(target_os = "linux", not(feature = "phone")))]
    return linux::read(std::path::Path::new("/sys/class/power_supply"));
    #[cfg(windows)]
    return windows::read();
    #[cfg(target_os = "macos")]
    return macos::read();
    #[cfg(not(any(feature = "phone", target_os = "linux", windows, target_os = "macos")))]
    None
}

/// Combine several batteries (some laptops have two) into one percentage: by stored
/// energy when every battery reports it, otherwise the plain average.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos")),
    allow(
        dead_code,
        reason = "only the Linux and macOS readers combine batteries"
    )
)]
fn combine(cells: &[(f64, Option<(f64, f64)>)]) -> Option<u8> {
    if cells.is_empty() {
        return None;
    }
    let energy: Option<(f64, f64)> = cells.iter().try_fold((0.0, 0.0), |(n, f), c| {
        c.1.map(|(now, full)| (n + now, f + full))
    });
    let pct = match energy {
        Some((now, full)) if full > 0.0 => now / full * 100.0,
        _ => cells.iter().map(|c| c.0).sum::<f64>() / cells.len() as f64,
    };
    Some(pct.round().clamp(0.0, 100.0) as u8)
}

#[cfg(target_os = "linux")]
mod linux {
    //! `/sys/class/power_supply/<name>/`: `type` is "Battery", "Mains", "USB"…;
    //! `scope` "Device" marks a peripheral's battery (a wireless mouse), not ours.

    use super::{combine, Battery};
    use std::fs;
    use std::path::Path;

    fn field(dir: &Path, name: &str) -> Option<String> {
        let s = fs::read_to_string(dir.join(name)).ok()?;
        Some(s.trim().to_owned())
    }

    fn number(dir: &Path, name: &str) -> Option<f64> {
        field(dir, name)?.parse().ok()
    }

    pub fn read(root: &Path) -> Option<Battery> {
        let mut cells = Vec::new();
        let mut charging = false;
        for entry in fs::read_dir(root).ok()?.flatten() {
            let dir = entry.path();
            if field(&dir, "scope").as_deref() == Some("Device") {
                continue;
            }
            match field(&dir, "type").as_deref() {
                Some("Battery") => {
                    if field(&dir, "present").as_deref() == Some("0") {
                        continue;
                    }
                    let energy = number(&dir, "energy_now")
                        .zip(number(&dir, "energy_full"))
                        .or_else(|| number(&dir, "charge_now").zip(number(&dir, "charge_full")));
                    let Some(pct) = number(&dir, "capacity")
                        .or_else(|| energy.and_then(|(n, f)| (f > 0.0).then_some(n / f * 100.0)))
                    else {
                        continue;
                    };
                    cells.push((pct, energy));
                    // "Not charging" is left out: some firmware says it on battery too.
                    // A plugged-in charger still shows up as Mains/USB online below.
                    charging |=
                        matches!(field(&dir, "status").as_deref(), Some("Charging" | "Full"));
                }
                Some("Mains" | "USB" | "USB_C" | "USB_PD") => {
                    charging |= field(&dir, "online").as_deref() == Some("1");
                }
                _ => {}
            }
        }
        Some(Battery {
            percent: combine(&cells)?,
            charging,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn supply(root: &Path, name: &str, fields: &[(&str, &str)]) {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (k, v) in fields {
                fs::write(dir.join(k), format!("{v}\n")).unwrap();
            }
        }

        fn root(name: &str) -> std::path::PathBuf {
            let r =
                std::env::temp_dir().join(format!("hubba-battery-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&r);
            fs::create_dir_all(&r).unwrap();
            r
        }

        #[test]
        fn desktop_has_none() {
            let r = root("desktop");
            assert_eq!(read(&r), None);
            // A wireless mouse's battery isn't the computer's.
            supply(
                &r,
                "hidpp_battery_0",
                &[("type", "Battery"), ("scope", "Device"), ("capacity", "40")],
            );
            assert_eq!(read(&r), None);
            assert_eq!(read(&r.join("missing")), None);
            fs::remove_dir_all(&r).unwrap();
        }

        #[test]
        fn laptop_on_battery_and_plugged_in() {
            let r = root("laptop");
            supply(
                &r,
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("capacity", "57"),
                    ("status", "Discharging"),
                ],
            );
            supply(&r, "AC", &[("type", "Mains"), ("online", "0")]);
            assert_eq!(
                read(&r),
                Some(Battery {
                    percent: 57,
                    charging: false
                })
            );
            supply(&r, "AC", &[("type", "Mains"), ("online", "1")]);
            supply(
                &r,
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("capacity", "57"),
                    ("status", "Not charging"),
                ],
            );
            assert_eq!(
                read(&r),
                Some(Battery {
                    percent: 57,
                    charging: true
                })
            );
            fs::remove_dir_all(&r).unwrap();
        }

        #[test]
        fn steam_deck_charging() {
            // The Deck: BAT1 + ACAD, charge_* instead of energy_*.
            let r = root("deck");
            supply(
                &r,
                "BAT1",
                &[
                    ("type", "Battery"),
                    ("capacity", "83"),
                    ("status", "Charging"),
                    ("charge_now", "4150000"),
                    ("charge_full", "5000000"),
                ],
            );
            supply(&r, "ACAD", &[("type", "Mains"), ("online", "1")]);
            assert_eq!(
                read(&r),
                Some(Battery {
                    percent: 83,
                    charging: true
                })
            );
            fs::remove_dir_all(&r).unwrap();
        }

        #[test]
        fn two_batteries_weighted_by_energy() {
            let r = root("two");
            supply(
                &r,
                "BAT0",
                &[
                    ("type", "Battery"),
                    ("capacity", "100"),
                    ("status", "Full"),
                    ("energy_now", "24000000"),
                    ("energy_full", "24000000"),
                ],
            );
            supply(
                &r,
                "BAT1",
                &[
                    ("type", "Battery"),
                    ("capacity", "0"),
                    ("status", "Discharging"),
                    ("energy_now", "0"),
                    ("energy_full", "72000000"),
                ],
            );
            assert_eq!(read(&r).map(|b| b.percent), Some(25));
            // No capacity file: worked out from energy.
            supply(
                &r,
                "BAT0",
                &[("type", "Battery"), ("capacity", "x"), ("present", "0")],
            );
            supply(
                &r,
                "BAT1",
                &[
                    ("type", "Battery"),
                    ("energy_now", "36000000"),
                    ("energy_full", "72000000"),
                ],
            );
            fs::remove_file(r.join("BAT1/capacity")).unwrap();
            assert_eq!(read(&r).map(|b| b.percent), Some(50));
            fs::remove_dir_all(&r).unwrap();
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::Battery;
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;
    const CHARGING: u8 = 8;

    pub fn read() -> Option<Battery> {
        // SAFETY: an all-zero SYSTEM_POWER_STATUS is a valid value; the call only
        // fills it in.
        let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: plain query into a struct we own.
        if unsafe { GetSystemPowerStatus(&raw mut s) } == 0 {
            return None;
        }
        let flag = s.BatteryFlag;
        if flag == UNKNOWN || flag & NO_BATTERY != 0 || s.BatteryLifePercent > 100 {
            return None;
        }
        Some(Battery {
            percent: s.BatteryLifePercent,
            charging: s.ACLineStatus == 1 || flag & CHARGING != 0,
        })
    }
}

#[cfg(target_os = "macos")]
mod macos {
    //! IOKit's power sources: the internal battery's "Current Capacity" out of "Max
    //! Capacity", and whether the computer runs on "AC Power".

    use super::Battery;
    use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef};
    use core_foundation_sys::base::{
        kCFAllocatorDefault, CFEqual, CFGetTypeID, CFRelease, CFTypeRef,
    };
    use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
    use core_foundation_sys::number::{
        kCFNumberSInt32Type, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef,
    };
    use core_foundation_sys::string::{
        kCFStringEncodingUTF8, CFStringCreateWithCString, CFStringRef,
    };
    use std::ffi::CStr;

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> CFTypeRef;
        fn IOPSCopyPowerSourcesList(blob: CFTypeRef) -> CFArrayRef;
        fn IOPSGetPowerSourceDescription(blob: CFTypeRef, ps: CFTypeRef) -> CFDictionaryRef;
        fn IOPSGetProvidingPowerSourceType(blob: CFTypeRef) -> CFStringRef;
    }

    /// A CFString we made, released when dropped.
    struct Str(CFStringRef);

    impl Str {
        fn new(s: &CStr) -> Option<Str> {
            // SAFETY: a valid C string; the result is owned by us (released in Drop).
            let r = unsafe {
                CFStringCreateWithCString(kCFAllocatorDefault, s.as_ptr(), kCFStringEncodingUTF8)
            };
            (!r.is_null()).then_some(Str(r))
        }
    }

    impl Drop for Str {
        fn drop(&mut self) {
            // SAFETY: we own this reference (see `new`).
            unsafe { CFRelease(self.0.cast()) };
        }
    }

    /// A Core Foundation object we got from a Copy function, released when dropped.
    struct Owned(CFTypeRef);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: we own this reference (it came from a Copy function).
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn number(dict: CFDictionaryRef, key: &Str) -> Option<i32> {
        // SAFETY: `dict` is a live dictionary and `key` a live string; the value isn't
        // ours (Get rule) and is only read while `dict` lives.
        unsafe {
            let v = CFDictionaryGetValue(dict, key.0.cast());
            if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0i32;
            CFNumberGetValue(v as CFNumberRef, kCFNumberSInt32Type, (&raw mut out).cast())
                .then_some(out)
        }
    }

    fn equals(dict: CFDictionaryRef, key: &Str, want: &Str) -> bool {
        // SAFETY: as in `number`; CFEqual accepts any two objects.
        unsafe {
            let v = CFDictionaryGetValue(dict, key.0.cast());
            !v.is_null() && CFEqual(v, want.0.cast()) != 0
        }
    }

    pub fn read() -> Option<Battery> {
        let k_type = Str::new(c"Type")?;
        let internal = Str::new(c"InternalBattery")?;
        let k_now = Str::new(c"Current Capacity")?;
        let k_max = Str::new(c"Max Capacity")?;
        let ac = Str::new(c"AC Power")?;
        // SAFETY: Copy functions give us references we release (Owned); the
        // descriptions and the providing type are borrowed from `info` while it lives.
        unsafe {
            let info = Owned(IOPSCopyPowerSourcesInfo());
            if info.0.is_null() {
                return None;
            }
            let list = Owned(IOPSCopyPowerSourcesList(info.0).cast());
            if list.0.is_null() {
                return None;
            }
            let mut cells = Vec::new();
            for i in 0..CFArrayGetCount(list.0.cast()) {
                let ps = CFArrayGetValueAtIndex(list.0.cast(), i);
                let d = IOPSGetPowerSourceDescription(info.0, ps);
                if d.is_null() || !equals(d, &k_type, &internal) {
                    continue;
                }
                if let (Some(now), Some(max)) = (number(d, &k_now), number(d, &k_max)) {
                    if max > 0 {
                        cells.push((f64::from(now) / f64::from(max) * 100.0, None));
                    }
                }
            }
            let source = IOPSGetProvidingPowerSourceType(info.0);
            let charging = !source.is_null() && CFEqual(source.cast(), ac.0.cast()) != 0;
            Some(Battery {
                percent: super::combine(&cells)?,
                charging,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_rounds_and_averages() {
        assert_eq!(combine(&[]), None);
        assert_eq!(combine(&[(99.6, None)]), Some(100));
        assert_eq!(combine(&[(40.0, None), (61.0, None)]), Some(51));
        // Energy wins over the reported percentages when every cell has it.
        assert_eq!(
            combine(&[(90.0, Some((9.0, 10.0))), (10.0, Some((10.0, 90.0)))]),
            Some(19)
        );
        assert_eq!(combine(&[(140.0, None)]), Some(100));
    }

    #[test]
    fn other_devices_numbers_are_checked() {
        assert!(Battery {
            percent: 100,
            charging: true
        }
        .checked()
        .is_some());
        assert!(Battery {
            percent: 101,
            charging: false
        }
        .checked()
        .is_none());
    }

    #[test]
    fn low_means_under_20_and_not_plugged_in() {
        let b = |percent, charging| Battery { percent, charging };
        assert!(b(19, false).is_low());
        assert!(b(0, false).is_low());
        assert!(!b(20, false).is_low());
        assert!(!b(5, true).is_low());
    }

    #[test]
    fn reading_never_panics() {
        let _ = read();
    }
}
