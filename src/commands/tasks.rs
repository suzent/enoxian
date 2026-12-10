use anyhow::Result;
use serde_json::Value;

pub async fn fetch(
    client: &reqwest::Client,
    base: &str,
    status_filter: Option<&str>,
) -> Result<Value> {
    let mut url = format!("{base}/tasks");
    if let Some(s) = status_filter {
        url = format!("{url}?status={s}");
    }
    super::json_or_error(client.get(&url).send().await?).await
}

pub async fn run(
    client: &reqwest::Client,
    base: &str,
    status_filter: Option<String>,
    json: bool,
) -> Result<()> {
    let val = fetch(client, base, status_filter.as_deref()).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&val)?);
    } else {
        render(&val);
    }
    Ok(())
}

pub fn render(val: &Value) {
    let tasks = val.as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    if tasks.is_empty() {
        println!("  (no tasks)");
    } else {
        for t in tasks {
            let id = &t["task_id"].as_str().unwrap_or("?")[..8]; // short ID
            let title = t["title"].as_str().unwrap_or("?");
            let status = t["status"].as_str().unwrap_or("?");
            let by = t["claimed_by"].as_str().unwrap_or("");
            let from = t["taken_over_from"]
                .as_str()
                .filter(|_| status == "claimed");
            if by.is_empty() {
                println!("  [{status}] {id}  {title}");
            } else if let Some(from) = from {
                println!("  [{status}] {id}  {title}  (→ {by}, taken over from {from})");
            } else {
                println!("  [{status}] {id}  {title}  (→ {by})");
            }
        }
    }
}

pub async fn create(
    client: &reqwest::Client,
    base: &str,
    title: String,
    description: Option<String>,
    parent_task_id: Option<String>,
    actor_token: Option<&str>,
    json: bool,
) -> Result<()> {
    let mut body = serde_json::json!({ "title": title });
    if let Some(desc) = description {
        body["description"] = serde_json::Value::String(desc);
    }
    if let Some(parent) = parent_task_id {
        body["parent_task_id"] = serde_json::Value::String(parent);
    }
    if let Some(token) = actor_token {
        body["actor_token"] = serde_json::Value::String(token.to_string());
    }
    let resp = client
        .post(format!("{base}/tasks"))
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let val: Value = resp.json().await?;
    if !status.is_success() {
        anyhow::bail!(
            "task creation failed: {}",
            val["error"].as_str().unwrap_or("unknown error")
        );
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&val)?);
    } else {
        let id = val["task_id"].as_str().unwrap_or("?");
        let short = if id.len() >= 8 { &id[..8] } else { id };
        println!("✦ Task created: {short}  {title}");
    }
    Ok(())
}
