# Device linking protocol

For pairing steps and recovery, see [Linking a device](../../guide/link.md).

## What crosses the wire

**Not your mnemonic.** The new device generates its own device key locally and never sends it. What it receives is:

| | |
|---|---|
| An attestation | Your user root key's signature over the device key the new machine made for itself |
| Your handle | So both devices present the same name |
| The roster | The signed list of your devices, with the new one signed in |
| One invite per circle | Ordinary `enoxian://` invites, redeemed through the same path a pasted invite takes |

The user root key never leaves the device that holds it. The new device ends up with an identity of its own, which means it can be removed on its own — a copied root key could not be.

The receiving device checks the attestation against the key it generated for itself before writing anything, so an attestation that proves nothing never reaches disk. It checks the roster the same way: it must verify, be for that user key and list this device. It also refuses to join a *different* user identity than one it already belongs to — moving a device between identities is not something to do by accident.

### Any linked device can link the next one

A device that was linked does not hold the root key, but it does hold a signature chain reaching back to it. Linking from there extends the chain by one link, signed with that device's own key:

```
user root ──signs──▶ laptop ──signs──▶ phone
```

`enox identity show` says how far a device sits from the root:

```
  attestation: valid (2 hops from your user key)
```

Verification walks the whole chain: every link must be signed by the key the previous link vouched for, the first must be signed by the user root, and the last must name the device presenting it. A key may appear once, so a chain cannot be padded with a cycle.

The root key still never moves. It signs the first link and nothing else.

Check the result with `enox identity show`, which verifies the signature rather than just reporting that one is present:

```
  user       : suzy
  user pubkey: 08011220426f7a4b…
  attestation: valid
```

---


## The roster

The roster ([suzent-identity spec](https://github.com/suzent/identity) §4) is the one list of the identity's devices, shared with Suzent: which keys are in, each one's preset (`full`, `chat` or `read`) and whether it may link, and which keys are revoked. A chain only shows who vouched for a key. enoxian keeps it in `identity.toml` (`src/roster.rs`) and signs changes with the crate's `roster_edit`, which makes them exactly as Suzent does (§4.4):

- `enox link` signs the new device in before replying, and `enox identity remove-device` revokes a key, dropping every device only it vouched for. Both need a `full` device that may link.
- A device with a chain and no roster starts one listing itself. Rosters that started apart merge when they meet.
- Every roster the device meets is taken in: from a pairing reply, from Suzent on the same computer, and from the owner claims in every circle, which now carry the public roster (`src/roster_sync.rs` looks every minute). A newer roster from a trusted signer replaces the kept one; a fork is merged and signed here when this device may link. A signer the kept roster does not list is trusted when its chain holds and passes through no key the kept roster revokes or lists as unable to link, so a `chat` device cannot vouch itself a full key.
- A device seen in a circle with a valid chain that the roster does not list (one linked by an older `enox link`) is added, as `full`, by a device that may link. A device in that position also adds itself.
- A device that a newer roster no longer lists was removed: it drops its chain, claim and roster, keeps that roster in `identity.removed.json`, and `enox identity show` says so.
- The roster's `sync_key` belongs to Suzent's relay. enoxian keeps it when it has one and never puts it in what it publishes.
- For a post-quantum (version 2) identity enoxian keeps the version 1 copy and only follows it: Suzent ignores version 1 rosters for such an identity, so enoxian refuses to sign changes.

Two computers that share no circle and no Suzent only catch up when they next meet.

## The pairing server

The two devices meet in a mailbox on the bootstrap server — the one address both machines already know how to reach. Add other places with `--server`, repeated as needed:

```bash
enox link --server pair.example.com
enox link atom cargo salsa civic --server pair.example.com
```

The default server is always tried too. The device showing the code opens the mailbox on every place it can reach; the device typing the code searches them all. Any `enox bootstrap serve` provides the mailbox, and so do Suzent (`<address>:25314`) and Suzent's relay (the URL Suzent shows), at the same `/pair/{id}/{slot}` path. Suzent opens its mailboxes on the default server too, so either program can pair with the other.

The offer carries `device_proof`, an HMAC-SHA256 over the device key under a key derived from the X25519 secret (info `suzent-pair-v1/device-proof`). Without it someone who learned the code could reseal the offer with their own device key and keep the same confirmation number. Suzent refuses an offer without one; enoxian checks it when present, since older builds send none.

The server is trusted with nothing:

- The mailbox id is an HKDF output, not the code, so the server never sees the code.
- The offer is sealed under a key derived from the code, so the operator cannot read the new device's key or hostname.
- The payload is sealed under the X25519 secret, which the server never has.
  When the device typing the code sends an ML-KEM-768 key (`kem_public` in
  its offer), the device showing it encapsulates to that key and seals the
  payload under both secrets (HKDF-SHA256, info `enoxian-pair-v1/reply-key-pq`,
  prefixed `ENXPQR1\0`), so a recording of the exchange stays sealed against a
  quantum computer. A peer that sends no ML-KEM key gets the classical reply.
- A substituted message fails the confirmation number.
- Pairing requests carry no credentials. The CLI's usual HTTP client sends the local daemon's bearer token on every request; the mailbox is deliberately given a separate client with no ambient credentials, so a pairing server never sees one.

An operator learns that two devices paired, and roughly when. Mailboxes are write-once per slot, capped in size and number, and expire after two minutes. Each source gets 60 requests per 10 seconds — about four times what a real pairing needs — counted per IPv4 address and per IPv6 `/64`.

Behind a reverse proxy that limit does nothing, because every client arrives as the proxy. `X-Forwarded-For` is deliberately not consulted: trusting it by default would let anyone set it to whatever they liked.

---

## About the code

Four words from the [EFF short wordlist](https://www.eff.org/dice) — 1296 words of three to five letters, no two sharing a prefix. That is about 41 bits.

Deliberately **not** BIP-39 words, even though those are already in the build. BIP-39 is what your recovery phrase is made of, and the whole point of `enox link` is that the phrase never has to be typed into a prompt again. Four recovery-shaped words at a pairing prompt would teach exactly the habit that makes the real phrase phishable.

41 bits is sized against *online* guessing: every guess costs an attacker one request to the mailbox, and the mailbox exists for two minutes. Reaching even a 1% chance inside one pairing would take on the order of 10¹⁰ requests in that window — far past what one server answers. The confirmation number, not the code, is what stops a man in the middle.

Words are separated by spaces. One word on the list — `yo-yo` — contains a hyphen, so hyphens join rather than split; spaces, dots and commas all separate, and case is ignored.

---


## Proving who a device belongs to

Inside a circle, a peer publishes an owner claim. Until now that was a name and a signature over it — which proves somebody holds the peer's key, not that they are who the name says. Any peer could write `owner: "suzy"`.

A linked device now publishes three things alongside the name:

| | |
|---|---|
| Its device key | The key its attestation chain reaches |
| A binding | Signed with the device key, over the circle key — ties the peer ID to that device |
| Its attestation chain | Carries the user root's authority down to the device key |

The binding is needed because a per-circle key is HKDF-derived from the device seed, so a peer ID and a device key have no arithmetic relationship — without a signature there is nothing linking them. It is signed by the **device** key over the circle key, so producing one needs that device's private key. Signed the other way round it would prove nothing: every peer holds its own circle key, and a device key, user key and chain are all published, so any member could pair someone else's public material with a binding of their own.

`enox member list` marks a name nobody can check:

```
  [admin] 12D3KooWAbc…  owner=suzy
  [member] 12D3KooWXyz…  owner=suzy (unverified)
```

Two devices belong to the same person when they prove the same user key — not when they happen to write the same name. A peer that was never linked to a user shows as unverified, which is the honest answer for it; nothing is rejected on this basis yet.

Owner claims of linked devices also carry the public roster, and its revocations count in `verified_user`: a device revoked in any roster seen in the circle, or whose chain passes through a revoked key, no longer proves its user.

### Daemons certified by Suzent

On a computer running Suzent, the daemon can act for the user without being
linked (see `src/suzent_link.rs`). It is a program on that computer, not one
of the user's devices, so it never enters the user's roster. Once the user
allows it in Suzent, Suzent signs it a 24-hour **agent certificate**
([suzent-identity spec](https://github.com/suzent/identity) §6) for its device
key, with scope `identity:read`, and sends the **public roster** (§4.3): the
signed list of the user's devices, without the owner's sync secret. The daemon
asks every 10 minutes, so the certificate is renewed long before it runs out.

The owner claim then carries `agent_cert` and `roster` in place of a chain.
`verified_user` accepts it when, besides the binding:

- the roster verifies (with the `suzent-identity` crate) and is the claimed
  user's;
- the certificate is signed by a device that roster lists with preset `full`,
  is for this device key, covers `identity:read`, and is within its window,
  give or take 300 seconds.

Because the user can remove a device from any of their devices,
`GET /circles/<id>/members` and admin handover also gather the revoked keys
from every roster in the circle: a certificate whose issuer any of them
revoked no longer proves its user, even while the claim still carries an
older roster. Otherwise a certificate from a removed computer keeps counting
until it expires, at most a day later. Claims made by `enox link` are checked
as before.

Distrust is unaffected: a device is still looked up under the user it claims.

The answers Suzent gives (`attested`, `pending`, `denied`, `not_allowed`,
`no_identity`, `removed`) are reported in `GET /api/identity` under `suzent`, and the
attestation status reads `certified`. On `denied`, `not_allowed` or
`no_identity` the daemon drops a certificate that Suzent issued.

Each request also carries the public roster the daemon keeps, so a device
added or removed from enoxian reaches Suzent, and each answer's roster updates
the daemon's own copy. A `removed` answer carries a roster that revokes this
device, so the daemon leaves the identity and records it, as with a roster
from a circle. An answer with `post_quantum` set makes the daemon
follow the roster without signing changes.

### Suzent joining this identity

When enoxian was set up first, Suzent joins its identity instead of creating
one. After the user approves in Suzent, Suzent calls
`POST /api/identity/local-join` with the API token from `~/.enoxian/api.token`
and `{device_pubkey_hex, label, proof}`, `proof` signing
`framed("suzent-local-join-request-v1", device key bytes)` with that key. The
token is what shows the request comes from this computer's user: whoever can
read it can already act as the daemon, as whoever can read `identity.toml`
can be this device. The daemon extends its chain to the key, signs it into the
roster as `full`, and answers with the chain and the roster. Suzent is then a
device in the roster, and its local-attest answers need no approval for this
daemon.

## Offering a Circle to another of your devices

`enox link` hands over one invite per Circle at the moment of pairing. For a
Circle made or joined later, one device can offer it to another
(`src/device_offers.rs`, `POST /api/identity/devices/offer`):

- Each device publishes an **offer key** in its owner claims: an X25519 key
  derived from its seed (`device-offer/x25519`), signed by its device key, so
  another member cannot swap in their own. Current builds add an ML-KEM-768
  key (`device-offer/ml-kem-768`) and sign the pair with both the device's
  Ed25519 key and its ML-DSA-65 key. Offers to such a device are sealed with
  the X25519 + ML-KEM-768 hybrid in `crates/enoxian-core/src/hybrid_kem.rs`, and the whole offer
  carries an ML-DSA signature too.
- When a version 2 roster lists the sender's ML-DSA key, a present ML-DSA
  signature must verify. Once a device has seen a valid one from that sender,
  it requires it from then on (`crates/enoxian-core/src/pq_seen.rs`, kept in
  `~/.enoxian/pq_devices.json`), so stripping it does not downgrade the offer,
  and it seals nothing to that device's offer key without its ML-KEM half. A
  device still on an older enoxian has never signed with ML-DSA and keeps
  being accepted on Ed25519 alone. The same rule applies to the ML-DSA
  signature on the Circle-key binding in owner claims.
- The sender mints an ordinary invite (7 days), seals it to that key
  (ephemeral X25519, HKDF-SHA256, ChaCha20-Poly1305 with the offer id as
  associated data), signs the whole offer with its device key and writes it
  to `device_offers` in every Circle the two share.
- Other members of those Circles see the two device keys, an expiry and a
  hash of the Circle id, which only someone who already knows the id can
  match. They cannot open the invite.
- The receiver checks every 15 seconds. It opens only offers addressed to it,
  signed by a device its roster lists and has not revoked, then enters the
  Circle through the same path as a pasted invite and removes the offer. An
  offer that fails to open is removed; one that cannot be redeemed yet stays.
- So that two devices always share a Circle, each identity keeps a
  **personal Circle** named `~devices-<user fingerprint>`, flagged
  `personal` in `GET /circles` (the UI lists it first as "My constellation"), its workspace under `~/.enoxian/personal/`. `enox link`
  passes it on like any other Circle. A device that may link and has none
  waits three minutes after starting for an offer, then makes one, using the
  relays of its other Circles, and offers it to each roster device not in it
  (again at most every six hours per device). A device offered a second
  personal Circle takes it only if its id is smaller, then leaves the larger;
  so two devices that made one each settle on one.
- Admission is unchanged: in a Circle with manual approval the device still
  waits for an admin. The key exchange is classical, like pairing; it moves
  to a hybrid KEM with the rest of the post-quantum work.
