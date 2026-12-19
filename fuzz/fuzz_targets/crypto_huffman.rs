//! UO Huffman (`S -> C`).
//!
//! - Round trip: compressing and decompressing returns the input, whatever the chunking.
//! - Garbage: decompressing arbitrary bytes never panics and respects the output limit.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use uo_crypto::huffman::{HuffmanDecoder, compress};

#[derive(Debug, Arbitrary)]
struct Input {
    data: Vec<u8>,
    /// Size of each chunk fed to the decoder (0 is treated as 1).
    chunk: u8,
    garbage: Vec<u8>,
    limit: u16,
}

fuzz_target!(|input: Input| {
    let wire = compress(&input.data);
    let mut decoder = HuffmanDecoder::new();
    let mut out = Vec::new();
    for piece in wire.chunks(usize::from(input.chunk.max(1))) {
        decoder
            .decompress(piece, &mut out, input.data.len())
            .unwrap_or_else(|e| panic!("round trip failed: {e}"));
    }
    assert_eq!(out, input.data, "Huffman round trip changed the bytes");

    let limit = usize::from(input.limit);
    let mut decoder = HuffmanDecoder::new();
    let mut out = Vec::new();
    let _ = decoder.decompress(&input.garbage, &mut out, limit);
    assert!(out.len() <= limit, "decompress wrote past its output limit");
});
