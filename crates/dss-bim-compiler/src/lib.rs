//! The compiler of building blueprints ([RFC-0065](../../../docs/rfcs/0065-parametric-bim-lite-buildings.md)).
//!
//! A blueprint is a TOML file of parameters, axes, cells and portals. [`compile`] works out one
//! building of it: the cells side by side, one wall between each two of them, the portals in the
//! walls, and what is wrong with it. [`snapshot`] puts the building into bytes for the server,
//! [`plan`] into a drawing for people, and [`suite`] is the guards that hold every blueprint of
//! `blueprints/` to the contract.
//!
//! It is hermetic: no clock, no float, nothing read but what it is given, and the same blueprint
//! gives the same bytes.

pub mod building;
pub mod catalog;
mod check;
mod compile;
pub mod expr;
pub mod finding;
pub mod map;
pub mod plan;
mod resolve;
pub mod snapshot;
pub mod source;
pub mod suite;

pub use building::{
    Building, Cell, Enclosure, Portal, PortalKind, PortalState, StairLink, Transmission, Wall,
};
pub use catalog::{MaterialArt, Profile, Projection};
pub use compile::{Compiled, compile, key};
pub use finding::{Finding, Guard};
pub use map::{
    BuildingMap, DoorLeaf, MapError, MapSnapshotError, RoomLink, RoomLinkKind, RoomNode, StairRun,
    StaticPiece, StepDirection,
};
pub use source::Blueprint;
pub use suite::Library;
