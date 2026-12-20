//! Async Ultima Online TCP network stack decoupled from ECS simulation.
//!
//! `uo-net` owns TCP listeners, per-connection handshake state machines, UO framing quirks,
//! login encryption auto-detection, and `S -> C` Huffman compression.

pub mod server;
pub mod state;

pub use server::{NetCommand, NetConfig, NetEvent, NetHandle, SessionId, spawn_network_server};
pub use state::{MIN_CLIENT_VERSION, NetError, NetStateMachine, ProtocolState};
