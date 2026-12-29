//! Deterministic snapshot + delta equivalence kernel for op-log replay verification.

use crate::codec::{CoreCommand, fnv1a_32};

pub const MINI_ACTORS: usize = 4;
pub const MINI_WALLS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiniWorldState {
    pub balances: [u32; MINI_ACTORS],
    pub hp: [u16; MINI_ACTORS],
    pub wall_hp: [u32; MINI_WALLS],
    pub portal_state: [u8; MINI_WALLS],
    pub last_dir: [u8; MINI_ACTORS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldSnapshot {
    pub at_tick: u64,
    pub state: MiniWorldState,
    pub state_hash: u64,
}

impl MiniWorldState {
    pub const fn genesis() -> Self {
        Self {
            balances: [1_000, 1_000, 1_000, 1_000],
            hp: [100, 100, 100, 100],
            wall_hp: [200, 200, 200, 200],
            portal_state: [1, 1, 1, 1],
            last_dir: [0, 0, 0, 0],
        }
    }

    pub fn total_currency(&self) -> u64 {
        let mut sum = 0u64;
        let mut i = 0;
        while i < MINI_ACTORS {
            sum += self.balances[i] as u64;
            i += 1;
        }
        sum
    }

    pub fn apply(&mut self, cmd: CoreCommand) {
        match cmd {
            CoreCommand::Move {
                mobile, direction, ..
            } => {
                let idx = (mobile as usize) % MINI_ACTORS;
                self.last_dir[idx] = direction & 7;
            }
            CoreCommand::SetWallPortal { portal, state } => {
                let idx = (portal as usize) % MINI_WALLS;
                if state <= 4 {
                    self.portal_state[idx] = state;
                }
            }
            CoreCommand::StrikeWall { wall, damage } => {
                let idx = (wall as usize) % MINI_WALLS;
                self.wall_hp[idx] = self.wall_hp[idx].saturating_sub(damage);
            }
            CoreCommand::ApplyAtmosphereHazard { mobile, damage, .. } => {
                let idx = (mobile as usize) % MINI_ACTORS;
                self.hp[idx] = self.hp[idx].saturating_sub(damage);
            }
            CoreCommand::TransferCurrency { from, to, amount } => {
                let src = (from as usize) % MINI_ACTORS;
                let dst = (to as usize) % MINI_ACTORS;
                if src != dst
                    && self.balances[src] >= amount
                    && let Some(new_dst) = self.balances[dst].checked_add(amount)
                {
                    self.balances[src] -= amount;
                    self.balances[dst] = new_dst;
                }
            }
        }
    }

    pub fn state_hash(&self) -> u64 {
        let mut buf = [0u8; 48];
        let mut off = 0usize;
        for b in self.balances {
            buf[off..off + 4].copy_from_slice(&b.to_be_bytes());
            off += 4;
        }
        for h in self.hp {
            buf[off..off + 2].copy_from_slice(&h.to_be_bytes());
            off += 2;
        }
        for w in self.wall_hp {
            buf[off..off + 4].copy_from_slice(&w.to_be_bytes());
            off += 4;
        }
        for p in self.portal_state {
            buf[off] = p;
            off += 1;
        }
        for d in self.last_dir {
            buf[off] = d;
            off += 1;
        }
        let lo = fnv1a_32(&buf[..off]) as u64;
        let hi = fnv1a_32(&buf[..off / 2]) as u64;
        (hi << 32) | lo
    }
}

pub fn apply_all(initial: &MiniWorldState, ops: &[CoreCommand]) -> MiniWorldState {
    let mut state = *initial;
    for &op in ops {
        state.apply(op);
    }
    state
}

pub fn take_snapshot(state: &MiniWorldState, at_tick: u64) -> WorldSnapshot {
    WorldSnapshot {
        at_tick,
        state: *state,
        state_hash: state.state_hash(),
    }
}

pub fn replay_from_snapshot(snapshot: &WorldSnapshot, tail_ops: &[CoreCommand]) -> MiniWorldState {
    apply_all(&snapshot.state, tail_ops)
}
