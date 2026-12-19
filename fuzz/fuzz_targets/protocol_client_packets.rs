//! Every client packet decoder on arbitrary frames.
//!
//! A frame that decodes must encode again, and that encoding must decode to the same packet
//! (the decoded value is a fixed point; the raw bytes need not be, e.g. text after a NUL).
#![no_main]

use libfuzzer_sys::fuzz_target;
use uo_protocol::{decode_client_packet, encode_client_packet};

fuzz_target!(|frame: &[u8]| {
    let Ok(packet) = decode_client_packet(frame) else {
        return;
    };
    // Not every client packet has an encoder (the server never sends them); skip those.
    let Ok(wire) = encode_client_packet(&packet) else {
        return;
    };
    let again = decode_client_packet(&wire).unwrap_or_else(|e| {
        panic!("re-encoded {packet:?} as {wire:02X?}, which fails to decode: {e}")
    });
    assert_eq!(
        again, packet,
        "decode(encode(p)) != p for frame {frame:02X?}"
    );
});
