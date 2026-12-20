//! The Base against the fake AB6 + MHG. Nothing here opens a real device.

use std::time::{Duration, Instant};

use crate::fake::{FakeBase, Sent};
use crate::ffb::{EFFECT_MS, MAX_PULSE_MS, REFRESH, RETRY_AFTER};
use crate::lights::{GripLight, GripPart, Rgb, RowSetting};
use crate::param::BaseParam;
use crate::safety::{group, pid, Refusal, BASE, GRIP};
use crate::{Error, StickInput};

const RESET_SEQ: [[u8; 2]; 4] = [[0x1C, 4], [0x1C, 3], [0x1C, 1], [0x1D, 255]];
const ENABLE_SEQ: [[u8; 2]; 3] = [[0x1C, 3], [0x1C, 1], [0x1D, 255]];

fn two(v: &[[u8; 2]]) -> Vec<Vec<u8>> {
    v.iter().map(|x| x.to_vec()).collect()
}

/// Set Effect reports in `outs`: (block, duration, direction, axes).
fn effects(outs: &[Vec<u8>]) -> Vec<(u8, u16, u16, u8)> {
    outs.iter()
        .filter(|r| r[0] == pid::SET_EFFECT)
        .map(|r| (r[1], u16::from_le_bytes([r[3], r[4]]), u16::from_le_bytes([r[14], r[15]]), r[13]))
        .collect()
}

/// Constant force magnitudes in `outs`: (block, magnitude).
fn magnitudes(outs: &[Vec<u8>]) -> Vec<(u8, i16)> {
    outs.iter().filter(|r| r[0] == pid::SET_CONSTANT).map(|r| (r[1], i16::from_le_bytes([r[2], r[3]]))).collect()
}

fn no_actuators_off(f: &FakeBase) {
    assert!(!f.hid.outputs().iter().any(|r| r == &[0x1C, 2]), "Device Control 0x02 went out");
}

// ---- force ----

#[test]
fn device_reset_once_per_launch() {
    let f = FakeBase::new();
    f.base.enable_force(0.5);
    let mut want = two(&RESET_SEQ);
    want.extend(two(&ENABLE_SEQ));
    assert_eq!(f.hid.outputs(), want);
    // stop and enable again: no second reset
    f.base.stop_all();
    f.hid.clear();
    f.base.enable_force(0.5);
    assert_eq!(f.hid.outputs(), two(&ENABLE_SEQ));
    // after a game had the base, or the base was replugged: one reset again
    f.base.hand_over();
    f.base.take_back();
    f.hid.clear();
    f.base.enable_force(0.5);
    assert_eq!(f.hid.outputs()[..4], two(&RESET_SEQ)[..]);
    f.base.stop_all();
    f.base.forget_effects();
    f.hid.clear();
    f.base.enable_force(0.5);
    assert_eq!(f.hid.outputs()[..4], two(&RESET_SEQ)[..]);
    no_actuators_off(&f);
}

#[test]
fn stream_is_three_constant_effects() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.hid.clear();
    f.base.stream([0.5, -0.5], [0.0, 0.0], 1.0);
    let sent = f.hid.sent();
    let creates: Vec<_> = sent.iter().filter(|s| matches!(s, Sent::Feature(_))).collect();
    assert_eq!(creates.len(), 3);
    assert!(creates.iter().all(|s| **s == Sent::Feature(vec![0x21, 1, 0, 0])));
    let b = f.base.ffb_status().blocks.unwrap();
    let outs = f.hid.outputs();
    // roll left: polar 9000; roll right: polar 27000; pitch: Y only. 3 s each (crash release).
    assert_eq!(
        effects(&outs),
        vec![(b.left, EFFECT_MS, 9000, 0b111), (b.right, EFFECT_MS, 27000, 0b111), (b.pitch, EFFECT_MS, 0, 0b010)]
    );
    for blk in [b.left, b.right, b.pitch] {
        assert!(outs.contains(&vec![0x1A, blk, 1, 1]));
    }
    // x +0.5 pushes right; y −0.5 (forward) is a positive pitch magnitude
    assert_eq!(magnitudes(&outs), vec![(b.left, 0), (b.right, 16383), (b.pitch, 16383)]);
    assert_eq!(f.base.ffb_status().sent, [0, 16383, 16383]);
    assert!(f.base.ffb_status().streaming);
}

#[test]
fn stream_sends_only_changes_and_restarts_every_second() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    let t0 = Instant::now();
    f.base.ffb.stream_at([0.2, 0.0], [0.0, 0.0], 1.0, t0);
    let b = f.base.ffb_status().blocks.unwrap();
    f.hid.clear();
    // same force: nothing goes out
    f.base.ffb.stream_at([0.2, 0.0], [0.0, 0.0], 1.0, t0 + Duration::from_millis(10));
    assert!(f.hid.outputs().is_empty());
    // only the right side changes
    f.base.ffb.stream_at([0.4, 0.0], [0.0, 0.0], 1.0, t0 + Duration::from_millis(20));
    assert_eq!(f.hid.outputs(), vec![vec![0x15, b.right, 0x32, 0x33]]); // 0.4·32767 = 13106 = 0x3332
    // a second later the three effects are restarted with the current magnitudes
    f.hid.clear();
    f.base.ffb.stream_at([0.4, 0.0], [0.0, 0.0], 1.0, t0 + REFRESH + Duration::from_millis(20));
    let outs = f.hid.outputs();
    assert_eq!(effects(&outs).len(), 3);
    assert_eq!(magnitudes(&outs), vec![(b.left, 0), (b.right, 13106), (b.pitch, 0)]);
}

#[test]
fn hold_is_added_after_strength() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([1.0, 0.0], [0.1, -0.2], 0.5);
    // x: 1·0.5 + 0.1 = 0.6 right; y: 0 + (−0.2) = forward 0.2
    assert_eq!(f.base.ffb_status().sent, [0, (0.6f64 * 32767.0) as i32, (0.2f64 * 32767.0) as i32]);
    // and the total is clamped to the base's range
    f.base.stream([1.0, 0.0], [0.9, 0.0], 1.0);
    assert_eq!(f.base.ffb_status().sent[1], 32767);
}

#[test]
fn effect_recovery_frees_partial_set_and_resets() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    // a pool with room for one effect: the second create fails
    f.hid.fill_pool(1);
    f.hid.clear();
    f.base.stream([0.1, 0.0], [0.0, 0.0], 1.0);
    let outs = f.hid.outputs();
    let freed: Vec<_> = outs.iter().filter(|r| r[0] == pid::BLOCK_FREE).collect();
    assert_eq!(freed.len(), 1, "the half-made set is freed");
    assert!(outs.contains(&vec![0x1C, 4]), "then a Device Reset");
    assert!(f.base.ffb_status().blocks.is_some(), "and the retry gets all three");
    assert_eq!(f.hid.allocated().len(), 3);
}

#[test]
fn refused_effects_wait_before_asking_again() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.hid.refuse_creates(1000);
    let t0 = Instant::now();
    f.base.ffb.stream_at([0.1, 0.0], [0.0, 0.0], 1.0, t0);
    let asked = |f: &FakeBase| f.hid.sent().iter().filter(|s| matches!(s, Sent::Feature(_))).count();
    assert_eq!(asked(&f), 2, "one try, a reset, one more try");
    assert!(f.base.ffb_status().error.is_some());
    f.base.ffb.stream_at([0.1, 0.0], [0.0, 0.0], 1.0, t0 + Duration::from_secs(1));
    assert_eq!(asked(&f), 2, "no asking ~100 times a second");
    f.hid.refuse_creates(0);
    f.base.ffb.stream_at([0.1, 0.0], [0.0, 0.0], 1.0, t0 + RETRY_AFTER);
    assert!(f.base.ffb_status().blocks.is_some());
}

#[test]
fn stop_all_stops_and_zeroes() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.5], [0.0, 0.0], 1.0);
    let b = f.base.ffb_status().blocks.unwrap();
    f.hid.clear();
    f.base.stop_all();
    assert_eq!(
        f.hid.outputs(),
        vec![vec![0x1C, 3], vec![0x15, b.left, 0, 0], vec![0x15, b.right, 0, 0], vec![0x15, b.pitch, 0, 0]]
    );
    let s = f.base.ffb_status();
    assert!(!s.enabled && !s.streaming);
    assert_eq!(s.sent, [0, 0, 0]);
    // nothing streams until enabled again
    f.hid.clear();
    f.base.stream([0.5, 0.5], [0.0, 0.0], 1.0);
    assert!(f.hid.outputs().is_empty());
    no_actuators_off(&f);
}

#[test]
fn end_stream_keeps_the_blocks() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.5], [0.0, 0.0], 1.0);
    let b = f.base.ffb_status().blocks.unwrap();
    f.base.end_stream();
    assert!(!f.hid.outputs().iter().any(|r| r[0] == pid::BLOCK_FREE));
    assert!(f.hid.outputs().contains(&vec![0x1A, b.pitch, 3, 0]));
    f.hid.clear();
    f.base.stream([0.1, 0.0], [0.0, 0.0], 1.0);
    assert!(!f.hid.sent().iter().any(|s| matches!(s, Sent::Feature(_))), "no new effects");
    assert_eq!(effects(&f.hid.outputs()).len(), 3, "restarted");
}

#[test]
fn hand_over_frees_only_trims_effects_and_goes_quiet() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.5], [0.0, 0.0], 1.0);
    f.base.pulse(0.5, 0.0, 100);
    f.hid.clear();
    f.base.hand_over();
    let outs = f.hid.outputs();
    assert!(!outs.iter().any(|r| r[0] == pid::DEVICE_CONTROL), "no Stop All or Reset: it would cut the game's force");
    assert_eq!(outs.iter().filter(|r| r[0] == pid::BLOCK_FREE).count(), 4);
    f.hid.clear();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.5], [0.0, 0.0], 1.0);
    f.base.pulse(0.5, 0.5, 100);
    assert!(f.hid.sent().is_empty());
    assert!(f.base.ffb_status().handed_over);
}

#[test]
fn pulse_uses_its_own_effects() {
    let f = FakeBase::new();
    f.base.enable_force(0.5);
    f.hid.clear();
    f.base.pulse(-1.0, 0.5, 180);
    let outs = f.hid.outputs();
    let e = effects(&outs);
    assert_eq!(e.len(), 2);
    assert_eq!((e[0].1, e[0].2, e[0].3), (180, 9000, 0b111));
    assert_eq!((e[1].1, e[1].2, e[1].3), (180, 0, 0b010));
    let m = magnitudes(&outs);
    assert_eq!(m[0].1, (0.5f64 * 32767.0) as i16);
    assert_eq!(m[1].1, -((0.25f64 * 32767.0) as i16));
}

#[test]
fn pulse_is_capped_inside_trim_base() {
    let f = FakeBase::new();
    f.base.enable_force(0.5);
    f.hid.clear();
    f.base.pulse(1.0, 1.0, 60_000);
    f.base.pulse(1.0, 1.0, u16::MAX); // 0xFFFF would be an infinite effect
    f.base.pulse(1.0, 1.0, 0);
    let durations: Vec<u16> = effects(&f.hid.outputs()).iter().map(|e| e.1).collect();
    assert_eq!(durations, [MAX_PULSE_MS, MAX_PULSE_MS, MAX_PULSE_MS, MAX_PULSE_MS, 1, 1]);
    assert_eq!(MAX_PULSE_MS, 1000);
}

#[test]
fn every_effect_trim_sends_ends_on_its_own() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([0.5, -0.3], [0.1, 0.0], 1.0);
    f.base.pulse(-1.0, 1.0, 500);
    let outs = f.hid.outputs();
    for (_, duration, _, _) in effects(&outs) {
        assert!((1..=pid::MAX_EFFECT_MS).contains(&duration), "{duration}");
    }
    for r in outs.iter().filter(|r| r[0] == pid::EFFECT_OP) {
        assert!(r[3] <= 1, "{r:02X?}");
    }
}

#[test]
fn dropping_an_enabled_base_stops_force() {
    let f = FakeBase::new();
    let hid = f.hid.clone();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.0], [0.0, 0.0], 1.0);
    hid.clear();
    drop(f);
    assert_eq!(hid.outputs()[0], vec![0x1C, 3]);
}

#[test]
fn the_gate_stops_reports_before_the_device() {
    // straight at the gate with the fake behind it: nothing reaches the device
    let f = FakeBase::new();
    let hid: std::sync::Arc<dyn crate::device::HidDevice> = f.hid.clone();
    assert_eq!(crate::gate::pid_output(hid.as_ref(), &[0x1C, 2]), Err(Error::Refused(Refusal::ActuatorsOff)));
    assert!(crate::gate::pid_feature(hid.as_ref(), &[0x21, 8, 0, 0]).is_err());
    assert!(f.hid.sent().is_empty());
}

// ---- settings ----

fn frames(f: &FakeBase) -> Vec<(u8, u8, Vec<u8>)> {
    f.serial().frames.iter().map(|x| (x.group, x.device, x.payload.clone())).collect()
}

#[test]
fn force_settings_go_in_with_the_gate_closed() {
    let f = FakeBase::new();
    f.base.set(BaseParam::Spring, 60).unwrap();
    assert_eq!(
        frames(&f),
        vec![
            (group::GET, BASE, vec![0xDE]),
            (group::SET, BASE, vec![0xDE, 0, 1]),
            (group::GET, BASE, vec![0xDE]),
            (group::SET, BASE, vec![0xAF, 0, 60]),
            (group::GET, BASE, vec![0xAF]),
            (group::SET, BASE, vec![0xDE, 0, 0]),
            (group::GET, BASE, vec![0xDE]),
        ]
    );
    assert_eq!(f.serial().reg(BASE, &[0xAF]), Some(&vec![0, 60]));
    assert_eq!(f.base.get(BaseParam::Spring), Some(60));
}

#[test]
fn other_settings_write_and_read_back() {
    let f = FakeBase::new();
    f.base.set(BaseParam::RestRoll, 120).unwrap();
    assert_eq!(frames(&f), vec![(group::SET, BASE, vec![0xAD, 0x00, 120]), (group::GET, BASE, vec![0xAD, 0x00])]);
    f.base.set(BaseParam::WorkMode, 1).unwrap();
    assert_eq!(f.serial().reg(BASE, &[0x5D]), Some(&vec![1]));
    // the shifter layout moves the gates the motors make: in with the force gate closed, the AZOM bytes
    f.serial().frames.clear();
    f.base.set(BaseParam::ShifterLayout, 9).unwrap();
    assert!(frames(&f).contains(&(group::SET, BASE, vec![0xD3, 0x00, 9])));
    assert_eq!(frames(&f)[1], (group::SET, BASE, vec![0xDE, 0, 1]));
    assert_eq!(f.base.get(BaseParam::ShifterLayout), Some(9));
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 0]));
}

#[test]
fn refused_settings_send_nothing() {
    let f = FakeBase::new();
    assert!(matches!(f.base.set(BaseParam::Spring, 101), Err(Error::Refused(Refusal::OutOfRange(_)))));
    assert!(matches!(f.base.set(BaseParam::RestPitch, 24), Err(Error::Refused(Refusal::OutOfRange(_)))));
    assert!(matches!(f.base.set(BaseParam::ForceGate, 2), Err(Error::Refused(_))));
    assert!(matches!(f.base.set(BaseParam::ShifterLayout, 10), Err(Error::Refused(Refusal::OutOfRange(_)))));
    assert!(matches!(f.base.set(BaseParam::ShiftResistance, 50), Err(Error::Refused(Refusal::NotDocumented(_)))));
    assert!(matches!(f.base.set(BaseParam::ShiftAssist, 50), Err(Error::Refused(Refusal::NotDocumented(_)))));
    assert_eq!(f.base.get(BaseParam::ShiftAssist), None);
    assert!(frames(&f).is_empty(), "not even the gate was touched");
}

#[test]
fn a_write_the_base_does_not_take_is_reported() {
    let f = FakeBase::new();
    f.serial().ignore.insert(vec![0xB0]);
    assert_eq!(f.base.set(BaseParam::Damper, 40), Err(Error::NotConfirmed { wanted: 40, got: Some(30) }));
    // the gate went back open anyway
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 0]));
}

#[test]
fn halt_keeps_the_gate_closed() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.halt().unwrap();
    assert!(f.hid.outputs().contains(&vec![0x1C, 3]));
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 1]));
    // a force setting written while halted doesn't reopen the gate
    f.base.set(BaseParam::Spring, 40).unwrap();
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 1]));
    assert!(f.base.halted());
    f.base.resume().unwrap();
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 0]));
    assert!(!f.base.halted());
}

#[test]
fn halt_closes_the_gate_before_stopping_effects() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.stream([0.5, 0.0], [0.0, 0.0], 1.0);
    f.hid.clear();
    // when the gate-close frame reaches the base, how many HID reports had gone out since the halt?
    let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (hid, at_close) = (f.hid.clone(), seen.clone());
    f.serial().on_frame = Some(Box::new(move |fr| {
        if fr.group == group::SET && fr.payload == [0xDE, 0, 1] {
            *at_close.lock().unwrap() = Some(hid.outputs().len());
        }
    }));
    f.base.halt().unwrap();
    assert_eq!(*seen.lock().unwrap(), Some(0), "an effect report went out before the gate closed");
    // then the effects stopped
    assert_eq!(f.hid.outputs()[0], vec![0x1C, 3]);
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 1]));
}

#[test]
fn halt_stops_effects_without_a_settings_port() {
    let hid = crate::fake::FakeHid::new();
    let base = crate::Base::from_devices(Some(hid.clone()), None, false).with_fast_reset();
    base.enable_force(1.0);
    base.stream([0.5, 0.0], [0.0, 0.0], 1.0);
    hid.clear();
    assert!(base.halt().is_err());
    assert!(base.halted());
    assert_eq!(hid.outputs()[0], vec![0x1C, 3]);
}

#[test]
fn a_halt_during_a_settings_write_keeps_the_gate_closed() {
    // `set` has checked `halted` and is about to reopen the gate when Stop is pressed on another thread
    let f = FakeBase::new();
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 0]));
    let (at_reopen_tx, at_reopen) = std::sync::mpsc::channel::<()>();
    let (halted_tx, halted_rx) = std::sync::mpsc::channel::<()>();
    let halted_rx = std::sync::Mutex::new(halted_rx);
    *f.base.before_reopen.lock().unwrap() = Some(Box::new(move || {
        let _ = at_reopen_tx.send(());
        // give the halt every chance to finish before the reopen goes out
        let _ = halted_rx.lock().unwrap().recv_timeout(Duration::from_millis(200));
    }));
    std::thread::scope(|s| {
        let writer = s.spawn(|| f.base.set(BaseParam::Spring, 40));
        at_reopen.recv_timeout(Duration::from_secs(5)).expect("set never reached the reopen");
        f.base.halt().unwrap();
        let _ = halted_tx.send(());
        writer.join().unwrap().unwrap();
    });
    assert!(f.base.halted());
    assert_eq!(f.serial().reg(BASE, &[0xDE]), Some(&vec![0, 1]), "the write reopened the gate after Stop");
    assert_eq!(f.serial().reg(BASE, &[0xAF]), Some(&vec![0, 40]));
}

#[test]
fn a_silent_base() {
    let f = FakeBase::new();
    f.serial().silent = true;
    assert_eq!(f.base.get(BaseParam::Spring), None);
    assert!(f.base.set(BaseParam::RestRoll, 100).is_err());
    assert_eq!(f.base.info().firmware, "");
}

#[test]
fn reads_settings_info_and_travel() {
    let f = FakeBase::new();
    let all = f.base.read_all();
    assert_eq!(all.len(), 16, "every documented setting but shift assist");
    assert!(all.contains(&(BaseParam::ShiftResistance, 100)));
    assert!(!all.iter().any(|(p, _)| *p == BaseParam::ShiftAssist));
    assert!(all.contains(&(BaseParam::Overall, 70)));
    assert!(all.contains(&(BaseParam::RestPitch, 100)));
    let info = f.base.info();
    assert_eq!(info.firmware, "1.1.10.2");
    assert_eq!(info.mcu_temp, Some(41.23));
    assert_eq!(info.calibration, Some(2));
    let t = f.base.read_travel_settings();
    assert_eq!(t.spring_curve[1][2], Some(vec![0, 100]));
    assert_eq!(t.deadband[0], [Some(vec![0]), Some(vec![100])]);
    assert!(t.text().starts_with("spring curve roll+: deadzone 0 0  input bound 0 100  output bound 0 100\n"));
    assert!(t.text().ends_with("spring centre: 0 0"));
    // reads only
    assert!(f.serial().writes().is_empty());
    assert_eq!(f.serial().frames.len(), 16 + 3 + crate::TravelSettings::commands().len());
}

#[test]
fn motor_calibration_start_and_progress() {
    let f = FakeBase::new();
    f.base.enable_force(1.0);
    f.base.start_motor_calibration().unwrap();
    assert!(f.hid.outputs().ends_with(&[vec![0x1C, 3]]), "Trim's force stops first");
    assert_eq!(frames(&f), vec![(group::SET, BASE, vec![0xC2, 0, 0])]);
    let p: Vec<i32> = (0..5).map(|_| f.base.motor_calibration_progress().unwrap()).collect();
    assert_eq!(p, vec![25, 50, 75, 100, 100]);
}

// ---- lights ----

#[test]
fn base_button_lights() {
    let f = FakeBase::new();
    let red = Rgb::new(255, 0, 0);
    f.base.set_key_color(1, red).unwrap();
    assert_eq!(f.base.key_color(1).unwrap(), red);
    let w = f.serial().writes().iter().map(|x| x.payload.clone()).collect::<Vec<_>>();
    assert_eq!(w, vec![vec![102, 1, 7, 255, 0, 0], vec![102, 1, 8, 255, 0, 0]]);
    // whole strip, fire-and-forget press lights
    f.base.set_led(2, 0, Rgb::new(0, 0, 255)).unwrap();
    assert_eq!(f.base.key_color(5).unwrap(), Rgb::new(0, 0, 255));
    f.base.send_key_color(4, Rgb::AUTOPILOT).unwrap();
    assert_eq!(f.base.led(1, 1).unwrap(), Rgb::AUTOPILOT);
    assert!(f.base.set_key_color(9, red).is_err());
    // rows: both at once, read back per strip
    f.base.set_row(RowSetting::Effect, 0, 1).unwrap();
    assert_eq!(f.base.row(RowSetting::Effect, 1).unwrap(), 1);
    assert_eq!(f.base.row(RowSetting::Effect, 2).unwrap(), 1);
    assert!(matches!(f.base.set_row(RowSetting::Brightness, 1, 16), Err(Error::Refused(_))));
}

#[test]
fn grip_lights() {
    let f = FakeBase::new();
    let l = f.base.grip_light(GripPart::Status).unwrap();
    assert_eq!(l, GripLight::default());
    // the status light's colour GET carries the extra 0 byte
    assert!(frames(&f).contains(&(group::GRIP_GET, GRIP, vec![99, 0, 0])));
    let new = GripLight { color: Rgb::new(10, 20, 30), effect: 2, ..l };
    f.serial().frames.clear();
    f.base.set_grip_light(GripPart::Toggle, &new, Some(&l)).unwrap();
    let w: Vec<_> = f.serial().writes().iter().map(|x| x.payload.clone()).collect();
    assert_eq!(w, vec![vec![99, 1, 10, 20, 30], vec![100, 1, 2]], "only what changed");
    assert_eq!(f.base.grip_light(GripPart::Toggle).unwrap(), new);
    let bad = GripLight { brightness: 16, ..l };
    assert!(f.base.set_grip_light(GripPart::Status, &bad, Some(&l)).is_err());
}

#[test]
fn grip_twist_sensor_and_calibration() {
    let f = FakeBase::new();
    assert_eq!(f.base.grip_axis_raw(2).unwrap(), 2225);
    f.base.grip_twist_calibration(true).unwrap();
    assert!(f.serial().grip_calibrating);
    f.base.grip_twist_calibration(false).unwrap();
    assert!(!f.serial().grip_calibrating);
    assert!(f.base.grip_axis_raw(3).is_err());
}

#[test]
fn read_only_refuses_every_write() {
    let f = FakeBase::read_only();
    assert_eq!(f.base.get(BaseParam::Spring), Some(50));
    assert_eq!(f.base.info().firmware, "1.1.10.2");
    let _ = f.base.read_travel_settings();
    assert_eq!(f.base.set(BaseParam::RestRoll, 100), Err(Error::Refused(Refusal::ReadOnly)));
    assert_eq!(f.base.set(BaseParam::Spring, 50), Err(Error::Refused(Refusal::ReadOnly)));
    assert_eq!(f.base.start_motor_calibration(), Err(Error::Refused(Refusal::ReadOnly)));
    assert_eq!(f.base.set_led(1, 1, Rgb::default()), Err(Error::Refused(Refusal::ReadOnly)));
    assert_eq!(f.base.grip_twist_calibration(true), Err(Error::Refused(Refusal::ReadOnly)));
    assert_eq!(f.base.halt(), Err(Error::Refused(Refusal::ReadOnly)));
    assert!(f.serial().writes().is_empty());
    // no HID: force calls do nothing
    f.base.enable_force(1.0);
    f.base.stream([1.0, 1.0], [0.0, 0.0], 1.0);
    assert!(!f.base.ffb_status().enabled);
}

// ---- input ----

#[test]
fn input_reports_with_twist_deadzone() {
    let f = FakeBase::new();
    let mut r = vec![0u8; 34];
    r[0] = 1;
    for i in 0..8 {
        r[1 + i * 2..3 + i * 2].copy_from_slice(&32768u16.to_le_bytes());
    }
    r[11..13].copy_from_slice(&33500u16.to_le_bytes()); // Rz, ~2% twisted
    r[17] = 0x08 | 0x10; // hat centred, button 1
    f.hid.push_input(r);
    f.base.set_twist_deadzone(0.05);
    let s = f.base.read_input(10).unwrap().unwrap();
    assert_eq!(s.axes[5], 32768);
    assert!(s.is_pressed(0));
    assert_eq!(s.hat, None);
    assert_eq!(f.base.raw_state().axes[5], 33500);
    assert_eq!(f.base.state().axes[5], 32768);
    assert_eq!(f.base.read_input(10).unwrap(), None, "timeout");
    assert_eq!(f.base.reports_per_sec(), 0, "under a second of reports");
}
