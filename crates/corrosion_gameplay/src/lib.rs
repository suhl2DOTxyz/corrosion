//! Gameplay rules shared by the CORROSION client and dedicated server.
//!
//! Everything here is deterministic, engine-independent Rust so the server can
//! run it headless and the client can run the same code for prediction.

pub mod movement;
