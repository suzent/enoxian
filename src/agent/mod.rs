//! Local agent execution: the layer that runs agents on *this* device.
//!
//! A chat mention is intent, not a command (see `docs/concepts/proposals.md`).
//! This module owns the local side of that boundary:
//!
//! - [`config`] — the daemon-local allowlist, per-agent driver, and this
//!   device's push/pull reaction policy. Never synced.
//! - [`reaction`] — the loop that watches chat mentions and, under a push
//!   policy, launches a permitted agent.
//! - [`driver`] — the execution layer: run an agent (argv or ACP) inside a
//!   `LocalChangeSession` so its file changes become an attributed proposal.
//! - [`acp`] — a minimal Agent Client Protocol client (enoxian is the client,
//!   the coding agent is the agent).

pub mod acp;
pub mod acp_registry;
pub mod ambient;
pub mod archive;
pub mod auth_terminal;
pub mod authentication;
pub mod cards;
pub mod claims;
pub mod config;
pub mod context;
pub mod decisions;
pub mod driver;
pub mod engagement;
pub mod handled;
pub mod health;
pub mod inbox;
pub mod label;
pub mod ledger;
pub mod liveness;
pub mod memory;
pub mod outcome;
pub mod plugin;
pub mod private;
pub mod probe;
pub mod provenance;
pub mod reaction;
pub mod spawn;
pub mod usage;
pub mod warden;

pub use enoxian_core::{mention, relay};
