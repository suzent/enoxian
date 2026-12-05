use anyhow::Result;
use std::io::{self, Write as _};

use crate::{config, resolve, workspace_removal};

pub async fn run(
    client: &reqwest::Client,
    daemon_base: &str,
    circle_hint: Option<&str>,
    yes: bool,
    admin_to: Option<&str>,
    force: bool,
    delete_files: bool,
) -> Result<()> {
    let configs = config::load_all()?;
    let cfg = match circle_hint {
        Some(h) => resolve::resolve(h, &configs)?,
        None => resolve::resolve_default(&configs)?,
    }
    .clone();

    // Checked before asking anything, so a refusal never follows a "yes".
    let removable = if delete_files {
        let removable = workspace_removal::check(&cfg, &configs)
            .map_err(|e| anyhow::anyhow!("not leaving, workspace files cannot be deleted: {e}"))?;
        if !removable.managed && !removable.missing && yes {
            anyhow::bail!(
                "{} is a folder you chose, outside ~/enoxian/, so it may hold more than \
                 the circle's files — run without --yes to confirm deleting it",
                config::display_path(&removable.path)
            );
        }
        Some(removable)
    } else {
        None
    };

    if !yes {
        let what = match &removable {
            Some(r) if !r.missing => format!(
                "This removes all local config and moves {} to the trash \
                 (other members keep their copies).",
                config::display_path(&r.path)
            ),
            _ => "This removes all local config.".to_string(),
        };
        if !confirm(&format!(
            "Leave '{}' ({})? {what} [y/N] ",
            cfg.circle_name, cfg.circle_id
        ))? {
            println!("Aborted.");
            return Ok(());
        }
        if let Some(r) = removable.as_ref().filter(|r| !r.managed && !r.missing) {
            if !confirm(&format!(
                "{} is outside ~/enoxian/ and may hold files that are not the circle's. \
                 Delete it anyway? [y/N] ",
                config::display_path(&r.path)
            ))? {
                println!("Aborted.");
                return Ok(());
            }
        }
    }

    // The daemon leaves for us: an admin has to hand its key over while the
    // circle still runs, and only then may the directory go.
    let url = format!("{}/circles/{}/api/leave", daemon_base, cfg.circle_id);
    let body = serde_json::json!({
        "admin_to": admin_to,
        "force": force,
        "delete_files": delete_files,
    });
    let mut files_result: Option<Result<&'static str, String>> = None;
    match client.post(&url).json(&body).send().await {
        Ok(response) if response.status().is_success() => {
            let reply: serde_json::Value = response.json().await.unwrap_or_default();
            if let Some(successor) = reply["admin_handed_to"].as_str() {
                println!("✦ Handed admin over to {successor}.");
            }
            if delete_files {
                files_result = Some(
                    match (reply["files"].as_str(), reply["files_error"].as_str()) {
                        (Some("trashed"), _) => Ok("trashed"),
                        (Some(_), _) => Ok("missing"),
                        (None, Some(error)) => Err(error.to_string()),
                        (None, None) => Err("the daemon did not delete the workspace files \
                                         (is it older than this CLI?)"
                            .to_string()),
                    },
                );
            }
        }
        Ok(response) => {
            let status = response.status();
            let reply: serde_json::Value = response.json().await.unwrap_or_default();
            let error = reply["error"].as_str().unwrap_or("unknown error");
            anyhow::bail!("did not leave '{}' ({status}): {error}", cfg.circle_name);
        }
        Err(error) => {
            // A failed request does not show that the daemon is down: it may
            // be running on another address, with the circle's watcher still
            // up, and that watcher would send a deletion to every member. Only
            // the daemon itself can remove the files safely, after it has
            // stopped the circle, so refuse rather than guess.
            if delete_files {
                anyhow::bail!(
                    "did not leave '{}': could not reach Enoxian at {daemon_base} ({error}),                      and workspace files are only deleted by the running daemon once it has                      stopped the circle — run `enox start` and try again, or leave without                      --delete-files and remove the folder yourself",
                    cfg.circle_name
                );
            }
            // No daemon: nothing is running to hand the admin key to anyone.
            let dir = config::circle_dir(&cfg.circle_id)?;
            if dir.join("admin.key").exists() && !force {
                anyhow::bail!(
                    "this device is the admin of '{}', and Enoxian is not running, so \
                     the admin key cannot be handed over — run `enox start` and try \
                     again, or pass --force to give admin up for good",
                    cfg.circle_name
                );
            }
            if dir.exists() {
                std::fs::remove_dir_all(&dir)
                    .map_err(|e| anyhow::anyhow!("failed to remove {}: {e}", dir.display()))?;
            }
        }
    }

    println!("✦ Left circle '{}'. Config removed.", cfg.circle_name);
    let workspace = removable
        .as_ref()
        .map(|r| config::display_path(&r.path))
        .unwrap_or_else(|| cfg.workspace_dir.clone());
    match files_result {
        None => println!("  Note: your workspace files at {workspace} are untouched."),
        Some(Ok("trashed")) => println!("  Moved {workspace} to the trash."),
        Some(Ok(_)) => println!("  {workspace} was already gone."),
        Some(Err(error)) => {
            eprintln!("  ⚠ Workspace files kept at {workspace}: {error}");
        }
    }
    Ok(())
}

fn confirm(prompt: &str) -> Result<bool> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(input.trim().eq_ignore_ascii_case("y"))
}
