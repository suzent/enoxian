//! A client without files (a phone) syncing with a daemon: the conversation
//! goes both ways, and nothing about files is sent to it.

use enoxian::api::chat::{post_message, Trigger};
use enoxian::config::JoinPolicy;
use enoxian::mls::{self, MlsGroupManager, MlsIdentity};
use enoxian::network::net::{self, Proto};
use enoxian::network::sync::run_sync;
use enoxian::state::{AppState, CircleState};
use libp2p_identity::{Keypair, PeerId};
use std::time::Duration;
use yrs::{GetString, Text, Transact};

struct Pair {
    daemon: AppState,
    daemon_peer: PeerId,
    phone: CircleState,
    phone_peer: PeerId,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// A daemon and a chat-only client in one MLS group.
fn pair() -> Pair {
    let id = || Keypair::generate_ed25519().public().to_peer_id();
    let (daemon_peer, phone_peer) = (id(), id());
    let theirs = MlsIdentity::generate(&daemon_peer.to_string()).unwrap();
    let ours = MlsIdentity::generate(&phone_peer.to_string()).unwrap();
    let mut group = MlsGroupManager::create(&theirs).unwrap();
    let (_, welcome, _) = group
        .add_member(&theirs, &ours.generate_key_package().unwrap())
        .unwrap();
    let joined = MlsGroupManager::join_from_welcome(&ours, &welcome, None).unwrap();

    let dirs = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let workspace = dirs.0.path().join("ws");
    std::fs::create_dir_all(&workspace).unwrap();
    let daemon = AppState::new(
        "circle".into(),
        "Circle".into(),
        workspace,
        dirs.0.path().into(),
        String::new(),
        "daemon".into(),
        1,
        daemon_peer.to_string(),
        JoinPolicy::Manual,
        "owner".into(),
        mls::new_mls_state(theirs, Some(group)),
    );
    let phone = CircleState::new(
        "circle".into(),
        "Circle".into(),
        dirs.1.path().into(),
        String::new(),
        "phone".into(),
        1,
        phone_peer.to_string(),
        JoinPolicy::Manual,
        "owner".into(),
        mls::new_mls_state(ours, Some(joined)),
    );
    Pair {
        daemon,
        daemon_peer,
        phone,
        phone_peer,
        _dirs: dirs,
    }
}

/// Post, waiting out a sync session that has the control document locked:
/// `post_message` reports that as an error for the caller to retry.
async fn say(state: &CircleState, text: &str) {
    until("the message is posted", || {
        post_message(state, state.agent_id.clone(), text.into(), Trigger::Human).is_ok()
    })
    .await;
}

fn write_file(state: &AppState, path: &str, text: &str) {
    let doc = state.get_or_create_doc(path);
    let content = doc.get_or_insert_text(path);
    content.push(&mut doc.transact_mut(), text);
}

fn heard(state: &CircleState, text: &str) -> bool {
    state.transcript().iter().any(|m| m.text == text)
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting until {what}"));
}

async fn chat_without_files(phone_dials: bool) {
    let pair = pair();
    let (daemon, phone) = (&pair.daemon, &pair.phone);
    write_file(daemon, "before.md", "written before the session");
    say(daemon, "earlier, from the daemon").await;
    say(phone, "earlier, from the phone").await;

    let (a, b) = tokio::io::duplex(1 << 20);
    tokio::spawn(run_sync(
        pair.phone_peer,
        Box::new(a),
        daemon.circle(),
        !phone_dials,
    ));
    tokio::spawn(run_sync(
        pair.daemon_peer,
        Box::new(b),
        phone.clone(),
        phone_dials,
    ));
    until("the phone has the history", || {
        heard(phone, "earlier, from the daemon")
    })
    .await;
    until("the daemon has the phone's", || {
        heard(daemon, "earlier, from the phone")
    })
    .await;

    // A file edit, a cursor and a deletion between two messages: once the
    // second one arrives, the others would have too.
    write_file(daemon, "during.md", "written during the session");
    let _ = daemon
        .all_awareness_updates
        .send(("during.md".into(), vec![1, 2, 3]));
    let _ = daemon.all_deletes.send("before.md".into());
    say(daemon, "live, from the daemon").await;
    until("a live message reaches the phone", || {
        heard(phone, "live, from the daemon")
    })
    .await;
    say(phone, "live, from the phone").await;
    until("a live message reaches the daemon", || {
        heard(daemon, "live, from the phone")
    })
    .await;

    assert!(phone.docs.is_empty(), "no file reached the phone");
    assert!(phone.awareness_updates.is_empty(), "no cursor did either");
    let doc = daemon.docs.get("before.md").unwrap().clone();
    let text = doc.get_or_insert_text("before.md");
    assert_eq!(
        text.get_string(&doc.transact()),
        "written before the session",
        "and the daemon's files are as they were"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_without_files_chats_when_it_dials() {
    chat_without_files(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_without_files_chats_when_it_is_dialed() {
    chat_without_files(false).await;
}

/// The history protocols end at once on a client without files, rather than
/// leaving the peer waiting or trying again.
#[tokio::test]
async fn a_client_without_files_closes_the_history_streams() {
    use tokio::io::AsyncReadExt;
    let pair = pair();
    for proto in [Proto::Proposals, Proto::Events] {
        let (a, mut b) = tokio::io::duplex(1024);
        net::serve(
            proto,
            pair.daemon_peer,
            Box::new(a),
            pair.phone.clone(),
            false,
        )
        .await;
        let mut sent = Vec::new();
        b.read_to_end(&mut sent).await.unwrap();
        assert!(sent.is_empty());
    }
}
