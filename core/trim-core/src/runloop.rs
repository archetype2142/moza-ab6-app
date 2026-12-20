//! The loop: reads the stick at ~1 kHz (trim-base's own HID thread keeps the latest), fires buttons and press lights
//! on every change, runs the feel tick at most every 4 ms, and talks to the sims through the link.

use crate::shifter;
use crate::bindings::{merged, BindingEngine, Output};
use crate::inner::Inner;
use crate::types::*;
use crate::{aircraft, travel};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use trim_link::Link;
use trim_feel::{DemoInput, Feel, FeelInput, Note, V2};
use trim_proto::{Message, SimEvent, StickFrame};

const FEEL_PERIOD: f64 = 0.004;
/// No input report for this long: the stick's position can't be trusted, so trim-feel sees no base (its envelope
/// ramps the force out over 0.25 s and the stream ends). The feel tick runs on a timer, not per sample as in the
/// Swift, so without this a stalled HID read would hold force against a frozen position.
pub const INPUT_STALE: f64 = 0.15;
/// No input report for this long: the base counts as gone (force off, as on a disconnect) until reports resume.
pub const INPUT_DEAD: f64 = 1.0;

struct Loop {
    me: Arc<Inner>,
    link: Option<Box<dyn Link>>,
    engine: BindingEngine,
    bound: (u64, String),
    feel: Feel,
    /// "Mini stick acts as a hat": its held direction between frames.
    thumb: crate::thumbhat::ThumbHat,
    /// "Stick follows sim trim": the centre the stick is sent from, glided.
    trim_follow: crate::trimfollow::TrimFollow,
    /// Each Start of a demo is a new run for trim-feel (the demo goes from none to some).
    demo_run: u32,
    demo_was: bool,
    prev_raw: StickState,
    connected: bool,
    /// The base's input is stale (`INPUT_STALE`): no force from the feel tick.
    input_stale: bool,
    last_feel: f64,
    last_second: f64,
    last_save: f64,
    stick_sent: Option<(StickFrame, f64)>,
    lever_sent: [Option<(i64, f64)>; 2],
    dcs_lines: u64,
}

pub fn run(me: Arc<Inner>, link: Option<Box<dyn Link>>) {
    let mut l = Loop {
        me,
        link,
        engine: BindingEngine::default(),
        bound: (0, String::new()),
        feel: Feel::new(0x5452_494d),
        thumb: Default::default(),
        trim_follow: Default::default(),
        demo_run: 0,
        demo_was: false,
        prev_raw: StickState::default(),
        connected: false,
        input_stale: false,
        last_feel: 0.0,
        last_second: 0.0,
        last_save: 0.0,
        stick_sent: None,
        lever_sent: [None; 2],
        dcs_lines: 0,
    };
    while !l.me.stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
        // a bug in a step never leaves force running: stop it, drop the link (the likely culprit), carry on
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| l.step())).is_err() {
            l.me.stop_effects();
            l.me.lock().force_on = false;
            l.link = None;
            crate::log("loop: a step panicked; force stopped, link dropped");
        }
    }
    l.me.stop_effects();
}

impl Loop {
    fn step(&mut self) {
        let me = self.me.clone();
        let now = me.now();
        // the input watchdog: a base whose reports stopped (a stalled read, a dead HID thread) is no base
        let age = me.device.input_age();
        let present = me.device.connected();
        // written so an age that isn't a number counts as stale (and below, as gone)
        let input_fresh = age < INPUT_STALE;
        let stale = present && !input_fresh;
        if stale != self.input_stale {
            self.input_stale = stale;
            crate::log(if stale { "base: no input for 150 ms; force ramps out" } else { "base: input back" });
        }
        let connected = present && age < INPUT_DEAD;
        if present && !connected && self.connected {
            crate::log("base: no input for 1 s; treated as gone");
        }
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
                // a game that already drives the base keeps it (a reconnect reopens the device fresh)
                if me.lock().handed_over {
                    me.device.hand_over(true);
                }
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
                Output::Sim { event, value } => me.send(Message::Event(SimEvent::new(event, value))),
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
        if let Some(r) = s.recorder.as_mut() {
            let t = crate::recorder::apple_now();
            for m in &msgs {
                r.message(t, m);
            }
        }
        for m in msgs {
            match m {
                Message::Telemetry(t) => {
                    let d = t.sim;
                    if !d.title.is_empty() {
                        let st = &mut *s;
                        if st.aircraft.title(&mut st.settings, &d.title, d.engine_type, now) {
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
                Message::Ffb(line) => {
                    // DCS's own force feedback: trim-feel's DcsFfb plays it
                    self.feel.apply_ffb(now, &line);
                    self.dcs_lines += 1;
                }
                Message::Stick(_) | Message::Event(_) => {}
            }
        }
    }

    /// The feel tick: trim-feel's force to the base, the travel finder, the stick and levers to the PC, and the
    /// autopilot light.
    fn feel(&mut self, now: f64, dt: f64) {
        let me = self.me.clone();
        let mut ap_change = None;
        let (input, send_stick, levers) = {
            let mut s = me.lock();
            let fresh = s.sim.fresh(now);
            let demo = s.demo.as_ref().map(|d| DemoInput {
                run: 0,
                speed: d.speed,
                load: d.load,
                aoa: d.aoa,
                stall: d.stall,
                turb: d.turb,
                gust: V2::from([d.gust_x, d.gust_y]),
                jolt: V2::from([d.jolt_x, d.jolt_y]),
                afterburner: d.afterburner,
                guns_firing: d.guns_firing,
                ghost: d.ghost,
                ghost_target: d.ghost_target.as_ref().map(|g| V2::from([g.x, g.y])),
            });
            // the base as a gear shifter: the gear in, and where each gear sits (learned from the driver's shifting)
            let layout = s.shifter_layout();
            if let Some(layout) = layout {
                let st = s.stick;
                let gear = if layout == shifter::SEQUENTIAL {
                    let (down, up) = (st.is_pressed(shifter::SEQ_DOWN), st.is_pressed(shifter::SEQ_UP));
                    let top = shifter::gears(layout) as i8;
                    let sh = &mut s.shifter;
                    if up && !sh.seq_held.1 {
                        sh.seq_gear = (sh.seq_gear + 1).min(top);
                    }
                    if down && !sh.seq_held.0 {
                        sh.seq_gear = (sh.seq_gear - 1).max(-1);
                    }
                    sh.seq_held = (down, up);
                    sh.seq_gear
                } else {
                    shifter::gear_from_buttons(&st, layout)
                };
                s.shifter.gear = gear;
                // what the base reports as the lever moves, for checking the button map on this base
                let mask = st.buttons & 0x3fff;
                if mask != s.shifter.logged {
                    s.shifter.logged = mask;
                    let held: Vec<u32> = st.pressed().into_iter().filter(|b| *b < 14).collect();
                    crate::log(&format!("shifter: buttons {held:?} → gear {gear} at {:+.2},{:+.2}", s.raw_xy[0], s.raw_xy[1]));
                }
                if layout != shifter::SEQUENTIAL {
                    let raw = s.raw_xy;
                    if let Some((g, pos)) = s.shifter.learner.step(gear, raw, now) {
                        if shifter::learn(&mut s.settings.shifter_gates, layout, g, pos) {
                            s.changed();
                        }
                    }
                }
            }
            let drive = s.drive.as_ref().map(|c| trim_feel::DriveInput {
                throttle: c.throttle,
                brake: c.brake,
                clutch: c.clutch,
                auto_clutch: c.auto_clutch,
                lever: if layout.is_some() { s.shifter.gear } else { 0 },
                gears: shifter::gears(layout.unwrap_or(s.settings.drive_gate_layout)),
                ignition: c.ignition,
                reset: c.reset,
                // the stick as the force sees it (travel-shaped), so Trim's gate sits where its walls push
                stick: [s.stick.normalized(0), s.stick.normalized(1)],
                shake: c.shake,
                // the base in stick mode: Trim makes the gate
                gate: layout.is_none().then(|| shifter::virtual_gate(s.settings.drive_gate_layout, &s.base_info.firmware)),
            });
            let demo = if drive.is_some() { None } else { demo };
            let profile = crate::aircraft::feel_for(&s.settings, &s.settings.aircraft);
            let f = &s.settings.feel;
            let input = FeelInput {
                t: now,
                dt: dt.min(0.03),
                stick: [s.stick.normalized(0), s.stick.normalized(1)],
                stick_raw: s.raw_xy,
                sim: s.sim.latest.clone(),
                sim_fresh: fresh,
                settings: f.into(),
                profile: (&profile).into(),
                // Drive: the base's gates place the lever, so Trim holds nothing
                trim_point: if drive.is_some() { [0.0; 2] } else { [f.center_x, f.center_y] },
                force_on: s.force_on,
                // Stop force, and the motor calibration: nothing from Trim
                halted: s.halted() || s.calibrating(),
                // handed to a game, or the input stale: trim-feel sees no base, so it ramps out and ends the stream,
                // and ramps back in afterwards
                connected: s.connected && !s.handed_over && !self.input_stale,
                feel_sim: s.settings.feel_sim,
                ap_moves_stick: s.settings.ap_moves_stick,
                demo,
                // "Stick follows sim trim": the sender sends stick − stick_centre (trimfollow.rs)
                trim_follow: s.settings.follow_sim_trim,
                trim_follow_ratio: s.settings.follow_sim_trim_ratio,
                options: s.settings.feel_options(),
                drive,
            };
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
            (input, s.settings.send_stick, levers)
        };
        let mut input = input;
        if input.demo.is_some() != self.demo_was {
            self.demo_was = input.demo.is_some();
            if self.demo_was {
                self.demo_run += 1;
            }
        }
        if let Some(d) = input.demo.as_mut() {
            d.run = self.demo_run;
        }
        let out = self.feel.tick(&input);
        if out.streaming {
            me.device.stream(out.stream, out.hold);
        } else if out.end_stream {
            me.device.end_stream();
        }
        let mut notes = vec![];
        let mut want_force = false;
        for n in &out.notes {
            match n {
                Note::WantForceOn => want_force = true,
                Note::Live(on) => crate::log(if *on { "feel: live sim force on" } else { "feel: live sim force off" }),
                Note::AircraftTitle(_) => {} // the link's telemetry already picked the profile
                Note::ApFollowOff(why) => crate::log(&format!("AP follow off: {why}")),
                Note::TookControl => notes.push("You have control. Fly it out from here.".to_string()),
                Note::ShakeGuard => crate::log("feel: shake guard cut the force"),
                Note::NonFinite(what) => crate::log(&format!("feel: non-finite numbers zeroed ({what})")),
                Note::DemoStopped => notes.push(
                    "Stopped: the stick started to oscillate, so Trim cut the force. Press Start to try again.".to_string(),
                ),
            }
        }
        let frame = {
            let mut s = me.lock();
            let st = &out.status;
            s.force_now = out.force_now;
            s.shake_guard = out.shake_guard;
            s.live_now = st.live_now;
            s.ap_flying = st.ap_flying;
            s.dcs_active = st.dcs_active;
            let p = &out.parts;
            s.parts = [("hold/AP", p.held), ("bumps", p.bumps), ("effects", p.effects), ("controls", p.controls), ("shaker", p.shaker),
                       ("wheels", p.wheels), ("rotor", p.rotor), ("aero", p.aero), ("jolt", p.jolt), ("total", p.total)]
                .into_iter()
                .map(|(n, v)| ForcePart { name: n.into(), x: v.x, y: v.y })
                .collect();
            let sim = out.sim_force.unwrap_or([0.0; 2]);
            let seq = s.feel.notes_seq + u64::from(!notes.is_empty());
            s.feel = crate::api::FeelStatus {
                live_note: st.live_note.clone(),
                ghost_on: st.ghost_on,
                speed: st.speed,
                load: st.load,
                aoa: st.aoa,
                stall: st.stall,
                turb: st.turb,
                buffet: st.buffet,
                pitch_weight: st.pitch_weight,
                roll_weight: st.roll_weight,
                envelope: st.envelope,
                sim_force_x: sim[0],
                sim_force_y: sim[1],
                trim_centre_x: st.trim_centre.x,
                trim_centre_y: st.trim_centre.y,
                droop: st.droop,
                shaker: st.shaker,
                notes: if notes.is_empty() { std::mem::take(&mut s.feel.notes) } else { notes },
                notes_seq: seq,
            };
            s.feel_raw = out.status.clone();
            if let Some(d) = &out.status.drive {
                let better = |best: Option<f64>, t: Option<f64>| t.filter(|t| best.is_none_or(|b| *t < b - 1e-6));
                if let Some(t) = better(s.settings.drive_best_0_100, d.best_0_100) {
                    s.settings.drive_best_0_100 = Some(t);
                    s.changed();
                }
                if let Some(t) = better(s.settings.drive_best_quarter, d.best_quarter) {
                    s.settings.drive_best_quarter = Some(t);
                    s.changed();
                }
            }
            s.drive_status = if s.drive.is_some() { out.status.drive.clone() } else { None };
            if s.recorder.is_some() {
                record_tick(&mut s, &input, &out);
            }
            want_force &= !s.force_on && s.force_allowed() && !self.input_stale;
            // only while sending, as the Swift: the mini stick's held hat direction lives with the sender
            // trim-feel moves the centre with the sim's trim (and back to 0 with the setting off or nothing live)
            self.trim_follow.step(out.stick_centre, now);
            (s.connected && s.settings.send_stick).then(|| {
                let mut f = frame_of(&s.stick, s.ap_flying, &mut self.thumb, s.settings.thumb_as_hat);
                if !s.ap_flying {
                    self.trim_follow.apply(&mut f.axes);
                }
                f
            })
        };
        if want_force {
            crate::log("force: on (live sim)");
            me.set_force(true);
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
                me.send(Message::Event(SimEvent::new(event, v)));
            }
        }
    }

    fn second(&mut self, now: f64) {
        let me = self.me.clone();
        if let Some(r) = me.lock().recorder.as_mut() {
            r.flush();
        }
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
            s.ffb = ffb.clone();
            match (&s.sim.latest, s.live_now) {
                (Some(d), true) => Some(crate::forcelog::lines(&s, d, &ffb, self.dcs_lines, &crate::clock())),
                _ => None,
            }
        };
        // a status line every 10 s, so a run nobody is watching can still be checked (trim-core.log)
        if (now / 10.0).floor() != ((now - 1.0) / 10.0).floor() {
            let s = me.lock();
            crate::log(&format!(
                "status: connected {} reports/s {} stick {:+.3},{:+.3} force on {} now {:+.3},{:+.3} live {} dcs {} serial {} ffb error {}",
                s.connected, s.reports_per_sec, s.raw_xy[0], s.raw_xy[1], s.force_on, s.force_now[0], s.force_now[1],
                s.live_now, s.dcs_active, s.serial_ready, s.force_error.as_deref().unwrap_or("none")
            ));
        }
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

fn frame_of(s: &StickState, centre_xy: bool, thumb: &mut crate::thumbhat::ThumbHat, thumb_as_hat: bool) -> StickFrame {
    let mut axes = s.axes.map(|a| a as u32);
    if centre_xy {
        axes[0] = 32768;
        axes[1] = 32768;
    }
    let b = s.buttons;
    StickFrame {
        axes,
        buttons: [b as u32, (b >> 32) as u32, (b >> 64) as u32, (b >> 96) as u32],
        hat: thumb.frame_hat(s.hat, s.axes[3], s.axes[4], thumb_as_hat),
    }
}

/// One tick to the flight recording (and the settings line when they changed); stops it past 15 minutes.
fn record_tick(s: &mut crate::state::State, i: &FeelInput, o: &trim_feel::FeelOutput) {
    let t = crate::recorder::apple_now();
    let cfg = serde_json::json!({
        "feel": s.settings.feel,
        "simFeel": crate::aircraft::feel_for(&s.settings, &s.settings.aircraft),
        "aircraft": s.settings.aircraft,
        "feelSim": i.feel_sim,
        "apMovesStick": i.ap_moves_stick,
        "connected": i.connected,
        "trimFollow": i.trim_follow,
        "trimFollowRatio": i.trim_follow_ratio,
        "options": i.options,
    });
    let trimmed = s.trimmed();
    let Some(r) = s.recorder.as_mut() else { return };
    if r.expired(t) {
        crate::log(&format!("record: stopped after 15 minutes ({} lines)", r.lines));
        s.recorder = None;
        return;
    }
    r.cfg(t, cfg);
    r.write(&serde_json::json!({
        "k": "tick", "t": t, "dt": i.dt, "pos": i.stick, "raw": i.stick_raw, "trim": i.trim_point, "trimmed": trimmed,
        "on": i.force_on, "halted": i.halted, "live": o.status.live_now, "sim": o.sim_force, "dcs": o.dcs,
        "out": o.stream, "hold": o.hold, "env": o.status.envelope,
    }));
}
