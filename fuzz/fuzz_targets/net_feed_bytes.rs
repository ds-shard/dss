//! Untrusted TCP bytes into the per-connection state machine.
//!
//! The fuzzer picks the encryption policy, the phase the connection starts in (a valid
//! handshake prefix is fed first so it can reach login and in-game framing quickly), and how
//! the bytes are split into TCP reads. A panic or a hang is a one-packet remote crash.
//!
//! Checked on every read:
//! - Huffman (`S -> C`) is on exactly when the connection is in game (AGENTS.md §3.4).
//! - With unencrypted clients only, how the bytes are split never changes what decodes.
#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use uo_crypto::EncryptionPolicy;
use uo_net::{NetStateMachine, ProtocolState};
use uo_protocol::{ClientPacket, encode_client_packet};
use uo_types::ClientVersion;

#[derive(Debug, Arbitrary)]
enum Policy {
    UnencryptedOnly,
    EncryptedOnly,
    Auto,
}

#[derive(Debug, Arbitrary)]
enum Start {
    /// Nothing sent yet: the seed parser sees the fuzzer's bytes.
    Fresh,
    /// `0xEF` seed sent: the account-login parser sees them, with a fuzzer-chosen version. A
    /// version older than `uo_net::MIN_CLIENT_VERSION` is refused at the seed (RFC-0036).
    AfterSeed {
        major: u8,
        minor: u8,
        revision: u8,
        prototype: u8,
    },
    /// Raw seed and `0x91` sent: in-game framing sees them.
    InGame,
}

#[derive(Debug, Arbitrary)]
struct Input {
    policy: Policy,
    start: Start,
    /// Each entry is one TCP read.
    reads: Vec<Vec<u8>>,
}

fn prefix(start: &Start) -> Vec<u8> {
    match *start {
        Start::Fresh => Vec::new(),
        Start::AfterSeed {
            major,
            minor,
            revision,
            prototype,
        } => {
            let version = ClientVersion::new(
                u32::from(major),
                u32::from(minor),
                u32::from(revision),
                u32::from(prototype),
            );
            encode_client_packet(&ClientPacket::SeedExtended {
                seed: 0x7F00_0001,
                version,
            })
            .unwrap_or_default()
        }
        Start::InGame => {
            let auth_id: u32 = 0x1234_5678;
            let mut wire = auth_id.to_be_bytes().to_vec();
            if let Ok(login) = encode_client_packet(&ClientPacket::GameServerLogin {
                auth_id,
                username: "fuzz".to_string(),
                password: "fuzz".to_string(),
            }) {
                wire.extend_from_slice(&login);
            }
            wire
        }
    }
}

/// Feeds `reads` one by one; returns every packet decoded before the first error, and
/// whether the connection ended in an error.
fn run(policy: EncryptionPolicy, prefix: &[u8], reads: &[&[u8]]) -> (Vec<ClientPacket>, bool) {
    let mut sm = NetStateMachine::new(policy);
    if sm.feed_bytes(prefix).is_err() {
        return (Vec::new(), true);
    }
    let mut out = Vec::new();
    for read in reads {
        match sm.feed_bytes(read) {
            Ok(packets) => out.extend(packets),
            Err(_) => return (out, true),
        }
        assert_eq!(
            sm.compression_enabled(),
            sm.state() == ProtocolState::InGame,
            "Huffman must be on exactly while in game"
        );
    }
    (out, false)
}

fuzz_target!(|input: Input| {
    let policy = match input.policy {
        Policy::UnencryptedOnly => EncryptionPolicy::UnencryptedOnly,
        Policy::EncryptedOnly => EncryptionPolicy::EncryptedOnly,
        Policy::Auto => EncryptionPolicy::Auto,
    };
    let prefix = prefix(&input.start);
    let reads: Vec<&[u8]> = input.reads.iter().map(Vec::as_slice).collect();
    let (split, split_failed) = run(policy, &prefix, &reads);

    // Encrypted login detection has a documented quirk that looks at exactly 62 buffered
    // bytes (ModernUO), so only unencrypted connections must not depend on the split.
    // Joining the reads can only fail where the split did not by passing `MAX_RECV_BUFFER`
    // (128 KiB) in one read; libFuzzer's default `-max_len` of 4096 keeps inputs far below it.
    // Raise `-max_len` past that and this check needs to account for it.
    if matches!(policy, EncryptionPolicy::UnencryptedOnly) && !split_failed {
        let joined: Vec<u8> = input.reads.concat();
        let (whole, whole_failed) = run(policy, &prefix, &[&joined]);
        assert!(!whole_failed, "one read failed where split reads succeeded");
        assert_eq!(
            whole, split,
            "decoded packets depend on how the bytes were split"
        );
    }
});
