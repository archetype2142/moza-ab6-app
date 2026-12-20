//! The loop: reads the stick at ~1 kHz (trim-base's own HID thread keeps the latest), fires buttons and press lights
//! on every change, runs the feel tick at most every 4 ms, and talks to the sims through the link.

use crate::bindings::{merged, BindingEngine, Output};
use crate::hold::{Hold, HoldIn};
use crate::inner::Inner;
use crate::types::*;
use crate::{aircraft, travel};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use trim_link::Link;
use trim_proto::{Message, SimEvent, StickFrame};

const FEEL_PERIOD: f64 = 0.004;

struct Loop {
    me: Arc<Inner>,
    link: Option<Box<dyn Link>>,
    engine: BindingEngine,
    bound: (u64, String),
    hold: Hold,
    prev_raw: StickState,
    connected: bool,
    last_feel: f64,
    last_second: f64,
    last_save: f64,
    stick_sent: Option<(StickFrame, f64)>,
    lever_sent: [Option<(i64, f64)>; 2],
    dcs_last: f64,
    dcs_lines: u64,
}

pub fn run(me: Arc<Inner>, link: Option<Box<dyn Link>>) {
    let mut l = Loop {
        me,
        link,
        engine: BindingEngine::default(),
        bound: (0, String::new()),
        hold: Hold::default(),
        prev_raw: StickState::default(),
        connected: false,
        last_feel: 0.0,
        last_second: 0.0,
        last_save: 0.0,
        stick_sent: None,
        lever_sent: [None; 2],
        dcs_last: f64::NEG_INFINITY,
        dcs_lines: 0,
    };
    while !l.me.stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
        // a bug in a step never leaves force running: stop it, drop the link (the likely culprit), carry on
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.step())).is_err() {
            l.me.device.stop_all();
            l.me.lock().force_on = false;
            l.link = None;
            crate::log("loop: a step panicked; force stopped, link dropped");
        }
    }
    l.me.device.stop_all();
}

impl Loop {
    fn step(&mut self) {
        let me = self.me.clone();
        let now = me.now();
        let connected = me.device.connected();
        if connected != self.connected {
            self.connected = connected;
            {
                let mut s = me.lock();
                s.connected = connected;
                s.product = if connected { me.device.product_name() } else { String::new() };
                if !connected {
                    s.force_on = false;
                    s.stick = StickState::default();
                }
            }
            if connected {
                crate::log(&format!("base: connected ({})", me.device.product_name()));
                me.open_base();
            } else {
                crate::log("base: gone");
                me.close_base();
            }
        }
        let raw = if connected { me.device.state() } else { StickState::default() };
        if raw != self.prev_raw {
            self.prev_raw = raw;
            self.input(raw, now);
        }
        if now - self.last_feel >= FEEL_PERIOD {
            let dt = now - self.last_feel;
            self.last_feel = now;
            self.poll_link(now);
            self.feel(now, dt);
        }
        if now - self.last_second >= 1.0 {
            self.last_second = now;
            self.second(now);
        }
        if now - self.last_save >= 0.5 {
            self.last_save = now;
            me.save_now();
        }
    }

    /// A new reading from the base: shape it, then buttons, teach, press lights and bindings.
    fn input(&mut self, raw: StickState, now: f64) {
        let me = self.me.clone();
        let mut presses = vec![];
        let mut releases = vec![];
        let (outputs, enabled) = {
            let mut s = me.lock();
            let mut st = raw;
            st.axes[5] = shape_twist(st.axes[5], s.settings.twist_deadzone);
            s.raw_xy = [st.normalized(0), st.normalized(1)];
            if !s.settings.travel.is_full() {
                st.axes[0] = s.settings.travel.shape(st.axes[0], 0);
                st.axes[1] = s.settings.travel.shape(st.axes[1], 1);
            }
            let old = s.stick;
            if st != old {
                let mut newly: Vec<u32> = st.pressed().into_iter().filter(|n| !old.is_pressed(*n)).collect();
                if let Some(h) = st.hat.filter(|h| Some(*h) != old.hat) {
                    newly.push(HAT_BASE + h as u32);
                }
                for n in newly {
                    s.last_press.insert(n, now);
                    s.know(n);
                    if s.teach.active() {
                        let st2 = &mut *s;
                        if st2.teach.press(n, now, &mut st2.settings.input_map).is_some() {
                            st2.changed();
                        }
                    } else {
                        presses.push(n);
                    }
                }
                releases = old.pressed().into_iter().filter(|n| !st.is_pressed(*n)).collect();
                for i in 0..8 {
                    let v = st.axes[i];
                    s.axis_range[i] = Some(s.axis_range[i].map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
                }
                s.stick = st;
            }
            // the bindings in force follow the settings and the frontmost app
            if self.bound.0 != s.config_rev || self.bound.1 != s.active_profile {
                self.bound = (s.config_rev, s.active_profile.clone());
                self.engine.use_bindings(merged(&s.settings.profiles, &s.active_profile));
            }
            (self.engine.handle(&raw, s.settings.bindings_on), s.settings.bindings_on)
        };
        let _ = enabled;
        for n in presses {
            me.key_light_pressed(n);
        }
        for n in releases {
            me.key_light_released(n);
        }
        for o in outputs {
            match o {
                Output::Key { combo, down } => me.host.key(combo.code, combo.mods, down),
                Output::Mouse { action, down } => me.host.mouse(action, down),
                Output::Macro(steps) => {
                    if let Some(tx) = me.macros.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                        let _ = tx.send(steps);
                    }
                }
                Output::Sim { event, value } => me.send(Message::Event(SimEvent { name: event, value })),
            }
        }
    }

    fn poll_link(&mut self, now: f64) {
        let Some(link) = self.link.as_mut() else { return };
        let msgs = link.poll();
        let out: Vec<Message> = std::mem::take(&mut *self.me.outbox.lock().unwrap_or_else(|e| e.into_inner()));
        for m in out {
            link.send(m);
        }
        if msgs.is_empty() {
            return;
        }
        let me = self.me.clone();
        let mut s = me.lock();
        for m in msgs {
            match m {
                Message::Telemetry(t) => {
                    let d = t.sim;
                    if !d.title.is_empty() {
                        let st = &mut *s;
                        if st.aircraft.title(&mut st.settings, &d.title, d.engine_type) {
                            crate::log(&format!("profile: {} (from the aircraft)", aircraft::find(&st.settings.aircraft).name));
                            st.changed();
                        }
                    }
                    s.sim.latest_json = sim_json(&d);
                    s.sim.latest = Some(d);
                    s.sim.latest_at = now;
                    s.sim.ever = true;
                    s.sim.host_status = None;
                    s.sim.packets += 1;
                    s.sim.counted += 1;
                }
                Message::HostStatus(h) => s.sim.host_status = Some((h.text, now)),
                Message::Games(g) => s.sim.games = Some(g),
                Message::Efb(e) => s.sim.efb = Some(e),
                Message::Nearby(n) => s.sim.near = Some(n),
                Message::Airport(a) => {
                    if s.sim.airports.len() > 48 && !s.sim.airports.contains_key(&a.icao) {
                        s.sim.airports.clear();
                    }
                    s.sim.airports.insert(a.icao.clone(), a);
                }
                Message::Ffb(_op) => {
                    // DCS's own force feedback: trim-feel's DcsFfb takes these when it lands
                    self.dcs_last = now;
                    self.dcs_lines += 1;
                }
                Message::Stick(_) | Message::Event(_) => {}
            }
        }
    }

    /// The feel tick: the hold and the sim's push to the base, the travel finder, the stick and levers to the PC,
    /// and the autopilot light.
    fn feel(&mut self, now: f64, _dt: f64) {
        let me = self.me.clone();
        let mut ap_change = None;
        let (input, send_stick, frame, levers, want_force) = {
            let mut s = me.lock();
            let fresh = s.sim.fresh(now);
            let menu = s.sim.latest.as_ref().is_some_and(|d| d.menu);
            s.live_now = s.settings.feel_sim && fresh && !menu;
            s.dcs_active = now - self.dcs_last < 1.5;
            // the autopilot has the stick: trim-feel's AP stick decides this when it lands
            s.ap_flying = false;
            // the live sim's push comes from trim-feel's Feel::tick when it lands; until then only the demo pushes
            let live_push: Option<[f64; 2]> = None;
            let sim = match (s.demo_force, live_push) {
                (Some(a), Some(b)) => Some([a[0] + b[0], a[1] + b[1]]),
                (a, b) => a.or(b),
            };
            let trim = s.trimmed().then(|| [s.settings.feel.center_x, s.settings.feel.center_y]);
            let pos = [s.stick.normalized(0), s.stick.normalized(1)];
            let input = HoldIn { now, pos, force_on: s.force_on, halted: s.halted(), connected: s.connected, trim, sim };
            let raw = s.raw_xy;
            travel::tick(&mut s, now, raw);
            // the autopilot light follows the sim while data comes in, and goes back to normal when it stops
            let want = fresh.then(|| s.sim.latest.as_ref().is_some_and(|d| d.autopilot));
            if want != s.sim.ap_shown {
                s.sim.ap_shown = want;
                if let Some(b) = s.settings.sim_ap_button {
                    ap_change = Some((b, want.unwrap_or(false)));
                }
            }
            let frame = s.connected.then(|| frame_of(&s.stick, s.ap_flying));
            let levers = (s.settings.levers_to_sim && s.settings.send_stick && s.connected).then(|| {
                [(6usize, "THROTTLE_SET", s.settings.reverse_slider), (7, "MIXTURE_SET", s.settings.reverse_dial)]
                    .into_iter()
                    .filter(|(a, _, _)| s.axis_live(*a))
                    .map(|(a, e, rev)| {
                        let mut f = ((s.stick.normalized(a) + 1.0) / 2.0).clamp(0.0, 1.0);
                        if rev {
                            f = 1.0 - f;
                        }
                        (a, e, (f * 16383.0).round() as i64)
                    })
                    .collect::<Vec<_>>()
            });
            let want_force = (s.live_now || s.dcs_active) && !s.force_on && !s.halted() && s.connected;
            (input, s.settings.send_stick, frame, levers, want_force)
        };
        if want_force {
            crate::log("force: on (live sim)");
            me.set_force(true);
        }
        let out = self.hold.tick(&input);
        if let Some((push, hold)) = out.stream {
            me.device.stream(push, hold);
        } else if out.end_stream {
            me.device.end_stream();
        }
        {
            let mut s = me.lock();
            s.force_now = out.force_now;
            s.shake_guard = out.shake_guard;
        }
        if let Some((b, on)) = ap_change {
            me.ap_light(b, on);
        }
        // the stick to the PC: when something changed, and every 100 ms anyway (the channel drops packets)
        if send_stick {
            if let Some(f) = frame {
                let due = self.stick_sent.is_none_or(|(last, at)| last != f || now - at >= 0.1);
                if due {
                    self.stick_sent = Some((f, now));
                    me.send(Message::Stick(f));
                }
            }
        }
        // the slider and dial work the throttle and mixture directly: once each has moved this session, on a real
        // change, at most 25 times a second
        for (axis, event, v) in levers.unwrap_or_default() {
            let i = axis - 6;
            let moved = self.lever_sent[i].is_none_or(|(last, _)| (last - v).abs() > 60 || (v != last && (v == 0 || v == 16383)));
            if moved && now - self.lever_sent[i].map_or(f64::NEG_INFINITY, |l| l.1) >= 0.04 {
                self.lever_sent[i] = Some((v, now));
                me.send(Message::Event(SimEvent { name: event.into(), value: v }));
            }
        }
    }

    fn second(&mut self, now: f64) {
        let me = self.me.clone();
        let reports = me.device.take_report_count();
        let ffb = me.device.ffb_status();
        let log = {
            let mut s = me.lock();
            s.reports_per_sec = reports;
            let since = now - s.sim.counted_from;
            if since > 0.0 {
                s.sim.per_sec = s.sim.counted as f64 / since;
            }
            s.sim.counted = 0;
            s.sim.counted_from = now;
            s.force_error = ffb.error.clone();
            match (&s.sim.latest, s.live_now) {
                (Some(d), true) => Some(crate::forcelog::lines(&s, d, &ffb, self.dcs_lines, &crate::clock())),
                _ => None,
            }
        };
        if let Some(lines) = log {
            let _ = std::fs::create_dir_all(&me.log_dir);
            let _ = std::fs::write(me.log_dir.join("msfs-force.txt"), lines.join("\n") + "\n");
        }
    }
}

/// The wire's "sim" object, for screens that read the sim as JSON.
fn sim_json(d: &trim_proto::SimData) -> Option<String> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serde_json::to_string(d)));
    r.ok().and_then(|r| r.ok())
}

fn frame_of(s: &StickState, centre_xy: bool) -> StickFrame {
    let mut axes = s.axes.map(|a| a as u32);
    if centre_xy {
        axes[0] = 32768;
        axes[1] = 32768;
    }
    let b = s.buttons;
    StickFrame {
        axes,
        buttons: [b as u32, (b >> 32) as u32, (b >> 64) as u32, (b >> 96) as u32],
        hat: s.hat.map_or(-1, |h| h as i32),
    }
}
