//! Entering a Circle with an invite.

use anyhow::{bail, Context, Result};

use crate::{
    config::{self, CircleConfig, JoinPolicy, Transport},
    control::JoinGrant,
    crypto::keypair_to_hex,
    identity::DeviceIdentity,
    invite::{self, InvitePayload},
    mls::MlsIdentity,
};

/// Most a relay may hand back for one invite, mirroring its own cap with slack.
/// A short link can name any host, so the client does not take that host's word
/// for how much it is about to be sent.
const MAX_SEALED_INVITE: u64 = 16 * 1024;

/// Fetch and open a short invite, yielding the self-contained link it stands for.
async fn resolve_short(uri: &str) -> Result<String> {
    let short = invite::ShortInvite::decode(uri)?;
    let host = short
        .host
        .clone()
        .or_else(|| crate::defaults::DEFAULT_RENDEZVOUS.map(str::to_string))
        .context(
            "this short invite names no relay and this build has no default — \
             ask for the long form of the link",
        )?;

    // Not the caller's client: it carries the local daemon's bearer token, and
    // this request goes to a relay named by whoever wrote the link.
    let client = crate::outbound::client();
    let base = format!(
        "{}/invite",
        crate::outbound::reachable_base(&client, &host).await
    );
    let resp = client
        .get(format!("{base}/{}", short.key.blob_id()))
        .send()
        .await
        .with_context(|| format!("could not reach the relay at {host}"))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!(
            "the relay at {host} has nothing for this invite — it may have expired, \
             or been minted against a different relay"
        );
    }
    if !resp.status().is_success() {
        bail!(
            "the relay at {host} refused this invite ({})",
            resp.status()
        );
    }
    if resp.content_length().is_some_and(|n| n > MAX_SEALED_INVITE) {
        bail!("the relay at {host} returned an implausibly large invite");
    }

    // Bounded while consuming, not after. `bytes()` buffers the whole response
    // first, so a relay that omits Content-Length and uses chunked encoding
    // would be allocated for until it finished or the timeout struck — the
    // header check above never getting a look in. Stopping mid-stream is what
    // makes the cap real; the header check just fails faster when it is honest.
    let mut sealed: Vec<u8> = Vec::new();
    let mut resp = resp;
    while let Some(chunk) = resp.chunk().await.context("reading the invite")? {
        if sealed.len() as u64 + chunk.len() as u64 > MAX_SEALED_INVITE {
            bail!("the relay at {host} returned an implausibly large invite");
        }
        sealed.extend_from_slice(&chunk);
    }

    let plain = short.key.open(&sealed)?;
    String::from_utf8(plain).context("the invite behind this link is not valid text")
}

/// Resolve once before decoding, shared by the CLI and management API.
pub async fn resolve_target(target: &str) -> Result<String> {
    if invite::is_short(target) {
        resolve_short(target).await
    } else {
        Ok(target.to_owned())
    }
}

/// The grant an invite carries, in the form this device presents it when it
/// asks to be admitted. It is checked then against the issuing member's
/// standing at that moment.
pub fn join_grant(payload: &InvitePayload) -> Option<JoinGrant> {
    payload.grant.as_ref().map(|g| JoinGrant {
        inviter_pubkey_hex: g.inviter_pubkey_hex.clone(),
        nonce: g.nonce.clone(),
        sig: g.sig.clone(),
        expires_at: payload.expires_at,
    })
}

/// Take an invite on a client that keeps no files, and return the Circle to
/// open. `enox enter` is the counterpart that also sets up a workspace.
///
/// An invite to a Circle this device is already in refreshes how it connects,
/// so a new invite repairs a Circle whose key or addresses changed.
pub async fn without_files(target: &str) -> Result<CircleConfig> {
    let target = resolve_target(target.trim()).await?;
    let payload = invite::decode(&target)?;
    invite::check_expiry(&payload)?;

    let peers = payload.peer_addr.clone().into_iter().collect();
    let psk_hex = hex::encode(payload.psk_bytes);
    if let Ok(mut existing) = config::load(&payload.circle_id) {
        existing.psk_hex = psk_hex;
        existing.peers = peers;
        existing.join_grant = join_grant(&payload).or(existing.join_grant);
        if !payload.iroh_relays.is_empty() {
            existing.iroh_relays = payload.iroh_relays;
        }
        config::save(&existing).context("failed to refresh circle config")?;
        return Ok(existing);
    }

    let device = DeviceIdentity::load_or_generate(None)?;
    let keypair = device.derive_circle_keypair(&payload.circle_id)?;
    let circle_dir = config::circle_dir(&payload.circle_id)?;
    let config = CircleConfig {
        circle_name: payload
            .circle_name
            .clone()
            .unwrap_or_else(|| payload.circle_id.clone()),
        psk_hex,
        keypair_proto_hex: keypair_to_hex(&keypair)?,
        join_grant: join_grant(&payload),
        // Never created. Named so that nothing falls back to a folder in the
        // home directory, which a phone does not have.
        workspace_dir: circle_dir.join("workspace").to_string_lossy().into_owned(),
        admin_pubkey_hex: payload
            .admin_pubkey_bytes
            .as_deref()
            .map(hex::encode)
            .unwrap_or_default(),
        disabled: false,
        force_relay: false,
        peers,
        relay_addrs: Vec::new(),
        rendezvous_addrs: payload.rendezvous_addr.into_iter().collect(),
        join_policy: JoinPolicy::default(),
        owner: device.display_name().to_string(),
        transport: Transport::Iroh,
        iroh_relays: payload.iroh_relays,
        circle_id: payload.circle_id,
    };
    // The MLS identity first: a Circle counts as entered once its config is
    // there, and it must be able to start then.
    std::fs::create_dir_all(&circle_dir)
        .with_context(|| format!("failed to create {}", circle_dir.display()))?;
    MlsIdentity::generate(&keypair.public().to_peer_id().to_string())?.save(&circle_dir)?;
    config::save(&config).context("failed to save circle config")?;
    Ok(config)
}

#[cfg(test)]
mod short_invite_tests {
    /// A relay named in a link can omit Content-Length and stream chunks
    /// forever. The cap has to bite while the body is being consumed: checking
    /// it afterwards means the allocation has already happened, and a server
    /// that never finishes is only stopped by the request timeout.
    #[tokio::test]
    async fn redemption_stops_reading_an_endless_relay_response() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        // Chunked, no Content-Length, and it never sends a terminating chunk.
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = stream.read(&mut buf).await;
                let _ = stream
                    .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                    .await;
                let chunk = vec![b'A'; 16 * 1024];
                loop {
                    if stream
                        .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await
                        .is_err()
                        || stream.write_all(&chunk).await.is_err()
                        || stream.write_all(b"\r\n").await.is_err()
                    {
                        return;
                    }
                }
            }
        });

        let uri = format!(
            "enoxian://s1/AAAAAAAAAAAAAAAAAAAAAA@127.0.0.1:{}",
            addr.port()
        );

        // Well inside the 15s client timeout: if this only stopped on timeout,
        // it would not finish here.
        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            super::resolve_short(&uri),
        )
        .await;

        let result = outcome.expect("redemption hung instead of enforcing the cap");
        let err = result.expect_err("an endless response must not be accepted");
        assert!(
            err.to_string().contains("implausibly large"),
            "stopped for the wrong reason: {err}"
        );
    }
}
