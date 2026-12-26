//! Devices this device has seen sign with ML-DSA.
//!
//! Once a version 2 roster lists a device's ML-DSA key, its signatures could
//! all be required to carry an ML-DSA half. That would refuse every device of
//! the identity still running an enoxian from before post-quantum signatures,
//! so the requirement is sticky instead: a device is held to it from the first
//! time this device sees it present a valid ML-DSA signature. A device that has
//! upgraded cannot be downgraded by stripping its signature; one that has not
//! upgraded yet is still recognised.
//!
//! Kept in `pq_devices.json` in the enoxian directory, so a restart does not
//! forget it.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

const FILE: &str = "pq_devices.json";

fn seen() -> &'static Mutex<HashSet<String>> {
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(load()))
}

fn canonical(device_key: &str) -> Option<String> {
    suzent_identity::keys::canonical(device_key).ok()
}

fn load() -> HashSet<String> {
    if cfg!(any(test, feature = "test-support")) {
        return HashSet::new();
    }
    crate::config::enoxian_dir()
        .ok()
        .and_then(|dir| std::fs::read(dir.join(FILE)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(keys: &HashSet<String>) {
    if cfg!(any(test, feature = "test-support")) {
        return;
    }
    let Ok(dir) = crate::config::enoxian_dir() else {
        return;
    };
    let mut sorted: Vec<_> = keys.iter().collect();
    sorted.sort();
    if let Ok(bytes) = serde_json::to_vec(&sorted) {
        let tmp = dir.join(format!("{FILE}.tmp"));
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(FILE));
        }
    }
}

/// Whether `device_key` has presented a valid ML-DSA signature before, so a
/// signature from it without one is refused.
pub fn required(device_key: &str) -> bool {
    let Some(key) = canonical(device_key) else {
        return false;
    };
    seen().lock().map(|s| s.contains(&key)).unwrap_or(true)
}

/// Record that `device_key` presented a valid ML-DSA signature.
pub fn mark(device_key: &str) {
    let Some(key) = canonical(device_key) else {
        return;
    };
    if let Ok(mut set) = seen().lock() {
        if set.insert(key) {
            save(&set);
        }
    }
}

/// Check `pq_sig` from `device_key` against its listed ML-DSA key `pq_key`
/// under the sticky rule: a present signature must verify (and makes the
/// requirement stick); an absent one is accepted only from a device that has
/// never presented one.
pub fn check(device_key: &str, pq_sig: Option<&str>, verify: impl FnOnce(&str) -> bool) -> bool {
    match pq_sig {
        Some(sig) => {
            let ok = verify(sig);
            if ok {
                mark(device_key);
            }
            ok
        }
        None => !required(device_key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_requirement_sticks_after_the_first_valid_signature() {
        let key = crate::identity::DeviceIdentity::generate("d".into())
            .device_pubkey_hex()
            .unwrap();
        assert!(check(&key, None, |_| unreachable!()), "not seen yet");
        assert!(!check(&key, Some("bad"), |_| false), "a bad one is refused");
        assert!(
            check(&key, None, |_| unreachable!()),
            "a bad one does not stick"
        );
        assert!(check(&key, Some("good"), |_| true));
        assert!(
            !check(&key, None, |_| unreachable!()),
            "stripped after upgrading"
        );
    }
}
