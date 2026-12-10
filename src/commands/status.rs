use anyhow::Result;
use serde_json::Value;

/// Why the daemon refused a status request: usually a circle it is not
/// running, with the reason its start failed when it has one.
fn refusal(val: &Value) -> anyhow::Error {
    let error = val["error"]
        .as_str()
        .unwrap_or("the daemon refused the request");
    match val["reason"].as_str() {
        Some(reason) => anyhow::anyhow!("{error}: {reason}"),
        None => anyhow::anyhow!("{error}"),
    }
}

/// The circle's status, or the daemon's refusal as an error.
pub async fn fetch(client: &reqwest::Client, base: &str) -> Result<Value> {
    let resp = client.get(format!("{base}/status")).send().await?;
    let ok = resp.status().is_success();
    let val: Value = resp.json().await?;
    if !ok {
        return Err(refusal(&val));
    }
    Ok(val)
}

pub async fn run(client: &reqwest::Client, base: &str, json: bool) -> Result<()> {
    let resp = client.get(format!("{base}/status")).send().await?;
    let ok = resp.status().is_success();
    let val: Value = resp.json().await?;
    // A circle the daemon is not running used to print a card of `?`s. Say
    // so, with the daemon's reason when it has one (why the start failed).
    if !ok && !json {
        return Err(refusal(&val));
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&val)?);
    } else {
        println!("◆ Circle:  {}", val["circle_name"].as_str().unwrap_or("?"));
        println!("  ID:      {}", val["circle_id"].as_str().unwrap_or("?"));
        println!("  Workspace: {}", val["workspace"].as_str().unwrap_or("?"));
        println!("  Docs:    {}", val["docs"]);

        if let Some(min) = val["upgrade_required"]["min_version"].as_str() {
            let server = val["upgrade_required"]["server"].as_str().unwrap_or("?");
            println!(
                "  ⚠ Upgrade required: {server} needs enox {min} or newer — run `enox update`"
            );
        }

        if let Some(conflicts) = val["conflicts"].as_array() {
            if conflicts.is_empty() {
                println!("  Conflicts: none");
            } else {
                println!("  Conflicts: {} unresolved", conflicts.len());
                for c in conflicts {
                    if let Some(s) = c.as_str() {
                        println!("    ✗ {s}");
                    }
                }
            }
        }

        if let Some(locks) = val["locks"].as_array() {
            if locks.is_empty() {
                println!("  Locks:   none");
            } else {
                println!("  Locks:   {} held", locks.len());
                for l in locks {
                    let path = l["path"].as_str().unwrap_or("?");
                    let agent = l["agent_id"].as_str().unwrap_or("?");
                    let until = crate::commands::bind::until(&l["expires_at"]);
                    match l["run_id"].as_str() {
                        Some(run) => println!("    ⊘ {path}  ← {agent} (run {run}) until {until}"),
                        None => println!("    ⊘ {path}  ← {agent} until {until}"),
                    }
                }
            }
        }
    }
    Ok(())
}

/// One line per circle for `enox status` across circles: conflicts, locks
/// and a needed upgrade, the parts that call for attention.
pub fn summary(val: &Value) -> String {
    let count = |key: &str, none: &str, some: &str| match val[key].as_array().map(Vec::len) {
        Some(0) => none.to_string(),
        Some(n) => format!("{n} {some}"),
        None => "?".to_string(),
    };
    let mut parts = vec![
        format!("conflicts: {}", count("conflicts", "none", "unresolved")),
        format!("locks: {}", count("locks", "none", "held")),
    ];
    if let Some(min) = val["upgrade_required"]["min_version"].as_str() {
        parts.push(format!("⚠ needs enox {min} or newer"));
    }
    format!("  {}", parts.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summary_counts_what_needs_attention() {
        let val = json!({"conflicts": [], "locks": [{"path": "a"}, {"path": "b"}]});
        assert_eq!(summary(&val), "  conflicts: none · locks: 2 held");
        let val = json!({
            "conflicts": ["x"], "locks": [],
            "upgrade_required": {"min_version": "0.9.0", "server": "s"},
        });
        assert_eq!(
            summary(&val),
            "  conflicts: 1 unresolved · locks: none · ⚠ needs enox 0.9.0 or newer"
        );
    }
}
