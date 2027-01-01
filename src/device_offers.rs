//! Bringing the user's own devices into a Circle without a link.
//!
//! `enox link` hands a new device an invite for every Circle at once, but a
//! Circle made or joined afterwards used to need a link pasted on each
//! device. Here one device seals an invite for another of the same user and
//! leaves it in a Circle the two share. The other device finds it there,
//! opens it, and enters the Circle through the path a pasted invite takes.
//!
//! What the other members of that shared Circle can see is an opaque blob,
//! the two device keys and a tag for the Circle, which only someone who
//! already knows the Circle's id can match. The invite itself is sealed to
//! the receiving device's offer key, an X25519 key it publishes in its owner
//! claim, signed by its device key so no member can swap in their own. The
//! offer is signed by the sending device, and the receiver only opens one
//! from a device its roster lists and has not revoked.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use tracing::{info, warn};
use uuid::Uuid;

use crate::control::{Presence, DEVICE_OFFERS_KEY, PRESENCE_KEY};
use crate::daemon::DaemonState;
use crate::identity::{same_key, DeviceIdentity};
use crate::state::AppState;

pub use enoxian_core::device_offers::*;

/// How long an offer stays good. Longer than `enox link`'s day: the device it
/// is for may be a laptop that stays shut for the weekend.
pub const OFFER_TTL: &str = "7d";

const FIRST_LOOK: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(15);

/// How long a daemon waits, after starting, for another device to offer it
/// the personal Circle before it makes one itself.
const PERSONAL_GRACE: Duration = Duration::from_secs(180);

/// How long before the same Circle is offered again to a device that has not
/// taken it, when the offer is gone (dropped by the other device, or
/// expired).
const REOFFER_AFTER: Duration = Duration::from_secs(6 * 3600);

/// How recently a device must have written presence to count as online.
const ONLINE_WITHIN_SECS: i64 = 90;

// ── The personal Circle ──────────────────────────────────────────────────────
//
// Offers travel through a Circle the two devices share. So that there always
// is one, each identity keeps a Circle only its devices are in. `enox link`
// hands it to a new device with every other Circle. A device linked before it
// existed is offered it through any Circle they do share, and two that made
// one each keep the one with the smaller id.

/// Create and start this device's personal `My constellation` Circle right away
/// if it does not already have one and is allowed to link devices. Returns its
/// Circle id when present or newly created.
pub async fn ensure_personal(daemon: &DaemonState) -> Option<String> {
    let device = DeviceIdentity::load().ok()?;
    let user = device.user_pubkey_hex.clone()?;
    if let Some(existing) = personal_circles(&user).into_iter().next() {
        if daemon.get(&existing.circle_id).is_none() {
            if let Err(e) = crate::lifecycle::spawn_circle(existing.clone(), daemon.clone()).await {
                warn!("[offers] could not start the personal Circle: {e}");
            }
        }
        return Some(existing.circle_id);
    }
    let may_link = device
        .standing_entry()
        .is_some_and(|e| e["can_link"] == true);
    if !may_link {
        return None;
    }
    let name = personal_name(&user);
    let id = Uuid::new_v4().to_string();
    let args = crate::cli::InitArgs {
        name: name.clone(),
        ttl: "1h".into(),
        dir: personal_workspace(&name, &id),
        owner: None,
        join_policy: "auto".into(),
    };
    match crate::commands::init::run(args).await {
        Ok(()) => {
            if let Some(mut cfg) = personal_circles(&user).into_iter().next() {
                // Reach the devices the way the Circles they share do: a
                // user on their own relay wants this one on it too.
                if let Some(other) = crate::config::load_all()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|c| !is_personal(&c.circle_name) && !c.iroh_relays.is_empty())
                {
                    cfg.iroh_relays = other.iroh_relays;
                    cfg.rendezvous_addrs = other.rendezvous_addrs;
                    if let Err(e) = crate::config::save(&cfg) {
                        warn!("[offers] could not set the personal Circle's relays: {e}");
                    }
                }
                let circle_id = cfg.circle_id.clone();
                info!("[offers] made the personal Circle for your devices");
                if let Err(e) = crate::lifecycle::spawn_circle(cfg, daemon.clone()).await {
                    warn!("[offers] could not start the personal Circle: {e}");
                }
                return Some(circle_id);
            }
            None
        }
        Err(e) => {
            warn!("[offers] could not make the personal Circle: {e}");
            None
        }
    }
}

/// Make the personal Circle if there is none, leave all but one, and offer it
/// to the user's devices that are not in it.
async fn tend_personal(
    daemon: &DaemonState,
    started: std::time::Instant,
    offered: &mut std::collections::HashMap<(String, String), std::time::Instant>,
) {
    let Ok(device) = DeviceIdentity::load() else {
        return;
    };
    let (Some(user), Some(body)) = (device.user_pubkey_hex.clone(), device.roster_body()) else {
        return;
    };
    let Ok(me) = device.device_pubkey_hex() else {
        return;
    };
    let mut mine = personal_circles(&user);
    for extra in mine.iter().skip(1) {
        info!(
            "[offers] leaving a second personal Circle ({})",
            extra.circle_id
        );
        match crate::api::management::leave_quietly(daemon, &extra.circle_id).await {
            // Its workspace was made here for it and holds nothing of the user's.
            Ok(()) => {
                let root = personal_workspace(&extra.circle_name, "x")
                    .and_then(|p| p.parent().map(|p| p.to_path_buf()));
                let dir = std::path::PathBuf::from(&extra.workspace_dir);
                if root.is_some_and(|root| dir.starts_with(&root) && dir != root) {
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
            Err(e) => warn!("[offers] could not leave a second personal Circle: {e}"),
        }
    }
    mine.truncate(1);

    let Some(personal) = mine.into_iter().next() else {
        // Wait for one of the other devices to offer theirs first.
        if started.elapsed() < PERSONAL_GRACE {
            return;
        }
        let _ = ensure_personal(daemon).await;
        return;
    };

    let Some(state) = daemon.get(&personal.circle_id) else {
        return;
    };
    let standing = device.standing_key();
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        if is_me(&me, standing.as_deref(), key) || !crate::roster::lists_device(&body, key) {
            continue;
        }
        if find_device(&state, &user, key, Some(&body)).is_some() {
            continue;
        }
        let slot = (key.to_string(), personal.circle_id.clone());
        if offered
            .get(&slot)
            .is_some_and(|at| at.elapsed() < REOFFER_AFTER)
        {
            continue;
        }
        let tag = circle_tag(&personal.circle_id);
        let pending = daemon.list().iter().any(|s| {
            read_offers(s)
                .iter()
                .any(|o| o.circle_tag == tag && same_key(&o.to, key) && !o.is_expired(Utc::now()))
        });
        if pending {
            continue;
        }
        match send(daemon, key, &personal.circle_id) {
            Ok(_) => {
                offered.insert(slot, std::time::Instant::now());
            }
            // Shares no Circle yet, or runs an older build: try again later.
            Err(e) => tracing::debug!("[offers] personal Circle not offered yet: {e}"),
        }
    }
}

// ── In the Circles ───────────────────────────────────────────────────────────

fn write_offer(state: &AppState, offer: &Offer) -> bool {
    use yrs::{Map, Transact, WriteTxn};
    let Ok(json) = serde_json::to_string(offer) else {
        return false;
    };
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return false;
    };
    txn.get_or_insert_map(DEVICE_OFFERS_KEY)
        .insert(&mut txn, offer.id.as_str(), json.as_str());
    true
}

fn presences(state: &AppState) -> Vec<Presence> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(PRESENCE_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<Presence>(&s).ok(),
            _ => None,
        })
        .collect()
}

// ── For the API ──────────────────────────────────────────────────────────────

/// The user's devices as this one knows them: the roster, with what the
/// Circles this device is in say about each.
pub fn devices(daemon: &DaemonState) -> Result<Value> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    let Some(body) = device.roster_body() else {
        return Ok(json!({ "devices": [], "circles": circles_json(daemon) }));
    };
    let user = device.user_pubkey_hex.clone().unwrap_or_default();
    let standing = device.standing_key();
    let states = daemon.list();
    let now = Utc::now();
    let mut out = Vec::new();
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        if !crate::roster::lists_device(&body, key) {
            continue;
        }
        let this_device = is_me(&me, standing.as_deref(), key);
        let mut circles = Vec::new();
        let mut reachable = false;
        let mut last_seen: Option<DateTime<Utc>> = None;
        let mut online = false;
        let mut pending = Vec::new();
        for state in &states {
            if this_device {
                circles.push(state.circle_id.clone());
                continue;
            }
            let Some((peer, offer_key)) = find_device(state, &user, key, Some(&body)) else {
                continue;
            };
            circles.push(state.circle_id.clone());
            reachable |= offer_key.is_some();
            for p in presences(state).into_iter().filter(|p| p.peer_id == peer) {
                if last_seen.is_none_or(|seen| p.last_seen > seen) {
                    last_seen = Some(p.last_seen);
                }
                if p.status != crate::control::AgentStatus::Offline
                    && (now - p.last_seen).num_seconds() < ONLINE_WITHIN_SECS
                {
                    online = true;
                }
            }
            for offer in read_offers(state) {
                if same_key(&offer.to, key) && same_key(&offer.from, &me) && !offer.is_expired(now)
                {
                    pending.push(offer.circle_tag);
                }
            }
        }
        // Tags back to the Circles this device knows.
        let mut pending_circles: Vec<String> = states
            .iter()
            .filter(|s| pending.contains(&circle_tag(&s.circle_id)))
            .map(|s| s.circle_id.clone())
            .filter(|id| !circles.contains(id))
            .collect();
        pending_circles.sort();
        pending_circles.dedup();
        out.push(json!({
            "device_key": key,
            "fingerprint": suzent_identity::fingerprint(key).unwrap_or_default(),
            "name": entry["name"],
            "preset": entry["preset"],
            "can_link": entry["can_link"] == true,
            "this_device": this_device,
            "online": this_device || online,
            "last_seen": if this_device { Some(now) } else { last_seen },
            "circles": circles,
            "pending_circles": pending_circles,
            // It shares a Circle with this device and can open an offer.
            "reachable": !this_device && reachable,
        }));
    }
    Ok(json!({ "devices": out, "circles": circles_json(daemon) }))
}

fn circles_json(daemon: &DaemonState) -> Value {
    Value::Array(
        daemon
            .list()
            .iter()
            .map(|s| json!({ "id": s.circle_id, "name": s.circle_name, "personal": is_personal(&s.circle_name) }))
            .collect(),
    )
}

/// Offer `circle_id` to the user's device `to`. Answers in how many shared
/// Circles the offer was left.
pub fn send(daemon: &DaemonState, to: &str, circle_id: &str) -> Result<usize> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    if is_me(&me, device.standing_key().as_deref(), to) {
        bail!("this device is already here");
    }
    if !roster_lists(&device, to) {
        bail!("that device is not one of yours");
    }
    let user = device
        .user_pubkey_hex
        .clone()
        .context("this device has no user identity")?;
    let circle = crate::config::load(circle_id).context("this device is not in that Circle")?;
    let states = daemon.list();
    let roster = device.roster_body();
    let shared: Vec<(&AppState, OfferPublic)> = states
        .iter()
        .filter_map(|s| {
            let (_, key) = find_device(s, &user, to, roster.as_ref())?;
            key.map(|k| (s, k))
        })
        .collect();
    if states
        .iter()
        .find(|s| s.circle_id == circle.circle_id)
        .is_some_and(|s| find_device(s, &user, to, roster.as_ref()).is_some())
    {
        bail!("that device is already in this Circle");
    }
    let Some((_, offer_key)) = shared.first() else {
        bail!(
            "that device shares no Circle with this one, or runs an older enoxian — \
             send it an invite link instead"
        );
    };
    // One key per device, so the first verified one serves for every copy.
    let ttl = crate::invite::parse_ttl(OFFER_TTL)?;
    let uri = crate::commands::link::mint_invite(&circle, OFFER_TTL)?;
    let offer = Offer::seal(
        &device,
        to,
        offer_key,
        &circle.circle_id,
        &uri,
        Utc::now() + ttl,
    )?;
    let mut left = 0;
    for (state, _) in &shared {
        if write_offer(state, &offer) {
            left += 1;
        }
    }
    if left == 0 {
        bail!("the shared Circles are busy — try again in a moment");
    }
    info!(
        "[offers] offered '{}' to {} through {left} Circle(s)",
        circle.circle_name,
        suzent_identity::fingerprint(to).unwrap_or_default()
    );
    Ok(left)
}

/// Take back what this device offered `to` for `circle_id`.
pub fn cancel(daemon: &DaemonState, to: &str, circle_id: &str) -> Result<usize> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    let tag = circle_tag(circle_id);
    let mut removed = 0;
    for state in daemon.list() {
        let ids: Vec<String> = read_offers(&state)
            .into_iter()
            .filter(|o| same_key(&o.to, to) && same_key(&o.from, &me) && o.circle_tag == tag)
            .map(|o| o.id)
            .collect();
        removed += ids.len();
        remove_offers(&state, &ids);
    }
    Ok(removed)
}

// ── Taking offers ────────────────────────────────────────────────────────────

/// Enter the Circles other devices of the user offered this one.
async fn take_offers(daemon: &DaemonState) {
    let circles = crate::lifecycle::circles(daemon);
    enoxian_core::device_offers::take(&circles, |uri, payload| async move {
        let name = payload.circle_name.clone().unwrap_or_default();
        let args = crate::cli::EnterArgs {
            target: uri,
            secret: None,
            dir: personal_workspace(&name, &payload.circle_id),
            peer: None,
            rendezvous: None,
            owner: None,
        };
        let client = reqwest::Client::new();
        crate::api::management::enter_and_start(daemon, args, Some(payload.circle_id), &client)
            .await
            .map(|_| ())
    })
    .await;
}

/// Look for offers in every Circle now and then.
pub fn spawn(daemon: DaemonState) {
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let mut offered = std::collections::HashMap::new();
        let mut wait = FIRST_LOOK;
        loop {
            tokio::select! {
                _ = daemon.shutdown_token.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = INTERVAL;
            take_offers(&daemon).await;
            tend_personal(&daemon, started, &mut offered).await;
        }
    });
}
