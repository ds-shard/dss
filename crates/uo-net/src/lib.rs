//! Async Ultima Online TCP network stack decoupled from ECS simulation.
//!
//! `uo-net` owns TCP listeners, per-IP connection rate limiting, per-connection handshake state
//! machines, POL-style phase packet allowlists, UO framing quirks, login and game encryption
//! auto-detection, and `S -> C` Huffman compression.

pub mod phase;
pub mod rate_limit;
pub mod server;
pub mod state;

pub use phase::{DEFAULT_MAX_PHASE_VIOLATIONS, PacketAllowlist, phase_allowlist};
pub use rate_limit::{DenyReason, IpRateLimiter, RateDecision, RateLimitConfig};
pub use server::{NetCommand, NetConfig, NetEvent, NetHandle, SessionId, spawn_network_server};
pub use state::{NetError, NetStateMachine, ProtocolState};
