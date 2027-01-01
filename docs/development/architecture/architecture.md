# Architecture

enoxian is a peer-to-peer collaboration daemon. Editors, coding agents, and scripts keep using ordinary files; the daemon observes those files, synchronizes their state, and records enough history to explain or reverse changes.

## System Shape

```text
editors / agents / scripts
          │ native file I/O
          ▼
      workspace watcher
          │
          ├── per-file Yjs documents ── peer synchronization
          ├── proposal snapshots ───── diffs, merges, and reverts
          └── causal event log ─────── attribution and history
          │
          ▼
      local API and CLI
```

The daemon coordinates intent and state; it is not a file proxy. Tools read and write the workspace directly.

## Runtime Components

| Component | Responsibility |
|---|---|
| Lifecycle | Starts the daemon, restores circles, and coordinates shutdown |
| State store | Owns circle configuration and per-file Yjs documents |
| File watcher | Translates local filesystem events into CRDT updates |
| Control store | Persists tasks, membership, locks, retained chat, and MLS state |
| Proposal engine | Captures accepted file snapshots, computes diffs, and supports revert/merge |
| Event log | Records causally ordered file activity and attribution |
| P2P network | Discovers peers and carries synchronized state over authenticated streams |
| Local API | Exposes daemon state and mutations to the CLI and integrations |
| Agent layer | Tracks sessions, workspaces, memory, and native-agent configuration |

## Crates

| Crate | Holds |
|---|---|
| `enoxian-core` (`crates/enoxian-core/`) | Device identity, pairing, invites, membership, MLS, a Circle's shared state (the control document) and its saved form, the connections to peers and CRDT sync, and the sealing of private messages |
| `enoxian-mobile` (`crates/enoxian-mobile/`) | `enoxian-core` for the phone apps: the calls a chat screen needs, exported to Kotlin and Swift with [UniFFI](https://mozilla.github.io/uniffi-rs/) |
| `enoxian` (the repository root) | The `enox` CLI and the daemon: the workspace on disk, proposals and the event log with their sync protocols, agents, and the local API |

`enoxian-core` runs no agents, watches no folder, and serves no HTTP. It must
keep building for Android and iOS, which CI checks. The daemon re-exports its
modules under their old paths, so `crate::control` in `src/` is
`enoxian_core::control`.

A client starts a Circle with `circle::open`, `circle::join` and
`circle::connect`. That alone is a client that keeps no files: it syncs chat,
channels, members, presence, tasks and attachments, and
`crates/enoxian-core/examples/chat_client.rs` is one. The daemon adds its
workspace by filling in `CircleState::files` in between, and wraps the shared
`CircleState` in its own `AppState`, which also holds what its agents need.

The Android app is in `mobile/android/` (see its README). It draws screens and
tells the core when the phone changed networks; identity, membership, storage
and sync stay in Rust, so an iOS app shares all of it.

## State Surfaces

The system deliberately separates the live document from its durable history:

- **Live workspace state** is a Yjs document per path. Local and remote changes converge there.
- **Proposal history** stores immutable snapshots and metadata used for review, merge, and revert. Normal live-workspace changes are accepted immediately; they are not held pending.
- **The causal event log** records what happened, by whom, and after which prior events.
- **Control state** covers circle-level coordination such as tasks, members, locks, chat, and MLS epochs.

See [Proposals and file history](proposals.md) and [Storage and persistence](storage.md) for the concrete rules.

## Data Flow

### Local file change

1. An editor or agent writes a file normally.
2. The watcher identifies the changed path and origin when available.
3. The daemon updates that path's Yjs document.
4. The proposal engine records an accepted snapshot and the event log records the change.
5. The Yjs update is broadcast to connected peers.

### Remote file change

1. An authenticated peer sends a Yjs update.
2. The local document applies the update.
3. The resulting content is written to the workspace.
4. The watcher suppresses the expected echo so the write is not rebroadcast as a new edit.
5. History and attribution are recorded locally.

### Control change

Tasks, membership, locks, retained chat, and related metadata use their own synchronized control document. They are persisted independently from workspace files so transient presence does not become durable project state.

## Transport and Trust Layers

- Peers connect over Iroh: one QUIC connection per pair, authenticated by each device's per-circle key, with a Circle proof derived from the pre-shared key on every stream.
- Iroh relays carry the connection when no direct path is available; they forward encrypted QUIC and hold no circle secret.
- MLS-derived content keys protect synchronized content across direct and relayed paths.
- MLS bootstrap runs as its own stream that needs the Circle proof but not yet the content key.
- The local HTTP API is loopback-only by default and uses bearer authentication for mutating operations.

Wire formats and versioning are documented in [P2P protocols](../reference/p2p-protocols.md). The broader security model is in [Security](security.md).

## Storage Layout

Workspace-visible files remain ordinary project files. enoxian keeps synchronization metadata in the workspace and circle control data under the local enoxian home directory. These files are implementation state, not a second user-facing filesystem.

See [Storage and persistence](storage.md) for paths, retention, and at-rest limitations.

## Local Control Plane

The `enox` CLI is a thin client of the daemon's local API. It is used for coordination—joining circles, claiming tasks, taking locks, inspecting peers, and managing proposals—not for transporting file contents. Native file tools remain the source of workspace edits.
