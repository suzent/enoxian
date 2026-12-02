//! Installs the `enoxian-circle` agent skill into the user-level skill folders
//! of the coding agents found on this device, and keeps it current.
//!
//! The skill text is compiled into the binary, so an installed skill always
//! matches the `enox` it describes. The installers call `enox skills install`;
//! every daemon start then refreshes the copies that are already installed, so
//! `enox update`, `brew upgrade` and a reinstall all bring the skill along.

use crate::cli::SkillsAction;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const SKILL_NAME: &str = "enoxian-circle";
pub const SKILL_MD: &str = include_str!("../../.agents/skills/enoxian-circle/SKILL.md");

/// A user-level skills folder one agent family reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Who reads this folder, for messages.
    pub label: &'static str,
    /// The agent's home, where the skills folder lives.
    pub home: PathBuf,
    /// The target counts as present when any of these exists.
    pub detect: Vec<PathBuf>,
    /// `<home>/skills`
    pub skills_dir: PathBuf,
}

impl Target {
    pub fn skill_file(&self) -> PathBuf {
        self.skills_dir.join(SKILL_NAME).join("SKILL.md")
    }

    fn detected(&self) -> bool {
        self.detect.iter().any(|dir| dir.is_dir())
    }
}

/// What happened to one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Installed,
    Updated,
    Current,
    /// The agent is not on this device (install) or the skill was never
    /// installed there (refresh).
    Skipped,
}

pub fn targets() -> Vec<Target> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    targets_for(
        &home,
        std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from),
    )
}

fn targets_for(home: &Path, claude_config_dir: Option<PathBuf>) -> Vec<Target> {
    let claude = claude_config_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| home.join(".claude"));
    let agents = home.join(".agents");
    vec![
        Target {
            label: "Claude Code",
            skills_dir: claude.join("skills"),
            detect: vec![claude.clone()],
            home: claude,
        },
        Target {
            // The cross-agent location Codex and other AGENTS.md-aware agents read.
            label: "Codex and other agents",
            skills_dir: agents.join("skills"),
            detect: vec![agents.clone(), home.join(".codex")],
            home: agents,
        },
    ]
}

/// Writes the skill into every detected agent's folder, creating it where it
/// is missing. With `refresh_only`, touches only targets that already have it.
pub fn sync(targets: &[Target], refresh_only: bool) -> Vec<(Target, Result<Outcome>)> {
    targets
        .iter()
        .map(|target| (target.clone(), sync_one(target, refresh_only)))
        .collect()
}

fn sync_one(target: &Target, refresh_only: bool) -> Result<Outcome> {
    let file = target.skill_file();
    let existing = fs::read_to_string(&file).ok();
    match existing.as_deref() {
        Some(text) if text == SKILL_MD => return Ok(Outcome::Current),
        None if refresh_only && !file.parent().is_some_and(Path::is_dir) => {
            return Ok(Outcome::Skipped)
        }
        None if !refresh_only && !target.detected() => return Ok(Outcome::Skipped),
        _ => {}
    }
    write_atomic(&file, SKILL_MD)?;
    Ok(if existing.is_some() {
        Outcome::Updated
    } else {
        Outcome::Installed
    })
}

fn write_atomic(file: &Path, contents: &str) -> Result<()> {
    let dir = file.parent().context("skill path has no parent")?;
    fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
    let staged = dir.join(format!(".SKILL.md.{}.tmp", std::process::id()));
    fs::write(&staged, contents)
        .with_context(|| format!("failed to write {}", staged.display()))?;
    if let Err(error) = fs::rename(&staged, file) {
        let _ = fs::remove_file(&staged);
        return Err(error).with_context(|| format!("failed to replace {}", file.display()));
    }
    Ok(())
}

fn uninstall(targets: &[Target]) -> Vec<(Target, Result<bool>)> {
    targets
        .iter()
        .map(|target| {
            let dir = target.skills_dir.join(SKILL_NAME);
            let result = if dir.is_dir() {
                fs::remove_dir_all(&dir)
                    .map(|_| true)
                    .with_context(|| format!("failed to remove {}", dir.display()))
            } else {
                Ok(false)
            };
            (target.clone(), result)
        })
        .collect()
}

/// Daemon start: refresh the copies already installed, never add new ones.
pub fn refresh_installed() {
    if std::env::var_os("ENOXIAN_SKIP_SKILLS").is_some_and(|v| v != "0") {
        return;
    }
    for (target, result) in sync(&targets(), true) {
        match result {
            Ok(Outcome::Updated) => tracing::info!(
                "Updated the {SKILL_NAME} skill for {} at {}",
                target.label,
                target.skill_file().display()
            ),
            Ok(_) => {}
            Err(error) => tracing::warn!(
                "Could not refresh the {SKILL_NAME} skill for {}: {error:#}",
                target.label
            ),
        }
    }
}

pub fn run(action: SkillsAction) -> Result<()> {
    let targets = targets();
    match action {
        SkillsAction::Install { quiet } => {
            let mut any = false;
            let mut failed = false;
            for (target, result) in sync(&targets, false) {
                let path = target.skill_file();
                match result {
                    Ok(Outcome::Skipped) => {
                        if !quiet {
                            println!("- {}: not found on this device", target.label);
                        }
                    }
                    Ok(outcome) => {
                        any = true;
                        let verb = match outcome {
                            Outcome::Installed => "installed",
                            Outcome::Updated => "updated",
                            _ => "up to date",
                        };
                        println!("✓ {}: {verb} {}", target.label, path.display());
                    }
                    Err(error) => {
                        failed = true;
                        eprintln!("✗ {}: {error:#}", target.label);
                    }
                }
            }
            if !any && !failed && !quiet {
                println!(
                    "No supported agent found. Install Claude Code or Codex, then run `enox skills install`."
                );
            }
            if failed {
                anyhow::bail!("the {SKILL_NAME} skill could not be installed everywhere");
            }
            Ok(())
        }
        SkillsAction::Uninstall => {
            for (target, result) in uninstall(&targets) {
                match result {
                    Ok(true) => println!(
                        "✓ {}: removed {}",
                        target.label,
                        target.skills_dir.join(SKILL_NAME).display()
                    ),
                    Ok(false) => {}
                    Err(error) => eprintln!("✗ {}: {error:#}", target.label),
                }
            }
            println!("Daemon starts no longer refresh the skill where it was removed.");
            Ok(())
        }
        SkillsAction::Status => {
            for target in &targets {
                let path = target.skill_file();
                let state = match fs::read_to_string(&path) {
                    Ok(text) if text == SKILL_MD => "installed, current",
                    Ok(_) => "installed, refreshed at the next daemon start",
                    Err(_) if target.detected() => "not installed",
                    Err(_) => "agent not found",
                };
                println!("{}: {state}\n  {}", target.label, path.display());
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "enox-skills-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn embedded_skill_has_frontmatter_name() {
        assert!(SKILL_MD.starts_with("---"));
        assert!(SKILL_MD
            .lines()
            .any(|line| line.trim_end() == "name: enoxian-circle"));
    }

    #[test]
    fn install_only_where_agent_exists_then_refresh_updates() {
        let home = temp_home();
        fs::create_dir_all(home.join(".claude")).unwrap();
        let targets = targets_for(&home, None);

        let results = sync(&targets, false);
        assert_eq!(*results[0].1.as_ref().unwrap(), Outcome::Installed);
        assert_eq!(*results[1].1.as_ref().unwrap(), Outcome::Skipped);
        assert!(!home.join(".agents").exists());

        // An installed copy that went stale is refreshed; a missing one is not added.
        fs::write(targets[0].skill_file(), "old").unwrap();
        fs::create_dir_all(home.join(".codex")).unwrap();
        let results = sync(&targets, true);
        assert_eq!(*results[0].1.as_ref().unwrap(), Outcome::Updated);
        assert_eq!(*results[1].1.as_ref().unwrap(), Outcome::Skipped);
        assert_eq!(
            fs::read_to_string(targets[0].skill_file()).unwrap(),
            SKILL_MD
        );

        let results = sync(&targets, true);
        assert_eq!(*results[0].1.as_ref().unwrap(), Outcome::Current);

        // Codex alone (no ~/.agents yet) still gets the shared folder on install.
        let results = sync(&targets, false);
        assert_eq!(*results[1].1.as_ref().unwrap(), Outcome::Installed);
        assert!(targets[1].skill_file().is_file());

        let removed = uninstall(&targets);
        assert!(*removed[0].1.as_ref().unwrap());
        assert!(*removed[1].1.as_ref().unwrap());
        assert_eq!(
            *sync(&targets, true)[0].1.as_ref().unwrap(),
            Outcome::Skipped
        );
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn claude_config_dir_overrides_default() {
        let home = PathBuf::from("/h");
        let targets = targets_for(&home, Some(PathBuf::from("/c")));
        assert_eq!(targets[0].skills_dir, PathBuf::from("/c/skills"));
        let targets = targets_for(&home, Some(PathBuf::new()));
        assert_eq!(targets[0].skills_dir, PathBuf::from("/h/.claude/skills"));
    }
}
