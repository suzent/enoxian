//! Joining the user's identity with the four words another device shows.

use std::sync::{Arc, Mutex};

use enoxian_core::{
    admission, config, defaults, identity::DeviceIdentity, link, outbound, pairing::Code,
};
use tracing::warn;

use crate::{CoreError, Enoxian, Inner, Result};

/// A pairing waiting for the user to compare the numbers.
#[derive(uniffi::Object)]
pub struct Pairing {
    number: String,
    joining: Mutex<Option<link::Joining>>,
}

#[uniffi::export]
impl Pairing {
    /// The number both devices must show.
    pub fn confirmation_number(&self) -> String {
        self.number.clone()
    }
}

/// What pairing brought.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Paired {
    /// Circles this device entered.
    pub joined: u32,
    /// Circles it was invited to and could not enter.
    pub failed: u32,
    /// Whether the device is now one of the user's. A device that is not itself
    /// linked can only hand its Circles over.
    pub linked: bool,
}

/// Circles entered before pairing carry the name this device had then.
fn take_name(inner: &Inner) -> anyhow::Result<()> {
    let name = DeviceIdentity::load()?.display_name().to_string();
    for mut config in config::load_all()? {
        if config.owner != name {
            config.owner = name.clone();
            config::save(&config)?;
        }
    }
    admission::republish_owner_claims(&inner.states());
    Ok(())
}

#[uniffi::export]
impl Enoxian {
    /// Find the device showing `words`. `server` is where to look besides
    /// enoxian's own pairing server, when the other device names one.
    pub async fn start_pairing(
        &self,
        words: String,
        server: Option<String>,
    ) -> Result<Arc<Pairing>> {
        self.run_while_waiting(async move {
            let code = Code::parse(&words)?;
            let client = outbound::client();
            let mut bases = Vec::new();
            for server in server
                .iter()
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
                .chain(defaults::DEFAULT_RENDEZVOUS)
            {
                bases.push(link::mailbox_base(&client, server).await);
            }
            let joining = link::Joining::start(code, &bases, &client).await?;
            Ok(Arc::new(Pairing {
                number: joining.confirmation_number(),
                joining: Mutex::new(Some(joining)),
            }))
        })
        .await
    }

    /// The user says both devices show the same number. Waits for the other
    /// device's yes, then takes the identity and enters its Circles. Dropping
    /// the [`Pairing`] instead, or this call while it waits, cancels it.
    pub async fn finish_pairing(&self, pairing: Arc<Pairing>) -> Result<Paired> {
        let joining = pairing
            .joining
            .lock()
            .ok()
            .and_then(|mut joining| joining.take())
            .ok_or_else(|| {
                CoreError::Failed(anyhow::anyhow!("this pairing is over, start again"))
            })?;
        let payload = self.run_while_waiting(joining.confirmed()).await?;
        let inner = self.inner.clone();
        self.run(async move {
            take_name(&inner)?;
            let (mut joined, mut failed) = (0, 0);
            for invite in &payload.invites {
                match inner.enter(invite).await {
                    Ok(_) => joined += 1,
                    Err(error) => {
                        warn!("[mobile] could not enter a Circle after pairing: {error:#}");
                        failed += 1;
                    }
                }
            }
            inner.listener.circles_changed();
            Ok(Paired {
                joined,
                failed,
                linked: !payload.attestation_chain.is_empty(),
            })
        })
        .await
    }
}
