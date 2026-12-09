//! Exact Ultima Online static Huffman encoder (ModernUO) and decoder (ClassicUO).
//!
//! **Hard wire fact (RFC-0002):**
//! UO compresses **Server -> Client** packets ONLY, starting immediately after the client's
//! `0x91` Game Server Login packet. Every compressed chunk ends with the 4-bit terminal symbol
//! `0x100` (`0b1101`) padded with zero bits to the next byte boundary.

use crate::CryptoError;

/// `(bit_count, bit_pattern)` for bytes `0x00..=0xFF` plus terminal symbol `0x100`.
/// Verified against `ModernUO/Projects/Server/Network/NetworkCompression.cs`.
#[rustfmt::skip]
const HUFFMAN_ENCODE_TABLE: [(u8, u16); 257] = [
    (0x2, 0x000), (0x5, 0x01F), (0x6, 0x022), (0x7, 0x034), (0x7, 0x075), (0x6, 0x028), (0x6, 0x03B), (0x7, 0x032),
    (0x8, 0x0E0), (0x8, 0x062), (0x7, 0x056), (0x8, 0x079), (0x9, 0x19D), (0x8, 0x097), (0x6, 0x02A), (0x7, 0x057),
    (0x8, 0x071), (0x8, 0x05B), (0x9, 0x1CC), (0x8, 0x0A7), (0x7, 0x025), (0x7, 0x04F), (0x8, 0x066), (0x8, 0x07D),
    (0x9, 0x191), (0x9, 0x1CE), (0x7, 0x03F), (0x9, 0x090), (0x8, 0x059), (0x8, 0x07B), (0x8, 0x091), (0x8, 0x0C6),
    (0x6, 0x02D), (0x9, 0x186), (0x8, 0x06F), (0x9, 0x093), (0xA, 0x1CC), (0x8, 0x05A), (0xA, 0x1AE), (0xA, 0x1C0),
    (0x9, 0x148), (0x9, 0x14A), (0x9, 0x082), (0xA, 0x19F), (0x9, 0x171), (0x9, 0x120), (0x9, 0x0E7), (0xA, 0x1F3),
    (0x9, 0x14B), (0x9, 0x100), (0x9, 0x190), (0x6, 0x013), (0x9, 0x161), (0x9, 0x125), (0x9, 0x133), (0x9, 0x195),
    (0x9, 0x173), (0x9, 0x1CA), (0x9, 0x086), (0x9, 0x1E9), (0x9, 0x0DB), (0x9, 0x1EC), (0x9, 0x08B), (0x9, 0x085),
    (0x5, 0x00A), (0x8, 0x096), (0x8, 0x09C), (0x9, 0x1C3), (0x9, 0x19C), (0x9, 0x08F), (0x9, 0x18F), (0x9, 0x091),
    (0x9, 0x087), (0x9, 0x0C6), (0x9, 0x177), (0x9, 0x089), (0x9, 0x0D6), (0x9, 0x08C), (0x9, 0x1EE), (0x9, 0x1EB),
    (0x9, 0x084), (0x9, 0x164), (0x9, 0x175), (0x9, 0x1CD), (0x8, 0x05E), (0x9, 0x088), (0x9, 0x12B), (0x9, 0x172),
    (0x9, 0x10A), (0x9, 0x08D), (0x9, 0x13A), (0x9, 0x11C), (0xA, 0x1E1), (0xA, 0x1E0), (0x9, 0x187), (0xA, 0x1DC),
    (0xA, 0x1DF), (0x7, 0x074), (0x9, 0x19F), (0x8, 0x08D), (0x8, 0x0E4), (0x7, 0x079), (0x9, 0x0EA), (0x9, 0x0E1),
    (0x8, 0x040), (0x7, 0x041), (0x9, 0x10B), (0x9, 0x0B0), (0x8, 0x06A), (0x8, 0x0C1), (0x7, 0x071), (0x7, 0x078),
    (0x8, 0x0B1), (0x9, 0x14C), (0x7, 0x043), (0x8, 0x076), (0x7, 0x066), (0x7, 0x04D), (0x9, 0x08A), (0x6, 0x02F),
    (0x8, 0x0C9), (0x9, 0x0CE), (0x9, 0x149), (0x9, 0x160), (0xA, 0x1BA), (0xA, 0x19E), (0xA, 0x39F), (0x9, 0x0E5),
    (0x9, 0x194), (0x9, 0x184), (0x9, 0x126), (0x7, 0x030), (0x8, 0x06C), (0x9, 0x121), (0x9, 0x1E8), (0xA, 0x1C1),
    (0xA, 0x11D), (0xA, 0x163), (0xA, 0x385), (0xA, 0x3DB), (0xA, 0x17D), (0xA, 0x106), (0xA, 0x397), (0xA, 0x24E),
    (0x7, 0x02E), (0x8, 0x098), (0xA, 0x33C), (0xA, 0x32E), (0xA, 0x1E9), (0x9, 0x0BF), (0xA, 0x3DF), (0xA, 0x1DD),
    (0xA, 0x32D), (0xA, 0x2ED), (0xA, 0x30B), (0xA, 0x107), (0xA, 0x2E8), (0xA, 0x3DE), (0xA, 0x125), (0xA, 0x1E8),
    (0x9, 0x0E9), (0xA, 0x1CD), (0xA, 0x1B5), (0x9, 0x165), (0xA, 0x232), (0xA, 0x2E1), (0xB, 0x3AE), (0xB, 0x3C6),
    (0xB, 0x3E2), (0xA, 0x205), (0xA, 0x29A), (0xA, 0x248), (0xA, 0x2CD), (0xA, 0x23B), (0xB, 0x3C5), (0xA, 0x251),
    (0xA, 0x2E9), (0xA, 0x252), (0x9, 0x1EA), (0xB, 0x3A0), (0xB, 0x391), (0xA, 0x23C), (0xB, 0x392), (0xB, 0x3D5),
    (0xA, 0x233), (0xA, 0x2CC), (0xB, 0x390), (0xA, 0x1BB), (0xB, 0x3A1), (0xB, 0x3C4), (0xA, 0x211), (0xA, 0x203),
    (0x9, 0x12A), (0xA, 0x231), (0xB, 0x3E0), (0xA, 0x29B), (0xB, 0x3D7), (0xA, 0x202), (0xB, 0x3AD), (0xA, 0x213),
    (0xA, 0x253), (0xA, 0x32C), (0xA, 0x23D), (0xA, 0x23F), (0xA, 0x32F), (0xA, 0x11C), (0xA, 0x384), (0xA, 0x31C),
    (0xA, 0x17C), (0xA, 0x30A), (0xA, 0x2E0), (0xA, 0x276), (0xA, 0x250), (0xB, 0x3E3), (0xA, 0x396), (0xA, 0x18F),
    (0xA, 0x204), (0xA, 0x206), (0xA, 0x230), (0xA, 0x265), (0xA, 0x212), (0xA, 0x23E), (0xB, 0x3AC), (0xB, 0x393),
    (0xB, 0x3E1), (0xA, 0x1DE), (0xB, 0x3D6), (0xA, 0x31D), (0xB, 0x3E5), (0xB, 0x3E4), (0xA, 0x207), (0xB, 0x3C7),
    (0xA, 0x277), (0xB, 0x3D4), (0x8, 0x0C0), (0xA, 0x162), (0xA, 0x3DA), (0xA, 0x124), (0xA, 0x1B4), (0xA, 0x264),
    (0xA, 0x33D), (0xA, 0x1D1), (0xA, 0x1AF), (0xA, 0x39E), (0xA, 0x24F), (0xB, 0x373), (0xA, 0x249), (0xB, 0x372),
    (0x9, 0x167), (0xA, 0x210), (0xA, 0x23A), (0xA, 0x1B8), (0xB, 0x3AF), (0xA, 0x18E), (0xA, 0x2EC), (0x7, 0x062),
    (0x4, 0x00D), // 0x100 terminal flush code
];

/// Binary decode tree mirroring `ClassicUO/src/ClassicUO.Client/Network/Huffman.cs`.
/// Positive values are child node indices; `<= 0` are leaves (`-256` = terminal flush, `-b` = byte `b`).
#[rustfmt::skip]
const HUFFMAN_DECODE_TREE: [i16; 512] = [
       1,    2,    3,    4,    5,    0,    6,    7,    8,    9,   10,   11,   12,   13, -256,   14,
      15,   16,   17,   18,   19,   20,   21,   22,   -1,   23,   24,   25,   26,   27,   28,   29,
      30,   31,   32,   33,   34,   35,   36,   37,   38,   39,   40,  -64,   41,   42,   43,   44,
      -6,   45,   46,   47,   48,   49,   50,   51, -119,   52,  -32,   53,   54,  -14,   55,   -5,
      56,   57,   58,   59,   60,   -2,   61,   62,   63,   64,   65,   66,   67,   68,   69,   70,
      71,   72,  -51,   73,   74,   75,   76,   77, -101, -111,   -4,  -97,   78,   79, -110,   80,
      81, -116,   82,   83,   84, -255,   85,   86,   87,   88,   89,   90,  -15,  -10,   91,   92,
     -21,   93, -117,   94,   95,   96,   97,   98,   99,  100, -114,  101, -105,  102,  -26,  103,
     104,  105,  106,  107,  108,  109,  110,  111,  112,   -3,  113,   -7,  114, -131,  115, -144,
     116,  117,  -20,  118,  119,  120,  121,  122,  123,  124,  125,  126,  127,  128,  129, -100,
     130,   -8,  131,  132,  133,  134, -120,  135,  136,  -31,  137,  138, -109, -234,  139,  140,
     141,  142,  143,  144, -112,  145,  -19,  146,  147,  148,  149,  -66,  150, -145,  -13,  -65,
     151,  152,  153,  154,  -30,  155,  156,  157,  -99,  158,  159,  160,  161,  162,  -23,  163,
     -29,  164,  -11,  165,  166, -115,  167,  168,  169,  170,  -16,  171,  -34,  172,  173, -132,
     174, -108,  175,  -22,  176,   -9,  177,  -84,  -17,  -37,  -28,  178,  179,  180,  181,  182,
     183,  184,  185,  186,  187, -104,  188,  -78,  189,  -61,  -79, -178,  -59, -134,  190,  -25,
     -83,  -18,  191,  -57,  -67,  192,  -98,  193,  -12,  -68,  194,  195,  -55, -128,  -24,  -50,
     -70,  196,  -94,  -33,  197, -129,  -74,  198,  -82,  199,  -56,  -87,  -44,  200, -248,  201,
    -163,  -81,  -52, -123,  202, -113,  -48,  -41, -122,  -40,  203,  -90,  -54,  204,  -86, -192,
     205,  206,  207, -130,  -53,  208, -133,  -45,  209,  210,  211,  -91,  212,  213, -106,  -88,
     214,  215,  216,  217,  218,  -49,  219,  220,  221,  222,  223,  224,  225,  226,  227, -102,
    -160,  228,  -46,  229, -127,  230, -103,  231,  232,  233,  -60,  234,  235,  -76,  236, -121,
     237,  -73, -149,  238,  239, -107,  -35,  240,  -71,  -27,  -69,  241,  -89,  -77,  -62, -118,
     -75,  -85,  -72,  -58,  -63,  -80,  242,  -42, -150, -157, -139, -236, -126, -243, -142, -214,
    -138, -206, -240, -146, -204, -147, -152, -201, -227, -207, -154, -209, -153, -254, -176, -156,
    -165, -210, -172, -185, -195, -170, -232, -211, -219, -239, -200, -177, -175, -212, -244, -143,
    -246, -171, -203, -221, -202, -181, -173, -250, -184, -164, -193, -218, -199, -220, -190, -249,
    -230, -217, -169, -216, -191, -197,  -47,  243,  244,  245,  246,  247, -148, -159,  248,  249,
     -92,  -93,  -96, -225, -151,  -95,  250,  251, -241,  252, -161,  -36,  253,  254, -135,  -39,
    -187, -124,  255, -251, -162, -238, -242,  -38,  -43, -125, -215, -253, -140, -208, -137, -235,
    -158, -237, -136, -205, -155, -141, -228, -229, -213, -168, -224, -194, -196, -226, -183, -233,
    -231, -167, -174, -189, -252, -166, -198, -222, -188, -179, -223, -182, -180, -186, -245, -247,
];

/// Compresses raw Server -> Client UO bytes into a newly allocated buffer using UO's static Huffman table.
///
/// Worst-case expansion is 11 bits per input byte + 4 terminal bits + byte alignment padding.
#[must_use]
pub fn compress(input: &[u8]) -> Vec<u8> {
    let worst_bits = input.len().saturating_mul(11).saturating_add(12);
    let mut out = Vec::with_capacity(worst_bits.div_ceil(8));
    compress_append(input, &mut out);
    out
}

/// Appends Huffman-compressed bytes (with terminal `0x100` code and byte alignment) onto `out`.
pub fn compress_append(input: &[u8], out: &mut Vec<u8>) {
    let mut bit_count: u32 = 0;
    let mut bit_value: u32 = 0;

    for &byte in input {
        let (bits, code) = HUFFMAN_ENCODE_TABLE[usize::from(byte)];
        bit_count += u32::from(bits);
        bit_value = (bit_value << u32::from(bits)) | u32::from(code);

        while bit_count >= 8 {
            bit_count -= 8;
            out.push((bit_value >> bit_count) as u8);
        }
    }

    // Append 4-bit terminal symbol (0x100 => bits=4, code=0x00D).
    let (term_bits, term_code) = HUFFMAN_ENCODE_TABLE[0x100];
    bit_count += u32::from(term_bits);
    bit_value = (bit_value << u32::from(term_bits)) | u32::from(term_code);

    // Align remaining bits to byte boundary by zero-padding LSBs.
    let rem = bit_count & 7;
    if rem != 0 {
        let pad = 8 - rem;
        bit_value <<= pad;
        bit_count += pad;
    }

    while bit_count >= 8 {
        bit_count -= 8;
        out.push((bit_value >> bit_count) as u8);
    }
}

/// Stateful streaming UO Huffman decompressor (used by `uo-smoke` and wire tests to mirror ClassicUO).
#[derive(Debug, Clone)]
pub struct HuffmanDecoder {
    bit_num: u8,
    value: u8,
    mask: u8,
    tree_pos: usize,
}

impl Default for HuffmanDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl HuffmanDecoder {
    /// Creates a fresh decoder positioned at the root of the UO Huffman tree.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bit_num: 8,
            value: 0,
            mask: 0,
            tree_pos: 0,
        }
    }

    /// Resets internal bit cursor and tree position.
    pub const fn reset(&mut self) {
        self.bit_num = 8;
        self.value = 0;
        self.mask = 0;
        self.tree_pos = 0;
    }

    /// Decompresses `src` chunks and appends decoded bytes to `dst`, failing if `dst` would exceed `max_output`.
    pub fn decompress(
        &mut self,
        src: &[u8],
        dst: &mut Vec<u8>,
        max_output: usize,
    ) -> Result<(), CryptoError> {
        let mut idx = 0;

        loop {
            if self.bit_num >= 8 {
                if idx >= src.len() {
                    return Ok(());
                }
                self.value = src[idx];
                idx += 1;
                self.bit_num = 0;
                self.mask = 0x80;
            }

            let next = if (self.value & self.mask) != 0 {
                HUFFMAN_DECODE_TREE[self.tree_pos * 2]
            } else {
                HUFFMAN_DECODE_TREE[self.tree_pos * 2 + 1]
            };

            self.mask >>= 1;
            self.bit_num += 1;

            if next <= 0 {
                if next == -256 {
                    // Terminal flush code: discard remaining zero padding bits in current byte.
                    self.bit_num = 8;
                    self.tree_pos = 0;
                    continue;
                }
                if dst.len() >= max_output {
                    return Err(CryptoError::DecompressionOverflow { limit: max_output });
                }
                dst.push((-next) as u8);
                self.tree_pos = 0;
            } else {
                self.tree_pos = next as usize;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn roundtrip_all_256_byte_values() {
        let input: Vec<u8> = (0u8..=255).collect();
        let compressed = compress(&input);
        let mut decoder = HuffmanDecoder::new();
        let mut out = Vec::new();
        decoder
            .decompress(&compressed, &mut out, 4096)
            .expect("decompress");
        assert_eq!(out, input);
    }

    #[test]
    fn streaming_multi_chunk_roundtrip_matches_classicuo() {
        let p1 = vec![0xB9, 0x00, 0x00, 0x80, 0x1F];
        let p2 = vec![0x55];
        let mut wire = compress(&p1);
        compress_append(&p2, &mut wire);

        // Feed byte-by-byte to simulate arbitrary TCP segmentation.
        let mut decoder = HuffmanDecoder::new();
        let mut out = Vec::new();
        for b in &wire {
            decoder
                .decompress(std::slice::from_ref(b), &mut out, 4096)
                .expect("byte-by-byte decompress");
        }
        let mut expected = p1;
        expected.extend_from_slice(&p2);
        assert_eq!(out, expected);
    }

    proptest! {
        #[test]
        fn proptest_huffman_roundtrip(data in proptest::collection::vec(any::<u8>(), 0..512)) {
            let compressed = compress(&data);
            let mut decoder = HuffmanDecoder::new();
            let mut decoded = Vec::new();
            decoder.decompress(&compressed, &mut decoded, 1024).expect("decompress");
            prop_assert_eq!(decoded, data);
        }
    }
}
