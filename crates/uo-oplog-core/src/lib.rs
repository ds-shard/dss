//! Pure, zero-FFI, zero-`unsafe` op-log kernel for `ds-shard/dss`.
//!
//! Isolates the canonical command frame codec, Timeline DAG (`--replay`, `--at-tick`,
//! `--rewind-to`), and snapshot/delta equivalence kernel from `rusqlite` and `flecs_ecs`
//! so `cargo kani -p uo-oplog-core` verifies invariants without hitting C FFI boundaries.

#![forbid(unsafe_code)]

pub mod codec;
pub mod dag;
pub mod snapshot;

#[cfg(kani)]
mod kani_proofs;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use crate::codec::{CoreCommand, OpFrame, decode_frame, encode_frame};
    use crate::dag::{DagError, TimelineDag};
    use crate::snapshot::{MiniWorldState, apply_all, replay_from_snapshot, take_snapshot};

    #[test]
    fn codec_roundtrip_all_variants() {
        let cases = [
            OpFrame {
                tick: 10,
                command: CoreCommand::Move {
                    mobile: 0x0000_0001,
                    direction: 3,
                    running: true,
                },
            },
            OpFrame {
                tick: 11,
                command: CoreCommand::SetWallPortal {
                    portal: 0x8000_0010,
                    state: 2,
                },
            },
            OpFrame {
                tick: 12,
                command: CoreCommand::StrikeWall {
                    wall: 0x8000_0020,
                    damage: 45,
                },
            },
            OpFrame {
                tick: 13,
                command: CoreCommand::ApplyAtmosphereHazard {
                    mobile: 0x0000_0002,
                    damage: 8,
                    smoke: 12_000,
                    heat_milli_c: 140_000,
                },
            },
            OpFrame {
                tick: 14,
                command: CoreCommand::TransferCurrency {
                    from: 0x0000_0001,
                    to: 0x0000_0002,
                    amount: 250,
                },
            },
        ];

        let mut buf = [0u8; 64];
        for frame in cases {
            let n = encode_frame(&frame, &mut buf).expect("encode succeeds");
            let decoded = decode_frame(&buf[..n]).expect("decode succeeds");
            assert_eq!(decoded, frame);
        }
    }

    #[test]
    fn codec_rejects_corrupted_checksum_and_truncated_input() {
        let frame = OpFrame {
            tick: 99,
            command: CoreCommand::StrikeWall {
                wall: 0x8000_0005,
                damage: 10,
            },
        };
        let mut buf = [0u8; 64];
        let n = encode_frame(&frame, &mut buf).expect("encode");
        assert!(decode_frame(&buf[..n - 1]).is_err());
        buf[n - 1] ^= 0xFF;
        assert!(decode_frame(&buf[..n]).is_err());
    }

    #[test]
    fn dag_branching_and_rewind_to_respect_lineage() {
        let mut dag = TimelineDag::new();
        dag.append(1, None, 0, 0, 0xAA).expect("root");
        dag.append(2, Some(1), 10, 0, 0xBB).expect("main t10");
        dag.append(3, Some(2), 20, 0, 0xCC).expect("main t20");
        dag.fork_branch(4, 2, 15, 1, 0xDD).expect("branch1 t15");
        dag.append(5, Some(4), 25, 1, 0xEE).expect("branch1 t25");

        assert_eq!(
            dag.append(6, Some(3), 19, 0, 0xFF),
            Err(DagError::NonMonotonicTick)
        );
        assert_eq!(dag.rewind_to(5, 18).map(|n| n.id), Some(4));
        assert_eq!(dag.rewind_to(5, 10).map(|n| n.id), Some(2));
        assert_eq!(dag.rewind_to(3, 18).map(|n| n.id), Some(2));
        assert!(!dag.is_ancestor(3, 5));
        assert!(dag.is_ancestor(2, 5));
        assert!(dag.validate_invariants().is_ok());
    }

    #[test]
    fn snapshot_replay_matches_full_replay() {
        let genesis = MiniWorldState::genesis();
        let ops = [
            CoreCommand::TransferCurrency {
                from: 0,
                to: 1,
                amount: 120,
            },
            CoreCommand::StrikeWall {
                wall: 0,
                damage: 35,
            },
            CoreCommand::ApplyAtmosphereHazard {
                mobile: 1,
                damage: 12,
                smoke: 8_000,
                heat_milli_c: 95_000,
            },
            CoreCommand::SetWallPortal {
                portal: 0,
                state: 1,
            },
        ];

        let full = apply_all(&genesis, &ops);
        for split in 0..=ops.len() {
            let prefix = apply_all(&genesis, &ops[..split]);
            let snap = take_snapshot(&prefix, split as u64);
            let replayed = replay_from_snapshot(&snap, &ops[split..]);
            assert_eq!(replayed, full);
            assert_eq!(replayed.state_hash(), full.state_hash());
        }
    }

    /// Every timeline of up to five nodes, with every parent and ticks of 0 to 2, against the rule
    /// worked out here from the bare list of parents.
    #[test]
    fn every_small_timeline_keeps_its_lineage() {
        const NODES: usize = 5;
        const TICKS: u64 = 3;
        let shapes: usize = (1..=NODES).product();
        let clocks = (TICKS as usize).pow(NODES as u32);
        let mut refused = 0;
        for case in 0..shapes * clocks {
            let (mut shape, mut clock) = (case / clocks, case % clocks);
            let mut dag = TimelineDag::new();
            // By id: the parent (0 for a root) and the tick of each node that was taken.
            let mut taken: [Option<(usize, u64)>; NODES + 1] = [None; NODES + 1];
            for id in 1..=NODES {
                let parent = shape % id;
                shape /= id;
                let tick = (clock % TICKS as usize) as u64;
                clock /= TICKS as usize;
                let expected = match (parent, taken[parent]) {
                    (0, _) => Ok(()),
                    (_, None) => Err(DagError::MissingParent),
                    (_, Some((_, before))) if tick < before => Err(DagError::NonMonotonicTick),
                    _ => Ok(()),
                };
                let parent_id = (parent != 0).then_some(parent as u64);
                assert_eq!(dag.append(id as u64, parent_id, tick, 0, 0), expected);
                if expected.is_ok() {
                    taken[id] = Some((parent, tick));
                } else {
                    refused += 1;
                }
            }
            assert_eq!(dag.validate_invariants(), Ok(()));

            for head in 1..=NODES {
                let mut lineage = Vec::new();
                let mut at = head;
                while let Some((parent, tick)) = taken[at] {
                    lineage.push((at as u64, tick));
                    at = parent;
                }
                for id in 1..=NODES as u64 {
                    let expected = lineage.iter().any(|&(ancestor, _)| ancestor == id);
                    assert_eq!(dag.is_ancestor(id, head as u64), expected);
                }
                for target in 0..=TICKS {
                    // Ids grow along a lineage, so the latest ancestor is the one of highest id.
                    let expected = lineage
                        .iter()
                        .filter(|&&(_, tick)| tick <= target)
                        .map(|&(id, _)| id)
                        .max();
                    let found = dag.rewind_to(head as u64, target).map(|node| node.id);
                    assert_eq!(found, expected, "case {case}, head {head}, target {target}");
                }
            }
        }
        assert!(refused > 0, "no case tried a tick that goes back");
    }

    /// Every sequence of four commands out of these, cut at every point, from an ordinary state and
    /// from one at its limits.
    #[test]
    fn every_short_log_replays_the_same_from_any_snapshot() {
        let transfer = |from, to, amount| CoreCommand::TransferCurrency { from, to, amount };
        let commands = [
            transfer(0, 1, 120),
            transfer(1, 0, 1_050),
            transfer(2, 2, 5),
            transfer(3, 0, u32::MAX),
            CoreCommand::StrikeWall {
                wall: 0,
                damage: 150,
            },
            CoreCommand::ApplyAtmosphereHazard {
                mobile: 1,
                damage: 60,
                smoke: 8_000,
                heat_milli_c: -95_000,
            },
            CoreCommand::SetWallPortal {
                portal: 0,
                state: 4,
            },
            CoreCommand::SetWallPortal {
                portal: 0,
                state: 5,
            },
            CoreCommand::Move {
                mobile: 5,
                direction: 3,
                running: true,
            },
        ];
        let at_limits = MiniWorldState {
            balances: [u32::MAX, 0, 1, u32::MAX],
            hp: [0, u16::MAX, 1, 0],
            wall_hp: [0, u32::MAX, 1, 0],
            portal_state: [0, 4, 1, 2],
            last_dir: [7, 0, 1, 2],
        };
        for start in [MiniWorldState::genesis(), at_limits] {
            for case in 0..commands.len().pow(4) {
                let mut rest = case;
                let log = [(); 4].map(|()| {
                    let command = commands[rest % commands.len()];
                    rest /= commands.len();
                    command
                });
                let full = apply_all(&start, &log);
                assert_eq!(full.total_currency(), start.total_currency());
                for split in 0..=log.len() {
                    let prefix = apply_all(&start, &log[..split]);
                    let snapshot = take_snapshot(&prefix, split as u64);
                    assert_eq!(snapshot.state_hash, prefix.state_hash());
                    assert_eq!(replay_from_snapshot(&snapshot, &log[split..]), full);
                }
            }
        }
    }
}
