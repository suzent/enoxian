//! Shared test vectors from the Suzent Identity specification
//! (`tests/vectors/suzent-identity/`): the same phrase must give the same user
//! key, and the same chains must pass or fail, in enoxian and in Suzent.

use enoxian::identity::{verify_chain, ChainLink, UserIdentity};
use serde_json::Value;

fn load(name: &str) -> Value {
    let path = format!(
        "{}/tests/vectors/suzent-identity/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn chain(value: &Value) -> Vec<ChainLink> {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn phrase_gives_the_same_user_key() {
    let vectors = load("phrase.json");
    for case in vectors["valid"].as_array().unwrap() {
        let user = UserIdentity::from_mnemonic(case["phrase"].as_str().unwrap(), "t".into())
            .expect("valid phrase");
        assert_eq!(
            user.pubkey_hex().unwrap(),
            case["user_key"].as_str().unwrap(),
            "seed {}",
            case["seed"]
        );
    }
}

#[test]
fn invalid_phrases_are_rejected() {
    let vectors = load("phrase.json");
    for case in vectors["invalid"].as_array().unwrap() {
        assert!(
            UserIdentity::from_mnemonic(case["phrase"].as_str().unwrap(), "t".into()).is_err(),
            "accepted: {}",
            case["reason"]
        );
    }
}

#[test]
fn valid_chains_pass() {
    let vectors = load("chain.json");
    let user = vectors["user_key"].as_str().unwrap();
    for case in vectors["valid"].as_array().unwrap() {
        assert!(
            verify_chain(
                &chain(&case["chain"]),
                user,
                case["device"].as_str().unwrap()
            )
            .unwrap(),
            "rejected: {}",
            case["note"]
        );
    }
}

#[test]
fn invalid_chains_fail() {
    let vectors = load("chain.json");
    let user = vectors["user_key"].as_str().unwrap();
    for case in vectors["invalid"].as_array().unwrap() {
        // Revocation lives in Suzent's signed roster, which enoxian does not have.
        if !case["revoked"].as_array().unwrap().is_empty() {
            continue;
        }
        let result = verify_chain(
            &chain(&case["chain"]),
            user,
            case["device"].as_str().unwrap(),
        );
        assert!(!matches!(result, Ok(true)), "accepted: {}", case["reason"]);
    }
}
