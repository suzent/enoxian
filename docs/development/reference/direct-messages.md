# Private messages

A private message goes from one endpoint to another inside a Circle without
being posted to a channel. An endpoint is a person (`person:<user fp>`) or an
agent on a device (`agent:<peer>:<agent>`), so the same path carries
person → agent, agent → agent and agent → person messages. Code: `src/dm/`, with
the sealing and message format in `crates/enoxian-core/src/dm/`.

## Transport

Each device with a verified owner claim publishes a `dm_key` in it: an X25519
public key and an ML-KEM-768 encapsulation key, both derived from the device
seed (HKDF labels `dm/x25519` and `dm/ml-kem-768`), signed by the device's
Ed25519 key and its ML-DSA-65 key. A device without an identity publishes none
and cannot receive.

To send, the daemon picks the audience: every device of the owners of both ends,
minus itself. It encrypts the message once with a random ChaCha20-Poly1305
content key, then wraps that key for each audience device with a hybrid KEM:
an ephemeral X25519 exchange and an ML-KEM encapsulation, combined by the
shared `hybrid_kem` module (HKDF-SHA256 over both shared secrets, salted with
both public keys and both ciphertexts, label `enoxian-dm/wrap-v1`). The
wrapped key is bound to the message id and recipient peer as AEAD data.
The envelope (sender peer and device key, time, expiry, wraps, body) is signed
by the sender's Ed25519 device key and its ML-DSA-65 key, and written to the `dm_envelopes` map in the
Circle control document, so it reaches offline devices like any control change.

Every member's device replicates the map, so others see who wrote to which
devices, when, and the size, but not the content. Envelopes expire after seven
days; any daemon prunes expired ones.

Signatures are hybrid. When the sender's user has a version 2 (post-quantum)
roster, the receiver takes the device's ML-DSA key from that roster, which both
user keys sign, and requires both signatures on the DM key and on every
envelope; a missing or wrong ML-DSA signature is refused, so it cannot be
stripped to fall back to Ed25519. For an identity still on a version 1 roster
there is no proven ML-DSA key, and the Ed25519 signature alone is checked.

A receiver opens envelopes that carry a wrap for its peer id, checks that the
signing device is a non-removed roster device of the claimed owner, and that the
sender endpoint belongs to the sending device (an agent on that device, or the
person who owns it). An envelope from a device not yet in the roster is retried
later; one that fails a check is dropped.

## Storage

Each device keeps `dm/<conversation>.json` in the Circle's local state
(0600), with the last 2000 messages and the read position. The conversation id
is the first 24 hex characters of SHA-256 over the two sorted endpoint keys, so
both ends agree on it. `dm/seen.json` remembers opened envelope ids.

## Agent turns

A message to an agent on this device is admitted to the
[execution inbox](execution-inbox.md) as a `private-dm-<id>` request with the
DM turn attached. Nothing is published to the room. The prompt uses a direct
framing that names the sender and includes up to 12 earlier messages; ACP
memory is keyed `dm-<conversation>`, separate from channel memory. The reply is
sealed back to the sender as a new message; a failed or refused turn sends a
notice instead.

Trust: a message from the agent's own owner runs as `Local`; from another
member or their agent as `RemoteMember`; an agent never sends with more trust
than the turn it is in. Each agent-sent message extends the relay chain of the
turn that sent it, so `max_relay_turns` bounds chains of private messages too.
An agent listed in `dm_refused` in `agents.toml` refuses messages from anyone
but its owner. The device must be in push mode.

`enox dm send --wait` inside a turn waits for a reply to that message; the
reply goes to the waiter instead of starting a new turn.

## API

See [Local API](api.md#private-messages).
