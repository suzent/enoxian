//! `enox dm`: private messages from the command line.

use anyhow::Result;
use serde_json::{json, Value};

use crate::cli::DmAction;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

async fn checked(resp: reqwest::Response) -> Result<Value> {
    let status = resp.status();
    let val: Value = resp.json().await.unwrap_or_default();
    if !status.is_success() {
        anyhow::bail!("{}", val["error"].as_str().unwrap_or("request failed"));
    }
    Ok(val)
}

fn when(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn print_message(m: &Value) {
    let notice = if m["notice"].as_bool() == Some(true) {
        "  · "
    } else {
        ""
    };
    println!(
        "{}  {}{}: {}",
        when(m["ts"].as_i64().unwrap_or(0)),
        notice,
        text(&m["from"]["label"]),
        text(&m["text"])
    );
}

pub async fn run(
    client: &reqwest::Client,
    base: &str,
    action: Option<DmAction>,
    actor_token: Option<&str>,
    json_out: bool,
) -> Result<()> {
    match action.unwrap_or(DmAction::List) {
        DmAction::List => {
            let val = checked(client.get(format!("{base}/dm")).send().await?).await?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            let list = val["conversations"].as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!(
                    "No private conversations yet. Start one with `enox dm send <who> \"<text>\"`."
                );
                return Ok(());
            }
            for c in list {
                let who = if c["mine"].as_bool() == Some(true) {
                    text(&c["with"]["label"]).to_string()
                } else {
                    format!("{} ↔ {}", text(&c["a"]["label"]), text(&c["b"]["label"]))
                };
                let unread = c["unread"].as_u64().unwrap_or(0);
                let mark = if unread > 0 {
                    format!(" ({unread} new)")
                } else {
                    String::new()
                };
                println!(
                    "{}  {who}{mark}\n          {}: {}",
                    &text(&c["id"])[..8.min(text(&c["id"]).len())],
                    text(&c["last"]["from"]["label"]),
                    text(&c["last"]["text"]).lines().next().unwrap_or_default()
                );
            }
        }
        DmAction::Send {
            to,
            text: body,
            wait,
            reply_to,
        } => {
            let mut req = json!({ "to": to, "text": body, "reply_to": reply_to, "wait": wait });
            if let Some(token) = actor_token {
                req["actor_token"] = json!(token);
            }
            let val = checked(client.post(format!("{base}/dm")).json(&req).send().await?).await?;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            println!(
                "✓ sent privately to {} (only the two of you and your devices' owners can read it)",
                text(&val["message"]["to"]["label"])
            );
            match (&val["answer"], wait) {
                (Value::Object(_), _) => {
                    println!();
                    print_message(&val["answer"]);
                }
                (_, Some(_)) => println!(
                    "No answer yet. It will arrive in this conversation: enox dm show {}",
                    &text(&val["conversation"])[..8]
                ),
                _ => {}
            }
        }
        DmAction::Show { conversation } => {
            let list = checked(client.get(format!("{base}/dm")).send().await?).await?;
            let wanted = conversation.trim().trim_start_matches('@');
            let found: Vec<Value> = list["conversations"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|c| {
                    text(&c["id"]).starts_with(wanted)
                        || [&c["a"], &c["b"]].iter().any(|e| {
                            e["here"].as_bool() != Some(true)
                                && (text(&e["agent"]) == wanted
                                    || text(&e["name"]) == wanted
                                    || text(&e["key"]) == wanted)
                        })
                })
                .collect();
            let id = match found.as_slice() {
                [one] => text(&one["id"]).to_string(),
                [] => anyhow::bail!("no conversation matches {conversation}"),
                _ => anyhow::bail!("more than one conversation matches {conversation}; use its id"),
            };
            let val = checked(client.get(format!("{base}/dm/{id}")).send().await?).await?;
            let _ = client.post(format!("{base}/dm/{id}/read")).send().await;
            if json_out {
                println!("{}", serde_json::to_string_pretty(&val)?);
                return Ok(());
            }
            for m in val["messages"].as_array().cloned().unwrap_or_default() {
                print_message(&m);
            }
        }
    }
    Ok(())
}
