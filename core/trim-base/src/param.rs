//! Settings the base keeps in its own memory and applies with or without any app running (docs/moza-protocol.md,
//! "Commands"). GET is group 0x1E, SET 0x1F, values big-endian.

/// One of the base's own settings.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum BaseParam {
    /// Overall strength 0xAE.
    Overall,
    /// Max torque 0xA9.
    MaxTorque,
    /// Spring 0xAF.
    Spring,
    /// Damper 0xB0.
    Damper,
    /// Inertia 0xB1.
    Inertia,
    /// Friction 0xB2.
    Friction,
    /// Game FFB gain 0x99.
    GameGain,
    /// Strength X `CD 00` (1 byte).
    StrengthRoll,
    /// Strength Y `CD 02` (1 byte).
    StrengthPitch,
    /// Rest position `AD 00` (1 byte, 25–175). MOZA's "initial position compensation", not a trim.
    RestRoll,
    /// Rest position `AD 01` (1 byte, 25–175).
    RestPitch,
    /// Adaptive centering 0xD0.
    AdaptiveCentering,
    /// Force gate 0xDE: 1 = force output zero (verified on this AB6).
    ForceGate,
    /// Base work mode `[93, 0 axis | 1 shifter]` (MOZA's table, MainSet_BaseWorkMode; 1 byte).
    WorkMode,
    /// Shifter layout `D3 00 <0–9>` (2 bytes; giantorth/AZOM ab9-shifter.md, PitHouse captures on an AB9). Whether it
    /// changes anything on an AB6 is unverified.
    ShifterLayout,
    /// The Mac app's shift assist 0xD5 (ShiftInhaleCoefficient). In no written source: refused, reads included.
    ShiftAssist,
    /// Gear shift mechanical resistance 0xD6 (AZOM: read 2 bytes BE). Readable; writes refused because no source gives
    /// its range.
    ShiftResistance,
}

impl BaseParam {
    pub const ALL: [BaseParam; 17] = [
        BaseParam::Overall,
        BaseParam::MaxTorque,
        BaseParam::Spring,
        BaseParam::Damper,
        BaseParam::Inertia,
        BaseParam::Friction,
        BaseParam::GameGain,
        BaseParam::StrengthRoll,
        BaseParam::StrengthPitch,
        BaseParam::RestRoll,
        BaseParam::RestPitch,
        BaseParam::AdaptiveCentering,
        BaseParam::ForceGate,
        BaseParam::WorkMode,
        BaseParam::ShifterLayout,
        BaseParam::ShiftAssist,
        BaseParam::ShiftResistance,
    ];

    /// The ones docs/moza-protocol.md lists: the only ones read or written.
    pub fn documented_all() -> impl Iterator<Item = BaseParam> {
        Self::ALL.into_iter().filter(|p| p.documented())
    }

    pub fn cmd(self) -> &'static [u8] {
        match self {
            BaseParam::Overall => &[0xAE],
            BaseParam::MaxTorque => &[0xA9],
            BaseParam::Spring => &[0xAF],
            BaseParam::Damper => &[0xB0],
            BaseParam::Inertia => &[0xB1],
            BaseParam::Friction => &[0xB2],
            BaseParam::GameGain => &[0x99],
            BaseParam::StrengthRoll => &[0xCD, 0x00],
            BaseParam::StrengthPitch => &[0xCD, 0x02],
            BaseParam::RestRoll => &[0xAD, 0x00],
            BaseParam::RestPitch => &[0xAD, 0x01],
            BaseParam::AdaptiveCentering => &[0xD0],
            BaseParam::ForceGate => &[0xDE],
            BaseParam::WorkMode => &[0x5D],
            BaseParam::ShifterLayout => &[0xD3],
            BaseParam::ShiftAssist => &[0xD5],
            BaseParam::ShiftResistance => &[0xD6],
        }
    }

    /// Value bytes after the command.
    pub fn width(self) -> usize {
        match self {
            BaseParam::StrengthRoll | BaseParam::StrengthPitch | BaseParam::RestRoll | BaseParam::RestPitch
            | BaseParam::WorkMode => 1,
            _ => 2,
        }
    }

    /// Inclusive documented range.
    pub fn range(self) -> (i32, i32) {
        match self {
            BaseParam::RestRoll | BaseParam::RestPitch => (25, 175),
            BaseParam::AdaptiveCentering | BaseParam::ForceGate | BaseParam::WorkMode => (0, 1),
            BaseParam::ShifterLayout => (0, 9),
            _ => (0, 100),
        }
    }

    pub fn clamp(self, v: i32) -> i32 {
        let (lo, hi) = self.range();
        v.clamp(lo, hi)
    }

    /// Listed in docs/moza-protocol.md, so it may be read. Everything else is refused by the gate, GETs included.
    pub fn documented(self) -> bool {
        !matches!(self, BaseParam::ShiftAssist)
    }

    /// Listed in docs/moza-protocol.md with a width and a range, so it may be written.
    pub fn writable(self) -> bool {
        self.documented() && !matches!(self, BaseParam::ShiftResistance)
    }

    /// Settings that change how hard the motors push. They go in with the base's force gate closed, so the motors
    /// never act on a half-written value (docs/moza-protocol.md, "Safety").
    pub fn shapes_force(self) -> bool {
        matches!(
            self,
            BaseParam::Overall
                | BaseParam::MaxTorque
                | BaseParam::Spring
                | BaseParam::Damper
                | BaseParam::Inertia
                | BaseParam::Friction
                | BaseParam::GameGain
                | BaseParam::StrengthRoll
                | BaseParam::StrengthPitch
                | BaseParam::ShifterLayout
        )
    }

    /// A stable key, the same as Trim for Windows uses in its settings files.
    pub fn key(self) -> &'static str {
        match self {
            BaseParam::Overall => "overall",
            BaseParam::MaxTorque => "max_torque",
            BaseParam::Spring => "spring",
            BaseParam::Damper => "damper",
            BaseParam::Inertia => "inertia",
            BaseParam::Friction => "friction",
            BaseParam::GameGain => "game_gain",
            BaseParam::StrengthRoll => "strength_roll",
            BaseParam::StrengthPitch => "strength_pitch",
            BaseParam::RestRoll => "rest_roll",
            BaseParam::RestPitch => "rest_pitch",
            BaseParam::AdaptiveCentering => "adaptive_centering",
            BaseParam::ForceGate => "force_gate",
            BaseParam::WorkMode => "work_mode",
            BaseParam::ShifterLayout => "shifter_layout",
            BaseParam::ShiftAssist => "shift_assist",
            BaseParam::ShiftResistance => "shift_resistance",
        }
    }

    pub fn from_key(k: &str) -> Option<BaseParam> {
        Self::ALL.into_iter().find(|p| p.key() == k)
    }

    /// The SET payload for `v`: command bytes then `width` big-endian value bytes. No clamping: the gate refuses a
    /// value outside the range.
    pub fn set_payload(self, v: i32) -> Vec<u8> {
        let mut p = self.cmd().to_vec();
        let v = v as u32;
        if self.width() == 1 {
            p.push(v as u8);
        } else {
            p.extend_from_slice(&[(v >> 8) as u8, v as u8]);
        }
        p
    }

    /// The value from a GET reply's payload (command bytes then value bytes).
    pub fn parse_reply(self, reply: &[u8]) -> Option<i32> {
        let v = reply.strip_prefix(self.cmd())?;
        if v.len() < self.width() {
            return None;
        }
        Some(v[..self.width()].iter().fold(0i32, |a, b| a << 8 | *b as i32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payloads_are_big_endian_at_their_width() {
        assert_eq!(BaseParam::Spring.set_payload(50), vec![0xAF, 0x00, 0x32]);
        assert_eq!(BaseParam::StrengthRoll.set_payload(100), vec![0xCD, 0x00, 100]);
        assert_eq!(BaseParam::RestPitch.set_payload(100), vec![0xAD, 0x01, 100]);
        assert_eq!(BaseParam::WorkMode.set_payload(1), vec![0x5D, 1]);
        assert_eq!(BaseParam::Spring.parse_reply(&[0xAF, 0x00, 0x32]), Some(50));
        assert_eq!(BaseParam::RestRoll.parse_reply(&[0xAD, 0x00, 25]), Some(25));
        assert_eq!(BaseParam::Spring.parse_reply(&[0xAF, 0x00]), None);
        assert_eq!(BaseParam::Spring.parse_reply(&[0xB0, 0x00, 0x32]), None);
    }

    #[test]
    fn keys_round_trip() {
        for p in BaseParam::ALL {
            assert_eq!(BaseParam::from_key(p.key()), Some(p));
        }
    }
}
