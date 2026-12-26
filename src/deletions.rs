//! Applying path deletions to this device's workspace.
//!
//! The tombstones themselves are part of the Circle's coordination state; see
//! `enoxian_core::deletions`, re-exported here.

pub use enoxian_core::deletions::*;

use crate::control::Deletion;
use crate::state::{CircleState, WorkspaceFiles};

/// Apply every tombstone to local state: forget the doc and remove the file.
///
/// Runs at startup and whenever a sync stream is established, which is what
/// closes the hole the live-frame-only design left. Idempotent.
pub async fn reconcile(state: &CircleState, files: &WorkspaceFiles) -> usize {
    let mut applied = 0;
    for deletion in all(state) {
        if apply(state, files, &deletion).await {
            applied += 1;
        }
        // A tombstone naming a directory stands for everything beneath it.
        // Applied one document at a time so a file re-created since the
        // deletion is still individually spared by the mtime check.
        for path in docs_under(state, &deletion.path) {
            if path == deletion.path {
                continue;
            }
            let child = Deletion {
                path,
                ts: deletion.ts,
                peer_id: deletion.peer_id.clone(),
            };
            if apply(state, files, &child).await {
                applied += 1;
            }
        }
    }
    applied
}

/// Apply one tombstone. Returns true if it changed anything locally.
///
/// A file modified after the tombstone was written is left alone: that is a
/// re-creation the deleting peer has not seen yet, and destroying it would lose
/// work. The watcher clears the tombstone when it observes that write.
pub async fn apply(state: &CircleState, files: &WorkspaceFiles, deletion: &Deletion) -> bool {
    let full = files
        .dir
        .join(deletion.path.replace('/', std::path::MAIN_SEPARATOR_STR));

    if let Ok(meta) = tokio::fs::metadata(&full).await {
        if let Ok(modified) = meta.modified() {
            let modified_ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if modified_ms > deletion.ts {
                // Re-created after the delete — keep it and retire the tombstone.
                clear(state, &deletion.path);
                return false;
            }
        }
    }

    let had_doc = state.docs.contains_key(&deletion.path);
    files.forget(state, &deletion.path);
    crate::store::crdt::delete(&files.dir, &deletion.path).await;
    let existed = tokio::fs::remove_file(&full).await.is_ok();

    if existed {
        prune_empty_parents(&files.dir, &full).await;
    }
    if had_doc || existed {
        let _ = state.events.send(crate::control::CircleEvent::FileDeleted {
            path: deletion.path.clone(),
        });
        return true;
    }
    false
}

/// Remove directories left empty by a deletion, stopping at the workspace root.
///
/// Deleting a folder arrives as one event per contained file, so without this
/// the emptied directory tree survives on every peer but the one that deleted
/// it. `remove_dir` only succeeds on an empty directory, so this can never
/// remove a directory that still holds anything.
pub(crate) async fn prune_empty_parents(workspace: &std::path::Path, from: &std::path::Path) {
    let mut dir = match from.parent() {
        Some(d) => d.to_path_buf(),
        None => return,
    };
    while dir.starts_with(workspace) && dir != workspace {
        if tokio::fs::remove_dir(&dir).await.is_err() {
            return; // not empty, or gone already
        }
        match dir.parent() {
            Some(parent) => dir = parent.to_path_buf(),
            None => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::DELETIONS_KEY;
    use crate::state::AppState;
    use crate::{config::JoinPolicy, mls};
    use std::path::PathBuf;
    use yrs::{Any, Map, Transact, WriteTxn};

    fn test_state(workspace: PathBuf) -> AppState {
        AppState::new(
            "circle".into(),
            "Circle".into(),
            workspace,
            PathBuf::new(),
            String::new(),
            "agent".into(),
            1,
            "peer-local".into(),
            JoinPolicy::Manual,
            "owner".into(),
            mls::new_mls_state(mls::MlsIdentity::generate("peer-local").unwrap(), None),
        )
    }

    /// A peer may tombstone a *directory* rather than each file in it — moving
    /// a folder to the Trash is one rename of the folder, not one event per
    /// file. Exact-key matching deletes nothing in that case.
    #[test]
    fn a_directory_tombstone_covers_the_files_beneath_it() {
        let state = test_state(PathBuf::new());
        record(&state, "repo");

        assert!(is_deleted(&state, "repo"));
        assert!(is_deleted(&state, "repo/src/main.rs"));
        assert!(is_deleted(&state, "repo/README.md"));

        // Prefix matching must respect path boundaries.
        assert!(!is_deleted(&state, "repository.rs"));
        assert!(!is_deleted(&state, "repo-backup/a.rs"));
        assert!(!is_deleted(&state, "other/repo.rs"));
    }

    #[test]
    fn docs_under_matches_on_path_boundaries_only() {
        let state = test_state(PathBuf::new());
        for p in [
            "repo/a.rs",
            "repo/src/b.rs",
            "repo",
            "repository.rs",
            "repo-backup/c.rs",
            "elsewhere/repo/d.rs",
        ] {
            state.get_or_create_doc(p);
        }
        let mut found = docs_under(&state, "repo");
        found.sort();
        assert_eq!(found, vec!["repo", "repo/a.rs", "repo/src/b.rs"]);
    }

    #[tokio::test]
    async fn reconcile_applies_a_directory_tombstone_to_every_file_under_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_state(dir.path().to_path_buf());
        std::fs::create_dir_all(dir.path().join("repo/src")).unwrap();
        for (p, body) in [("repo/a.rs", "a"), ("repo/src/b.rs", "b")] {
            std::fs::write(dir.path().join(p), body).unwrap();
            state.get_or_create_doc(p);
        }
        // An unrelated file with a confusingly similar name must survive.
        std::fs::write(dir.path().join("repository.rs"), "keep").unwrap();
        state.get_or_create_doc("repository.rs");

        record(&state, "repo");
        assert!(reconcile(&state, &state.workspace_files).await >= 2);

        assert!(!dir.path().join("repo/a.rs").exists());
        assert!(!dir.path().join("repo/src/b.rs").exists());
        assert!(
            !dir.path().join("repo").exists(),
            "emptied tree should be pruned"
        );
        assert!(
            dir.path().join("repository.rs").exists(),
            "a similarly-named sibling must not be deleted"
        );
    }

    #[test]
    fn record_and_clear_round_trip() {
        let state = test_state(PathBuf::new());
        assert!(!is_deleted(&state, "a.txt"));
        assert!(record(&state, "a.txt"));
        assert!(is_deleted(&state, "a.txt"));

        // Re-creating the path must retire the tombstone, or the file would be
        // deleted again on the next reconcile.
        assert!(clear(&state, "a.txt"));
        assert!(!is_deleted(&state, "a.txt"));
    }

    #[tokio::test]
    async fn apply_removes_the_file_and_its_empty_parents() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_state(dir.path().to_path_buf());
        let nested = dir.path().join("repo").join("src");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("main.rs"), "fn main() {}").unwrap();

        record(&state, "repo/src/main.rs");
        let deletion = get(&state, "repo/src/main.rs").unwrap();
        assert!(apply(&state, &state.workspace_files, &deletion).await);

        assert!(!nested.join("main.rs").exists());
        // Deleting a folder arrives per-file, so the emptied tree must go too.
        assert!(!nested.exists(), "empty src/ should be pruned");
        assert!(
            !dir.path().join("repo").exists(),
            "empty repo/ should be pruned"
        );
        assert!(dir.path().exists(), "workspace root must never be removed");
    }

    #[tokio::test]
    async fn a_file_recreated_after_the_delete_survives() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_state(dir.path().to_path_buf());
        std::fs::write(dir.path().join("a.txt"), "original").unwrap();

        // Tombstone dated before the file was written.
        let stale = Deletion {
            path: "a.txt".into(),
            ts: now_ms() - 60_000,
            peer_id: "other".into(),
        };
        assert!(!apply(&state, &state.workspace_files, &stale).await);
        assert!(
            dir.path().join("a.txt").exists(),
            "a newer file must not be destroyed by an older tombstone"
        );
    }

    #[tokio::test]
    async fn apply_is_idempotent_and_safe_when_nothing_exists() {
        let dir = tempfile::tempdir().unwrap();
        let state = test_state(dir.path().to_path_buf());
        let deletion = Deletion {
            path: "never/existed.txt".into(),
            ts: now_ms(),
            peer_id: "other".into(),
        };
        assert!(!apply(&state, &state.workspace_files, &deletion).await);
        assert!(!apply(&state, &state.workspace_files, &deletion).await);
    }

    #[test]
    fn prune_drops_only_expired_tombstones() {
        let state = test_state(PathBuf::new());
        record(&state, "fresh.txt");
        {
            // Backdate one past the retention window.
            let old = Deletion {
                path: "old.txt".into(),
                ts: now_ms() - RETENTION_MS - 1,
                peer_id: "p".into(),
            };
            let json = serde_json::to_string(&old).unwrap();
            let mut txn = state.control.try_transact_mut().unwrap();
            let m = txn.get_or_insert_map(DELETIONS_KEY);
            m.insert(&mut txn, "old.txt".to_string(), Any::String(json.into()));
        }
        assert_eq!(prune(&state), 1);
        assert!(is_deleted(&state, "fresh.txt"));
        assert!(!is_deleted(&state, "old.txt"));
    }
}
