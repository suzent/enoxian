//! Meeting another of the user's devices with a four-word code, over a pairing
//! mailbox (see [`crate::pairing`]).
//!
//! The mailbox calls serve both sides. [`Joining`] is the side being added: the
//! device that types the code in, whether that is `enox link <code>` or a
//! phone.

use anyhow::{bail, Context, Result};
use std::time::{Duration, Instant};

use crate::{
    identity::DeviceIdentity,
    pairing::{Agreed, Code, LinkPayload, Offer, Session, SESSION_TIMEOUT_SECS, VERSION},
};

const POLL_INTERVAL: Duration = Duration::from_millis(700);

/// Most a mailbox slot can hold, mirroring the server's own cap with a little
/// slack. The user can name any host, so the client does not take the server's
/// word for how much it is about to be sent.
const MAX_REPLY: u64 = 80 * 1024;

/// This device joining an identity, once the other device's key is known and
/// before the user has compared the numbers.
pub struct Joining {
    device: DeviceIdentity,
    agreed: Agreed,
    client: reqwest::Client,
    /// Where the other device's answer will be.
    reply: String,
}

impl Joining {
    /// Find the device showing `code` at one of `bases` and tell it about this
    /// one. The device key is this device's own and never leaves it; a device
    /// that already has one keeps it.
    pub async fn start(code: Code, bases: &[String], client: &reqwest::Client) -> Result<Self> {
        let mailbox = code.mailbox_id();
        let device = DeviceIdentity::load_or_generate(None)?;
        let device_pubkey_hex = hex::encode(device.device_keypair()?.public().encode_protobuf());

        let session = Session::new(code.clone())?;
        let ephemeral_pubkey = session.ephemeral_pubkey_hex();

        // The source's ephemeral key is not in the code — a code short enough
        // to retype has no room for 32 bytes — so it is fetched from whichever
        // mailbox the other device opened.
        let (base, source_pubkey) = poll_any(client, bases, &format!("{mailbox}/hello")).await?;
        let mut agreed = session.agree(&hex::encode(&source_pubkey), false)?;
        // A one-time ML-KEM key, so a source that speaks ML-KEM seals the reply
        // under it too (see `Offer::kem_public`).
        let kem = crate::hybrid_kem::MlKemSecret::generate()?;
        let kem_public = hex::encode(kem.public());
        agreed.expect_kem(kem);
        let offer = Offer {
            version: VERSION,
            session_id: code.session_id_hex(),
            ephemeral_pubkey,
            device_proof: Some(agreed.device_proof(&device_pubkey_hex)),
            pq: device.pq_announcement().ok(),
            kem_public: Some(kem_public),
            device_pubkey_hex,
            device_label: device.device_label.clone(),
        };
        put(
            client,
            &format!("{base}/{mailbox}/offer"),
            code.seal_offer(&offer)?,
        )
        .await?;
        Ok(Self {
            device,
            agreed,
            client: client.clone(),
            reply: format!("{base}/{mailbox}/reply"),
        })
    }

    /// The number both devices must show. Comparing it is what keeps a man in
    /// the middle out, so call [`Self::confirmed`] only on an explicit yes.
    pub fn confirmation_number(&self) -> String {
        self.agreed.confirmation_number()
    }

    /// The user confirmed that the numbers match: wait for the other device's
    /// answer and take the identity in it. The invites it carries are left to
    /// the caller to enter.
    pub async fn confirmed(self) -> Result<LinkPayload> {
        let Self {
            mut device,
            agreed,
            client,
            reply,
        } = self;
        let sealed_payload = poll(&client, &reply).await?;

        // Held as sealed bytes until both sides have said yes. The transcript is
        // checked inside `open_payload`, so a payload from a session the source
        // did not confirm cannot reach this code at all.
        let payload = agreed.open_payload(&sealed_payload)?;

        // A device that already belongs to one user must not be quietly moved to
        // another. Refuse before writing anything; re-linking to the same
        // identity is fine and re-attests.
        if let (Some(existing), Some(incoming)) = (
            device.claimed_user_pubkey(),
            payload.user_pubkey_hex.as_deref(),
        ) {
            if !crate::identity::same_key(existing, incoming) {
                bail!(
                    "this device already belongs to user '{}' — linking it to a different \
                     identity would strand it. Run `enox identity show` on both devices, and \
                     remove this one from the old identity first if that is what you want.",
                    device.user_handle.as_deref().unwrap_or("(unknown)")
                );
            }
        }

        if let (Some(handle), Some(pubkey), false) = (
            payload.user_handle.clone(),
            payload.user_pubkey_hex.clone(),
            payload.attestation_chain.is_empty(),
        ) {
            // Checked against this device's own key inside `adopt_chain`, so a
            // chain that proves nothing is never written to disk.
            device.adopt_chain(handle, pubkey, payload.attestation_chain.clone())?;
            if let Some(roster) = payload.roster_v2.as_ref().or(payload.roster.as_ref()) {
                take_linked_roster(&mut device, roster)?;
            }
            device.save()?;
            crate::roster::joined_again();
        } else if let Some(handle) = payload.user_handle.clone() {
            device.set_user_handle(handle);
            device.save()?;
        }
        Ok(payload)
    }
}

/// Keep the roster that came with the link. It must list this device: the
/// other device signed it in before replying.
fn take_linked_roster(device: &mut DeviceIdentity, roster: &serde_json::Value) -> Result<()> {
    device
        .take_roster(roster, crate::roster::now())
        .context("the roster from the other device")?;
    if device.roster_entry().is_none() {
        bail!("the other device's roster does not list this device — nothing was saved");
    }
    Ok(())
}

/// The mailbox for a meeting place. A URL is taken as given (a Suzent relay
/// address); `host[:port]` is a pairing server or a Suzent computer, reached
/// as [`crate::outbound::reachable_base`] finds it. Every one serves the same
/// `/pair/{id}/{slot}` mailbox.
pub async fn mailbox_base(client: &reqwest::Client, server: &str) -> String {
    let server = server.trim().trim_end_matches('/');
    if server.contains("://") {
        return url_mailbox(server);
    }
    format!(
        "{}/pair",
        crate::outbound::reachable_base(client, server).await
    )
}

fn url_mailbox(url: &str) -> String {
    format!("{}/pair", url.trim_end_matches("/pair"))
}

/// Write a slot, turning the mailbox's refusals into something a user can act on.
pub async fn put(client: &reqwest::Client, url: &str, body: Vec<u8>) -> Result<()> {
    let status = client
        .post(url)
        .body(body)
        .send()
        .await
        .context("could not reach the pairing server")?
        .status();
    match status {
        s if s.is_success() => Ok(()),
        reqwest::StatusCode::CONFLICT => bail!(
            "that code is already in use by another device — \
             start `enox link` again for a fresh one"
        ),
        reqwest::StatusCode::SERVICE_UNAVAILABLE => {
            bail!("the pairing server is busy — try again in a moment")
        }
        other => bail!("the pairing server refused the message ({other})"),
    }
}

/// Poll a slot until the other side writes to it, or the session window closes.
async fn poll(client: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(SESSION_TIMEOUT_SECS);
    loop {
        let resp = client
            .get(url)
            .send()
            .await
            .context("could not reach the pairing server")?;
        if resp.status().is_success() {
            // A slot is capped at `MAX_SLOT` server-side, but `--server` can
            // name any host, so the cap is enforced here too rather than
            // buffering whatever arrives.
            if let Some(len) = resp.content_length() {
                if len > MAX_REPLY {
                    bail!("the pairing server returned an implausibly large reply");
                }
            }
            let body = resp.bytes().await.context("reading the pairing reply")?;
            if body.len() as u64 > MAX_REPLY {
                bail!("the pairing server returned an implausibly large reply");
            }
            return Ok(body.to_vec());
        }
        if Instant::now() >= deadline {
            bail!(
                "nothing arrived within {SESSION_TIMEOUT_SECS} seconds — \
                 the code has expired, start again"
            );
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Poll `path` under every base at once until one answers, and say which.
pub async fn poll_any(
    client: &reqwest::Client,
    bases: &[String],
    path: &str,
) -> Result<(String, Vec<u8>)> {
    let deadline = Instant::now() + Duration::from_secs(SESSION_TIMEOUT_SECS);
    loop {
        let tries = bases.iter().map(|base| async move {
            let url = format!("{base}/{path}");
            let resp = client.get(&url).send().await.ok()?;
            if !resp.status().is_success() || resp.content_length().is_some_and(|l| l > MAX_REPLY) {
                return None;
            }
            let body = resp.bytes().await.ok()?;
            (body.len() as u64 <= MAX_REPLY).then(|| (base.clone(), body.to_vec()))
        });
        if let Some(found) = futures::future::join_all(tries)
            .await
            .into_iter()
            .flatten()
            .next()
        {
            return Ok(found);
        }
        if Instant::now() >= deadline {
            bail!(
                "nothing arrived within {SESSION_TIMEOUT_SECS} seconds — \
                 the code has expired, start again"
            );
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_a_relay_address_taken_as_given() {
        assert_eq!(
            url_mailbox("https://relay.example.com/r/abc"),
            "https://relay.example.com/r/abc/pair"
        );
        assert_eq!(
            url_mailbox("https://relay.example.com/pair"),
            "https://relay.example.com/pair"
        );
    }

    #[tokio::test]
    async fn a_suzent_address_keeps_its_port() {
        let client = crate::outbound::client();
        assert_eq!(
            mailbox_base(&client, "192.168.1.20:25314").await,
            "http://192.168.1.20:25314/pair"
        );
        assert_eq!(
            mailbox_base(&client, "https://relay.example.com/r/abc/").await,
            "https://relay.example.com/r/abc/pair"
        );
    }
}
