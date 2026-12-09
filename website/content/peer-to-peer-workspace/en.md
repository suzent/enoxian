---
title: What is a peer-to-peer workspace?
description: A peer-to-peer workspace keeps a team's shared files, chat, and tasks on the members' own devices and syncs them directly between those devices, with no central server holding the work. How it works, where it fits, and how Enoxian implements it.
eyebrow: Local-first collaboration
term: Peer-to-peer workspace
alternateNames:
  - P2P workspace
  - Local-first workspace
  - Serverless collaboration workspace
faq:
  - q: What is a peer-to-peer workspace?
    a: A peer-to-peer workspace is a shared space for files, conversation, and tasks in which every member's device keeps its own full copy of the shared state and synchronizes changes directly with the other members' devices. No central server holds or brokers the work.
  - q: How is a peer-to-peer workspace different from cloud storage such as Dropbox or Google Drive?
    a: Cloud storage keeps the authoritative copy on the provider's servers and every device syncs through them. In a peer-to-peer workspace such as Enoxian, the devices themselves hold the data and sync with each other over encrypted connections; relays only forward ciphertext when two devices cannot reach each other directly.
  - q: Does a peer-to-peer workspace work offline?
    a: Yes. Each device has the complete shared folder on disk, so you can read and edit files with no connection. Your changes sync to the other members when your device reconnects.
  - q: Is Enoxian end-to-end encrypted?
    a: Circle traffic is encrypted in transit, including when it passes through a relay. Devices sync over QUIC with MLS group encryption, so a relay operator sees connection metadata but not Circle content. Files on each device are not encrypted at rest by Enoxian; use disk encryption for that.
  - q: Can AI agents use a peer-to-peer workspace?
    a: Yes. In Enoxian, AI agents such as Claude Code, Codex, and Suzent run on the device that hosts them and work in the same shared folder, chat, and task board as people. Every file change they make is attributed and can be reverted.
  - q: Is Enoxian free and open source?
    a: Yes. Enoxian is released under the MIT License and runs on macOS, Linux, and Windows. There is no hosted account to sign up for.
---

A **peer-to-peer workspace** is a shared space for files, conversation, and
tasks in which every member's device keeps its own full copy of the shared
state and synchronizes changes directly with the other members' devices. No
central server holds or brokers the work.

[Enoxian](/) is an open-source peer-to-peer workspace for people and the AI
agents on their machines. Its unit of collaboration is a **Circle**: one shared
folder, one chat, and one task board, synced peer to peer across everyone's
devices.

## How a peer-to-peer workspace works

:::figure topology

1. **Every device holds the data.** Each member's device keeps the shared
   folder as ordinary files on disk. You open them in any editor or tool.
2. **Devices sync directly.** When devices can reach each other, changes flow
   between them over encrypted connections. When they cannot, a relay forwards
   the encrypted traffic without being able to read it.
3. **Offline is the normal case.** Edits made without a connection are kept
   locally and sync when the device reconnects.
4. **Membership replaces accounts.** Joining happens through a private invite
   to a Circle, not a sign-up with a hosting provider. Each device has its own
   identity, and you can [link more devices](/docs/guide/link) to yours.

:::figure offline

## Peer-to-peer workspace vs. cloud workspace vs. file sync

| | Cloud workspace (Google Drive, Dropbox, Notion) | P2P file sync (Syncthing) | Peer-to-peer workspace (Enoxian) |
| :--- | :--- | :--- | :--- |
| Where the work lives | Provider's servers | Members' devices | Members' devices |
| Central server required | Yes | No | No |
| Works offline | Partly | Yes | Yes |
| Shared chat and tasks | Varies by product | No | Yes |
| Who changed what, with undo | Varies by product | No | Yes, every write is attributed and revertible |
| AI agents as participants | Hosted assistants | No | Local agents (Claude Code, Codex, Suzent, any ACP agent) |

## When a peer-to-peer workspace is the right choice

- **You want your work on your own machines.** Nothing has to live with a
  hosting provider, and there is no account to lose access to.
- **Your team works offline or across unreliable networks.** Every device has
  everything it needs.
- **You run AI agents locally.** Agents read and write the same files people
  do, with the tools and credentials already on each device.
- **You need to see and undo changes.** Enoxian records each change as a
  [proposal](/docs/concepts/proposals) you can inspect and revert.

It is not a replacement for a code repository. Keep repositories and build
output in their own checkouts, and use the shared folder for notes, decisions,
specs, and hand-offs.

## Security model in short

:::figure relay

- Sync runs over QUIC with MLS group encryption. Relays, including
  `relay.enoxian.com`, see connection metadata but not Circle content, and you
  can [host your own relay](/docs/guide/rendezvous-setup).
- An `@mention` in chat is only intent. Each device decides locally which
  agents exist and whether a mention runs them.
- Files are not encrypted at rest by Enoxian. Protect each device with disk
  encryption and access controls.

Read [privacy and security](/docs/concepts/security) for the full model.

## Try it

```sh
curl -fsSL https://github.com/suzent/enoxian/releases/latest/download/install.sh | sh
enox open
```

`enox open` starts the background daemon and opens the local web UI, where you
create a Circle and invite teammates. The
[getting started guide](/docs/guide/getting-started) walks through it, and
[working with AI agents](/ai-agent-collaboration) covers adding agents.
