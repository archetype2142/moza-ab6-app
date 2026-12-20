//! The safety gate. Every serial frame and every HID PID report Trim sends to the base passes through [`check`]
//! first, at the last step before the wire (see [`crate::gate`]); anything it refuses never leaves the process.
//!
//! The rules, from docs/moza-protocol.md and what the base has taught us:
//! - never group 0x20 subcommand 15: it locks the serial port until the base is power-cycled;
//! - never a write to 0x82 or 0xC1 (travel calibration): guessed writes wiped an AB9's calibration;
//! - never PID Device Control 0x02 (disable actuators): it switches the base's own spring off with them;
//! - otherwise only the commands docs/moza-protocol.md lists, at their documented widths and ranges. Nothing is
//!   allowed because it "looks harmless": an unknown id is refused, a read included.
//!
//! The allow list is deliberately narrower than the document: a documented command Trim doesn't use (HID curve
//! writes, travel deadband writes, travel calibration) is refused too, so the set of things that can reach the
//! base is exactly the set of things Trim does.

use std::fmt;

use crate::param::BaseParam;

/// The flight base's serial device id.
pub const BASE: u8 = 0x12;
/// The MHG grip's serial device id.
pub const GRIP: u8 = 0x13;

/// Serial groups.
pub mod group {
    pub const FIRMWARE: u8 = 0x04;
    pub const GET: u8 = 0x1E;
    pub const SET: u8 = 0x1F;
    /// Racing-wheel control group. Subcommand 15 locks the port; Trim sends nothing in this group.
    pub const CONTROL_20: u8 = 0x20;
    pub const STATUS: u8 = 0x2B;
    pub const GRIP_GET: u8 = 50;
    pub const GRIP_SET: u8 = 51;
    pub const GRIP_CTRL: u8 = 52;
}

/// HID PID report ids, from the AB6's own descriptor.
pub mod pid {
    pub const SET_EFFECT: u8 = 0x11;
    pub const SET_CONSTANT: u8 = 0x15;
    pub const EFFECT_OP: u8 = 0x1A;
    pub const BLOCK_FREE: u8 = 0x1B;
    pub const DEVICE_CONTROL: u8 = 0x1C;
    pub const DEVICE_GAIN: u8 = 0x1D;
    /// Feature: Create New Effect.
    pub const CREATE_EFFECT: u8 = 0x21;
    /// Feature: Block Load (read).
    pub const BLOCK_LOAD: u8 = 0x22;

    /// Device Control values Trim may send.
    pub const DC_ENABLE_ACTUATORS: u8 = 1;
    /// Never sent: switches the actuators, and the base's own centring spring, off until 0x01.
    pub const DC_DISABLE_ACTUATORS: u8 = 2;
    pub const DC_STOP_ALL: u8 = 3;
    pub const DC_RESET: u8 = 4;

    /// Effect type: constant force. The only kind Trim creates.
    pub const ET_CONSTANT: u8 = 1;
    /// The AB6 holds 80 effect blocks, 1-based.
    pub const MAX_BLOCK: u8 = 80;
    /// Set Effect is 22 bytes on the AB6, report id included.
    pub const SET_EFFECT_LEN: usize = 22;
    /// The longest an effect may run, start delay included, so it ends on its own if Trim stops talking.
    /// Trim's own effects run 3000 ms and are restarted every second.
    pub const MAX_EFFECT_MS: u16 = 5000;
    /// Effect Operation loop count for a start: once. 255 would be infinite.
    pub const LOOP_ONCE: u8 = 1;
}

/// One thing about to go to the base.
#[derive(Clone, Copy, Debug)]
pub enum Outgoing<'a> {
    /// A serial frame before framing: group, device, payload (command bytes then value bytes).
    Serial { group: u8, device: u8, payload: &'a [u8] },
    /// A HID output report, report id first.
    PidOutput(&'a [u8]),
    /// A HID feature report being set, report id first.
    PidFeature(&'a [u8]),
}

/// Why the gate refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Group 0x20 subcommand 15: locks the serial port until a power cycle.
    LocksSerialPort,
    /// A write to 0x82 or 0xC1, the travel calibration.
    CalibrationWrite(u8),
    /// PID Device Control 0x02: the actuators, and the base's spring, off.
    ActuatorsOff,
    /// Not a command docs/moza-protocol.md documents (or not one Trim uses).
    NotDocumented(String),
    /// A documented command with the wrong number of value bytes.
    WrongWidth(String),
    /// A documented command with a value outside its documented range.
    OutOfRange(String),
    /// The connection was opened read-only (the probe): no writes at all.
    ReadOnly,
    /// A PID effect that would not end on its own within [`pid::MAX_EFFECT_MS`]: infinite or too long a duration,
    /// a start delay or trigger repeat, or a loop count other than once.
    NoExpiry(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::LocksSerialPort => write!(f, "group 0x20 subcommand 15 locks the base's serial port; never sent"),
            Refusal::CalibrationWrite(c) => write!(f, "write to 0x{c:02X} (travel calibration) refused; never sent"),
            Refusal::ActuatorsOff => write!(f, "PID Device Control 0x02 turns the actuators off; never sent"),
            Refusal::NotDocumented(s) => write!(f, "not a documented command: {s}"),
            Refusal::WrongWidth(s) => write!(f, "wrong width: {s}"),
            Refusal::OutOfRange(s) => write!(f, "out of range: {s}"),
            Refusal::ReadOnly => write!(f, "opened read-only: writes are refused"),
            Refusal::NoExpiry(s) => write!(f, "the effect would not end on its own within {} ms: {s}", pid::MAX_EFFECT_MS),
        }
    }
}

impl std::error::Error for Refusal {}

/// The one gate. `Ok` means it may go on the wire.
pub fn check(o: &Outgoing<'_>) -> Result<(), Refusal> {
    match *o {
        Outgoing::Serial { group, device, payload } => check_serial(group, device, payload),
        Outgoing::PidOutput(r) => check_pid_output(r),
        Outgoing::PidFeature(r) => check_pid_feature(r),
    }
}

/// True for the groups that change something on the device (as opposed to reading it).
pub fn is_write_group(group: u8) -> bool {
    matches!(group, group::SET | group::GRIP_SET | group::GRIP_CTRL | group::CONTROL_20)
}

fn hex(group: u8, device: u8, payload: &[u8]) -> String {
    format!("group 0x{group:02X} dev 0x{device:02X} {payload:02X?}")
}

fn check_serial(group: u8, device: u8, payload: &[u8]) -> Result<(), Refusal> {
    let first = payload.first().copied();
    // the hard rules first, whatever the device
    if group == group::CONTROL_20 && first == Some(15) {
        return Err(Refusal::LocksSerialPort);
    }
    if is_write_group(group) {
        if let Some(c @ (0x82 | 0xC1)) = first {
            return Err(Refusal::CalibrationWrite(c));
        }
    }
    let what = || hex(group, device, payload);
    let undocumented = || Err(Refusal::NotDocumented(what()));
    let range = |ok: bool| if ok { Ok(()) } else { Err(Refusal::OutOfRange(what())) };
    let len = |n: usize| if payload.len() == n { Ok(()) } else { Err(Refusal::WrongWidth(what())) };

    match (device, group) {
        (BASE, group::FIRMWARE) => len(0),
        (BASE, group::STATUS) => {
            // 04: MCU temperature
            if payload == [0x04] { Ok(()) } else { undocumented() }
        }
        (BASE, group::GET) => check_base_get(payload).ok_or_else(|| Refusal::NotDocumented(what())).and_then(len),
        (BASE, group::SET) => check_base_set(payload, what),
        (GRIP, group::GRIP_GET) => {
            let Some(c) = first else { return undocumented() };
            match c {
                // lights: brightness, colour, effect, source of part 0 (status light) or 1 (TGL button). A colour GET
                // of part 0 takes one extra 0 byte.
                98..=101 => {
                    let part = *payload.get(1).ok_or_else(|| Refusal::WrongWidth(what()))?;
                    range(part <= 1)?;
                    if c == 99 && part == 0 {
                        len(3)?;
                        range(payload[2] == 0)
                    } else {
                        len(2)
                    }
                }
                // StickGet_AxisRawData [5, axis]: 0, 1 the mini stick, 2 the twist
                5 => {
                    len(2)?;
                    range(payload[1] <= 2)
                }
                _ => undocumented(),
            }
        }
        (GRIP, group::GRIP_SET) => {
            let Some(c) = first else { return undocumented() };
            let part_ok = |p: &[u8]| p.get(1).is_some_and(|v| *v <= 1);
            match c {
                98 => { len(3)?; range(part_ok(payload) && payload[2] <= 15) }
                99 => { len(5)?; range(part_ok(payload)) }
                100 => { len(3)?; range(part_ok(payload) && payload[2] <= 3) }
                101 => { len(3)?; range(part_ok(payload) && payload[2] <= 2) }
                _ => undocumented(),
            }
        }
        (GRIP, group::GRIP_CTRL) => {
            // StickCtrl_Axis2Calib [6, 1 start | 0 stop]: the twist only (verified on this MHG, 2026-12-19)
            match payload {
                [6, v] => range(*v <= 1),
                [6, ..] => Err(Refusal::WrongWidth(what())),
                _ => undocumented(),
            }
        }
        _ => undocumented(),
    }
}

/// The documented base GETs: returns the exact payload length the request must have.
fn check_base_get(p: &[u8]) -> Option<usize> {
    let c = *p.first()?;
    // a BaseParam: its command bytes, no value
    if let Some(bp) = BaseParam::ALL.iter().find(|bp| p == bp.cmd()) {
        return bp.documented().then_some(bp.cmd().len());
    }
    match c {
        // travel calibration status, motor calibration progress (reads only)
        0x82 | 0xC2 => Some(1),
        // button LED colour [102, strip 1|2, led 0–8]
        102 => (p.len() == 3 && (1..=2).contains(&p[1]) && p[2] <= 8).then_some(3),
        // a row of buttons: 103 brightness, 104 effect style, 105 effect; [cmd, strip 1|2]
        103..=105 => (p.len() == 2 && (1..=2).contains(&p[1])).then_some(2),
        // HID curve [15, axis, k]: axis 0 X, 1 Y, 4 Z, +128 for the negative side; k 32 deadzone, 33 input bound,
        // 34 output bound, 1–4 X1–X4, 17–21 Y1–Y5
        15 => {
            let axis_ok = matches!(p.get(1)?, 0 | 1 | 4 | 128 | 129 | 132);
            let k_ok = matches!(p.get(2)?, 1..=4 | 17..=21 | 32..=34);
            (p.len() == 3 && axis_ok && k_ok).then_some(3)
        }
        // spring force curve [225, 16, axis 0|1|16|17, k 0|1|2] and spring centre [225, 19]
        225 => match p.get(1)? {
            16 => (p.len() == 4 && matches!(p[2], 0 | 1 | 16 | 17) && p[3] <= 2).then_some(4),
            19 => (p.len() == 2).then_some(2),
            _ => None,
        },
        // travel deadband [151|152, 1 centre | 2 border]
        151 | 152 => (p.len() == 2 && matches!(p[1], 1 | 2)).then_some(2),
        _ => None,
    }
}

fn check_base_set(p: &[u8], what: impl Fn() -> String) -> Result<(), Refusal> {
    let Some(&c) = p.first() else { return Err(Refusal::NotDocumented(what())) };
    // a BaseParam: command bytes, then exactly `width` value bytes, big-endian, inside the documented range
    if let Some(bp) = BaseParam::ALL.iter().filter(|bp| p.starts_with(bp.cmd())).max_by_key(|bp| bp.cmd().len()) {
        if !bp.writable() {
            return Err(Refusal::NotDocumented(format!("{} (no documented range for writing {:?})", what(), bp)));
        }
        let v = &p[bp.cmd().len()..];
        if v.len() != bp.width() {
            return Err(Refusal::WrongWidth(what()));
        }
        let value = v.iter().fold(0i64, |a, b| a << 8 | *b as i64);
        let (lo, hi) = bp.range();
        return if (lo as i64..=hi as i64).contains(&value) { Ok(()) } else { Err(Refusal::OutOfRange(what())) };
    }
    let range = |ok: bool| if ok { Ok(()) } else { Err(Refusal::OutOfRange(what())) };
    match c {
        // motor (cogging) calibration start, exactly as captured from MOZA Cockpit
        0xC2 => {
            if p == [0xC2, 0x00, 0x00] { Ok(()) } else { Err(Refusal::NotDocumented(what())) }
        }
        // button LED colour [102, strip 1|2, led 0–8, r, g, b]
        102 => {
            if p.len() != 6 {
                return Err(Refusal::WrongWidth(what()));
            }
            range((1..=2).contains(&p[1]) && p[2] <= 8)
        }
        // rows [cmd, strip 0 (both)|1|2, value]: 103 brightness 0–15, 104 style 0–1, 105 effect 0–5
        103..=105 => {
            if p.len() != 3 {
                return Err(Refusal::WrongWidth(what()));
            }
            let max = match c { 103 => 15, 104 => 1, _ => 5 };
            range(p[1] <= 2 && p[2] <= max)
        }
        _ => Err(Refusal::NotDocumented(what())),
    }
}

fn check_pid_output(r: &[u8]) -> Result<(), Refusal> {
    let what = || format!("PID output {r:02X?}");
    let Some(&id) = r.first() else { return Err(Refusal::NotDocumented(what())) };
    let len = |n: usize| if r.len() == n { Ok(()) } else { Err(Refusal::WrongWidth(what())) };
    let block_ok = |b: u8| if (1..=pid::MAX_BLOCK).contains(&b) { Ok(()) } else { Err(Refusal::OutOfRange(what())) };
    match id {
        pid::DEVICE_CONTROL => {
            len(2)?;
            match r[1] {
                pid::DC_DISABLE_ACTUATORS => Err(Refusal::ActuatorsOff),
                pid::DC_ENABLE_ACTUATORS | pid::DC_STOP_ALL | pid::DC_RESET => Ok(()),
                _ => Err(Refusal::NotDocumented(what())),
            }
        }
        pid::DEVICE_GAIN => len(2),
        pid::SET_EFFECT => {
            len(pid::SET_EFFECT_LEN)?;
            block_ok(r[1])?;
            if r[2] != pid::ET_CONSTANT {
                return Err(Refusal::NotDocumented(what()));
            }
            // [3..5] duration, [5..7] trigger repeat interval, [7..9] sample period, [9..11] start delay (ms, LE).
            // Every effect must end on its own: a finite duration (0xFFFF is infinite, and 0 is left to the
            // firmware, so neither), no trigger repeat, and delay + duration within MAX_EFFECT_MS. Trim's 3 s
            // release then holds whatever a caller does.
            let le = |i: usize| u16::from_le_bytes([r[i], r[i + 1]]);
            let (duration, repeat, delay) = (le(3), le(5), le(9));
            if duration == 0 || duration as u32 + delay as u32 > pid::MAX_EFFECT_MS as u32 || repeat != 0 {
                return Err(Refusal::NoExpiry(what()));
            }
            // [11] gain, [12] trigger button (none), [13] axes and direction enable, [14..16] direction 0–35999
            let dir = le(14);
            if r[12] != 0xFF || r[13] & !0b111 != 0 || dir > 35999 {
                return Err(Refusal::OutOfRange(what()));
            }
            Ok(())
        }
        pid::SET_CONSTANT => {
            len(4)?;
            block_ok(r[1])
        }
        pid::EFFECT_OP => {
            len(4)?;
            block_ok(r[1])?;
            // [2] 1 start, 2 start solo, 3 stop; [3] loop count: a start runs exactly once (255 would loop
            // forever, and 2+ would outlast the duration), a stop carries 0 or 1
            match (r[2], r[3]) {
                (1 | 2, pid::LOOP_ONCE) | (3, 0..=1) => Ok(()),
                (1..=3, _) => Err(Refusal::NoExpiry(what())),
                _ => Err(Refusal::OutOfRange(what())),
            }
        }
        pid::BLOCK_FREE => {
            len(2)?;
            block_ok(r[1])
        }
        _ => Err(Refusal::NotDocumented(what())),
    }
}

fn check_pid_feature(r: &[u8]) -> Result<(), Refusal> {
    let what = || format!("PID feature {r:02X?}");
    match r {
        // Create New Effect: a constant force, byte count 0
        [pid::CREATE_EFFECT, pid::ET_CONSTANT, 0, 0] => Ok(()),
        [pid::CREATE_EFFECT, ..] if r.len() != 4 => Err(Refusal::WrongWidth(what())),
        _ => Err(Refusal::NotDocumented(what())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serial(group: u8, device: u8, payload: &[u8]) -> Result<(), Refusal> {
        check(&Outgoing::Serial { group, device, payload })
    }
    fn out(r: &[u8]) -> Result<(), Refusal> {
        check(&Outgoing::PidOutput(r))
    }
    fn feat(r: &[u8]) -> Result<(), Refusal> {
        check(&Outgoing::PidFeature(r))
    }

    // ---- rule 1: never group 0x20 subcommand 15 ----

    #[test]
    fn rule_group_20_subcommand_15_is_refused() {
        for dev in [BASE, GRIP, 0x10, 0x00, 0xFF] {
            assert_eq!(serial(0x20, dev, &[15]), Err(Refusal::LocksSerialPort));
            assert_eq!(serial(0x20, dev, &[15, 0, 1]), Err(Refusal::LocksSerialPort));
        }
        // and nothing else in group 0x20 either (MainCtrl_YawCalib lives there and is untried)
        assert!(serial(0x20, BASE, &[32, 6, 1]).is_err());
        assert!(serial(0x20, BASE, &[]).is_err());
    }

    // ---- rule 2: no writes to 0x82 or 0xC1 ----

    #[test]
    fn rule_no_writes_to_0x82_or_0xc1() {
        for c in [0x82u8, 0xC1] {
            for payload in [vec![c], vec![c, 0], vec![c, 0, 0], vec![c, 0, 1], vec![c, 0xFF, 0xFF, 0xFF]] {
                for g in [group::SET, group::GRIP_SET, group::GRIP_CTRL] {
                    for dev in [BASE, GRIP] {
                        assert_eq!(serial(g, dev, &payload), Err(Refusal::CalibrationWrite(c)), "{g:02X} {dev:02X} {payload:02X?}");
                    }
                }
            }
        }
        // reading the travel calibration status is fine
        assert_eq!(serial(group::GET, BASE, &[0x82]), Ok(()));
        // but not 0xC1, which isn't documented as a read
        assert!(serial(group::GET, BASE, &[0xC1]).is_err());
    }

    // ---- rule 3: no PID Device Control 0x02 ----

    #[test]
    fn rule_no_pid_device_control_02() {
        assert_eq!(out(&[0x1C, 0x02]), Err(Refusal::ActuatorsOff));
        // not padded either
        assert!(out(&[0x1C, 0x02, 0, 0]).is_err());
        // the ones Trim uses
        assert_eq!(out(&[0x1C, 1]), Ok(()));
        assert_eq!(out(&[0x1C, 3]), Ok(()));
        assert_eq!(out(&[0x1C, 4]), Ok(()));
        // pause/continue aren't used
        assert!(out(&[0x1C, 5]).is_err());
        assert!(out(&[0x1C, 6]).is_err());
    }

    // ---- rule 4: only documented commands, widths and ranges ----

    #[test]
    fn rule_only_documented_serial_commands() {
        // unknown command ids, read or write
        assert!(matches!(serial(group::SET, BASE, &[0xAA, 0, 0]), Err(Refusal::NotDocumented(_))));
        assert!(matches!(serial(group::GET, BASE, &[0xAA]), Err(Refusal::NotDocumented(_))));
        // documented but unused writes stay refused: travel calibration, HID curves, travel deadband, spring curve
        assert!(serial(group::SET, BASE, &[112, 0, 1]).is_err());
        assert!(serial(group::SET, BASE, &[15, 0, 32, 5]).is_err());
        assert!(serial(group::SET, BASE, &[151, 1, 0]).is_err());
        assert!(serial(group::SET, BASE, &[225, 16, 0, 0, 0]).is_err());
        // shift assist 0xD5 is in no written source: no reads, no writes
        assert!(matches!(serial(group::GET, BASE, &[0xD5]), Err(Refusal::NotDocumented(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xD5, 0, 50]), Err(Refusal::NotDocumented(_))));
        // shift resistance 0xD6: readable (AZOM documents the read), but no source gives a range to write
        assert_eq!(serial(group::GET, BASE, &[0xD6]), Ok(()));
        assert!(matches!(serial(group::SET, BASE, &[0xD6, 0, 50]), Err(Refusal::NotDocumented(_))));
        // an unknown group, a device nobody documented, the grip's other calibration axes
        assert!(serial(0x40, BASE, &[]).is_err());
        assert!(serial(group::GET, 0x14, &[0xAE]).is_err());
        assert!(serial(group::GRIP_CTRL, GRIP, &[4, 1]).is_err());
        assert!(serial(group::GRIP_CTRL, GRIP, &[5, 1]).is_err());
        // base commands sent to the grip and the other way round
        assert!(serial(group::SET, GRIP, &[0xAE, 0, 50]).is_err());
        assert!(serial(group::GRIP_SET, BASE, &[98, 0, 5]).is_err());
        // firmware request with junk
        assert!(serial(group::FIRMWARE, BASE, &[1]).is_err());
        assert!(serial(group::STATUS, BASE, &[0x05]).is_err());
    }

    #[test]
    fn rule_documented_widths() {
        // 2-byte params refuse 1 or 3 value bytes
        assert!(matches!(serial(group::SET, BASE, &[0xAE, 50]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xAE, 0, 0, 50]), Err(Refusal::WrongWidth(_))));
        // 1-byte params refuse 2
        assert!(matches!(serial(group::SET, BASE, &[0xCD, 0x00, 0, 50]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xAD, 0x01, 0, 100]), Err(Refusal::WrongWidth(_))));
        // a GET carries no value
        assert!(serial(group::GET, BASE, &[0xAE, 0]).is_err());
        // LEDs, rows, grip lights
        assert!(matches!(serial(group::SET, BASE, &[102, 1, 3, 255, 0]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(serial(group::SET, BASE, &[105, 1]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[99, 0, 1, 2]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[98, 0, 5, 0]), Err(Refusal::WrongWidth(_))));
        // PID reports at their descriptor lengths
        assert!(matches!(out(&[0x15, 1, 0]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(out(&[0x1A, 1, 1]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(out(&[0x11, 1, 1]), Err(Refusal::WrongWidth(_))));
        assert!(matches!(feat(&[0x21, 1, 0]), Err(Refusal::WrongWidth(_))));
    }

    #[test]
    fn rule_documented_ranges() {
        // 0–100 settings
        assert_eq!(serial(group::SET, BASE, &[0xAF, 0, 100]), Ok(()));
        assert!(matches!(serial(group::SET, BASE, &[0xAF, 0, 101]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xAE, 1, 0]), Err(Refusal::OutOfRange(_))));
        // rest position 25–175
        assert!(matches!(serial(group::SET, BASE, &[0xAD, 0x00, 24]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xAD, 0x00, 176]), Err(Refusal::OutOfRange(_))));
        assert_eq!(serial(group::SET, BASE, &[0xAD, 0x00, 25]), Ok(()));
        assert_eq!(serial(group::SET, BASE, &[0xAD, 0x01, 175]), Ok(()));
        // gate, adaptive centering, work mode: 0|1
        assert!(matches!(serial(group::SET, BASE, &[0xDE, 0, 2]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[0x5D, 2]), Err(Refusal::OutOfRange(_))));
        // shifter layout `D3 00 <0–9>` (AZOM ab9-shifter.md)
        assert_eq!(serial(group::SET, BASE, &[0xD3, 0, 0]), Ok(()));
        assert_eq!(serial(group::SET, BASE, &[0xD3, 0, 9]), Ok(()));
        assert!(matches!(serial(group::SET, BASE, &[0xD3, 0, 10]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xD3, 1, 0]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[0xD3, 5]), Err(Refusal::WrongWidth(_))));
        // LEDs: strips 1–2, LEDs 0–8
        assert!(matches!(serial(group::SET, BASE, &[102, 3, 1, 0, 0, 0]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[102, 1, 9, 0, 0, 0]), Err(Refusal::OutOfRange(_))));
        // rows: brightness 0–15, effect 0–5
        assert!(matches!(serial(group::SET, BASE, &[103, 1, 16]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::SET, BASE, &[105, 0, 6]), Err(Refusal::OutOfRange(_))));
        // grip: parts 0–1, brightness 0–15, effect 0–3, source 0–2
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[98, 2, 5]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[98, 0, 16]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[100, 0, 4]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::GRIP_SET, GRIP, &[101, 1, 3]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(serial(group::GRIP_CTRL, GRIP, &[6, 2]), Err(Refusal::OutOfRange(_))));
        // motor calibration start: only the captured frame
        assert_eq!(serial(group::SET, BASE, &[0xC2, 0, 0]), Ok(()));
        assert!(serial(group::SET, BASE, &[0xC2, 0, 1]).is_err());
        // PID: blocks 1–80, start/solo/stop only, constant effects only, direction ≤ 35999
        assert!(matches!(out(&[0x15, 0, 0, 0]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(out(&[0x15, 81, 0, 0]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(out(&[0x1A, 1, 4, 0]), Err(Refusal::OutOfRange(_))));
        assert!(matches!(out(&[0x1B, 0]), Err(Refusal::OutOfRange(_))));
        let mut eff = [0u8; 22];
        eff[0] = 0x11;
        eff[1] = 1;
        eff[2] = 1;
        eff[3..5].copy_from_slice(&3000u16.to_le_bytes());
        eff[12] = 0xFF;
        eff[13] = 0b111;
        eff[14..16].copy_from_slice(&27000u16.to_le_bytes());
        assert_eq!(out(&eff), Ok(()));
        let mut spring = eff;
        spring[2] = 8;
        assert!(matches!(out(&spring), Err(Refusal::NotDocumented(_))));
        let mut far = eff;
        far[14..16].copy_from_slice(&36000u16.to_le_bytes());
        assert!(matches!(out(&far), Err(Refusal::OutOfRange(_))));
        let mut axes = eff;
        axes[13] = 0b1000;
        assert!(matches!(out(&axes), Err(Refusal::OutOfRange(_))));
    }

    /// A valid Set Effect, as Trim sends it: block 1, constant, 3000 ms, polar push right.
    fn set_effect() -> [u8; 22] {
        let mut eff = [0u8; 22];
        eff[0] = pid::SET_EFFECT;
        eff[1] = 1;
        eff[2] = pid::ET_CONSTANT;
        eff[3..5].copy_from_slice(&3000u16.to_le_bytes());
        eff[11] = 255;
        eff[12] = 0xFF;
        eff[13] = 0b111;
        eff[14..16].copy_from_slice(&27000u16.to_le_bytes());
        eff
    }

    #[test]
    fn rule_every_effect_ends_on_its_own() {
        let with = |at: usize, v: u16| {
            let mut e = set_effect();
            e[at..at + 2].copy_from_slice(&v.to_le_bytes());
            out(&e)
        };
        assert_eq!(out(&set_effect()), Ok(()));
        // duration: 1–5000 ms; 0xFFFF is infinite, 0 is left to the firmware
        assert_eq!(with(3, 1), Ok(()));
        assert_eq!(with(3, 5000), Ok(()));
        assert!(matches!(with(3, 0xFFFF), Err(Refusal::NoExpiry(_))));
        assert!(matches!(with(3, 5001), Err(Refusal::NoExpiry(_))));
        assert!(matches!(with(3, 0), Err(Refusal::NoExpiry(_))));
        // trigger repeat interval: none
        assert!(matches!(with(5, 1), Err(Refusal::NoExpiry(_))));
        assert!(matches!(with(5, 0xFFFF), Err(Refusal::NoExpiry(_))));
        // start delay: delay + duration within 5000 ms
        assert_eq!(with(9, 2000), Ok(()));
        assert!(matches!(with(9, 2001), Err(Refusal::NoExpiry(_))));
        assert!(matches!(with(9, 0xFFFF), Err(Refusal::NoExpiry(_))));
        // Effect Operation: a start loops exactly once; 255 is infinite
        assert_eq!(out(&[0x1A, 1, 1, 1]), Ok(()));
        assert_eq!(out(&[0x1A, 1, 2, 1]), Ok(()));
        assert!(matches!(out(&[0x1A, 1, 1, 255]), Err(Refusal::NoExpiry(_))));
        assert!(matches!(out(&[0x1A, 1, 2, 255]), Err(Refusal::NoExpiry(_))));
        assert!(matches!(out(&[0x1A, 1, 1, 2]), Err(Refusal::NoExpiry(_))));
        assert!(matches!(out(&[0x1A, 1, 1, 0]), Err(Refusal::NoExpiry(_))));
        // a stop carries 0 or 1
        assert_eq!(out(&[0x1A, 1, 3, 0]), Ok(()));
        assert_eq!(out(&[0x1A, 1, 3, 1]), Ok(()));
        assert!(matches!(out(&[0x1A, 1, 3, 255]), Err(Refusal::NoExpiry(_))));
    }

    #[test]
    fn rule_only_documented_pid_reports() {
        // Set Condition, Set Periodic and anything else Trim doesn't use
        assert!(matches!(out(&[0x13, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]), Err(Refusal::NotDocumented(_))));
        assert!(matches!(out(&[0x14, 1, 0, 0]), Err(Refusal::NotDocumented(_))));
        assert!(out(&[0x01, 0]).is_err());
        assert!(out(&[]).is_err());
        // only constant effects are created, and only through feature 0x21
        assert_eq!(feat(&[0x21, 1, 0, 0]), Ok(()));
        assert!(matches!(feat(&[0x21, 8, 0, 0]), Err(Refusal::NotDocumented(_))));
        assert!(feat(&[0x22, 0, 0, 0]).is_err());
        assert!(feat(&[0x1C, 2]).is_err());
    }

    #[test]
    fn documented_reads_and_writes_pass() {
        let ok: &[(u8, u8, &[u8])] = &[
            (group::FIRMWARE, BASE, &[]),
            (group::STATUS, BASE, &[0x04]),
            (group::GET, BASE, &[0xAE]),
            (group::GET, BASE, &[0xCD, 0x02]),
            (group::GET, BASE, &[0x82]),
            (group::GET, BASE, &[0xC2]),
            (group::GET, BASE, &[102, 1, 3]),
            (group::GET, BASE, &[105, 2]),
            (group::GET, BASE, &[15, 0, 33]),
            (group::GET, BASE, &[225, 16, 17, 2]),
            (group::GET, BASE, &[225, 19]),
            (group::GET, BASE, &[151, 1]),
            (group::SET, BASE, &[0xDE, 0, 1]),
            (group::SET, BASE, &[0xCD, 0x00, 50]),
            (group::SET, BASE, &[0x5D, 1]),
            (group::SET, BASE, &[102, 1, 3, 255, 0, 0]),
            (group::SET, BASE, &[104, 0, 1]),
            (group::GRIP_GET, GRIP, &[99, 0, 0]),
            (group::GRIP_GET, GRIP, &[99, 1]),
            (group::GRIP_GET, GRIP, &[5, 2]),
            (group::GRIP_SET, GRIP, &[99, 0, 1, 2, 3]),
            (group::GRIP_SET, GRIP, &[100, 1, 2]),
            (group::GRIP_CTRL, GRIP, &[6, 1]),
            (group::GRIP_CTRL, GRIP, &[6, 0]),
        ];
        for (g, d, p) in ok {
            assert_eq!(serial(*g, *d, p), Ok(()), "{g:02X} {d:02X} {p:02X?}");
        }
        for r in [&[0x1D, 255][..], &[0x15, 3, 0xFF, 0x7F], &[0x1A, 3, 1, 1], &[0x1A, 3, 3, 0], &[0x1B, 80]] {
            assert_eq!(out(r), Ok(()), "{r:02X?}");
        }
    }
}
