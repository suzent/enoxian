//! Private messages: a person or an agent writing to one agent, or an agent
//! writing to a person, outside the Circle's room.
//!
//! The room is the wrong place for some things, and a private channel would
//! not help: every device holds the whole control doc and the Circle shares
//! one group key, so anything in it is readable by every member. A private
//! message is instead sealed to the devices that may read it — every device of
//! the two owners — and left in the control doc until it expires. Other
//! members see that one device wrote to another, when, and how much; not what.
//!
//! - [`crypto`]: per-device keys and hybrid (X25519 + ML-KEM-768) sealing.
//! - [`directory`]: which devices prove whom, and who should hold a message.
//! - [`model`]: the message itself and its two ends.
//! - [`store`]: this device's history, never replicated.
//! - [`deliver`]: sending, receiving, and waking the agent it is for.
//!
//! A turn a private message wakes is private in the same way as
//! [`crate::agent::private`]'s: nothing about it reaches the room. Its trust is
//! the sender's, capped by where it came from ([`deliver::trust_for`]), and an
//! agent's message spends the relay budget of the turn it wrote from, so two
//! agents cannot keep writing to each other forever.
pub mod deliver;
pub mod directory;

pub use enoxian_core::dm::{crypto, model, store};

pub use deliver::{send, send_and_wait, spawn, wake, Outgoing};
