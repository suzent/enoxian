//! Circle resolution: map a name/prefix/UUID-prefix to a CircleConfig.
//!
//! Resolution order:
//!   1. Exact name match (case-sensitive)
//!   2. Case-insensitive name prefix match
//!   3. UUID prefix match
//!   4. Error — not found or ambiguous

use crate::config::CircleConfig;
use anyhow::{bail, Result};

/// Minimal `(circle_id, circle_name)` entry for resolving circles from either
/// local disk configs or the running daemon's `GET /circles` endpoint.
#[derive(Debug, Clone)]
pub struct CircleRef {
    pub circle_id: String,
    pub circle_name: String,
}

/// Resolve `target` against a slice of `(circle_id, circle_name)` pairs.
pub fn resolve_refs<'a>(target: &str, circles: &'a [CircleRef]) -> Result<&'a CircleRef> {
    let exact: Vec<_> = circles.iter().filter(|c| c.circle_name == target).collect();
    match exact.len() {
        1 => return Ok(exact[0]),
        n if n > 1 => {
            let ids: Vec<_> = exact.iter().map(|c| c.circle_id.as_str()).collect();
            bail!(
                "several circles are named '{}' — pick one by id prefix: {}",
                target,
                ids.join(", ")
            );
        }
        _ => {}
    }

    let lower = target.to_lowercase();
    let name_hits: Vec<_> = circles
        .iter()
        .filter(|c| c.circle_name.to_lowercase().starts_with(&lower))
        .collect();
    match name_hits.len() {
        1 => return Ok(name_hits[0]),
        n if n > 1 => {
            let names: Vec<_> = name_hits.iter().map(|c| c.circle_name.as_str()).collect();
            bail!("'{}' is ambiguous — matches: {}", target, names.join(", "));
        }
        _ => {}
    }

    let uuid_hits: Vec<_> = circles
        .iter()
        .filter(|c| c.circle_id.starts_with(target))
        .collect();
    match uuid_hits.len() {
        1 => return Ok(uuid_hits[0]),
        n if n > 1 => {
            let ids: Vec<_> = uuid_hits.iter().map(|c| c.circle_id.as_str()).collect();
            bail!("'{}' is ambiguous — matches: {}", target, ids.join(", "));
        }
        _ => {}
    }

    bail!("no circle found matching '{target}' — run `enox circles` to list known circles")
}

/// Pick the single active circle from `circles`, or error if zero or many.
pub fn resolve_default_refs(circles: &[CircleRef]) -> Result<&CircleRef> {
    match circles.len() {
        0 => bail!("no circles found — run `enox init` to create one"),
        1 => Ok(&circles[0]),
        _ => {
            let names: Vec<_> = circles.iter().map(|c| c.circle_name.as_str()).collect();
            bail!(
                "multiple circles found ({}): specify one with --circle or ENOXIAN_CIRCLE",
                names.join(", ")
            )
        }
    }
}

/// Resolve `target` against a slice of known circle configs.
pub fn resolve<'a>(target: &str, configs: &'a [CircleConfig]) -> Result<&'a CircleConfig> {
    // 1. Exact name match. Joining a second Circle of the same name is allowed
    // (its workspace gets an id suffix), so a name alone may not pick one.
    let exact: Vec<_> = configs.iter().filter(|c| c.circle_name == target).collect();
    match exact.len() {
        1 => return Ok(exact[0]),
        n if n > 1 => {
            let ids: Vec<_> = exact.iter().map(|c| c.circle_id.as_str()).collect();
            bail!(
                "several circles are named '{}' — pick one by id prefix: {}",
                target,
                ids.join(", ")
            );
        }
        _ => {}
    }

    // 2. Case-insensitive name prefix
    let lower = target.to_lowercase();
    let name_hits: Vec<_> = configs
        .iter()
        .filter(|c| c.circle_name.to_lowercase().starts_with(&lower))
        .collect();

    match name_hits.len() {
        1 => return Ok(name_hits[0]),
        n if n > 1 => {
            let names: Vec<_> = name_hits.iter().map(|c| c.circle_name.as_str()).collect();
            bail!("'{}' is ambiguous — matches: {}", target, names.join(", "));
        }
        _ => {}
    }

    // 3. UUID prefix
    let uuid_hits: Vec<_> = configs
        .iter()
        .filter(|c| c.circle_id.starts_with(target))
        .collect();

    match uuid_hits.len() {
        1 => return Ok(uuid_hits[0]),
        n if n > 1 => {
            let ids: Vec<_> = uuid_hits.iter().map(|c| c.circle_id.as_str()).collect();
            bail!("'{}' is ambiguous — matches: {}", target, ids.join(", "));
        }
        _ => {}
    }

    bail!("no circle found matching '{target}' — run `enox circles` to list known circles")
}

/// Pick the one active circle, or error if there are zero or many.
pub fn resolve_default(configs: &[CircleConfig]) -> Result<&CircleConfig> {
    match configs.len() {
        0 => bail!("no circles found — run `enox init` to create one"),
        1 => Ok(&configs[0]),
        _ => {
            let names: Vec<_> = configs.iter().map(|c| c.circle_name.as_str()).collect();
            bail!(
                "multiple circles found ({}): specify one with --circle or ENOXIAN_CIRCLE",
                names.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(id: &str, name: &str) -> CircleConfig {
        CircleConfig {
            join_grant: None,
            circle_id: id.to_string(),
            circle_name: name.to_string(),
            psk_hex: String::new(),
            keypair_proto_hex: String::new(),
            workspace_dir: String::new(),
            admin_pubkey_hex: String::new(),
            disabled: false,
            force_relay: false,
            peers: vec![],
            relay_addrs: vec![],
            rendezvous_addrs: vec![],
            join_policy: Default::default(),
            owner: String::new(),
            transport: Default::default(),
            iroh_relays: vec![],
        }
    }

    #[test]
    fn exact_name() {
        let cfgs = vec![cfg("aaa-111", "Work"), cfg("bbb-222", "Personal")];
        assert_eq!(resolve("Work", &cfgs).unwrap().circle_id, "aaa-111");
    }

    #[test]
    fn name_prefix() {
        let cfgs = vec![cfg("aaa-111", "Work"), cfg("bbb-222", "Personal")];
        assert_eq!(resolve("per", &cfgs).unwrap().circle_id, "bbb-222");
    }

    #[test]
    fn uuid_prefix() {
        let cfgs = vec![cfg("aaa-111", "Work"), cfg("bbb-222", "Personal")];
        assert_eq!(resolve("bbb", &cfgs).unwrap().circle_id, "bbb-222");
    }

    #[test]
    fn ambiguous_name() {
        let cfgs = vec![cfg("aaa-111", "WorkA"), cfg("bbb-222", "WorkB")];
        assert!(resolve("Work", &cfgs).is_err());
    }

    #[test]
    fn duplicate_exact_name_is_ambiguous_but_id_prefix_still_works() {
        let cfgs = vec![cfg("aaa-111", "Work"), cfg("bbb-222", "Work")];
        let error = resolve("Work", &cfgs).unwrap_err().to_string();
        assert!(
            error.contains("aaa-111") && error.contains("bbb-222"),
            "{error}"
        );
        assert_eq!(resolve("bbb", &cfgs).unwrap().circle_id, "bbb-222");
    }

    #[test]
    fn not_found() {
        let cfgs = vec![cfg("aaa-111", "Work")];
        assert!(resolve("xyz", &cfgs).is_err());
    }
}
