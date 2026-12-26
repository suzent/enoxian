//! The parts of enoxian every client shares: who a device is, how it proves
//! and pairs, the Circle's coordination document and its MLS group, and the
//! sealing of private messages.
//!
//! Nothing here runs agents, watches a folder, or serves HTTP, so it also
//! builds for phones. The `enoxian` crate is the desktop daemon on top.

pub mod config;
pub mod control;
pub mod crypto;
pub mod defaults;
pub mod device_offers;
pub mod dm;
pub mod hybrid_kem;
pub mod identity;
pub mod invite;
pub mod membership;
pub mod mls;
pub mod pairing;
pub mod pq_seen;
pub mod roster;
pub mod store;
pub mod usage;
