//! `enoxian-core` for the phone apps: what a chat screen needs, as plain
//! records and blocking or async calls, exported to Kotlin and Swift by UniFFI.
//!
//! The app opens one [`Enoxian`] for as long as its process lives. It runs every
//! Circle this device is in, tells the app's [`Listener`] when something changed,
//! and the app asks for what it shows again. No protocol, identity or storage
//! logic belongs in the apps themselves.

#[cfg(target_os = "android")]
mod android;
mod circles;
mod pairing;

pub use circles::{Agent, Channel, Circle, Member, Message, Standing};
pub use pairing::{Paired, Pairing};

use std::{future::Future, path::PathBuf, sync::Arc, time::Duration};

use dashmap::DashMap;
use enoxian_core::{
    circle,
    config::{self, CircleConfig},
    crypto, device_offers, enter,
    identity::DeviceIdentity,
    roster_sync,
    state::CircleState,
};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

uniffi::setup_scaffolding!();

/// How often to start Circles that are not running and look for ones offered by
/// the user's other devices.
const SWEEP: Duration = Duration::from_secs(15);

/// Something the app asked for did not work. The message is for the user.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CoreError {
    /// Syncing holds the Circle's state; ask again.
    #[error("busy, try again")]
    Busy,
    #[error("{0:#}")]
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for CoreError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed(error)
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

/// Told when to read again. Called from the core's own threads.
#[uniffi::export(with_foreign)]
pub trait Listener: Send + Sync {
    /// Messages, channels, members or the standing of this Circle changed.
    fn circle_changed(&self, circle_id: String);
    /// A Circle was added or removed, or this device's identity changed.
    fn circles_changed(&self);
}

/// Who this device is.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Identity {
    /// The user's name, once one is set or came with pairing.
    pub user_name: Option<String>,
    pub device_name: String,
    /// Whether the user's other devices vouch for this one.
    pub linked: bool,
    /// The user's key in short, to compare with other devices. Only when linked.
    pub fingerprint: Option<String>,
}

struct Running {
    state: CircleState,
    token: CancellationToken,
}

pub(crate) struct Inner {
    running: DashMap<String, Running>,
    /// Held while a Circle starts, so two sweeps cannot start it twice.
    starting: tokio::sync::Mutex<()>,
    listener: Arc<dyn Listener>,
    shutdown: CancellationToken,
}

#[derive(uniffi::Object)]
pub struct Enoxian {
    pub(crate) inner: Arc<Inner>,
    runtime: tokio::runtime::Runtime,
}

/// Names travel in mentions (`@user/device/agent`), where only letters, digits,
/// `-` and `_` may stand.
fn mentionable(raw: &str) -> String {
    let dashed: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    dashed
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

impl Inner {
    pub(crate) fn states(&self) -> Vec<CircleState> {
        self.running.iter().map(|r| r.state.clone()).collect()
    }

    pub(crate) fn state(&self, circle_id: &str) -> Result<CircleState> {
        self.running
            .get(circle_id)
            .map(|r| r.state.clone())
            .ok_or_else(|| CoreError::Failed(anyhow::anyhow!("this Circle is not running yet")))
    }

    async fn start(self: &Arc<Self>, config: &CircleConfig) -> anyhow::Result<()> {
        let _one_at_a_time = self.starting.lock().await;
        // Left while this waited, or started by someone else.
        if self.running.contains_key(&config.circle_id) || config::load(&config.circle_id).is_err()
        {
            return Ok(());
        }
        let keypair = crypto::keypair_from_hex(&config.keypair_proto_hex)?;
        let token = self.shutdown.child_token();
        let state = circle::open(config, &keypair).await?;
        self.relay_events(&state, &token);
        circle::join(&state, config, &keypair, &[], &token).await?;
        circle::connect(&state, config, &keypair, &token).await?;
        info!("[mobile] started {}", config.circle_id);
        self.running
            .insert(config.circle_id.clone(), Running { state, token });
        self.listener.circles_changed();
        Ok(())
    }

    /// Pass the Circle's events on, many at a time as one.
    fn relay_events(self: &Arc<Self>, state: &CircleState, token: &CancellationToken) {
        let mut events = state.events.subscribe();
        let (id, token, listener) = (
            state.circle_id.clone(),
            token.clone(),
            self.listener.clone(),
        );
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = token.cancelled() => return,
                    event = events.recv() => match event {
                        Ok(_) | Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => return,
                    },
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                while !matches!(
                    events.try_recv(),
                    Err(tokio::sync::broadcast::error::TryRecvError::Empty
                        | tokio::sync::broadcast::error::TryRecvError::Closed)
                ) {}
                listener.circle_changed(id.clone());
            }
        });
    }

    /// Take an invite and start its Circle. Restarts one that is already
    /// running, since the invite may have refreshed how it connects.
    pub(crate) async fn enter(self: &Arc<Self>, invite: &str) -> anyhow::Result<String> {
        let config = enter::without_files(invite).await?;
        if let Some((_, old)) = self.running.remove(&config.circle_id) {
            old.token.cancel();
            settle(&old.state).await;
        }
        self.start(&config).await?;
        Ok(config.circle_id)
    }

    async fn sweep(self: &Arc<Self>) {
        for config in config::load_all().unwrap_or_default() {
            if self.running.contains_key(&config.circle_id) {
                continue;
            }
            if let Err(error) = self.start(&config).await {
                warn!("[mobile] could not start {}: {error:#}", config.circle_id);
            }
        }
        let states = self.states();
        device_offers::take(&states, |uri, _| async move {
            self.enter(&uri).await.map(|_| ())
        })
        .await;
    }
}

/// Wait for a stopped Circle's tasks to exit, so the next start reads what they
/// saved. `state` and the caller's copy are the last ones then.
async fn settle(state: &CircleState) {
    for _ in 0..100 {
        if Arc::strong_count(&state.control) <= 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

impl Enoxian {
    /// Run on the core's own runtime, whatever thread the app calls from. The
    /// work goes on to its end if the app stops waiting.
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> Result<T> {
        match self.runtime.spawn(work).await {
            Ok(result) => result.map_err(CoreError::from),
            Err(error) => Err(CoreError::Failed(error.into())),
        }
    }

    /// As [`Self::run`], but the work ends where it is when the app stops
    /// waiting: the user cancelled.
    pub(crate) async fn run_while_waiting<T: Send + 'static>(
        &self,
        work: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) -> Result<T> {
        let stop = CancellationToken::new();
        let _stop_when_dropped = stop.clone().drop_guard();
        self.run(async move {
            tokio::select! {
                biased;
                _ = stop.cancelled() => Err(anyhow::anyhow!("cancelled")),
                result = work => result,
            }
        })
        .await
    }
}

#[uniffi::export]
impl Enoxian {
    /// Start, keeping everything under `folder`. `device_name` names this device
    /// to others the first time.
    #[uniffi::constructor]
    pub fn open(
        folder: String,
        device_name: String,
        listener: Arc<dyn Listener>,
    ) -> Result<Arc<Self>> {
        config::set_enoxian_dir(PathBuf::from(folder))?;
        let label = Some(mentionable(&device_name)).filter(|name| !name.is_empty());
        DeviceIdentity::load_or_generate(Some(label.unwrap_or_else(|| "phone".into())))?;

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(anyhow::Error::from)?;
        let inner = Arc::new(Inner {
            running: DashMap::new(),
            starting: tokio::sync::Mutex::new(()),
            listener,
            shutdown: CancellationToken::new(),
        });
        {
            let _in_runtime = runtime.enter();
            let circles = inner.clone();
            roster_sync::spawn(move || circles.states(), inner.shutdown.clone());
        }
        let sweeper = inner.clone();
        runtime.spawn(async move {
            let mut ticks = tokio::time::interval(SWEEP);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = sweeper.shutdown.cancelled() => return,
                    _ = ticks.tick() => sweeper.sweep().await,
                }
            }
        });
        Ok(Arc::new(Self { inner, runtime }))
    }

    pub fn identity(&self) -> Result<Identity> {
        let device = DeviceIdentity::load()?;
        let linked = device.attestation_is_valid();
        Ok(Identity {
            linked,
            fingerprint: device
                .user_pubkey_hex
                .as_deref()
                .filter(|_| linked)
                .and_then(|key| suzent_identity::fingerprint(key).ok()),
            user_name: device.user_handle,
            device_name: device.device_label,
        })
    }

    /// Name the user, for a device that joins Circles without being paired. A
    /// paired device has the name its identity came with.
    pub fn set_user_name(&self, name: String) -> Result<()> {
        let name = mentionable(&name);
        if name.is_empty() {
            return Err(anyhow::anyhow!("enter a name").into());
        }
        let mut device = DeviceIdentity::load()?;
        if device.claimed_user_pubkey().is_some() {
            return Err(anyhow::anyhow!("this device's name comes from your identity").into());
        }
        device.set_user_handle(name);
        device.save()?;
        Ok(())
    }

    /// Join the Circle an `enoxian://` link is for, and answer its id. The
    /// Circle may still have to let this device in.
    pub async fn join(&self, invite: String) -> Result<String> {
        let inner = self.inner.clone();
        self.run(async move { inner.enter(&invite).await }).await
    }

    /// Leave a Circle and delete what this device keeps of it.
    pub async fn leave(&self, circle_id: String) -> Result<()> {
        let inner = self.inner.clone();
        self.run(async move {
            let state = inner.running.get(&circle_id).map(|r| r.state.clone());
            circles::hand_over_admin(&circle_id, state.as_ref()).await?;
            circle::forget(&circle_id, state, || {
                if let Some((_, old)) = inner.running.remove(&circle_id) {
                    old.token.cancel();
                }
            })
            .await?;
            inner.listener.circles_changed();
            Ok(())
        })
        .await
    }

    /// The app came to the front or the phone changed networks: connect again
    /// now.
    pub fn reconnect(&self) {
        for state in self.inner.states() {
            if let Some(net) = state.net() {
                self.runtime.spawn(net.reconnect());
            }
        }
    }

    /// The app went to the background, where the system may end it without
    /// notice: write everything down.
    pub async fn save(&self) -> Result<()> {
        let states = self.inner.states();
        self.run(async move {
            for state in states {
                circle::save_control(&state, &state.circle_dir).await?;
            }
            Ok(())
        })
        .await
    }
}

impl Drop for Enoxian {
    fn drop(&mut self) {
        self.inner.shutdown.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::mentionable;

    #[test]
    fn names_fit_in_a_mention() {
        assert_eq!(mentionable(" Pixel 8 Pro "), "Pixel-8-Pro");
        assert_eq!(mentionable("Suzy's (work) phone"), "Suzy-s-work-phone");
        assert_eq!(mentionable("小明"), "小明");
        assert_eq!(mentionable(" - "), "");
    }
}
