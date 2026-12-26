//! The smallest client on `enoxian-core`: it takes part in a Circle's
//! conversation and keeps no files, as the phone apps will.
//!
//! It runs a Circle this device already entered (`enox enter`), in place of the
//! daemon, so the two must not run on the same `ENOXIAN_HOME` at once. Lines on
//! stdin are posted to `#general`; messages, tasks and the number of file docs
//! held are printed.
//!
//! ```sh
//! ENOXIAN_HOME=… cargo run -p enoxian-core --example chat_client -- <circle-id>
//! ```

use anyhow::{Context, Result};
use enoxian_core::{chat, circle, config, control::CircleEvent, crypto, state::CircleState};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

/// Post `line`. A sync session locks the control document for a moment at a
/// time, and posting then fails rather than blocks, so try again.
async fn send(state: &CircleState, line: String) -> Result<()> {
    let mut tries = 0;
    loop {
        let sender = state.agent_id.clone();
        match chat::post_message(state, sender, line.clone(), chat::Trigger::Human) {
            Ok(_) => return Ok(()),
            Err(error) if tries == 20 => return Err(error.context("message not sent")),
            Err(_) => tries += 1,
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let circle_id = std::env::args()
        .nth(1)
        .context("usage: chat_client <circle-id>")?;
    let config = config::load(&circle_id)?;
    let keypair = crypto::keypair_from_hex(&config.keypair_proto_hex)?;

    let state = circle::open(&config, &keypair).await?;
    let mut events = state.events.subscribe();
    let token = CancellationToken::new();
    circle::join(&state, &config, &keypair, &[], &token).await?;
    circle::connect(&state, &config, &keypair, &token).await?;
    println!("ready {}", state.peer_id);

    // A thread, not tokio's stdin: that one cannot be cancelled on exit.
    let (lines_tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if lines_tx.send(line).is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            line = lines.recv() => {
                let Some(line) = line else { break };
                send(&state, line).await?;
            }
            event = events.recv() => match event {
                Ok(CircleEvent::MessagePosted { message }) => {
                    println!("message {}: {}", message.agent_id, message.text);
                }
                Ok(CircleEvent::TaskCreated { task_id }) => println!("task {task_id}"),
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
        }
        println!("files {}", state.docs.len());
    }

    token.cancel();
    circle::save_control(&state, &state.circle_dir).await
}
