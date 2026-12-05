//! Removing a Circle's workspace folder when this device leaves it.
//!
//! Only this device's copy goes: the folder is moved to the system trash once
//! the Circle has stopped, so its watcher cannot see the deletion and send it
//! to the other members. What may be removed is decided up front by [`check`],
//! before leaving starts, so a refusal never leaves the device half gone.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::config::{self, CircleConfig};

/// A workspace that [`check`] found may be removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removable {
    /// The folder to move to the trash, resolved.
    pub path: PathBuf,
    /// The folder is directly under `~/enoxian/`, where Enoxian puts the
    /// workspaces it makes. Anything else is a folder the user chose, which
    /// may hold more than the Circle's files, so it needs a second look.
    pub managed: bool,
    /// The folder is already gone; there is nothing to remove.
    pub missing: bool,
}

/// What happened to the workspace when leaving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Trashed,
    Missing,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Trashed => "trashed",
            Outcome::Missing => "missing",
        }
    }
}

/// Decide whether `circle`'s workspace may be removed. `all` is every Circle
/// configured on this device, `circle` included. Errors say why not.
pub fn check(circle: &CircleConfig, all: &[CircleConfig]) -> Result<Removable, String> {
    let configured = if circle.workspace_dir.is_empty() {
        config::default_workspace_dir(&circle.circle_name).map_err(|e| e.to_string())?
    } else {
        PathBuf::from(&circle.workspace_dir)
    };
    let shown = config::display_path(&configured);
    if !configured.is_absolute() {
        return Err(format!("workspace path {shown} is not absolute"));
    }

    // A link would be followed to wherever it points; that is not the
    // Circle's folder to throw away.
    match std::fs::symlink_metadata(&configured) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!("workspace {shown} is a symbolic link"));
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(format!("workspace {shown} is not a folder"));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Removable {
                path: configured,
                managed: false,
                missing: true,
            });
        }
        Err(e) => return Err(format!("cannot inspect workspace {shown}: {e}")),
    }

    let path = config::normalize_workspace_dir(&configured).map_err(|e| e.to_string())?;
    let shown = config::display_path(&path);

    if path.parent().is_none() {
        return Err(format!("workspace {shown} is a filesystem root"));
    }

    // Folders whose loss would take far more than this Circle with it.
    let mut protected: Vec<PathBuf> = Vec::new();
    if let Some(home) = dirs::home_dir() {
        protected.push(home);
    }
    if let Ok(root) = config::workspace_root() {
        protected.push(root);
    }
    if let Ok(dir) = config::enoxian_dir() {
        protected.push(dir);
    }
    for guarded in &protected {
        let Ok(guarded) = config::normalize_workspace_dir(guarded) else {
            continue;
        };
        if guarded.starts_with(&path) {
            return Err(format!(
                "workspace {shown} contains {}, which must not be removed",
                config::display_path(&guarded)
            ));
        }
    }

    if path.join(".git").exists() {
        return Err(format!(
            "workspace {shown} is a git repository; remove it yourself if you mean to"
        ));
    }

    for other in all {
        if other.circle_id == circle.circle_id {
            continue;
        }
        let theirs = if other.workspace_dir.is_empty() {
            match config::default_workspace_dir(&other.circle_name) {
                Ok(dir) => dir,
                Err(_) => continue,
            }
        } else {
            PathBuf::from(&other.workspace_dir)
        };
        let Ok(theirs) = config::normalize_workspace_dir(&theirs) else {
            continue;
        };
        if theirs.starts_with(&path) || path.starts_with(&theirs) {
            return Err(format!(
                "workspace {shown} overlaps the workspace of circle '{}' ({})",
                other.circle_name, other.circle_id
            ));
        }
    }

    let managed = config::workspace_root()
        .and_then(|root| config::normalize_workspace_dir(&root))
        .map(|root| path.parent() == Some(root.as_path()))
        .unwrap_or(false);

    Ok(Removable {
        path,
        managed,
        missing: false,
    })
}

/// Move a workspace [`check`] approved to the system trash. Call this only
/// once the Circle has stopped: a running watcher would send the deletion to
/// every member.
pub fn remove(removable: &Removable) -> Result<Outcome> {
    if removable.missing || !removable.path.exists() {
        return Ok(Outcome::Missing);
    }
    move_to_trash(&removable.path)?;
    Ok(Outcome::Trashed)
}

fn move_to_trash(path: &Path) -> Result<()> {
    trash::delete(path).with_context(|| {
        format!(
            "could not move {} to the trash; it is still there",
            config::display_path(path)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle(id: &str, name: &str, dir: &Path) -> CircleConfig {
        let mut cfg: CircleConfig = toml::from_str(&format!(
            "circle_id = \"{id}\"\ncircle_name = \"{name}\"\npsk_hex = \"\"\nkeypair_proto_hex = \"\"\n"
        ))
        .unwrap();
        cfg.workspace_dir = dir.to_string_lossy().into_owned();
        cfg
    }

    #[test]
    fn an_ordinary_folder_is_removable_but_not_managed() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("notes");
        std::fs::create_dir(&dir).unwrap();
        let me = circle("a", "notes", &dir);
        let found = check(&me, std::slice::from_ref(&me)).unwrap();
        assert!(!found.missing);
        assert!(!found.managed);
        assert_eq!(found.path, std::fs::canonicalize(&dir).unwrap());
    }

    #[test]
    fn a_missing_folder_has_nothing_to_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let me = circle("a", "gone", &tmp.path().join("gone"));
        let found = check(&me, std::slice::from_ref(&me)).unwrap();
        assert!(found.missing);
        assert_eq!(remove(&found).unwrap(), Outcome::Missing);
    }

    #[test]
    fn a_git_repository_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join(".git")).unwrap();
        let me = circle("a", "repo", tmp.path());
        let error = check(&me, std::slice::from_ref(&me)).unwrap_err();
        assert!(error.contains("git repository"), "{error}");
    }

    #[test]
    fn a_folder_holding_another_circles_workspace_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = tmp.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        let me = circle("a", "outer", tmp.path());
        let other = circle("b", "inner", &inner);
        let error = check(&me, &[me.clone(), other.clone()]).unwrap_err();
        assert!(error.contains("overlaps"), "{error}");
        // And the other way round: a folder inside another Circle's.
        let error = check(&other, &[me, other.clone()]).unwrap_err();
        assert!(error.contains("overlaps"), "{error}");
    }

    #[test]
    fn the_home_folder_is_refused() {
        let Some(home) = dirs::home_dir() else { return };
        let me = circle("a", "home", &home);
        let error = check(&me, std::slice::from_ref(&me)).unwrap_err();
        assert!(error.contains("must not be removed"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let me = circle("a", "link", &link);
        let error = check(&me, std::slice::from_ref(&me)).unwrap_err();
        assert!(error.contains("symbolic link"), "{error}");
    }

    #[test]
    fn a_file_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let me = circle("a", "file", &file);
        let error = check(&me, std::slice::from_ref(&me)).unwrap_err();
        assert!(error.contains("not a folder"), "{error}");
    }
}
