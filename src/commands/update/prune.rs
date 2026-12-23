//! Removes the build outputs that `enox update --dev` leaves behind.
//!
//! Cargo names each compiled crate `lib<crate>-<hash>.rlib` (plus `.rmeta`
//! and `.d`), and the hash changes whenever the version, a dependency in
//! Cargo.lock, the features or the compiler change. Old copies are never
//! deleted, so every dev update that pulls such a change adds another
//! 100–150 MB to `target/release/deps`. After a build, this module keeps the
//! hashes that build produced for the source tree's own packages and deletes
//! that package's other hashes. Third-party crates are left alone, so the
//! next build never has to recompile dependencies.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

/// The hashes the current build produced, per artifact file stem.
#[derive(Debug, Default)]
pub struct Kept {
    by_stem: HashMap<String, HashSet<String>>,
}

impl Kept {
    fn keep(&mut self, stem: &str, hash: &str) {
        self.by_stem
            .entry(stem.to_string())
            .or_default()
            .insert(hash.to_string());
    }

    /// Records one line of `cargo build --message-format=json` output.
    pub fn record(&mut self, message: &serde_json::Value) {
        if message["reason"] != "compiler-artifact" {
            return;
        }
        // Only the source tree's own packages: registry and git dependencies
        // change rarely, and pruning them would force long rebuilds.
        let local = message["package_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("path+"));
        if !local {
            return;
        }

        for file in message["filenames"].as_array().into_iter().flatten() {
            let Some(path) = file.as_str().map(Path::new) else {
                continue;
            };
            let in_deps = path
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|dir| dir == "deps");
            let Some((stem, hash)) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(split_hashed)
            else {
                continue;
            };
            if !in_deps {
                continue;
            }
            self.keep(stem, hash);
            // `libfoo-<hash>.rlib` comes with `foo-<hash>.d`.
            if let Some(bare) = stem.strip_prefix("lib") {
                self.keep(bare, hash);
            }
        }

        // A binary is reported only at its copied-out path
        // (`target/release/enox`); its hashed original in `deps/` is the same
        // file. On Windows the original carries no hash, so nothing is kept
        // and that stem is left alone.
        if let (Some(exe), Some(name)) = (
            message["executable"].as_str().map(Path::new),
            message["target"]["name"].as_str(),
        ) {
            let name = name.replace('-', "_");
            if let Some(hash) = deps_twin_hash(exe, &name) {
                self.keep(&name, &hash);
                self.keep(&format!("lib{name}"), &hash);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.by_stem.is_empty()
    }
}

/// `libenoxian-0123456789abcdef.rlib` → (`libenoxian`, `0123456789abcdef`).
fn split_hashed(file_name: &str) -> Option<(&str, &str)> {
    let base = file_name.split('.').next()?;
    let (stem, hash) = base.rsplit_once('-')?;
    let is_hash = hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    (is_hash && !stem.is_empty()).then_some((stem, hash))
}

fn deps_twin_hash(exe: &Path, name: &str) -> Option<String> {
    let deps = exe.parent()?.join("deps");
    let exe_meta = fs::metadata(exe).ok()?;
    for entry in fs::read_dir(&deps).ok()?.flatten() {
        let file_name = entry.file_name();
        let Some((stem, hash)) = file_name.to_str().and_then(split_hashed) else {
            continue;
        };
        if stem != name {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() && same_file(&exe_meta, &meta) {
            return Some(hash.to_string());
        }
    }
    None
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

/// What a prune removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    pub files: usize,
    pub bytes: u64,
}

/// Deletes every file in `deps` whose stem the build produced but whose hash
/// it did not. Files that can't be deleted (for example a running test
/// binary on Windows) are skipped.
pub fn prune(deps: &Path, kept: &Kept) -> Pruned {
    let mut pruned = Pruned::default();
    let Ok(entries) = fs::read_dir(deps) else {
        return pruned;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some((stem, hash)) = file_name.to_str().and_then(split_hashed) else {
            continue;
        };
        let Some(hashes) = kept.by_stem.get(stem) else {
            continue;
        };
        if hashes.contains(hash) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if fs::remove_file(entry.path()).is_ok() {
            pruned.files += 1;
            pruned.bytes += meta.len();
        }
    }
    pruned
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NEW: &str = "1111111111111111";
    const OLD: &str = "2222222222222222";
    const DEP: &str = "3333333333333333";

    #[test]
    fn splits_only_cargo_hashed_names() {
        assert_eq!(
            split_hashed("libenoxian-0123456789abcdef.rlib"),
            Some(("libenoxian", "0123456789abcdef"))
        );
        assert_eq!(
            split_hashed("enox-0123456789abcdef"),
            Some(("enox", "0123456789abcdef"))
        );
        assert_eq!(split_hashed("enox.exe"), None);
        assert_eq!(split_hashed("my-crate.d"), None);
        assert_eq!(split_hashed("libfoo-xyz.rlib"), None);
    }

    #[test]
    fn removes_old_copies_of_local_crates_only() {
        let dir = tempfile::tempdir().unwrap();
        let deps = dir.path().join("release").join("deps");
        fs::create_dir_all(&deps).unwrap();
        let write = |name: &str| fs::write(deps.join(name), b"0123456789").unwrap();
        for hash in [NEW, OLD] {
            write(&format!("libenoxian-{hash}.rlib"));
            write(&format!("libenoxian-{hash}.rmeta"));
            write(&format!("enoxian-{hash}.d"));
        }
        // An old version of a registry dependency stays.
        write(&format!("libserde-{DEP}.rlib"));
        write(&format!("libserde-{OLD}.rlib"));
        write("enox.exe");

        let mut kept = Kept::default();
        kept.record(&json!({
            "reason": "compiler-artifact",
            "package_id": "path+file:///src/enoxian#0.20.1",
            "target": {"name": "enoxian", "kind": ["lib"]},
            "filenames": [
                deps.join(format!("libenoxian-{NEW}.rlib")),
                deps.join(format!("libenoxian-{NEW}.rmeta")),
            ],
            "executable": null,
        }));
        kept.record(&json!({
            "reason": "compiler-artifact",
            "package_id": "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0",
            "target": {"name": "serde", "kind": ["lib"]},
            "filenames": [deps.join(format!("libserde-{DEP}.rlib"))],
            "executable": null,
        }));

        let pruned = prune(&deps, &kept);
        assert_eq!(
            pruned,
            Pruned {
                files: 3,
                bytes: 30
            }
        );
        let mut left: Vec<_> = fs::read_dir(&deps)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            vec![
                "enox.exe".to_string(),
                format!("enoxian-{NEW}.d"),
                format!("libenoxian-{NEW}.rlib"),
                format!("libenoxian-{NEW}.rmeta"),
                format!("libserde-{OLD}.rlib"),
                format!("libserde-{DEP}.rlib"),
            ]
        );
    }

    #[test]
    #[cfg(unix)]
    fn keeps_the_deps_original_of_the_built_binary() {
        let dir = tempfile::tempdir().unwrap();
        let release = dir.path().join("release");
        let deps = release.join("deps");
        fs::create_dir_all(&deps).unwrap();
        fs::write(deps.join(format!("enox-{NEW}")), b"new").unwrap();
        fs::write(deps.join(format!("enox-{OLD}")), b"old").unwrap();
        fs::hard_link(deps.join(format!("enox-{NEW}")), release.join("enox")).unwrap();

        let mut kept = Kept::default();
        kept.record(&json!({
            "reason": "compiler-artifact",
            "package_id": "path+file:///src/enoxian#0.20.1",
            "target": {"name": "enox", "kind": ["bin"]},
            "filenames": [release.join("enox")],
            "executable": release.join("enox"),
        }));

        assert_eq!(prune(&deps, &kept).files, 1);
        assert!(deps.join(format!("enox-{NEW}")).exists());
        assert!(!deps.join(format!("enox-{OLD}")).exists());
    }

    #[test]
    fn nothing_recorded_means_nothing_removed() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(format!("libenoxian-{OLD}.rlib")), b"x").unwrap();
        assert_eq!(prune(dir.path(), &Kept::default()), Pruned::default());
    }
}
