//! What only Windows does for trim-core: key presses and mouse clicks for the stick's bindings (SendInput), and
//! noticing DCS.exe, which drives the base's force itself through DirectInput while it runs.

use trim_core::{Host, MouseAction};

pub struct WinHost;

impl Host for WinHost {
    /// `code` is a Windows virtual-key code; `mods` 1 Ctrl, 2 Alt, 4 Shift, 8 Win.
    fn key(&self, code: u16, mods: u8, down: bool) {
        key(code, mods, down);
    }

    fn mouse(&self, action: MouseAction, down: bool) {
        mouse(action, down);
    }
}

/// Keys that need the extended flag when sent as scan codes.
fn extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C | 0x6F | 0x90)
}

fn key_input(vk: u16, up: bool) -> windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    // scan codes: games that read the keyboard through DirectInput see them; plain VK events they can miss
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = KEYEVENTF_SCANCODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn key(vk: u16, mods: u8, down: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let mod_keys: Vec<u16> = [(1u8, VK_CONTROL), (2, VK_MENU), (4, VK_SHIFT), (8, VK_LWIN)]
        .iter()
        .filter(|(b, _)| mods & b != 0)
        .map(|(_, k)| *k)
        .collect();
    let mut v = Vec::new();
    if down {
        for m in &mod_keys {
            v.push(key_input(*m, false));
        }
        v.push(key_input(vk, false));
    } else {
        v.push(key_input(vk, true));
        for m in mod_keys.iter().rev() {
            v.push(key_input(*m, true));
        }
    }
    unsafe { SendInput(v.len() as u32, v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

fn mouse(action: MouseAction, down: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let (flags, data): (u32, i32) = match (action, down) {
        (MouseAction::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseAction::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseAction::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseAction::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseAction::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseAction::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseAction::ScrollUp, true) => (MOUSEEVENTF_WHEEL, 120),
        (MouseAction::ScrollDown, true) => (MOUSEEVENTF_WHEEL, -120),
        _ => return,
    };
    let i = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    unsafe { SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) };
}

/// Process names that mean DCS owns the base. The dedicated server ("DCS_server.exe") has no cockpit and no
/// force feedback, so it isn't one.
const DCS_PROCESSES: &[&str] = &["dcs.exe"];

/// DCS.exe is running: it drives the base's force, so Trim hands the base over.
pub fn dcs_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase();
            if DCS_PROCESSES.contains(&name.as_str()) {
                found = true;
                break;
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}
