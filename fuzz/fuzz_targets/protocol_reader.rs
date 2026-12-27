//! Random sequences of `PacketReader` calls on arbitrary buffers.
//!
//! Every call either fails or stays inside the buffer, and the cursor accounting
//! (`position + remaining == len`) holds after each one.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use uo_protocol::PacketReader;

#[derive(Debug, Arbitrary)]
enum Op {
    Bytes(u16),
    Skip(u16),
    U8,
    I8,
    U16Be,
    I16Be,
    U32Be,
    I32Be,
    U32Le,
    Serial,
    Latin1Fixed(u16),
    Utf8Null,
    Utf16BeNull,
    Ipv4Normal,
    Ipv4Reversed,
}

#[derive(Debug, Arbitrary)]
struct Input {
    ops: Vec<Op>,
    buf: Vec<u8>,
}

fuzz_target!(|input: Input| {
    let len = input.buf.len();
    let mut r = PacketReader::new(&input.buf);
    for op in &input.ops {
        let before = r.position();
        let ok = match *op {
            Op::Bytes(n) => r
                .read_bytes(usize::from(n))
                .map(|b| assert_eq!(b.len(), usize::from(n)))
                .is_ok(),
            Op::Skip(n) => r.skip(usize::from(n)).is_ok(),
            Op::U8 => r.read_u8().is_ok(),
            Op::I8 => r.read_i8().is_ok(),
            Op::U16Be => r.read_u16_be().is_ok(),
            Op::I16Be => r.read_i16_be().is_ok(),
            Op::U32Be => r.read_u32_be().is_ok(),
            Op::I32Be => r.read_i32_be().is_ok(),
            Op::U32Le => r.read_u32_le().is_ok(),
            Op::Serial => r.read_serial().is_ok(),
            Op::Latin1Fixed(n) => r.read_latin1_fixed(usize::from(n)).is_ok(),
            Op::Utf8Null => {
                r.read_utf8_null();
                true
            }
            Op::Utf16BeNull => {
                r.read_utf16_be_null();
                true
            }
            Op::Ipv4Normal => r.read_ipv4_normal().is_ok(),
            Op::Ipv4Reversed => r.read_ipv4_reversed().is_ok(),
        };
        assert!(r.position() <= len, "cursor past the end after {op:?}");
        assert_eq!(
            r.position() + r.remaining(),
            len,
            "cursor accounting broke after {op:?}"
        );
        if !ok {
            assert_eq!(r.position(), before, "a failed {op:?} moved the cursor");
        }
    }
});
