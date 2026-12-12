use std::path::{Path, PathBuf};
use std::sync::Arc;
use yrs::updates::decoder::Decode;
use yrs::{Doc, ReadTxn, StateVector, Transact, Update};

/// Path where the binary CRDT state for a doc is persisted.
/// Under the hidden `.enox` root so the watcher ignores it (`.` prefix rule).
pub fn state_path(workspace: &Path, rel_path: &str) -> PathBuf {
    super::layout::crdt(workspace).join(rel_path.replace('/', std::path::MAIN_SEPARATOR_STR))
}

/// Was the file at `rel_path` changed after its document was last saved?
///
/// Every path that brings a file and its document in line (the watcher
/// taking a file in, a flush writing a document out) writes the file and
/// then saves the state, so a file modified later than its saved state holds
/// an edit the document has not seen. A document ahead of its file, whose
/// flush was deferred, saved nothing either. Unknown times, or equal ones on
/// a coarse clock, count as not newer.
pub fn file_is_newer(workspace: &Path, rel_path: &str) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let file = workspace.join(rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
    match (modified(&file), modified(&state_path(workspace, rel_path))) {
        (Some(file), Some(saved)) => file > saved,
        _ => false,
    }
}

/// Encode and write the full CRDT state for a doc.
pub async fn save(workspace: &Path, rel_path: &str, doc: &Arc<Doc>) {
    let bytes = match doc.try_transact() {
        Ok(txn) => txn.encode_diff_v1(&StateVector::default()),
        Err(_) => {
            tracing::debug!("[crdt] state busy; deferring save for {rel_path}");
            return;
        }
    };
    let path = state_path(workspace, rel_path);
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let _ = tokio::fs::write(path, bytes).await;
}

/// Load and apply a previously saved CRDT state into a fresh doc.
/// Returns true if state was found and applied.
pub async fn restore(workspace: &Path, rel_path: &str, doc: &Arc<Doc>) -> bool {
    let path = state_path(workspace, rel_path);
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(_) => return false,
    };
    let update = match Update::decode_v1(&bytes) {
        Ok(u) => u,
        Err(_) => return false,
    };
    match doc.try_transact_mut_with("restore") {
        Ok(mut txn) => txn.apply_update(update).is_ok(),
        Err(_) => false,
    }
}

pub async fn delete(workspace: &Path, rel_path: &str) {
    let _ = tokio::fs::remove_file(state_path(workspace, rel_path)).await;
}
