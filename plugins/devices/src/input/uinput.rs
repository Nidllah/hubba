//! A virtual mouse and keyboard made with Linux's `/dev/uinput`: how input is replayed
//! under Wayland (Steam Deck desktop mode), where no program may move the pointer.
//!
//! The mouse is an *absolute* pointer (like a drawing tablet or a virtual machine's
//! mouse): positions span the whole desktop, so the pointer lands exactly where the
//! sender says, without the system's pointer acceleration in between.
//!
//! Opening `/dev/uinput` needs permission. Steam installs a udev rule that gives it to
//! the person at the screen, so on a Steam Deck (or anywhere with Steam) it just works.
//! Elsewhere, a udev rule like this one does the same:
//! `KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

use super::Wheel;
use crate::wire::Screen;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0;
const REL_HWHEEL: u16 = 0x06;
const REL_WHEEL: u16 = 0x08;
const REL_WHEEL_HI_RES: u16 = 0x0b;
const REL_HWHEEL_HI_RES: u16 = 0x0c;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;
const BUS_VIRTUAL: u16 = 0x06;

// ioctl numbers from <linux/uinput.h>: _IOW('U', n, int) and _IO('U', n).
const UI_SET_EVBIT: u64 = 0x4004_5564;
const UI_SET_KEYBIT: u64 = 0x4004_5565;
const UI_SET_RELBIT: u64 = 0x4004_5566;
const UI_SET_ABSBIT: u64 = 0x4004_5567;
const UI_DEV_CREATE: u64 = 0x5501;
const UI_DEV_DESTROY: u64 = 0x5502;

/// One virtual device. Destroyed when dropped.
struct Device {
    file: File,
}

impl Device {
    /// `abs`: the size of the absolute axes, for a pointer.
    fn create(
        name: &str,
        setup: impl Fn(&Device) -> bool,
        abs: Option<Screen>,
    ) -> Result<Self, String> {
        let file = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open("/dev/uinput")
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => {
                    "no permission to make a virtual mouse (/dev/uinput). Installing Steam, or a udev rule for uinput, allows it".to_owned()
                }
                _ => format!("can't open /dev/uinput ({e})"),
            })?;
        let dev = Device { file };
        if !setup(&dev) {
            return Err("the system refused the virtual device's setup".into());
        }
        // The legacy setup struct works on every kernel that has uinput.
        // SAFETY: an all-zero uinput_user_dev is a valid value.
        let mut info: libc::uinput_user_dev = unsafe { std::mem::zeroed() };
        for (d, s) in info.name.iter_mut().zip(name.bytes().take(70)) {
            *d = s as libc::c_char;
        }
        info.id.bustype = BUS_VIRTUAL;
        info.id.vendor = 0x6862; // "hb"
        info.id.product = 0x0001;
        info.id.version = 1;
        if let Some(s) = abs {
            info.absmax[ABS_X as usize] = s.w.saturating_sub(1) as i32;
            info.absmax[ABS_Y as usize] = s.h.saturating_sub(1) as i32;
        }
        // SAFETY: we write exactly the bytes of a plain C struct.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&info as *const libc::uinput_user_dev).cast::<u8>(),
                std::mem::size_of::<libc::uinput_user_dev>(),
            )
        };
        (&dev.file)
            .write_all(bytes)
            .map_err(|e| format!("can't set up the virtual device ({e})"))?;
        if !dev.ioctl(UI_DEV_CREATE, 0) {
            return Err("the system refused to make the virtual device".into());
        }
        Ok(dev)
    }

    fn ioctl(&self, request: u64, arg: i32) -> bool {
        // SAFETY: uinput ioctls that take an int (or nothing) by value.
        unsafe { libc::ioctl(self.file.as_raw_fd(), request as _, arg) >= 0 }
    }

    fn enable(&self, kind: u16, codes: impl IntoIterator<Item = u16>, set: u64) -> bool {
        self.ioctl(UI_SET_EVBIT, kind.into())
            && codes.into_iter().all(|c| self.ioctl(set, c.into()))
    }

    fn emit(&self, events: &[(u16, u16, i32)]) {
        let mut buf = Vec::with_capacity((events.len() + 1) * EVENT_SIZE);
        for &(kind, code, value) in events.iter().chain([(EV_SYN, SYN_REPORT, 0)].iter()) {
            // SAFETY: an all-zero input_event is valid; the kernel fills in the time.
            let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
            ev.type_ = kind;
            ev.code = code;
            ev.value = value;
            // SAFETY: plain C struct as bytes.
            buf.extend_from_slice(unsafe {
                std::slice::from_raw_parts(
                    (&ev as *const libc::input_event).cast::<u8>(),
                    EVENT_SIZE,
                )
            });
        }
        let _ = (&self.file).write_all(&buf);
    }
}

const EVENT_SIZE: usize = std::mem::size_of::<libc::input_event>();

impl Drop for Device {
    fn drop(&mut self) {
        self.ioctl(UI_DEV_DESTROY, 0);
    }
}

pub struct Injector {
    mouse: Device,
    keyboard: Device,
    wheel: Wheel,
}

impl Injector {
    pub fn new(screen: Screen) -> Result<Self, String> {
        let mouse = Device::create(
            "hubba mouse",
            |d| {
                d.enable(
                    EV_KEY,
                    [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE, BTN_SIDE, BTN_EXTRA],
                    UI_SET_KEYBIT,
                ) && d.enable(EV_ABS, [ABS_X, ABS_Y], UI_SET_ABSBIT)
                    && d.enable(
                        EV_REL,
                        [REL_WHEEL, REL_HWHEEL, REL_WHEEL_HI_RES, REL_HWHEEL_HI_RES],
                        UI_SET_RELBIT,
                    )
            },
            Some(screen),
        )?;
        let keyboard = Device::create(
            "hubba keyboard",
            |d| d.enable(EV_KEY, (1..=248).collect::<Vec<u16>>(), UI_SET_KEYBIT),
            None,
        )?;
        Ok(Self {
            mouse,
            keyboard,
            wheel: Wheel::default(),
        })
    }
}

impl super::Injector for Injector {
    fn move_to(&mut self, x: i32, y: i32) {
        self.mouse
            .emit(&[(EV_ABS, ABS_X, x.max(0)), (EV_ABS, ABS_Y, y.max(0))]);
    }

    fn button(&mut self, b: u8, down: bool) {
        let code = match b {
            2 => BTN_RIGHT,
            3 => BTN_MIDDLE,
            4 => BTN_SIDE,
            5 => BTN_EXTRA,
            _ => BTN_LEFT,
        };
        self.mouse.emit(&[(EV_KEY, code, down.into())]);
    }

    fn wheel(&mut self, dx: i32, dy: i32) {
        // Smooth scrolling for programs that read it, plus whole notches for the rest.
        let (nx, ny) = self.wheel.notches(dx, dy);
        let mut evs = Vec::with_capacity(4);
        if dy != 0 {
            evs.push((EV_REL, REL_WHEEL_HI_RES, dy));
        }
        if ny != 0 {
            evs.push((EV_REL, REL_WHEEL, ny));
        }
        if dx != 0 {
            evs.push((EV_REL, REL_HWHEEL_HI_RES, dx));
        }
        if nx != 0 {
            evs.push((EV_REL, REL_HWHEEL, nx));
        }
        if !evs.is_empty() {
            self.mouse.emit(&evs);
        }
    }

    fn key(&mut self, code: u16, down: bool, repeat: bool) {
        // The desktop repeats held keys by itself.
        if !repeat {
            self.keyboard.emit(&[(EV_KEY, code, down.into())]);
        }
    }
}
