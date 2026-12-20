//! What each stick button does, per profile, and the engine that does it (Sources/Bindings.swift and
//! windows/src/bindings.rs, reconciled). The engine runs on the input loop and only decides; the platform's own
//! key and mouse output happens in the UI app behind the `Host` callback, and sim events go out on the link.
//!
//! Reconciled rules:
//! - Actions: Joystick (nothing), Key (held while the button is), Mouse (clicks held, wheels on press), Macro
//!   (played once per press, from the Mac), Sim (an event on press, from Windows).
//! - Profiles (from the Mac): the first is "Everywhere"; the profile following the frontmost app inherits its
//!   bindings and overrides the ones it sets. Windows had one flat set: it is the Everywhere profile.
//! - A master switch (`bindings_on`, from Windows).

use crate::types::*;
use std::collections::HashMap;

/// What the engine wants done.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Key { combo: KeyCombo, down: bool },
    Mouse { action: MouseAction, down: bool },
    Macro(Vec<MacroStep>),
    Sim { event: String, value: i64 },
}

/// The bindings in force: Everywhere's, overridden by the active profile's.
pub fn merged(profiles: &[Profile], active: &str) -> HashMap<u32, Action> {
    let Some(first) = profiles.first() else { return HashMap::new() };
    let mut b = first.bindings.clone();
    if let Some(p) = profiles.iter().find(|p| p.id == active) {
        if p.id != first.id {
            b.extend(p.bindings.clone());
        }
    }
    b.retain(|_, a| *a != Action::Joystick);
    b
}

/// The action a control has in a profile, as the Buttons page shows it.
pub fn action_for(profiles: &[Profile], profile: &str, id: u32) -> Action {
    let Some(first) = profiles.first() else { return Action::Joystick };
    let p = profiles.iter().find(|p| p.id == profile).unwrap_or(first);
    if let Some(a) = p.bindings.get(&id) {
        return a.clone();
    }
    if p.apps.is_empty() {
        return Action::Joystick;
    }
    first.bindings.get(&id).cloned().unwrap_or(Action::Joystick)
}

/// The profile that follows an app (Everywhere when none does).
pub fn profile_for_app(profiles: &[Profile], app: &str) -> String {
    profiles.iter().find(|p| p.apps.iter().any(|a| a == app)).or(profiles.first()).map(|p| p.id.clone()).unwrap_or_default()
}

#[derive(Default)]
pub struct BindingEngine {
    bindings: HashMap<u32, Action>,
    previous: StickState,
}

impl BindingEngine {
    pub fn use_bindings(&mut self, b: HashMap<u32, Action>) {
        self.bindings = b;
    }

    /// Called with every new stick state.
    pub fn handle(&mut self, s: &StickState, enabled: bool) -> Vec<Output> {
        let prev = std::mem::replace(&mut self.previous, *s);
        if !enabled || self.bindings.is_empty() {
            return vec![];
        }
        let mut ids: Vec<&u32> = self.bindings.keys().collect();
        ids.sort();
        let mut out = vec![];
        for id in ids {
            let (was, now) = (prev.control_pressed(*id), s.control_pressed(*id));
            if was == now {
                continue;
            }
            match &self.bindings[id] {
                Action::Joystick => {}
                Action::Key { combo } => out.push(Output::Key { combo: combo.clone(), down: now }),
                Action::Mouse { action } => match action {
                    MouseAction::ScrollUp | MouseAction::ScrollDown if !now => {}
                    a => out.push(Output::Mouse { action: *a, down: now }),
                },
                Action::Macro { steps } if now => out.push(Output::Macro(steps.clone())),
                Action::Macro { .. } => {}
                Action::Sim { event, value } if now => out.push(Output::Sim { event: event.clone(), value: *value }),
                Action::Sim { .. } => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(c: u16) -> Action {
        Action::Key { combo: KeyCombo { code: c, mods: 0, label: "K".into() } }
    }

    #[test]
    fn app_profile_overrides_everywhere() {
        let mut every = Profile::everywhere();
        every.bindings.insert(1, key(1));
        every.bindings.insert(2, key(2));
        let mut app = Profile { id: "app".into(), name: "MSFS".into(), apps: vec!["com.x".into()], app_names: vec![], bindings: HashMap::new() };
        app.bindings.insert(2, key(22));
        app.bindings.insert(3, Action::Joystick);
        let ps = vec![every.clone(), app];
        let m = merged(&ps, "app");
        assert_eq!(m.get(&1), Some(&key(1)));
        assert_eq!(m.get(&2), Some(&key(22)));
        assert_eq!(m.get(&3), None);
        assert_eq!(action_for(&ps, "app", 1), key(1));
        assert_eq!(action_for(&ps, &every.id, 3), Action::Joystick);
        assert_eq!(profile_for_app(&ps, "com.x"), "app");
        assert_eq!(profile_for_app(&ps, "other"), every.id);
    }

    #[test]
    fn keys_hold_macros_and_sim_events_fire_on_press() {
        let mut e = BindingEngine::default();
        let mut b = HashMap::new();
        b.insert(0, key(5));
        b.insert(1, Action::Sim { event: "GEAR_TOGGLE".into(), value: 0 });
        b.insert(HAT_BASE + 2, Action::Mouse { action: MouseAction::ScrollUp });
        e.use_bindings(b);
        let mut s = StickState::default();
        s.buttons = 0b11;
        let out = e.handle(&s, true);
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0], Output::Key { down: true, .. }));
        assert!(matches!(&out[1], Output::Sim { event, .. } if event == "GEAR_TOGGLE"));
        s.buttons = 0;
        let out = e.handle(&s, true);
        assert_eq!(out, vec![Output::Key { combo: KeyCombo { code: 5, mods: 0, label: "K".into() }, down: false }]);
        s.hat = Some(2);
        assert_eq!(e.handle(&s, true), vec![Output::Mouse { action: MouseAction::ScrollUp, down: true }]);
        s.hat = None;
        assert!(e.handle(&s, true).is_empty());
        s.buttons = 1;
        assert!(e.handle(&s, false).is_empty());
    }
}
