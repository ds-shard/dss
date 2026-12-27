//! The headless wire client behind `uo-smoke`, shared with the `uo-bench` load generator
//! (RFC-0022): real TCP, `S -> C` Huffman after `0x91`, framing by the packet length table.

pub mod client;

pub use client::{MAX_DECODED_BUFFER, READ_TIMEOUT, WireClient, try_extract_frame};
