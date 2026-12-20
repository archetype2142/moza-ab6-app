//! What each stick button does besides being a joystick button (the Mac's Bindings.swift): a key held for as
//! long as the button, a mouse click, or a sim event. MSFS still sees every button as a joystick button, so
//! leave a button unbound here to bind it in MSFS instead. Base buttons also drive their press lights.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::hid::{Stick, StickState};

/// Hat directions are bindable like buttons: ids 200–207, clockwise from up.
pub const HAT_BASE: u32 = 200;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Action {
    /// A Windows virtual-key code with modifiers (1 Ctrl, 2 Alt, 4 Shift, 8 Win), held while the button is.
    Key { vk: u16, mods: u8, label: String },
    /// left, right, middle, scroll_up, scroll_down
    Mouse { which: String },
    /// A sim event from the allowed list (sim.rs EVENTS), sent on press.
    Sim { event: String, value: i64 },
}

impl Action {
    pub fn summary(&self) -> String {
        match self {
            Action::Key { mods, label, .. } => {
                let mut s = String::new();
                if mods & 1 != 0 { s += "Ctrl+"; }
                if mods & 2 != 0 { s += "Alt+"; }
                if mods & 4 != 0 { s += "Shift+"; }
                if mods & 8 != 0 { s += "Win+"; }
                s + label
            }
            Action::Mouse { which } => match which.as_str() {
                "left" => "Left click".into(),
                "right" => "Right click".into(),
                "middle" => "Middle click".into(),
                "scroll_up" => "Scroll up".into(),
                "scroll_down" => "Scroll down".into(),
                w => w.replace('_', " "),
            },
            Action::Sim { event, .. } => event.clone(),
        }
    }
}

pub fn pressed(s: &StickState, id: u32) -> bool {
    if id >= HAT_BASE {
        s.hat == Some((id - HAT_BASE) as u8)
    } else {
        id < 128 && s.buttons & (1u128 << id) != 0
    }
}

/// Everything the engine needs from the settings, copied in so the poll never waits on the UI.
#[derive(Clone, Default)]
pub struct Config {
    pub enabled: bool,
    pub bindings: HashMap<u32, Action>,
    /// HID button id → base button 1–8 (learnt in the window)
    pub base_keys: HashMap<u32, u8>,
    pub press_lights: HashMap<u8, crate::base::PressLight>,
}

/// Polls the stick at 250 Hz and fires on each change. `config` is read every pass; `fire_sim` sends sim events;
/// `key_light` drives a base button's press light.
pub fn start(
    stick: Arc<Stick>,
    config: impl Fn() -> Config + Send + 'static,
    fire_sim: impl Fn(&str, i64) + Send + 'static,
    key_light: impl Fn(u8, bool, &crate::base::PressLight) + Send + 'static,
) {
    std::thread::Builder::new()
        .name("buttons".into())
        .spawn(move || {
            let mut prev = StickState::default();
            loop {
                std::thread::sleep(Duration::from_millis(4));
                let s = stick.state();
                if s.buttons == prev.buttons && s.hat == prev.hat {
                    continue;
                }
                let c = config();
                let changed = s.buttons ^ prev.buttons;
                let mut ids: Vec<u32> = (0..128u32).filter(|n| changed & (1u128 << n) != 0).collect();
                if s.hat != prev.hat {
                    if let Some(h) = prev.hat { ids.push(HAT_BASE + h as u32); }
                    if let Some(h) = s.hat { ids.push(HAT_BASE + h as u32); }
                }
                for id in ids {
                    let down = pressed(&s, id);
                    if c.enabled {
                        if let Some(a) = c.bindings.get(&id) {
                            fire(a, down, &fire_sim);
                        }
                    }
                    if let Some(n) = c.base_keys.get(&id) {
                        if let Some(l) = c.press_lights.get(n) {
                            key_light(*n, down, l);
                        }
                    }
                }
                prev = s;
            }
        })
        .ok();
}

fn fire(a: &Action, down: bool, fire_sim: &dyn Fn(&str, i64)) {
    match a {
        Action::Key { vk, mods, .. } => key(*vk, *mods, down),
        Action::Mouse { which } => mouse(which, down),
        Action::Sim { event, value } => {
            if down {
                fire_sim(event, *value);
            }
        }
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
    if up { flags |= KEYEVENTF_KEYUP; }
    if extended(vk) { flags |= KEYEVENTF_EXTENDEDKEY; }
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
        for m in &mod_keys { v.push(key_input(*m, false)); }
        v.push(key_input(vk, false));
    } else {
        v.push(key_input(vk, true));
        for m in mod_keys.iter().rev() { v.push(key_input(*m, true)); }
    }
    unsafe { SendInput(v.len() as u32, v.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

fn mouse(which: &str, down: bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let (flags, data): (u32, i32) = match (which, down) {
        ("left", true) => (MOUSEEVENTF_LEFTDOWN, 0),
        ("left", false) => (MOUSEEVENTF_LEFTUP, 0),
        ("right", true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        ("right", false) => (MOUSEEVENTF_RIGHTUP, 0),
        ("middle", true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        ("middle", false) => (MOUSEEVENTF_MIDDLEUP, 0),
        ("scroll_up", true) => (MOUSEEVENTF_WHEEL, 120),
        ("scroll_down", true) => (MOUSEEVENTF_WHEEL, -120),
        _ => return,
    };
    let i = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    unsafe { SendInput(1, &i, std::mem::size_of::<INPUT>() as i32) };
}
