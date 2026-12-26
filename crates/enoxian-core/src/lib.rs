//! The parts of enoxian every client shares: who a device is, how it proves
//! and pairs, the Circle's coordination document and its MLS group, and the
//! sealing of private messages.
//!
//! Nothing here runs agents, watches a folder, or serves HTTP, so it also
//! builds for phones. The `enoxian` crate is the desktop daemon on top.

pub mod admission;
pub mod blob;
pub mod channel;
pub mod chat;
pub mod circle;
pub mod config;
pub mod control;
pub mod crypto;
pub mod defaults;
pub mod deletions;
pub mod device_offers;
pub mod dm;
pub mod enter;
pub mod hybrid_kem;
pub mod identity;
pub mod invite;
pub mod link;
pub mod membership;
pub mod mention;
pub mod mls;
pub mod network;
pub mod outbound;
pub mod pairing;
pub mod pq_seen;
pub mod presence;
pub mod relay;
pub mod roster;
pub mod roster_sync;
pub mod state;
pub mod store;
pub mod usage;
