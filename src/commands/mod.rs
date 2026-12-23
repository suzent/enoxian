pub mod agent;
pub mod bind;
pub mod channels;
pub mod chat;
pub mod circles;
pub mod claim;
pub mod disable;
pub mod dm;
pub mod done_cmd;
pub mod enable;
pub mod enter;
pub mod identity;
pub mod inbox;
pub mod init;
pub mod invite;
pub mod leave;
pub mod link;
pub mod member;
pub mod open;
pub mod overview;
pub mod proposals;
pub mod register;
pub mod release;
pub mod rendezvous;
pub mod runs;
pub mod say;
pub mod serve;
pub mod service;
pub mod session;
pub mod skills;
pub mod start;
pub mod status;
pub mod stop;
pub mod tasks;
pub mod unclaim;
pub mod update;
pub mod warden;
pub mod watch;
pub mod who;

/// A daemon answer's JSON body, or its `error` as an error when the status
/// is not a success, so an unavailable circle never reads as an empty list.
pub async fn json_or_error(resp: reqwest::Response) -> anyhow::Result<serde_json::Value> {
    let ok = resp.status().is_success();
    let status = resp.status();
    let val: serde_json::Value = resp.json().await?;
    if !ok {
        match val["error"].as_str() {
            Some(error) => anyhow::bail!("{error}"),
            None => anyhow::bail!("the daemon answered {status}"),
        }
    }
    Ok(val)
}

pub fn daemon_root() -> String {
    let base = std::env::var("ENOXIAN_API")
        .or_else(|_| std::env::var("enoxian_API"))
        .unwrap_or_else(|_| "http://127.0.0.1:36521".to_string());
    base.trim_end_matches("/api").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16, body: &str) -> reqwest::Response {
        reqwest::Response::from(
            axum::http::Response::builder()
                .status(status)
                .body(body.to_string())
                .unwrap(),
        )
    }

    #[tokio::test]
    async fn an_error_answer_is_an_error_not_data() {
        let error = json_or_error(response(503, r#"{"error":"circle is syncing"}"#))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "circle is syncing");
        let error = json_or_error(response(404, "{}")).await.unwrap_err();
        assert!(error.to_string().contains("404"), "{error}");
        let val = json_or_error(response(200, "[]")).await.unwrap();
        assert_eq!(val, serde_json::json!([]));
    }
}
