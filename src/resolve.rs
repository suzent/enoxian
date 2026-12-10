//! Circle resolution: map a name/prefix/UUID-prefix to a CircleConfig.
//!
//! Resolution order:
//!   1. Exact name match (case-sensitive)
//!   2. Case-insensitive name prefix match
//!   3. UUID prefix match
//!   4. Error — not found or ambiguous
//!
//! With no target, [`choose_default`] picks the circle whose workspace holds
//! the current directory, else the only running one; read-only commands show
//! every running circle when several are left.

use crate::config::CircleConfig;
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

/// Minimal circle entry for resolving circles from either local disk configs
/// or the running daemon's `GET /circles` endpoint.
#[derive(Debug, Clone, Default)]
pub struct CircleRef {
    pub circle_id: String,
    pub circle_name: String,
    pub disabled: bool,
    /// Workspace folder, when known; empty otherwise.
    pub workspace: String,
}

impl From<&CircleConfig> for CircleRef {
    fn from(config: &CircleConfig) -> Self {
        Self {
            circle_id: config.circle_id.clone(),
            circle_name: config.circle_name.clone(),
            disabled: config.disabled,
            workspace: config.workspace_dir.clone(),
        }
    }
}

/// What a command with no `--circle` should act on.
#[derive(Debug)]
pub enum Choice<'a> {
    One(&'a CircleRef),
    /// Several circles are running and nothing picks one of them.
    Several(Vec<&'a CircleRef>),
}

impl<'a> Choice<'a> {
    /// The single circle, or an error naming the candidates.
    pub fn single(self) -> Result<&'a CircleRef> {
        match self {
            Choice::One(circle) => Ok(circle),
            Choice::Several(circles) => Err(ambiguous(&circles)),
        }
    }
}

/// Pick the circle a command means when none was named: the one whose
/// workspace holds `cwd` (the deepest, if workspaces nest), else the only
/// circle that is not paused, else the only circle at all.
pub fn choose_default<'a>(circles: &'a [CircleRef], cwd: Option<&Path>) -> Result<Choice<'a>> {
    if circles.is_empty() {
        bail!("no circles found — run `enox init` to create one");
    }
    if let Some(circle) = cwd.and_then(|cwd| containing_workspace(circles, cwd)) {
        return Ok(Choice::One(circle));
    }
    if let [only] = circles {
        return Ok(Choice::One(only));
    }
    let running: Vec<_> = circles.iter().filter(|c| !c.disabled).collect();
    match running.as_slice() {
        [only] => Ok(Choice::One(only)),
        [] => Ok(Choice::Several(circles.iter().collect())),
        _ => Ok(Choice::Several(running)),
    }
}

fn containing_workspace<'a>(circles: &'a [CircleRef], cwd: &Path) -> Option<&'a CircleRef> {
    let cwd = normalize(cwd)?;
    circles
        .iter()
        .filter(|c| !c.workspace.is_empty())
        .filter_map(|c| normalize(Path::new(&c.workspace)).map(|dir| (c, dir)))
        .filter(|(_, dir)| cwd.starts_with(dir))
        .max_by_key(|(_, dir)| dir.components().count())
        .map(|(c, _)| c)
}

fn normalize(path: &Path) -> Option<PathBuf> {
    let key = crate::config::workspace_key(path).ok()?;
    Some(PathBuf::from(key))
}

/// The error for a command that needs one circle when any of `circles`
/// could be meant.
pub fn ambiguous(circles: &[&CircleRef]) -> anyhow::Error {
    several_error(
        circles
            .iter()
            .map(|c| (c.circle_name.as_str(), c.circle_id.as_str(), c.disabled)),
    )
}

fn several_error<'a>(circles: impl Iterator<Item = (&'a str, &'a str, bool)>) -> anyhow::Error {
    let lines: Vec<_> = circles
        .map(|(name, id, disabled)| {
            let tag = if disabled { " [paused]" } else { "" };
            format!("  {name}{tag}  ({id})")
        })
        .collect();
    anyhow::anyhow!(
        "several circles could be meant — pass --circle <name> (or set ENOXIAN_CIRCLE), \
         or run this inside a circle's workspace:\n{}",
        lines.join("\n")
    )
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

/// Pick the one circle, or error if there are zero or many. Lifecycle
/// commands (leave, disable, enable) use this: they never guess.
pub fn resolve_default(configs: &[CircleConfig]) -> Result<&CircleConfig> {
    match configs {
        [] => bail!("no circles found — run `enox init` to create one"),
        [only] => Ok(only),
        _ => Err(several_error(configs.iter().map(|c| {
            (c.circle_name.as_str(), c.circle_id.as_str(), c.disabled)
        }))),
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

    fn circle(id: &str, name: &str, disabled: bool, workspace: &Path) -> CircleRef {
        CircleRef {
            circle_id: id.into(),
            circle_name: name.into(),
            disabled,
            workspace: workspace.to_string_lossy().into_owned(),
        }
    }

    fn chosen_id(choice: Choice<'_>) -> &str {
        match choice {
            Choice::One(c) => &c.circle_id,
            Choice::Several(_) => panic!("expected one circle"),
        }
    }

    #[test]
    fn the_workspace_holding_cwd_wins() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let home = dir.path().join("home");
        std::fs::create_dir_all(work.join("notes")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        let circles = vec![
            circle("aaa", "Work", false, &work),
            circle("bbb", "Home", false, &home),
        ];
        let choice = choose_default(&circles, Some(&work.join("notes"))).unwrap();
        assert_eq!(chosen_id(choice), "aaa");
        // A sibling folder whose name merely starts the same is not inside.
        let elsewhere = dir.path().join("workshop");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(matches!(
            choose_default(&circles, Some(&elsewhere)).unwrap(),
            Choice::Several(_)
        ));
    }

    #[test]
    fn the_deepest_nested_workspace_wins() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("outer");
        let inner = outer.join("inner");
        std::fs::create_dir_all(&inner).unwrap();
        let circles = vec![
            circle("aaa", "Outer", false, &outer),
            circle("bbb", "Inner", false, &inner),
        ];
        assert_eq!(
            chosen_id(choose_default(&circles, Some(&inner)).unwrap()),
            "bbb"
        );
    }

    #[test]
    fn a_paused_circle_does_not_count_against_the_only_running_one() {
        let nowhere = Path::new("");
        let circles = vec![
            circle("aaa", "Work", true, nowhere),
            circle("bbb", "Home", false, nowhere),
        ];
        assert_eq!(chosen_id(choose_default(&circles, None).unwrap()), "bbb");
    }

    #[test]
    fn a_single_circle_is_used_even_when_paused() {
        let circles = vec![circle("aaa", "Work", true, Path::new(""))];
        assert_eq!(chosen_id(choose_default(&circles, None).unwrap()), "aaa");
    }

    #[test]
    fn several_running_circles_are_all_offered_and_paused_ones_left_out() {
        let nowhere = Path::new("");
        let circles = vec![
            circle("aaa", "Work", false, nowhere),
            circle("bbb", "Home", false, nowhere),
            circle("ccc", "Old", true, nowhere),
        ];
        let Choice::Several(several) = choose_default(&circles, None).unwrap() else {
            panic!("expected several circles");
        };
        let ids: Vec<_> = several.iter().map(|c| c.circle_id.as_str()).collect();
        assert_eq!(ids, ["aaa", "bbb"]);
        let error = Choice::Several(several).single().unwrap_err().to_string();
        assert!(error.contains("--circle"), "{error}");
        assert!(
            error.contains("Work  (aaa)") && error.contains("Home  (bbb)"),
            "{error}"
        );
    }

    #[test]
    fn when_every_circle_is_paused_all_are_offered() {
        let nowhere = Path::new("");
        let circles = vec![
            circle("aaa", "Work", true, nowhere),
            circle("bbb", "Home", true, nowhere),
        ];
        let Choice::Several(several) = choose_default(&circles, None).unwrap() else {
            panic!("expected several circles");
        };
        assert_eq!(several.len(), 2);
        let error = Choice::Several(several).single().unwrap_err().to_string();
        assert!(error.contains("Work [paused]"), "{error}");
    }

    #[test]
    fn no_circles_is_an_error() {
        assert!(choose_default(&[], None).is_err());
    }

    #[test]
    fn resolve_default_lists_the_circles_to_choose_from() {
        let cfgs = vec![cfg("aaa-111", "Work"), cfg("bbb-222", "Personal")];
        let error = resolve_default(&cfgs).unwrap_err().to_string();
        assert!(error.contains("Work  (aaa-111)"), "{error}");
        assert!(error.contains("Personal  (bbb-222)"), "{error}");
    }
}
