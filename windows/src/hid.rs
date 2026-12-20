//! The AB6's USB HID side on Windows: input report 0x01 (8 axes, a hat, 128 buttons) read on a thread of its
//! own at the base's ~1000 Hz, and the output and feature reports that force feedback uses (ffb.rs).
//!
//! Plain Win32 HID (hid.dll + SetupAPI): the device is opened shared, so MSFS keeps reading the stick as an
//! ordinary joystick while Trim reads it too and sends its force reports. Two handles: synchronous I/O on one
//! handle is serialised by Windows, and the reader's ReadFile must never hold up a force report.

use crate::log;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;

pub const VENDOR: u16 = 0x346E;
pub const PRODUCTS: [u16; 2] = [0x1002, 0x1000]; // AB6, AB9

/// One reading of the stick, as the base reports it.
#[derive(Clone, Copy, PartialEq)]
pub struct StickState {
    /// X, Y, Z, Rx, Ry, Rz, Slider, Dial: 0ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦65535, 32767 is centre.
    pub axes: [u16; 8],
    /// 0ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦7 clockwise from up; None when centred.
    pub hat: Option<u8>,
    /// bit n = button n+1
    pub buttons: u128,
}

impl Default for StickState {
    /// Centred: what an unplugged or not-yet-read stick counts as.
    fn default() -> Self {
        StickState { axes: [32768; 8], hat: None, buttons: 0 }
    }
}

impl StickState {
    /// -1ÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦1 around centre. Pitch (axis 1): + is back, towards the pilot.
    pub fn normalized(&self, axis: usize) -> f64 {
        (self.axes[axis] as f64 - 32767.5) / 32767.5
    }
}

struct Open {
    write: HANDLE,
    out_len: usize,
    feat_len: usize,
}
unsafe impl Send for Open {}

pub struct Stick {
    open: Mutex<Option<Open>>,
    state: Mutex<StickState>,
    pub connected: AtomicBool,
    pub reports: AtomicU64,
    pub name: Mutex<String>,
}

/// Device interface paths of every present HID device.
fn hid_paths() -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(&guid, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == -1 {
            return out;
        }
        let mut i = 0;
        loop {
            let mut ifd: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            ifd.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, i, &mut ifd) == 0 {
                break;
            }
            i += 1;
            let mut need = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &ifd, std::ptr::null_mut(), 0, &mut need, std::ptr::null_mut());
            if need < 8 {
                continue;
            }
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W: cbSize (8 on x64) then the path
            let mut buf = vec![0u64; (need as usize + 7) / 8];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &ifd, detail, need, std::ptr::null_mut(), std::ptr::null_mut()) == 0 {
                continue;
            }
            let p = std::ptr::addr_of!((*detail).DevicePath) as *const u16;
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let mut v = std::slice::from_raw_parts(p, n).to_vec();
            v.push(0);
            out.push(v);
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    out
}

unsafe fn open_path(path: &[u16]) -> HANDLE {
    CreateFileW(
        path.as_ptr(),
        GENERIC_READ | GENERIC_WRITE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        std::ptr::null(),
        OPEN_EXISTING,
        0,
        std::ptr::null_mut(),
    )
}

/// The base's joystick collection: (path, input, output, feature report lengths, product name).
fn find() -> Option<(Vec<u16>, usize, usize, usize, String)> {
    for path in hid_paths() {
        unsafe {
            // attributes and caps need no access rights, so a device another program holds still answers
            let h = CreateFileW(path.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
            if h == INVALID_HANDLE_VALUE {
                continue;
            }
            let mut a: HIDD_ATTRIBUTES = std::mem::zeroed();
            a.Size = std::mem::size_of::<HIDD_ATTRIBUTES>() as u32;
            let ok = HidD_GetAttributes(h, &mut a) != 0 && a.VendorID == VENDOR && PRODUCTS.contains(&a.ProductID);
            let mut found = None;
            if ok {
                let mut pp: PHIDP_PREPARSED_DATA = 0;
                if HidD_GetPreparsedData(h, &mut pp) != 0 {
                    let mut caps: HIDP_CAPS = std::mem::zeroed();
                    let st = HidP_GetCaps(pp, &mut caps);
                    HidD_FreePreparsedData(pp);
                    // usage page 1 (generic desktop), usage 4 (joystick)
                    if st == HIDP_STATUS_SUCCESS && caps.UsagePage == 1 && caps.Usage == 4 {
                        let mut name = [0u16; 128];
                        let n = if HidD_GetProductString(h, name.as_mut_ptr() as _, 256) != 0 {
                            String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)])
                        } else {
                            "MOZA base".into()
                        };
                        found = Some((path.clone(), caps.InputReportByteLength as usize, caps.OutputReportByteLength as usize,
                                      caps.FeatureReportByteLength as usize, n));
                    }
                }
            }
            CloseHandle(h);
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

impl Stick {
    pub fn new() -> Arc<Stick> {
        Arc::new(Stick {
            open: Mutex::new(None),
            state: Mutex::new(StickState::default()),
            connected: AtomicBool::new(false),
            reports: AtomicU64::new(0),
            name: Mutex::new(String::new()),
        })
    }

    pub fn state(&self) -> StickState {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Finds the base, reads it, and finds it again whenever it goes. Runs for ever on its own thread.
    pub fn start(self: &Arc<Self>, on_connect: impl Fn(bool) + Send + 'static) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("hid".into())
            .spawn(move || {
                let mut told = false;
                loop {
                    let Some((path, in_len, out_len, feat_len, name)) = find() else {
                        if !told {
                            log("hid: no MOZA base found (VID 346E); looking every 2 s");
                            told = true;
                        }
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    };
                    let (read, write) = unsafe { (open_path(&path), open_path(&path)) };
                    if read == INVALID_HANDLE_VALUE || write == INVALID_HANDLE_VALUE {
                        let err = unsafe { GetLastError() };
                        log(&format!("hid: found {name} but couldn't open it (error {err}); trying again in 5 s"));
                        unsafe {
                            if read != INVALID_HANDLE_VALUE { CloseHandle(read); }
                            if write != INVALID_HANDLE_VALUE { CloseHandle(write); }
                        }
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                    told = false;
                    log(&format!("hid: {name} open (input {in_len}, output {out_len}, feature {feat_len} bytes)"));
                    *me.name.lock().unwrap_or_else(|e| e.into_inner()) = name;
                    *me.open.lock().unwrap_or_else(|e| e.into_inner()) = Some(Open { write, out_len, feat_len });
                    me.connected.store(true, Ordering::SeqCst);
                    on_connect(true);
                    me.read_loop(read, in_len.max(34));
                    // gone
                    me.connected.store(false, Ordering::SeqCst);
                    if let Some(o) = me.open.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        unsafe { CloseHandle(o.write) };
                    }
                    unsafe { CloseHandle(read) };
                    *me.state.lock().unwrap_or_else(|e| e.into_inner()) = StickState::default();
                    log("hid: the base went away");
                    on_connect(false);
                    std::thread::sleep(Duration::from_secs(1));
                }
            })
            .ok();
    }

    fn read_loop(&self, h: HANDLE, len: usize) {
        let mut buf = vec![0u8; len];
        loop {
            let mut got = 0u32;
            let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), len as u32, &mut got, std::ptr::null_mut()) };
            if ok == 0 {
                return;
            }
            if got >= 34 && buf[0] == 1 {
                self.reports.fetch_add(1, Ordering::Relaxed);
                *self.state.lock().unwrap_or_else(|e| e.into_inner()) = parse(&buf);
            }
        }
    }

    /// An output report (first byte its id), padded to the collection's output length as Windows requires.
    pub fn set_output(&self, r: &[u8]) -> bool {
        let g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let Some(o) = g.as_ref() else { return false };
        let mut buf = vec![0u8; o.out_len.max(r.len())];
        buf[..r.len()].copy_from_slice(r);
        let mut wrote = 0u32;
        unsafe { WriteFile(o.write, buf.as_ptr(), buf.len() as u32, &mut wrote, std::ptr::null_mut()) != 0 }
    }

    pub fn set_feature(&self, r: &[u8]) -> bool {
        let g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let Some(o) = g.as_ref() else { return false };
        let mut buf = vec![0u8; o.feat_len.max(r.len())];
        buf[..r.len()].copy_from_slice(r);
        unsafe { HidD_SetFeature(o.write, buf.as_mut_ptr() as _, buf.len() as u32) != 0 }
    }

    pub fn get_feature(&self, id: u8) -> Option<Vec<u8>> {
        let g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let o = g.as_ref()?;
        let mut buf = vec![0u8; o.feat_len.max(8)];
        buf[0] = id;
        let ok = unsafe { HidD_GetFeature(o.write, buf.as_mut_ptr() as _, buf.len() as u32) != 0 };
        ok.then_some(buf)
    }
}

/// Report 0x01: [id] [8 ÃƒÆ’Ã¢â‚¬â€ u16 axes] [hat:4 | buttonsÃƒÂ¢Ã¢â€šÂ¬Ã‚Â¦]. The hat sits in the low nibble of byte 17 and the 128
/// button bits follow, starting at bit 4 of that byte.
fn parse(r: &[u8]) -> StickState {
    let mut s = StickState::default();
    for i in 0..8 {
        s.axes[i] = r[1 + i * 2] as u16 | (r[2 + i * 2] as u16) << 8;
    }
    let hat = r[17] & 0x0F;
    s.hat = (hat < 8).then_some(hat);
    let mut b: u128 = 0;
    for n in 0..128usize {
        let bit = 4 + n;
        let byte = 17 + bit / 8;
        if byte < r.len() && r[byte] & (1 << (bit % 8)) != 0 {
            b |= 1 << n;
        }
    }
    s.buttons = b;
    s
}

