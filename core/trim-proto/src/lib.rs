//! Trim's messages and their JSON wire format (docs/core-plan.md §2, docs/dcs-contract.md).
//!
//! The wire format is today's JSON, unchanged:
//! - telemetry `{"sim":{…},"s":session,"n":seq,"src":"dcs"?}` → 127.0.0.1:47615 ([`PORT_TELEMETRY`])
//! - host status `{"sim":{"st":"…"}}`, games `{"games":[…],"s":…}`, EFB `{"efb":{…}}`, `{"near":[…]}`, `{"apt":{…}}`
//!   → 47615, often several of them in one datagram's object
//! - stick `{"t":"j","a":[8],"b":[4],"h":hat}` and sim events `{"t":"se","e":name,"v":value}` → 47616
//!   ([`PORT_STICK`])
//! - DCS force feedback lines `{"t":"ffb","op":…}` → 47617 ([`PORT_FFB`]); one datagram may carry several lines
//!
//! Decoding follows what the Swift app reads today (Sources/Fly/SimLink.swift, EFBState.swift, DCSForce.swift),
//! including its defaults for missing keys, so the Rust and Swift sides agree on every packet.

pub mod efb;
pub mod ffb;
pub mod games;
pub mod sim;
pub mod stick;
mod wire;

pub use efb::{EfbAirport, EfbData, EfbFrequency, EfbNearby, EfbRunway};
pub use ffb::{DeviceCmd, EffectKind, FfbLine, FfbOp};
pub use games::{GameList, PcGame};
pub use sim::{SimData, SimEngine, SimPlan, SimRoutePoint, SimState, Source};
pub use stick::{SimEvent, StickFrame};

/// The wire object a message was decoded from, kept so that decode → encode never loses data and gives back the
/// same bytes: keys trim-proto doesn't model (the relay's `"type"`/`"raw"`, future keys) and the received form of
/// those it does (`0` vs `false` vs `0.0`). Encoding writes it back as it was while the message still decodes to
/// the same values; changed values are written from the typed fields, unknown keys are kept either way.
///
/// It is not part of a message's value: `==` ignores it (two messages that decode the same are equal). Build
/// messages with `extra: Extra::default()` (or put extra keys in it to send them).
#[derive(Clone, Debug, Default)]
pub struct Extra(pub serde_json::Map<String, serde_json::Value>);

impl PartialEq for Extra {
    fn eq(&self, _: &Extra) -> bool {
        true
    }
}

impl Eq for Extra {}

impl std::ops::Deref for Extra {
    type Target = serde_json::Map<String, serde_json::Value>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Extra {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// Telemetry, host status, games and EFB packets: PC Viewer (or Trim for Windows' own sims) → Trim.
pub const PORT_TELEMETRY: u16 = 47615;
/// Stick frames and sim events: Trim → PC Viewer → the PC's agent.
pub const PORT_STICK: u16 = 47616;
/// DCS force-feedback lines: PC Viewer → Trim.
pub const PORT_FFB: u16 = 47617;
/// DCS Export.lua → the remote-desk agent on the PC.
pub const PORT_DCS_AGENT: u16 = 47618;
/// DCS Export.lua → Trim for Windows on the PC.
pub const PORT_DCS_TRIM: u16 = 47619;

/// One flight-data packet: the sim's values plus the sender's session and sequence number (used to drop the
/// duplicates several PC Viewer windows pass on).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Telemetry {
    /// `"s"`: the sender's session id; `None` when the packet had none.
    pub session: Option<i64>,
    /// `"n"`: sequence number within the session (0 when missing).
    pub seq: i64,
    pub sim: SimData,
    /// The packet's top-level keys as received (`n`, `s`, `src`, unknown ones); `sim` has its own.
    pub extra: Extra,
}

/// `{"sim":{"st":"…"}}`: the PC's agent saying why there is no flight data (MSFS not running, …).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HostStatus {
    pub text: String,
    /// What the stick is on the PC ("vjoy 1", "xbox", "none"), when the status packet said.
    pub joy: Option<String>,
    /// The packet as received (its `"s"`, unknown keys).
    pub extra: Extra,
}

/// Every message that crosses one of Trim's UDP ports.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Telemetry(Telemetry),
    HostStatus(HostStatus),
    Games(GameList),
    /// The EFB's numbers, once a second (`"efb"`).
    Efb(EfbData),
    /// Airports near the aircraft (`"near"`).
    Nearby(Vec<EfbNearby>),
    /// One airport's runways and frequencies, answering an `AIRPORT:<icao>` event (`"apt"`).
    Airport(EfbAirport),
    Stick(StickFrame),
    Event(SimEvent),
    Ffb(FfbLine),
}

/// Decodes one datagram into every message it carries (none for junk). Lines are split on `\n`; each line is one
/// JSON object, which may itself carry several messages (a telemetry packet with an `"efb"` object next to it).
pub fn decode_packet(bytes: &[u8]) -> Vec<Message> {
    wire::decode_packet(bytes)
}

/// Encodes one message as one JSON object (no trailing newline), keys sorted at every level as the remote-desk
/// agent's serde_json writes them. A decoded, unchanged message gives back exactly the bytes it came from (when
/// they were sorted JSON, as everything the agent sends is).
pub fn encode(m: &Message) -> Vec<u8> {
    wire::encode(m)
}

/// Encodes several messages as one datagram: consecutive 47615 messages (telemetry, status, games, EFB) share one
/// object, as the agent sends them; stick, event and FFB messages are one line each, lines joined by `\n`. So
/// `encode_packet(&decode_packet(d)) == d` for anything the agent sends.
pub fn encode_packet(msgs: &[Message]) -> Vec<u8> {
    wire::encode_packet(msgs)
}
