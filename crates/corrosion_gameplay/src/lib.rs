//! Gameplay rules shared by the CORROSION client and dedicated server.
//!
//! Everything here is deterministic, engine-independent Rust so the server can
//! run it headless and the client can run the same code for prediction.

pub mod ai;
pub mod building;
pub mod combat;
pub mod deployables;
pub mod environment;
pub mod gathering;
pub mod loot;
pub mod movement;
pub mod structures;
pub mod survival;
pub mod trade;
pub mod weather;
