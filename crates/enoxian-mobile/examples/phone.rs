//! The phone app without a screen, for `scripts/test-phone.sh`: the same calls
//! the apps make, driven by lines on stdin.
//!
//! ```text
//! name <user name>          pair <server> <four words>     join <invite>
//! say <circle id> <text>    leave <circle id>              reconnect
//! ```

use std::{
    io::BufRead,
    sync::{mpsc, Arc},
    time::Duration,
};

use enoxian_mobile::{Enoxian, Listener};

struct Changed(mpsc::Sender<Option<String>>);

impl Listener for Changed {
    fn circle_changed(&self, _circle_id: String) {
        let _ = self.0.send(None);
    }
    fn circles_changed(&self) {
        let _ = self.0.send(None);
    }
}

async fn command(phone: &Enoxian, line: &str) -> Result<String, enoxian_mobile::CoreError> {
    let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
    let (first, second) = rest.split_once(' ').unwrap_or((rest, ""));
    Ok(match verb {
        "name" => {
            phone.set_user_name(rest.into())?;
            "named".into()
        }
        "pair" => {
            let pairing = phone
                .start_pairing(second.into(), Some(first.into()))
                .await?;
            println!("number {}", pairing.confirmation_number());
            let paired = phone.finish_pairing(pairing).await?;
            let identity = phone.identity()?;
            format!(
                "paired joined={} failed={} linked={} as {}",
                paired.joined,
                paired.failed,
                identity.linked,
                identity.user_name.unwrap_or_default()
            )
        }
        "join" => format!("joined {}", phone.join(rest.into()).await?),
        "say" => {
            phone.send(first.into(), None, second.into(), None).await?;
            "said".into()
        }
        "leave" => {
            phone.leave(rest.into()).await?;
            "left".into()
        }
        "reconnect" => {
            phone.reconnect();
            "reconnecting".into()
        }
        _ => format!("unknown command {verb}"),
    })
}

async fn show(phone: &Enoxian) -> Result<(), enoxian_mobile::CoreError> {
    for circle in phone.circles().await? {
        println!(
            "circle {} {:?} personal={} connected={}",
            circle.id, circle.standing, circle.personal, circle.connected
        );
        // Not running yet.
        let Ok(channels) = phone.channels(circle.id.clone()) else {
            continue;
        };
        for channel in channels {
            for m in phone.messages(circle.id.clone(), channel.id, 50)? {
                println!(
                    "message #{} {} mine={} agent={}: {}",
                    channel.name, m.sender, m.mine, m.from_agent, m.text
                );
            }
        }
        for m in phone.members(circle.id)? {
            println!(
                "member {} {} mine={} online={} this={}",
                m.name, m.device, m.mine, m.online, m.this_device
            );
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    let folder = std::env::args().nth(1).expect("usage: phone <folder>");
    let (tx, rx) = mpsc::channel();
    let phone = Enoxian::open(folder, "Test Phone".into(), Arc::new(Changed(tx.clone())))
        .expect("the core opens");
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(Some(line));
        }
        let _ = tx.send(Some("quit".into()));
    });
    loop {
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(Some(line)) if line == "quit" => break,
            Ok(Some(line)) => match command(&phone, &line).await {
                Ok(answer) => println!("{answer}"),
                Err(error) => println!("error {error}"),
            },
            Ok(None) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if let Err(error) = show(&phone).await {
            println!("error {error}");
        }
    }
    phone.save().await.expect("saved");
    // Dropping a runtime inside another one is refused.
    std::process::exit(0);
}
