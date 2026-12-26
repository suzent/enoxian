//! Invites: the format is in [`enoxian_core::invite`]; asking the network
//! about the defaults one names is done here.

pub use enoxian_core::invite::*;

/// Resolve the compiled-in default relay and rendezvous addresses for an invite
/// that asked for them by flag.
///
/// Kept out of [`decode`] because decoding is pure and this reaches the network:
/// the default is a hostname, and turning it into a multiaddr means asking the
/// bootstrap server for its peer ID — exactly what the daemon does at startup.
/// A server that cannot be reached leaves the field `None`, the same
/// non-fatal outcome as an invite that carried no address at all.
pub async fn resolve_defaults(payload: &mut InvitePayload) {
    use crate::commands::rendezvous as rdvz;

    if payload.rendezvous_is_default && payload.rendezvous_addr.is_none() {
        payload.rendezvous_addr = rdvz::resolve_default().await;
    }
}
