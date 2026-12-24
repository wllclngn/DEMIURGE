// gk_probe: The QEMU suite's keyboard for GORDIAN KNOT (tests/qemu/
// gk_suite.py). Built as an example so it is never installed with the
// product. It runs inside the guest only, as root, and types through a
// keyboard of its own on /dev/uinput, so a key reaches the lock as the
// kernel hands one over from a real keyboard:
//
//   gk-probe uinput-type TEXT     letters, digits, '-', '_' and spaces
//   gk-probe uinput-key NAME      enter, backspace, escape, up, f1,
//                                 ctrl+u, num_lock, kp0 .. kp9

use std::time::Duration;

const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;
const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const KEY_ESC: u16 = 1;
const KEY_BACKSPACE: u16 = 14;
const KEY_U: u16 = 22;
const KEY_ENTER: u16 = 28;
const KEY_LEFTCTRL: u16 = 29;
const KEY_LEFTSHIFT: u16 = 42;
const KEY_F1: u16 = 59;
const KEY_NUMLOCK: u16 = 69;
const KEY_UP: u16 = 103;
// The keypad's 0 to 9.
const KEY_KP: [u16; 10] = [82, 79, 80, 81, 75, 76, 77, 71, 72, 73];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("uinput-type"), Some(text)) => type_text(text),
        (Some("uinput-key"), Some(name)) => key(name),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("usage: gk-probe uinput-type TEXT | uinput-key NAME");
    std::process::exit(2);
}

// Linux key codes for the US layout; (code, shift).
fn code(c: char) -> Option<(u16, bool)> {
    const ROW_QWERTY: &str = "qwertyuiop";
    const ROW_ASDF: &str = "asdfghjkl";
    const ROW_ZXCV: &str = "zxcvbnm";
    let lower = c.to_ascii_lowercase();
    let shift = c.is_ascii_uppercase();
    if let Some(i) = ROW_QWERTY.find(lower) {
        return Some((16 + i as u16, shift));
    }
    if let Some(i) = ROW_ASDF.find(lower) {
        return Some((30 + i as u16, shift));
    }
    if let Some(i) = ROW_ZXCV.find(lower) {
        return Some((44 + i as u16, shift));
    }
    match c {
        '1'..='9' => Some((2 + (c as u16 - '1' as u16), false)),
        '0' => Some((11, false)),
        '-' => Some((12, false)),
        '_' => Some((12, true)),
        ' ' => Some((57, false)),
        _ => None,
    }
}

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [u8; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    time: libc::timeval,
    kind: u16,
    code: u16,
    value: i32,
}

struct Device(i32);

impl Device {
    fn create() -> Device {
        let path = std::ffi::CString::new("/dev/uinput").unwrap();
        let fd = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_NONBLOCK) };
        assert!(fd >= 0, "open /dev/uinput: {}", std::io::Error::last_os_error());
        unsafe {
            libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int);
            for k in 1..=120 {
                libc::ioctl(fd, UI_SET_KEYBIT, k as libc::c_int);
            }
            let mut setup = UinputSetup {
                id: InputId { bustype: 0x06, vendor: 0x1234, product: 0x5678, version: 1 },
                name: [0; 80],
                ff_effects_max: 0,
            };
            setup.name[..12].copy_from_slice(b"gk-probe-kbd");
            assert_eq!(libc::ioctl(fd, UI_DEV_SETUP, &setup), 0, "UI_DEV_SETUP");
            assert_eq!(libc::ioctl(fd, UI_DEV_CREATE), 0, "UI_DEV_CREATE");
        }
        // Let the kernel's keyboard handler and logind attach.
        std::thread::sleep(Duration::from_millis(800));
        Device(fd)
    }

    fn emit(&self, kind: u16, code: u16, value: i32) {
        let ev = InputEvent { time: libc::timeval { tv_sec: 0, tv_usec: 0 }, kind, code, value };
        let n = unsafe {
            libc::write(self.0, &ev as *const InputEvent as *const libc::c_void, std::mem::size_of::<InputEvent>())
        };
        assert_eq!(n as usize, std::mem::size_of::<InputEvent>(), "uinput write");
    }

    fn press(&self, code: u16, value: i32) {
        self.emit(EV_KEY, code, value);
        self.emit(EV_SYN, 0, 0);
    }

    // `code` pressed and let go with `held` down around it.
    fn tap(&self, code: u16, held: &[u16]) {
        for &k in held {
            self.press(k, 1);
        }
        self.press(code, 1);
        self.press(code, 0);
        for &k in held.iter().rev() {
            self.press(k, 0);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        std::thread::sleep(Duration::from_millis(200));
        unsafe {
            libc::ioctl(self.0, UI_DEV_DESTROY);
            libc::close(self.0);
        }
    }
}

fn type_text(text: &str) {
    let codes: Vec<(u16, bool)> = text
        .chars()
        .map(|c| {
            code(c).unwrap_or_else(|| {
                eprintln!("gk-probe: uinput-type has no key for {c:?}");
                std::process::exit(2);
            })
        })
        .collect();
    let dev = Device::create();
    for (code, shift) in codes {
        dev.tap(code, if shift { &[KEY_LEFTSHIFT] } else { &[] });
    }
}

fn key(name: &str) {
    let (code, held): (u16, &[u16]) = match name {
        "enter" => (KEY_ENTER, &[]),
        "backspace" => (KEY_BACKSPACE, &[]),
        "escape" => (KEY_ESC, &[]),
        "up" => (KEY_UP, &[]),
        "f1" => (KEY_F1, &[]),
        "ctrl+u" => (KEY_U, &[KEY_LEFTCTRL]),
        "num_lock" => (KEY_NUMLOCK, &[]),
        kp => match kp.strip_prefix("kp").and_then(|d| d.parse::<usize>().ok()).filter(|&d| d < 10) {
            Some(d) => (KEY_KP[d], &[]),
            None => usage(),
        },
    };
    Device::create().tap(code, held);
}
