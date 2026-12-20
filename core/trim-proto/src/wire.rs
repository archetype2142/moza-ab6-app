//! The JSON wire format. Decoding mirrors the Swift readers key for key.

use crate::*;
use serde_json::{Map, Value};

pub(crate) fn decode_packet(_bytes: &[u8]) -> Vec<Message> {
    todo!()
}

pub(crate) fn encode(_m: &Message) -> Vec<u8> {
    todo!()
}

pub(crate) fn sim_from_json(_sim: &Map<String, Value>, _src: Option<&str>) -> SimData {
    todo!()
}

pub(crate) fn sim_to_json(_s: &SimData) -> Map<String, Value> {
    todo!()
}
