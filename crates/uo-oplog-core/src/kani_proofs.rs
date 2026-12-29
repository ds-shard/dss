//! Kani bounded model-checking proofs for `uo-oplog-core`.
//!
//! Run locally with:
//! `cargo kani -p uo-oplog-core`
//!
//! The timeline and the snapshot are not here: their proofs ran out of time or memory. The tests of
//! `lib.rs` go through every small case of them instead.

use crate::codec::{CoreCommand, OpFrame, decode_frame, encode_frame};
use crate::snapshot::MiniWorldState;

fn any_core_command() -> CoreCommand {
    let tag: u8 = kani::any();
    match tag % 5 {
        0 => {
            let direction: u8 = kani::any();
            kani::assume(direction <= 7);
            CoreCommand::Move {
                mobile: kani::any(),
                direction,
                running: kani::any(),
            }
        }
        1 => {
            let state: u8 = kani::any();
            kani::assume(state <= 4);
            CoreCommand::SetWallPortal {
                portal: kani::any(),
                state,
            }
        }
        2 => CoreCommand::StrikeWall {
            wall: kani::any(),
            damage: kani::any(),
        },
        3 => CoreCommand::ApplyAtmosphereHazard {
            mobile: kani::any(),
            damage: kani::any(),
            smoke: kani::any(),
            heat_milli_c: kani::any(),
        },
        _ => CoreCommand::TransferCurrency {
            from: kani::any(),
            to: kani::any(),
            amount: kani::any(),
        },
    }
}

#[kani::proof]
#[kani::unwind(65)]
fn prove_codec_no_panic() {
    let buf: [u8; 64] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= buf.len());
    let _ = decode_frame(&buf[..len]);
}

#[kani::proof]
#[kani::unwind(48)]
fn prove_codec_roundtrip() {
    let frame = OpFrame {
        tick: kani::any(),
        command: any_core_command(),
    };
    let mut buf = [0u8; 64];
    let written = encode_frame(&frame, &mut buf).expect("valid command must encode");
    let decoded = decode_frame(&buf[..written]).expect("encoded frame must decode");
    assert_eq!(decoded, frame);
}

/// No command makes or destroys currency, whatever the state it meets.
#[kani::proof]
#[kani::unwind(6)]
fn prove_currency_conserved() {
    let mut state = MiniWorldState {
        balances: kani::any(),
        hp: kani::any(),
        wall_hp: kani::any(),
        portal_state: kani::any(),
        last_dir: kani::any(),
    };
    let before = state.total_currency();
    state.apply(any_core_command());
    assert!(state.total_currency() == before);
}
