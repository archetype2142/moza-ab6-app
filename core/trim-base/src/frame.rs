//! MOZA's serial framing (docs/moza-protocol.md, "Serial protocol").
//!
//! Frame: `7E N group device cmd… value… checksum`, N = len(cmd + value). The checksum is
//! (0x0D + the sum of every byte before it as it goes on the wire, the leading 7E included) & 0xFF, so a doubled
//! 0x7E counts twice; this is what the Mac's MozaSerial and Trim for Windows both send and check, and what the
//! base accepts. Values are big-endian. Any 0x7E inside the frame (the checksum included) is sent twice.

/// The bytes for one frame, ready for the wire. Callers go through [`crate::gate`], never straight here.
pub(crate) fn frame(group: u8, device: u8, payload: &[u8]) -> Vec<u8> {
    debug_assert!(payload.len() <= 255);
    let mut wire = Vec::with_capacity(payload.len() + 8);
    wire.push(0x7E);
    for b in [payload.len() as u8, group, device].into_iter().chain(payload.iter().copied()) {
        wire.push(b);
        if b == 0x7E {
            wire.push(0x7E);
        }
    }
    let sum: u32 = wire.iter().map(|b| *b as u32).sum();
    let chk = ((0x0D + sum) & 0xFF) as u8;
    wire.push(chk);
    if chk == 0x7E {
        wire.push(0x7E);
    }
    wire
}

/// One frame read back: group, device and payload, with length and checksum checked and removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub group: u8,
    pub device: u8,
    pub payload: Vec<u8>,
}

/// Splits the serial byte stream into frames, undoing 0x7E doubling and checking the checksum. Frames with a bad
/// checksum are dropped.
#[derive(Default)]
pub struct FrameParser {
    in_frame: bool,
    pending_7e: bool,
    body: Vec<u8>,
    need: i32,
    sum: u32,
}

impl FrameParser {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Frame> {
        let mut out = Vec::new();
        for &b in bytes {
            if self.pending_7e {
                self.pending_7e = false;
                if b == 0x7E {
                    // doubled: a literal 0x7E, counted twice in the checksum like on the wire
                    if self.need < 0 || (self.body.len() as i32) < self.need {
                        self.sum += 0x7E;
                    }
                    self.data(0x7E, &mut out);
                } else {
                    // the lone 7E started a new frame
                    self.start();
                    self.data(b, &mut out);
                }
                continue;
            }
            if b == 0x7E {
                if self.in_frame {
                    self.pending_7e = true;
                } else {
                    self.start();
                }
                continue;
            }
            self.data(b, &mut out);
        }
        out
    }

    fn start(&mut self) {
        self.in_frame = true;
        self.body.clear();
        self.need = -1;
        self.sum = 0x7E;
    }

    fn data(&mut self, b: u8, out: &mut Vec<Frame>) {
        if !self.in_frame {
            return;
        }
        if self.need >= 0 && self.body.len() as i32 == self.need {
            if ((0x0D + self.sum) & 0xFF) as u8 == b && self.body.len() >= 3 {
                out.push(Frame { group: self.body[1], device: self.body[2], payload: self.body[3..].to_vec() });
            }
            self.in_frame = false;
            return;
        }
        self.body.push(b);
        self.sum += b as u32;
        if self.body.len() == 1 {
            self.need = b as i32 + 3;
        }
        if self.body.len() > 300 {
            self.in_frame = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verified_spring_write() {
        // docs/moza-protocol.md: `7E 03 1F 12 AF 00 32 A0` set spring 50 on this AB6, ack `7E 00 9F 21 4B`
        assert_eq!(frame(0x1F, 0x12, &[0xAF, 0x00, 0x32]), vec![0x7E, 0x03, 0x1F, 0x12, 0xAF, 0x00, 0x32, 0xA0]);
        assert_eq!(frame(0x9F, 0x21, &[]), vec![0x7E, 0x00, 0x9F, 0x21, 0x4B]);
        // the motor calibration start as captured from Cockpit: `7E 03 1F 12 C2 00 00 81`
        assert_eq!(frame(0x1F, 0x12, &[0xC2, 0x00, 0x00]), vec![0x7E, 0x03, 0x1F, 0x12, 0xC2, 0x00, 0x00, 0x81]);
        let mut p = FrameParser::default();
        assert_eq!(p.feed(&[0x7E, 0x00, 0x9F, 0x21, 0x4B]), vec![Frame { group: 0x9F, device: 0x21, payload: vec![] }]);
    }

    #[test]
    fn doubling_round_trips() {
        let f = frame(0x9E, 0x21, &[0xAE, 0x00, 0x7E]);
        assert!(f.windows(2).any(|w| w == [0x7E, 0x7E]));
        let mut p = FrameParser::default();
        assert_eq!(p.feed(&f), vec![Frame { group: 0x9E, device: 0x21, payload: vec![0xAE, 0x00, 0x7E] }]);
        // every single-byte value, split at every point
        for v in 0..=255u8 {
            let f = frame(0x9E, 0x21, &[0xAF, v, v]);
            for cut in 0..f.len() {
                let mut p = FrameParser::default();
                let mut got = p.feed(&f[..cut]);
                got.extend(p.feed(&f[cut..]));
                assert_eq!(got, vec![Frame { group: 0x9E, device: 0x21, payload: vec![0xAF, v, v] }], "v {v} cut {cut}");
            }
        }
    }

    #[test]
    fn bad_checksum_and_noise_are_dropped() {
        let mut f = frame(0x9E, 0x21, &[0xAE, 0x00, 0x46]);
        let n = f.len();
        f[n - 1] ^= 1;
        let mut p = FrameParser::default();
        assert!(p.feed(&f).is_empty());
        // noise, then a good frame
        let mut bytes = vec![0x01, 0x02, 0x03];
        bytes.extend(frame(0x84, 0x21, &[1, 1, 10, 2]));
        assert_eq!(p.feed(&bytes), vec![Frame { group: 0x84, device: 0x21, payload: vec![1, 1, 10, 2] }]);
    }
}
