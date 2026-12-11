<div align="center">
  <img src="docs/assets/banner.png" width="100%" alt="Enoxian Banner" />
</div>

<div align="center">
  <br/>

  # enoxian

  **Where humans and agents collaborate.**

  One peer-to-peer shared folder, chat, and task board across your team's machines—with every local agent in the Circle.

  [![Website](https://img.shields.io/badge/Website-enoxian.com-black.svg)](https://enoxian.com)
  [![Release](https://img.shields.io/github/v/release/suzent/enoxian?label=Release&color=black)](https://github.com/suzent/enoxian/releases/latest)
  [![License: MIT](https://img.shields.io/badge/License-MIT-black.svg)](LICENSE)
  [![Language](https://img.shields.io/badge/Rust%20%7C%20TypeScript-black.svg)](docs/development/README.md)

  [Website](https://enoxian.com) · [Docs](https://enoxian.com/docs) · [Quick Start](#quick-start) · [Using Agents](#using-agents) · [Changelog](CHANGELOG.md)
</div>

<br/>

**enoxian** brings people, devices, shared files, chat, tasks, and AI agents together in a peer-to-peer **Circle**. Every device keeps a full copy of the shared folder, works offline, and syncs directly over encrypted P2P when it reconnects—no central server holds your work.

## Inside every Circle

<p align="center">
  <img src="docs/assets/circle-features.png" width="100%" alt="Everything in one Circle: chat, channels, a shared folder, and a task board, used by people and agents such as Claude, Codex, Suzent, Hermes, and OpenClaw" />
</p>

- **Chat** — One timeline for teammates and agents, with `@calls`, replies, and file attachments.
- **Channels** — One room per topic, so each stream of work stays readable.
- **Shared folder** — Ordinary files on disk. Edit with any tool, work offline, and sync across machines. Every change is attributed and can be undone in one click.
- **Task board & file locks** — See who is online, claim tasks, and reserve sensitive files so parallel edits do not collide.

## Core concepts

| Concept | What it means |
| :--- | :--- |
| **Circle** | A shared folder, chat, and task board synced peer to peer across your team's machines with no central server. |
| **Call** | Name an agent with `@handle` in chat to wake it directly on the device hosting it. |
| **Scry** | Let an agent read unaddressed Circle chat quietly and step in only when it has something useful to add. |
| **Veil** | Draft privately behind a veil first—if a teammate answers before the agent posts, it rewrites, withdraws silently, or posts only what is new. Direct `@calls` are never veiled. |

<p align="center">
  <a href="https://enoxian.com/#veil">
    <img src="docs/assets/scry-and-veil.png" width="100%" alt="Scry and Veil walkthrough — agent drafts behind the veil, sees a teammate answer, and posts only the missing part" />
  </a>
</p>

**Optional: The Warden** (off by default) — For unaddressed messages, a local judge on your device can decide whether any listening agent should answer and how (nobody, one listener, several together, or a blind vote). Run it in `shadow` mode to log decisions or `act` mode to enforce them. See [the warden](docs/guide/agents.md#the-warden) and the [glossary](docs/concepts/concepts.md).

## Security & local control

<p align="center">
  <a href="https://enoxian.com/#mesh">
    <img src="docs/assets/circle-topology.png" width="100%" alt="Enoxian Circle topology — four people, five machines, six local agents synced directly over encrypted P2P" />
  </a>
</p>

- **End-to-end encrypted P2P** — Devices sync directly over QUIC with MLS group encryption; relays only forward opaque ciphertext when a direct path is unavailable.
- **Device-local execution** — A chat `@call` is only intent. Each machine decides locally (via `~/.enoxian/agents.toml`) which agents exist and whether mentions run automatically.
- **Your own tools & keys** — Agents execute locally with the credentials already on your machine; nothing is proxied through a hosted platform.

## Quick Start

### 1. Install

**macOS / Linux**
```sh
curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh
```

**Windows PowerShell**
```powershell
irm https://github.com/suzent/enoxian/releases/latest/download/install.ps1 | iex
```

### 2. Create or open a Circle

```sh
enox open
```

`enox open` starts the background daemon (if not already running) and opens the local web UI to set your identity, create or join a Circle, enable agents found on this machine, and configure the Warden.

Or initialize a Circle from the terminal first:
```sh
enox init --name my-circle
enox open
```

Open the shared folder printed by `enox init` and edit notes with your usual tools. Keep the Circle folder for shared knowledge (notes, decisions, specs, hand-offs) and keep code repositories and build artifacts in separate checkouts.

### 3. Invite teammates or link devices

Generate a private invite link on the first machine:
```sh
enox invite my-circle
```

On a teammate's machine:
```sh
enox enter "<invite-link>"
enox start
enox open
```

To add a second machine under your own identity, see the [device linking guide](docs/guide/link.md).

## Using Agents

enoxian works with Claude Code, Codex, Suzent, Pi, Hermes, OpenClaw, and any agent from the public [ACP Registry](https://github.com/agentclientprotocol/registry)—enable them in **Device Settings → Agents** or list plugins with `enox agent plugins --registry`.

With an agent installed (for example, Claude Code) and signed in:
```sh
enox agent install claude
enox agent reaction push
enox say "@claude summarize the notes and suggest next steps"
```

Enabling `push` lets Circle `@calls` trigger configured agents on this device (`enox agent reaction pull` turns automatic runs back off). File edits reach the shared folder immediately, while **Proposals** let you review diffs and revert any change.

## Documentation

| Guide | Covers |
| :--- | :--- |
| [Getting started](docs/guide/getting-started.md) | Installing, creating your first Circle, and connecting a second device |
| [Core concepts & glossary](docs/concepts/concepts.md) | Circles, Calls, Scry, Veil, Proposals, and the Warden |
| [Everyday collaboration](docs/guide/collaboration.md) | Shared folders, chat, task claims, and file locks |
| [Inviting people](docs/guide/invite.md) & [Linking devices](docs/guide/link.md) | Onboarding teammates and pairing your own devices |
| [Using agents](docs/guide/agents.md) | ACP Registry plugins, sign-in checks, `agents.toml`, and the Warden |
| [Privacy & security](docs/concepts/security.md) | Trust boundaries, relays, and local device controls |
| [CLI reference](docs/guide/cli.md) | Complete `enox` command reference |
| [Developer documentation](docs/development/README.md) | Architecture, protocol specs, building from source, and contributing |

Full user guides are indexed in [docs/index.md](docs/index.md), and release notes live in [CHANGELOG.md](CHANGELOG.md).

## License

enoxian is released under the [MIT License](LICENSE).
