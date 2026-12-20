//! The teach pass: MOZA doesn't publish which HID button each control is, so Trim learns it. The drawing lives in
//! the UI (StickLayout.swift); the order and the names live here so both apps teach the same way.

use std::collections::HashMap;

/// (control id, legend, shape, inputs) in the order the teach pass walks.
const CONTROLS: &[(&str, &str, Shape, &[&str])] = &[
    ("trigger", "Trigger", Shape::Trigger, &["1", "2"]),
    ("launch", "LAUNCH", Shape::Button, &[""]),
    ("data", "DATA", Shape::Hat5, &["up", "right", "down", "left", "push"]),
    ("tgt", "TGT", Shape::Hat5, &["up", "right", "down", "left", "push"]),
    ("rev", "REV", Shape::Button, &[""]),
    ("pov", "POV", Shape::Ministick, &["push", "up", "right", "down", "left"]),
    ("def", "DEF", Shape::Hat5, &["up", "right", "down", "left", "push"]),
    ("tgl", "TGL", Shape::Button, &[""]),
    ("ctl", "CTL", Shape::Hat5, &["forward", "back", "push"]),
    ("nws", "Pinky", Shape::Button, &[""]),
];

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Button,
    Hat5,
    Trigger,
    Ministick,
}

/// "data.up", "launch", "base3" …
pub fn teach_order() -> Vec<String> {
    let mut v: Vec<String> = CONTROLS
        .iter()
        .flat_map(|(id, _, _, inputs)| inputs.iter().map(move |p| if p.is_empty() { id.to_string() } else { format!("{id}.{p}") }))
        .collect();
    v.extend((1..=8).map(|n| format!("base{n}")));
    v
}

/// "DATA up", "Trigger, first stage", "Base button 3".
pub fn label(key: &str) -> String {
    if let Some(n) = key.strip_prefix("base") {
        return format!("Base button {n}");
    }
    let (id, part) = key.split_once('.').unwrap_or((key, ""));
    let Some((_, legend, shape, _)) = CONTROLS.iter().find(|c| c.0 == id) else { return key.to_string() };
    match (shape, part) {
        (Shape::Trigger, "1") => "Trigger, first stage".into(),
        (Shape::Trigger, "2") => "Trigger, all the way".into(),
        (Shape::Ministick, "push") => "POV stick, pressed in".into(),
        (Shape::Ministick, p) => format!("POV {p}"),
        (_, "") => format!("{legend} button"),
        (_, p) => format!("{legend} {p}"),
    }
}

/// The base button (1–8) a HID button is, from the teach pass.
pub fn base_button(input_map: &HashMap<String, u32>, hid: u32) -> Option<u8> {
    input_map.iter().find(|(k, v)| **v == hid && k.starts_with("base")).and_then(|(k, _)| k[4..].parse().ok())
}

#[derive(Clone, Debug, Default)]
pub struct Teach {
    /// The index in `teach_order` being asked for, or None when not teaching.
    pub index: Option<usize>,
    /// Reteaching one input on its own: its key.
    pub only: Option<String>,
    pub note: Option<String>,
    last_taught: Option<f64>,
}

impl Teach {
    pub fn active(&self) -> bool {
        self.index.is_some() || self.only.is_some()
    }

    pub fn target(&self) -> Option<String> {
        if let Some(k) = &self.only {
            return Some(k.clone());
        }
        let order = teach_order();
        self.index.and_then(|i| order.get(i).cloned())
    }

    pub fn start(&mut self, input_map: &mut HashMap<String, u32>) {
        self.only = None;
        input_map.clear();
        self.note = None;
        self.index = Some(0);
    }

    pub fn one(&mut self, key: &str) {
        self.index = None;
        self.note = None;
        self.only = Some(key.to_string());
    }

    pub fn skip(&mut self) {
        self.advance();
    }

    pub fn back(&mut self, input_map: &mut HashMap<String, u32>) {
        let Some(i) = self.index.filter(|i| *i > 0) else { return };
        self.index = Some(i - 1);
        input_map.remove(&teach_order()[i - 1]);
        self.note = None;
    }

    pub fn stop(&mut self) {
        self.index = None;
        self.only = None;
        self.note = None;
    }

    fn advance(&mut self) {
        let Some(i) = self.index else { return };
        let n = teach_order().len();
        self.index = (i + 1 < n).then_some(i + 1);
        if self.index.is_none() {
            self.note = Some("Done. Your stick is mapped.".into());
        }
    }

    /// A press while teaching. Returns the button if it was learnt (to add to the known buttons).
    pub fn press(&mut self, n: u32, now: f64, input_map: &mut HashMap<String, u32>) -> Option<u32> {
        // one input per press, even if two buttons go down in the same instant
        let target = self.target()?;
        if n >= crate::types::HAT_BASE || self.last_taught.is_some_and(|t| now - t <= 0.15) {
            return None;
        }
        if self.only.is_some() {
            // a single reteach wins: whatever input had this button before gives it up
            let previous = input_map.iter().find(|(k, v)| **v == n && **k != target).map(|(k, _)| k.clone());
            if let Some(p) = &previous {
                input_map.remove(p);
            }
            input_map.insert(target.clone(), n);
            self.last_taught = Some(now);
            self.only = None;
            let moved = previous.map(|k| format!(" (it was {}; that one is now unknown)", label(&k))).unwrap_or_default();
            self.note = Some(format!("{} is B{}{moved}.", label(&target), n + 1));
            return Some(n);
        }
        if let Some((other, _)) = input_map.iter().find(|(k, v)| **v == n && **k != target) {
            self.note = Some(format!("B{} is already {}. Press {}, or skip it.", n + 1, label(other), label(&target)));
            return None;
        }
        input_map.insert(target, n);
        self.last_taught = Some(now);
        self.note = None;
        self.advance();
        Some(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_labels() {
        let o = teach_order();
        assert_eq!(o[0], "trigger.1");
        assert_eq!(o.len(), 2 + 1 + 5 + 5 + 1 + 5 + 5 + 1 + 3 + 1 + 8);
        assert_eq!(label("data.up"), "DATA up");
        assert_eq!(label("pov.push"), "POV stick, pressed in");
        assert_eq!(label("tgl"), "TGL button");
        assert_eq!(label("base3"), "Base button 3");
    }

    #[test]
    fn teach_walks_and_refuses_duplicates() {
        let mut m = HashMap::new();
        let mut t = Teach::default();
        t.start(&mut m);
        assert_eq!(t.press(5, 1.0, &mut m), Some(5));
        assert_eq!(m["trigger.1"], 5);
        assert_eq!(t.press(5, 2.0, &mut m), None);
        assert!(t.note.as_deref().unwrap().contains("already"));
        assert_eq!(t.press(6, 1.1, &mut m), None); // too soon after the last
        assert_eq!(t.press(6, 3.0, &mut m), Some(6));
        t.one("trigger.1");
        assert_eq!(t.press(6, 4.0, &mut m), Some(6));
        assert_eq!(m.get("trigger.2"), None);
        assert_eq!(m["trigger.1"], 6);
        m.insert("base3".into(), 50);
        assert_eq!(base_button(&m, 50), Some(3));
    }
}
