//! Entity-Component-System-Relationship ("Not-a-Tree") RPG world backed by Flecs v4 (`flecs_ecs`).
//!
//! Completely decoupled from `uo-net` and `tokio`.

pub mod components;
pub mod world;

pub use components::{
    AlliedWith, Body, ContainedIn, EquipSlot, EquippedBy, Facing, HostileTo, Hue, InFacet, ItemTag,
    MemberOf, MobileTag, Name, Position, SerialComponent, Stats, Vitals, WarMode, Weight,
};
pub use world::{EcsrError, EcsrWorld, MobileSnapshot, SerialAllocator};
