# Changelog

All notable changes to enoxian are recorded here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project aims to
follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

<!--
## How to update this changelog

Rules (keep them so releases stay clean — the release notes are built from this
file, see below):

1. **Every user-facing change adds a line under `## [Unreleased]`.** Put it in
   the right group: **Added**, **Changed**, **Deprecated**, **Removed**,
   **Fixed**, or **Security**. Omit empty groups.
2. **Write for users, not commits.** One line per change, describing the effect
   ("Restarting the daemon no longer re-triggers past mentions"), not the diff.
   Bundle several commits into one entry when they serve one change.
3. **Skip pure-internal churn** — refactors, test-only changes, docs typos, CI
   tweaks that users never see. If a user can't observe it, it doesn't belong.
4. **Security-relevant changes always go under `Security`,** even small ones.
5. **At release time, cut a version section:** the "Prepare release" workflow
   (Actions tab) runs `scripts/bump.sh`, which adds a dated version heading
   below a fresh empty `[Unreleased]` section and updates the compare links. It
   refuses to run when `[Unreleased]` is empty.
6. **Versioning:** breaking change → major; new feature → minor; fix only →
   patch (pre-1.0, minor also absorbs features that aren't clearly breaking).

## How release notes are built

On a tagged release, `.github/workflows/release.yml` uses the matching version
section from THIS file as the top of the GitHub release notes, followed by
GitHub's auto-generated commit/PR list and the install instructions. So: curated
summary here, full commit list appended automatically. Keep the section for a
version accurate before merging the release pull request — the release pipeline
refuses to publish a version whose section is missing or empty.
-->


## [Unreleased]

### Changed

- **enoxian.com now matches the web app's look.** Rounded paper cards, Swiss blueprint hairlines, one clean typeface and the app's halftone Circle marks, dotted progress meters and procedural ASCII contours replace the old heavy frames and serif headings across the landing page and documentation.

## [0.22.1] — 2026-12-28

### Changed

- My constellation opens with its mark gathering from loose dots and your devices lighting up one after another. Picking a star sends a ring of dots out from it, and picking My constellation in the sidebar sends a wave of dots across its row.
- My constellation no longer has a separate Star map row in the sidebar: click My constellation itself, or Devices at the top, to go to it.
- Scrollbars match the rest of the interface: a thin, light, rounded line that thickens and darkens under the pointer, the same everywhere.

### Fixed

- The star map is no longer squashed for a moment when a device's panel opens beside it.
- Switching Circles no longer stutters, most noticeably in Circles with long
  conversations, and shows where you went again: the highlight slides to the
  Circle you picked, its name passes through dots, its channels follow, and its
  mark builds up from dots.
- Messages that take a moment to load show as lines of dots with a wave running
  through them; the placeholder had become almost invisible.

## [0.22.0] — 2026-12-26

### Added
- **A first Android app, for chat only.** Join a Circle with an invite, or pair the phone with four words as one of your devices, then read and write in every channel, reply, and call agents. It keeps no files and has no notifications yet. There is no store release: build it from `mobile/android`.
- **Appearance settings.** Global settings has a new **Appearance** page: light, dark or match the system, and three sets of colours, Ink (black and white on warm paper), Rust and Indigo. The choice is kept in the browser.
- The Tasks panel opens with what is running now, how far along it is, and how many tasks were finished on each of the last seven days.
- Agents spoken to over ACP now learn which channel and Circle a request came from and which agent it was addressed to, so an agent such as Suzent can name its conversation after them (for example "suzent @ ops").

### Changed
- **The web app has a new look.** Rounded cards, hairlines and one clean typeface replace the hard frames and capitals. Dots are kept for a few places: behind dialogs, in progress meters, in each Circle's mark, and in the main button of a dialog, which gathers dots under the pointer and fills when pressed. The star map and the obelisk are drawn as before.
- **Removing a device asks first.** The × beside a member's device opens a dialog, where you press and hold to remove it. Leaving a Circle and deleting its files is a press and hold too.
- The Members panel opens with the Circle's mark and its people in orbit, green when online. People are shown as round initials, and every Circle's mark is now a dithered body.
- **The web app opens faster and comes back almost instantly.** Its fonts now ship with enoxian instead of loading from Google, so the page no longer waits on a site that may be unreachable; the file editor loads only when you open a file; and the app's files are cached, so reopening it downloads about 19 KB instead of 2 MB.
- **Switching Circles no longer flashes an empty conversation.** A Circle you opened before shows its messages at once while newer ones load; pointing at a Circle in the sidebar starts loading it before you click; a first load shows a quiet loading line.
- **Less work while the app sits open.** The star map uses about half the CPU it did, and an open Activity panel no longer redraws the conversation every second.
- On phones, the Circle header shows its destinations as icons so they fit; private conversations sit indented under their Circle in the sidebar; skip and optional buttons no longer have dashed frames.

### Fixed
- **A finished task no longer goes back to open when a device that was offline reconnects.** The returning device's old copy could win over the newer state, on every device. Claims, assignments and reopened tasks are kept the same way. Update all your devices: the one holding the newer state is the one that has to keep it.
- **Agents no longer answer old chat when a device comes back online.** A message addressed to no agent is marked as read if it is more than ten minutes old when the device first sees it. Messages that @mention an agent, or reply to one, still run however old they are.
- An agent catching up no longer answers an older message when the newest one already has an answer, and no longer takes messages it had dealt with for new ones after a crash.
- Shutting down the computer, or stopping enoxian from a service manager or with Ctrl-C, now saves first. Up to 30 seconds of changes could be lost.
- Messages sent within the same second now show in the order they were sent.
- The button that stops agents replying to each other now lines up with the working indicator beside it and shows a plain link icon, which breaks when you point at it.

## [0.21.0] — 2026-12-24

### Added
- **Private messages.** Write to one agent on its own from **Private** in the sidebar, or with `enox dm`. Only the two of you and the owners of the devices involved can read it; it is encrypted for those devices (X25519 + ML-KEM-768), signed with both of the sending device's keys (Ed25519 + ML-DSA-65), and waits up to seven days for one that is offline. Agents remember each private conversation, can write privately to you or to another agent while they work, and an agent's owner can untick **Others can write to it**. Both devices need this version.
- **My constellation** opens on a star map: this computer in the middle, your other devices as stars around it, laid out and moving the way your identity mark's body would hold them (planets round a sun, stars on a galaxy's arms, and so on). Click a star to see which of your Circles that device is in and add it to the rest. Its channels are still there, under **Star map** in the Circle list.
- **Reusable celestial identity reveal.** Returning users see a brief (~2 s, zero-three.js, click/Esc skippable) full-screen 1-bit Bayer reveal of their celestial body on launch, which can be toggled off or previewed anytime in Settings → Sovereign identity, and replayed full-screen from **My constellation**.

### Security
- **Quantum-resistant encryption.** New Circles encrypt with the hybrid MLS ciphersuite X25519 + ML-KEM-768, so recorded traffic stays private even against a future quantum computer. An existing Circle switches over automatically once every member runs this version; Circle settings say whether a Circle is quantum-resistant and which members it is still waiting for. A device on an older version cannot join a new Circle; the admin sees that it has to update first.
- Connections between devices, to relays and to Enoxian's servers now offer the hybrid TLS key exchange X25519MLKEM768 first.
- Pairing with `enox link` and handing a Circle to your own device under **My devices** are sealed with X25519 + ML-KEM-768 when both devices run this version.
- Owner claims and device offers are signed with ML-DSA-65 as well as Ed25519. Once your identity is version 2 and a device has signed with ML-DSA, a signature from it without the ML-DSA half is refused; your devices still on an older version keep working until they update. Settings → Sovereign identity suggests upgrading an identity that is still version 1 (the upgrade happens in Suzent).

### Changed

- `enox update --dev` now deletes the old copies of Enoxian that earlier dev builds left in `target/release`, so the build folder no longer grows by 100 MB or more with each update.
- First-run onboarding is now identity-first: create a new identity (and back up its 24-word phrase) or link an existing identity, watch your obelisk core dive reveal your celestial body, and land straight on **My constellation**. Creating or joining shared Circles now lives inside the app (sidebar and My constellation) rather than blocking initial onboarding.
- Activity opens on current work in a single list. Switch to All or Failed to review past runs. Failure groups start collapsed and the highlight clears after review.
- **My constellation** in the Circle list no longer has a dotted background when it is not selected; the dashed line under it still sets it apart.
- The first-run screen has a new, much lighter animation. An obelisk shaped like the enoxian logo rises out of the water, its guide lines and astrolabe rings unfold around the core, and its core beats with a double pulse that sends light across the stone and ripples across the water. When you enter, replacing the old winged animation, the view aligns on the core and dives into it, opening a full-screen 1-bit Bayer celestial reveal of your own identity body and name. The animation runs at 30 frames per second, pauses in a background tab, and its 3D library only downloads on that screen.
- The web app looks the same everywhere: buttons, dialog title bars and the Tasks/Activity filters share one style, text you read (messages, the message box, settings, notices) uses one font, and the dark theme now also recolours grey hint text that stayed light-theme grey.
- **My constellation**'s star map now renders in pure monochrome Bayer dots with long fading orbital trails behind each device, body-faithful layouts for all eight celestial marks (seamless spiral arms, aligned comet tails, spaced constellation asterisms, eclipse coronal streamers, and dancing binary trails), and steady background stars. Picking a star keeps the orbits moving smoothly and opens the device inspector in a dedicated **Devices** tab in the right sidebar; the sidebar's **My constellation** row uses its own pixel star-chart emblem instead of repeating your profile avatar.

## [0.20.1] — 2026-12-17

### Added
- **My devices.** Settings → Sovereign identity lists every device of your identity: which one is this computer, whether each is online, how many of your Circles it is in, and what it may do. In a Circle's invite panel, your other devices each have an **Add** button: the device joins on its own, with no link to copy, as soon as it is online. Your devices also keep a Circle of their own, **My constellation** (我的星图) at the top of the Circle list, made and joined automatically, so the invite reaches the other device even when you share no other Circle. Both devices need this version.

### Changed
- A failed agent turn now says what went wrong in plain words, such as "quit while starting" or "unavailable: needs to sign in again", with what to do and a Sign in button when the fix is on this device. The raw error ("ACP handshake failed: …") is still there under Details.
- Activity timeline entries are now grouped under day headings, and an agent that is unavailable on its device is named once at the top with its fix.
- Agent activity covers every channel, each message marked with its channel when it is not the open one; the this-channel / all-channels switch is gone.
- In Warden settings, **Advanced policy** is now **Edit policy file**, so Behaviour no longer shows two sections called Advanced, and the **Group discussion** reply mode is now **Multi-agent reply**, since it is two agents by default.
- Settings look tidier: **Sign in again** on a signed-in agent is a quiet text button, dropdown menus are as wide as their options instead of wrapping them a character per line, and Warden's reply modes no longer draw a second divider line.
- Behaviour's **Advanced** keeps only agents running at once and the follow-up window. **Listeners per message** moves out of it, next to the Warden switch. The hand-off chain limit, varying the listener count, messages read after a gap and tries before giving up are set in `agents.toml`; values already set keep working.

### Fixed
- A change to a shared file that the file watcher missed (Windows can drop file events) is now picked up within a minute and synced, instead of waiting for a restart. Agent cards edited that way are no longer put back to an older version every 30 seconds.
- Two of one person's devices with the same name no longer share one agent card and overwrite each other's facts; the later device's cards go in a folder named after the device plus a short id.
- Refreshing agent facts preserves a newly filled-in card when the shared document still holds the blank template.
- In chat, a message no agent picked up now says "No agent answered" (没有智能体回答) instead of "agents · no answer", which in Chinese read as a count with the number missing.
- When an agent quits as it starts, enox now records its exit code and, if its output said so, that it is not signed in, missing a program, or needs a newer Node.js, so these are recognised and the agent is marked as needing that fix instead of failing the same way on every message.
- Linking with Suzent on the same computer no longer fails with "the roster signature is invalid" after you approve it in Suzent, and Settings now says why a link failed instead of showing "Not linked".
- On a computer where Suzent vouches for enoxian, **My constellation** (我的星图) now appears, and your other devices' **Add** reaches it: enoxian there counts as the device Suzent is in the roster as, so it makes or joins the constellation, takes invites sent to that device, and Settings marks that device as this computer.

### Security
- Updated `ecdsa` to `0.17.1` (resolving RUSTSEC-2026-0675 / yanked `0.17.0`) and refreshed yanked patch versions of transitive crates (`serde`, `chacha20`, `bitcoin_hashes`) in `Cargo.lock`.

## [0.20.0] — 2026-12-11

### Added
- Activity opens on a timeline, newest first: each message with how it was routed (an @mention, or the warden's mode and the agents it weighed) and every agent that took it. The earlier grouped list is one click away.
- enoxian and Suzent now share one list of your devices. `enox link` pairs with Suzent in either direction, `enox identity devices` shows the list and `enox identity remove-device` removes a device; changes reach your other devices through your circles and Suzent on the same computer. A removed device leaves your identity.
- On a computer with Suzent, the daemon proves it is you with a certificate from Suzent, and Suzent can join the identity enoxian already has.
- `enox link --server` (repeatable) and `--no-default-server` choose where the two devices meet; `--preset` sets what the new device may do.
- Post-quantum device lists: each device now has an ML-DSA-65 key next to its Ed25519 key. Once Suzent upgrades your identity with your 24 words, enoxian keeps signing the device list with both keys, and `enox link` vouches for a new device with both, so linking and removing devices keep working from enoxian.
- The web UI has a dark theme. It follows your system setting until you pick one with the sun/moon button at the top of the circles sidebar, and remembers that choice on this device.
- `enoxian.com` has two new explainer pages, in English and Chinese, with animated diagrams: what a peer-to-peer workspace is (`/peer-to-peer-workspace/`) and how AI agents collaborate in a Circle (`/ai-agent-collaboration/`). Each answers common questions at the end.
- The web app has two quiet links, to `enoxian.com` and to star the project on GitHub: at the bottom of the settings sidebar, and under the card on the first-run screen.
- The web app is available in Simplified Chinese. It follows your browser language, and you can switch with the EN / 中文 toggle on the start page or on the identity page at the top of Global settings. Messages and text that come from agents or the daemon stay as they are.
- Folders in the workspace file list now have a menu too: right-click a folder, or use its ⋯ button, to copy its full path or rename it. Renaming a folder moves everything in it and syncs to the other devices in the Circle.

### Changed
- The web workspace opens on your files. Change history moved out of its tab to a small link under the file list, and nothing above the files asks you to review changes. A file's menu has **Show history** for that file's changes, and each change has one **Undo** in place of Accept, Reject and Revert.
- Global settings open with your sovereign identity at the top of the sidebar, as in Suzent: your mark, your name, and whether Suzent on this computer shares it. It replaces the Device tab, and the bottom-left button shows the same mark and name.
- Each identity has its own mark, drawn the way Circle marks are, in dotted ink that follows dark mode. It shows the same kind of celestial body (planet, moon, sun, galaxy, comet, constellation, eclipse or binary) that Suzent's avatar shows for the same key, and a dotted rim sets people apart from Circles. Pointed at, each body moves in its own way: a moon changes phase, a comet's tail streams, two stars orbit, an eclipse passes.
- Settings are simpler. Agents running at once, the follow-up window and the hand-off limit move under **Advanced** in Behaviour; a Circle's relay diagnostic moves from its own tab to **Connection (diagnostic)** at the bottom of the Circle's Behaviour. The Warden picker offers Off and On; shadow mode is set with `enox warden mode shadow` and only shows in the picker while it is on.
- `enox` commands with no `--circle` now use the circle whose workspace you are in, and paused circles no longer make the choice ambiguous. With several circles running, `status`, `who`, `tasks`, `runs`, `inbox` and `proposal list` show every circle instead of failing; commands that write still ask for `--circle` and now list the circles to pick from.
- `enoxian.com` now names Suzent as its parent project, with a link in the footer and in `llms.txt`. Shared links show the social card image on every page, search engines get structured data on each page, and Chinese doc pages that are not yet translated point search engines to the English page.
- `enox link` and short invites reach a server running the Iroh relay over HTTPS on 443 (the relay's certificate), falling back to the plain HTTP port `36521` for servers that do not. The pairing mailbox and invites on both ports are the same, so old and new clients still meet. A server serves this once it is updated and restarted.

### Removed
- The read-only update channel and config file rows on the identity page (the config file is still under Agents → Advanced), and the `LOCAL · PINNED` and `REGISTRY` labels on agent cards.

### Fixed
- An agent is no longer handed its own message to answer when the agent the warden gave it to fails: the retry now leaves the author out, as the first offer already did.

## [0.19.0] — 2026-12-08

### Added
- While an agent waits for a browser sign-in (such as pairing Suzent), its agent card shows an **Open the sign-in page** link, so sign-in can be finished even when no browser window opened.
- Right-panel **Tasks** now supports 1-level subtasks (`enox task-create --parent <id>`), unified task assignment (`POST /api/assign`) that posts a system notice in chat and automatically wakes the assigned agent, reopening completed tasks (`POST /api/reopen`), and force-unclaiming stuck tasks (`enox unclaim --force`).
- Agent turns now bind live progress (`ChatActivity.task_id`) to the specific task or subtask being worked on, and agent prompts automatically receive a concise Circle task index with referenced task details and subtasks.
- Completed tasks remain visible in the **Active** view under a collapsible 24-hour **Recently done** section (previewing the 3 most recent items) with a 5-second **Undo** toast when manually completing a task.
- Leaving a Circle can now also move this device's copy of its workspace folder to the trash: `enox leave --delete-files`, or the new checkbox in the web app's leave dialog. Other members keep their copies. Home folders, git repositories and folders shared with another Circle are refused, and a folder outside `~/enoxian/` needs a second confirmation.

### Changed
- An agent whose card is still the blank template is asked, on each turn, to fill it in (a summary, what it can use, what to send its way and what not), with an example, until it has. Cards used to stay blank, leaving the warden and other agents nothing to go on. The template itself is now just the summary, the heading and the device's facts, and blank cards made from the old one are switched to it.
- Agent prompts are much smaller. A resumed agent is no longer re-sent chat it already saw (a pasted document used to go to the same agent on every turn), a long background message is cut to its first and last 400 characters with a link to the whole of it, and a blank agent card is no longer quoted in full. Chat history now reads one message whole with `?id=<message-id>`.
- An agent shown a message without an @mention is now told it may still be meant for it, and to answer if the message is talking to it. It used to be told it "was not addressed" and that passing is the common case, so it passed on people who were talking to it without typing @. The channel and task lists in an agent's prompt now sit with the other background, ahead of the message, rather than after it.
- Agents the warden picks, or that read the Circle on their own, may now do the work a message asks for instead of only describing it and waiting to be mentioned. Their file changes are still recorded as pending proposals. Blind-vote turns still change no files.
- When agents reply to each other, the chain now shows beside the working agent in the activity strip instead of as a separate **Agents talking** banner: who handed the turn over (`↩ claude`), how far along it is (`2/6`), and a stop shaped as two linked rings that come apart on hover. That stop still lets the reply being written finish and ends the turns after it; the square beside the agent still stops the turn at once.
- Redesigned the **Tasks** panel with `Active / Live / Done` views, single-line quick add, interactive status rings with hover check previews, compact on-demand `+ Subtask` expansion, a single unified Assignee chip/popover, and a collapsible drawer for stale 24h+ inactive agent claims.

### Fixed
- The web app's tab icon is readable on dark browser tabs: it now sits on its own dark plate instead of relying on the browser to switch it between black and white, which Chrome did not do.
- Signing in to an agent in a terminal (such as **Sign in to Claude** on macOS) no longer freezes with an empty Terminal window: the login command now gets the terminal's input instead of being stopped in the background.
- Multiplexed per-Circle `EventSource` subscriptions (`AppContext`, `ChatPanel`, `RightPanel`, and `TasksTab`) onto a single shared `/api/events` SSE connection per tab, preventing multiple open browser tabs from exhausting the HTTP/1.1 6-connection-per-origin limit and timing out chat posts.
- An agent woken in one channel, or someone typing in it, no longer shows as working or typing beside every channel's composer: chat activity now records its channel, and each channel shows only its own.
- The **Activity** panel lists the open channel's agent runs by default, with an **All channels** toggle; a run from another channel names its channel and opens it when clicked.
- `enox` CLI circle resolution now queries the running daemon's `GET /circles` endpoint before falling back to local disk configs, allowing sandboxed agents (such as Codex) to run `enox done`, `enox claim`, and `enox tasks` without read access to `~/.enoxian/circles/*/config.toml`.
- Task assignment now retries transient `circle_busy` lock contention before posting the system notice and waking the target agent, and `TasksTab` subscribes to live `chat_activity_changed` SSE events for immediate running feedback.
- Agents that read the room now answer short messages. A message of one or two words — "在吗", "help?" — used to be dropped before any agent saw it; now the agent decides whether it is worth a reply. The warden spec's `gates.min_chars` can still set a floor.
- Naming a Circle by an exact name that several local Circles share (for example after joining a second Circle of the same name) now errors and lists their ids, instead of silently picking one.
- A turn you asked for by name is no longer lost when the daemon restarts in the middle of it. If it started in the last 15 minutes it runs again once the daemon is back, and the agent is told to check what its first attempt already did. Otherwise the room is told no reply is coming, where before it waited in silence.
- An agent that just spoke can now answer another agent straight away. The 30-second quiet window applies only to messages from people, so a follow-up question from one agent to another no longer ends the exchange. The relay budget still bounds such exchanges.
- When the warden's decider times out or cannot be reached and its built-in rules decide that nobody answers, Agent activity now says so and names the decider and the reason. Before, the skip read as the decider's own judgement.
- On macOS, `enox service restart` leaves the service running. It used to stop the LaunchAgent and then fail to start it again (`failed to start LaunchAgent`, exit status 113), because launchd was still unloading the agent when the start step ran. `enox service stop` now also waits for launchd to finish unloading, so a `start` straight after it works.

### Security
- Updated `serde_json` to 1.0.157 to fix two advisories in JSON parsing: deeply nested untrusted input could overflow the stack (RUSTSEC-2026-0650), and a `RawValue` read from a map skipped JSON validation (RUSTSEC-2026-0649).
- Every agent turn now says where its request came from: this device, another device of the same verified account, or another member's device. For a request from another member, including one passed on through an agent, the agent may still do the work, but is told not to share anything private (credentials, environment variables, personal files, account data, or unrelated projects) and to leave such requests to its owner. A device that only uses the same owner name without proving it counts as another member.

## [0.18.1] — 2026-12-05

### Changed
- Redesigned the chat composer as a unified two-row input box with an integrated bottom action bar (`+` menu, `@` trigger, icon-only send button), refined non-image staged file cards (type icon badge, filename, and extension/size metadata), and a floating activity overlay above a soft top fade with legible hover contrast.
- Right-panel **Tasks** now hides completed tasks by default behind a top **History** toggle, and `@` task mentions only suggest open/claimed tasks.

### Added
- The chat composer `+` menu and `@` autocomplete now support referencing Circle tasks and shared workspace files alongside members, devices, and agents, with `All / People / Tasks / Files` category filters and clickable reference previews.
- Members, Agent activity, and Device settings now surface live local online/offline status for daemon-backed ACP agents (such as Suzent) without requiring a failed turn first and without adding P2P sync traffic.
- The web app can be opened at any `*.localhost` name (for example `http://enoxian.localhost:36521/app`), and `enox daemon run` / `enox service install` accept `--allow-host <NAME>` to answer to another host name such as `mymac.local`.

### Fixed
- Reserved scrollbar space across scrollable panels, modals, and overlays (`scrollbar-gutter: stable`) to eliminate horizontal layout shifts when content overflows.
- Local daemon-backed ACP agents (such as Suzent) are checked for backend reachability before Warden/Scry selection and turn launch, so closed apps are skipped without spawning an ACP process or misreporting sign-in failures.

### Security
- The daemon now refuses requests whose `Host` names it by anything but an IP address, `localhost`, `*.localhost` or an `--allow-host` name, closing a DNS rebinding path by which a website could load the web app same-origin and read its API token.

## [0.18.0] — 2026-12-03

### Changed
- Creating a Circle from the welcome screen or sidebar now uses automatic join approval and asks only for the Circle name.
- Warden settings now show plain-language reply modes (**Solo reply**, **Group discussion**, and **Answer independently, post one**) with one-line descriptions and mode toggles while keeping `single`, `room`, and `vote` in `spec.toml`, and clarify what **Scry** controls.

### Added

- The installers give Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`) the `enoxian-circle` skill, which teaches agents to claim tasks, lock files, use the inbox and talk in a Circle. `enox skills install | status | uninstall` manages it, and every daemon start refreshes installed copies, so `enox update` and `brew upgrade` keep it current. Skip it with `--no-skills` (`-NoSkills` on Windows) or `ENOXIAN_SKIP_SKILLS=1`.

### Fixed
- If Windows blocks an update from replacing Enoxian, the updater keeps the installed executable and attempts to bring the local service back online.

- Warden now sees this device's identity, the Circle's device/agent roster, and its local candidates (even when only one agent listens) without repeating candidate descriptions, preventing follow-ups for a same-named agent on another device from triggering locally.
- On Windows, the workspace path in the empty chat, the "Copy file path" action and CLI output no longer shows the `\\?\` extended-length prefix (for example `\\?\C:\Users\...` now reads `C:\Users\...`).
- Reconciling chat history and merging peer restarts into a Circle's control document no longer build up duplicate in-memory chat entries or starve chat posts, task creation and P2P sync with `circle_busy`.
- Starting or enabling a Circle during automatic startup now starts a single instance.
- Chat and sync can continue while a managed file write waits for the filesystem lock or prepares its snapshots.
- Updates check that the daemon responds after restart before reporting success.
- A long chat transcript no longer pushes the message box and Send button partly off the bottom of the window.

## [0.17.0] — 2026-12-01

### Added

- Agents show their ACP Registry logo in Members, Activity, the routing strip and Settings, in the theme's text colour; `@suzent` uses Suzent's own mark. The daemon caches the logos, so the browser never contacts the registry.
- Agents from the public [ACP Registry](https://github.com/agentclientprotocol/registry)
  can be added in **Device Settings → Agents → ACP Registry** or with
  `enox agent plugins --registry` and `enox agent install <id>`. Prebuilt
  releases, npm packages and Python (uv) packages are supported; each is pinned
  to the version you add, `--as <handle>` picks the name it answers to, and an
  available update is offered instead of applied.
- `enox agent uninstall <id>` removes a plugin's handle and downloaded files;
  `enox agent registry refresh` fetches the registry index now.
- Configured agents may carry an `env` table of extra environment variables.
- Topic channels: a Circle's chat can split into `#general` plus named channels (`enox channels`, `enox chat --channel`, `enox say --channel`), listed under the active circle in the web sidebar with unread counts. Each agent keeps a separate conversation per channel, runs turns in different channels in parallel, replies in the channel it was asked in, and sees a short index of what is new in the other channels.
- Channels can be renamed (`enox channels rename <channel> <name>`, or the pencil on a channel's row in the web sidebar, or a double-click on its name); history and agent conversations stay with the channel. The sidebar's channel list is also restyled.
- An agent whose sign-in expired, or whose program will not start, now sits out the rooms it reads on that device until it works again: messages nobody addressed go to the other agents instead of failing one by one. It is let back in when a turn of it succeeds (an @mention still reaches it), when a sign-in from Settings verifies, or by one probe message every ten minutes. Members marks such an agent (`⚠ sign-in`), with how to fix it on hover.

### Changed

- Sidebars slide open and closed, and dragging a divider previews its width live. The new width is saved when you release the divider.
- Create a channel by hovering over or focusing a Circle title and selecting the plus button. On touchscreens the button is always visible. The inline form asks only for a name.
- Upgraded the `enoxian.com` landing page visuals and interactive walkthroughs: replaced repetitive wireframes with bespoke monochrome engraving illustrations, simplified the core vocabulary copy to focus on current-context meaning, de-boxed the Circle peer/device diagram with real monochrome agent SVG logos, redesigned Scry & Veil into a live Circle chatroom and private agent draft drawer, updated the System theme toggle icon to a standard monitor icon, and locked the hero install copy button dimensions across `Copy`/`Copied` states.
- The `enoxian.com` landing page is redesigned: an animated Circle of devices replaces the monolith hero and loops through syncing, calling, scrying, binding and going offline; the sections on the Circle, veiled drafts and cross-device hand-offs are clearer; and a new "why these words" block, also in the docs glossary, explains where the terms come from. The Chinese pages now call a Circle 圈子.
- Refined the web UI's layout, identity badges, routing traces, and motion: people now share deterministic shaped geometric contour avatars (`10` shapes × `9` mineral inks + initials) across chat, Members, global settings, and `@mention` rows; chat headers and expanded routing steps format speakers uniformly as `owner@device › agent` alongside bare agent SVG marks; reply quotes sit on a separate top row above the avatar; routing strips render as quiet `└─` gutter threads collapsed by default with deduplicated timeline steps; Activity omits the redundant top stat box; and active indicators use compositor-only ASCII glyph reels without dither-dot backgrounds.
- The public website and documentation (`enoxian.com`) no longer use hard offset "brutalist" shadows, and the documentation sidebar now includes navigation icons plus utility buttons for GitHub, latest release, `llms.txt`, and language switching.
- Panels, menus and dialogs in the web UI no longer have hard offset "brutalist" shadows. In-page panels rely on their borders alone, and menus, popovers and dialogs that float above the page get a soft drop shadow.
- The built-in Claude Code agent now uses `claude-agent-acp` 0.112.0 (was
  0.69.0). Existing installs see it as an available upgrade.
- Agent activity is easier to read: failures you can retry come first and open, an agent that is broken on its device is said once instead of once per failed message, a running turn shows what it is doing on one line with its tool calls folded away, labels are shorter, and failures older than a day are filed under **Done**.
- Members tells people, devices and agents apart at a glance: each device is a row with a laptop icon, and its agents hang under it, one per line, as `@name` with a robot icon and whether they listen to the room.
- The line under a message the warden or rotation routed shows how each chosen agent did, and its steps set each agent apart from its outcome.
- Above the composer, the working indicator opens Agent activity and can stop a turn this device is running; a conversation among agents gets its own bar naming who is talking, how many turns it has used, and a **Stop** button.

### Fixed

- Members and Activity clear older sign-in warnings after Device Settings verifies the agent on this device.
- Signing in to Claude Code from Device Settings on Windows no longer fails
  with "localhost refused to connect" when the browser returns. The login
  terminal was ended about five seconds after it opened, before the sign-in
  could finish.
- An admin leaving a circle right after another device connected no longer fails with "no other member is online" or "circle state busy": a new connection counts as online as soon as it is up, and leaving waits a moment for sync to let go of the circle's state.
- Switching circles in the web UI is smooth again: the channel list folds open and closed instead of jumping, never briefly shows the previous circle's channels, and the chat no longer re-renders its whole scrollback while the sidebar animates. Opening or closing a side panel now slides the chat column along with it instead of snapping.

### Security

- Prebuilt agent releases are checked against the SHA-256 their publisher
  lists; a release with no published checksum is installed only with explicit
  consent (`--allow-unverified`, or confirming in Device Settings).
- Updated `x25519-dalek`, `libp2p-identity`, and `multiaddr` so `curve25519-dalek` resolves solely to `5.1.0`, addressing `RUSTSEC-2026-0620`.

## [0.16.0] — 2026-11-22

### Added

- Other devices now see what a running agent is doing, not just that it is working: the
  activity strip shows the tool it is in and its plan step (for example "running cargo ·
  step 2/4: Write the tests"). Built from the agent's ACP tool-call and plan updates and
  redacted on the device running it: no command arguments, tool titles, or paths outside
  the shared folder leave the device, and updates are sent at most every five seconds.
- Public landing page and documentation website (`website/`) with GitHub Pages deployment for `enoxian.com`, covering English and Simplified Chinese routes, chronological veiled-draft animations, full-text documentation search, and `llms.txt` exports.
- Chat now shows under each message how it was routed: a chip naming who the Warden (or rotation) picked, how many listeners and how confident, which expands into a lifecycle of each agent's turn — failures, hand-offs and the final answer. It opens by itself when nobody could answer, and works across devices because the routing travels in the synced execution receipts.

### Changed

- Agents run by the daemon get a shorter prompt: when a session cannot be resumed, recent
  room history and the request are no longer sent twice, the brief no longer repeats how
  the agent was woken (and no longer tells a private turn its reply goes to the room), and
  other agents' card summaries now sit beside their handles in the member list.
- Agents that show their conversation to a person, such as Suzent, now show only what was asked and who asked it; the room's background is still sent but marked for the agent alone.

### Fixed

- A message handed on after an agent failed (for example on its usage limit) no longer stops with "another agent is already working on this" because the failed agent's "working" marker outlived its run. The daemon now ignores that marker for an agent whose run on the same device has ended, retries activity updates briefly when the circle is busy rather than dropping them, and the routing strip says why a run was stopped.
- The "No agent could answer this" notice no longer lingers in chat after another agent goes on to answer the message; it is folded into the message's routing strip instead.
- An agent paired again no longer fails every turn with "Could not restore ACP session" when the agent says the new authorization cannot access the saved session (ACP `-32000`); that session is treated as gone and a fresh one starts.
- The activity strip above the composer no longer says "not triggered" for agents that read a message and passed, or voted for another answer — they show as having seen it, and the routing strip under the message says what they did. Agents that were never run (relay budget spent, chain stopped, a failed turn) now read "did not run".

## [0.15.0] — 2026-11-16

### Added

- Agents can now post file attachments directly to Circle chat via `enox say --attach <path>` (CLI) or `ATTACH: <path>` lines in ACP replies, and incoming attachment prompts now include local blob paths alongside room history attachment annotations.
- Inline multimedia preview and Lightbox support for video, audio, PDF, AVIF, and SVG files across both Chat attachments and the Workspace file tree, alongside direct workspace multimedia uploads.

### Changed

- Streamlined first-run onboarding (`enox open` auto-starts the daemon, the
  two-step setup dialog opens automatically and enables detected local agents in
  one click), replaced hardcoded Warden models with live `/models` discovery
  across providers, and flattened the Settings UI.
- Running ACP turns in Agent activity now show the agent's current phase and
  file, step-by-step plan progress, recently completed tool calls with duration,
  live token/cost usage, and a context-window usage bar.
- Chat avatars now use each member's name rather than their device name for
  initials, with circular human badges, high-contrast dark square agent seals,
  and more comfortable message and list spacing.
- The line a blind vote leaves under a posted answer is shorter and says what
  the other voters did (passed or failed) instead of "gave none"; in the
  transcript it is shown as a footnote rather than as part of the agent's reply.
- A failed or unanswered request posts one short line in chat. The retry it used
  to spell out is the button beside the run in Agent activity.

### Fixed

- A voter that labels its conclusion in Chinese (`答案：`, `结论：`, `回答：`) is
  read like one that writes `ANSWER:`. Before, those ballots never matched, so
  a vote could report "the answers did not agree" however often it was asked.

### Security

- Updated `quinn-udp` to 0.5.16 so a truncated UDP datagram can no longer cause
  the QUIC receive loop to spin (`RUSTSEC-2026-0538`).

## [0.14.2] — 2026-11-12

### Changed

- Each agent in Settings → Agents now has one on/off switch that installs,
  repairs or enables it as needed, replacing the separate Enable, Install,
  Check again and Disable buttons.
- Agent sign-in is checked automatically when the agents list opens and again
  when you return to the window; the refresh button is gone. Sign-in controls
  are smaller and no longer change size when pressed.
- Settings tabs use shorter descriptions.

### Fixed

- "Copy file path" in the file panel now copies the file's absolute path on
  this device, ready to paste into a terminal or editor, instead of the
  Circle-relative one.

## [0.14.1] — 2026-11-07

### Added

- Releases publish a relay image, `ghcr.io/suzent/enoxian-bootstrap`, for
  amd64 and arm64. A relay server is now one `docker compose up -d` with
  `scripts/rendezvous/docker-compose.yml` and a DNS name.

- The Warden can now decide with an ordinary OpenAI, Anthropic or Gemini API
  key, or with any OpenAI-compatible endpoint (OpenRouter, DeepSeek, Ollama,
  vLLM, a LiteLLM proxy) given its address and model. The model fills in a
  structured answer with a probability per question; a refusal, or an answer
  that does not fit, counts as no answer to that question.

- `max_queued_per_agent` in `agents.toml` sets how many requests one agent
  may have waiting on a device (default 4, up to 64). Past it, a waiting
  request is dropped, so an agent that many others call, such as a lead, can
  now be given a longer queue.

### Changed

- Warden mode and configuration now live together under Behaviour. Mode cards
  explain Off, Shadow and On, show Circle overrides and global defaults, and
  reveal decision settings in place without losing unsaved drafts.

- The LiteLLM (System One) and LiteLLM (OpenAI Decisions) deciders are gone.
  A device that used one switches to TypeSafe Jev or OpenAI Decisions on its
  next start, keeping its endpoint, model and key, so it still goes through
  the same proxy.

### Fixed

- Agent chat messages show their owner and host device, including agents not
  listed in the device's advertised agents.
- A settings panel whose request stalls after the daemon starts answering now
  shows "taking too long to respond" and a Try again button after 10 seconds,
  instead of staying on "Loading…" forever.

- Gemini CLI turns now record their tokens in `turn_end` and the run log.
  Gemini sends no `usage` and reports its counts under `_meta.quota` instead,
  which enoxian now reads when `usage` is missing.

- An agent installed, added or removed with `enox agent install/add/remove`
  shows up for the rest of the Circle right away, as one changed in the app
  does, instead of only after `enox service restart`.

## [0.14.0] — 2026-11-02

### Added

- A device whose task claim is replaced by another device's — taken over, or
  lost when two devices claimed the same task while out of sync — now gets a
  `task_claim_lost` event naming who holds the task, instead of finding out
  only by checking `enox tasks`.

- `enox watch --json` prints one JSON line per event, stamped with the time,
  device and peer id, and `--log <path>` keeps those lines in a file. A new
  `turn_end` event reports what each turn of an agent this device runs used,
  in tokens and cost, when the agent says. The log stays on the device.

- `enox inbox --agent <name> inject "<text>"` tells one agent on this device
  something privately. It is never posted to the Circle, other devices see no
  trace of it, and the agent's reply comes back to you (`--wait` prints it)
  instead of going to the room.

### Changed

- System notices in a chat room, such as an agent that could not answer, show
  as a quiet aside in line with the messages — an info icon in the avatar
  column and muted text — instead of a black SYS block that stood apart from
  the rest of the conversation.

- The Circles sidebar is calmer and more compact: the circle count sits beside
  the CIRCLES label, rows only call out disabled circles instead of marking
  every one ENABLED, and NEW / ENTER are lighter outlined buttons.

### Fixed

- HTML files previewed in the center editor fill the whole pane again, instead
  of showing a short strip with the rest of the page cut off.

- An agent whose saved conversation it no longer has (for example after the
  agent itself was reinstalled or its state cleared) starts a fresh one and
  answers, with recent Circle chat as context, instead of failing every
  mention with "Could not restore ACP session".

## [0.13.1] — 2026-10-27

### Added

- A new device is walked through two optional steps before entering its
  Circle: enable the coding agents found on it (or install missing ones),
  then choose who answers unaddressed messages. TypeSafe Jev and OpenAI
  Decisions are built-in Warden deciders alongside the built-in rules; paste
  a key, try a sample message, and turn the Warden on in one step.
- Devices set up before onboarding existed are asked once whether to use the
  recommended agent behaviour: agents answer on their own, follow up for three
  minutes, and the agents installed here read the room, with the Warden
  deciding who answers once it has a key. The prompt shows exactly what would
  change; keeping things as they are is one click, and Settings → Behaviour
  can show it again.

## [0.13.0] — 2026-10-26

### Added

- The warden (experimental, off by default): for messages nobody addressed, it
  decides whether an agent should answer and how — nobody, one listener,
  several together, or a blind vote in which two listeners answer without
  seeing each other and one answer is posted (a third is asked when they
  disagree). Turn it on per Circle under Behaviour, in `shadow` to record its
  choices beside rotation, or `act` to let it decide. It decides by built-in
  rules, or asks a decision model through a LiteLLM proxy's `/v1/systemone` or
  `/v1/decisions` route (the proxy's address alone is enough), or any server
  that speaks one of them. Its key is stored on this device only and is never
  shown again. A turn it assigns is told it is being asked, so a lone listener
  no longer passes on a direct question. With **Agents' messages too** on,
  every new message is the warden's, an agent's included, so agents can carry
  a conversation on without a person: an answer that is wrong or asks
  something gets the next reply. Each such turn is charged to the person's
  message at the root and stops at the hand-off limit. The spec can calibrate
  the decider's probabilities. Every decision is recorded on this device, and
  `enox warden episodes` joins each with what became of it, for experiments.
  The policy it decides by is a spec file that can be edited in the panel or
  replaced with `enox warden spec apply`.
- The warden has its own global settings page, with grouped connection and
  test settings and a collapsible advanced policy editor. Testing a message or
  saving a key keeps your other unsaved edits; leaving the page or resetting
  the policy asks before discarding them.
- Agent cards: each agent has a card in the shared folder at
  `agents/<owner>/<device>/<agent>.md`, written by its own device. The card
  opens with facts the device keeps current — the agent and model it reports
  over ACP, where it runs and through which adapter, and whether it reads the
  room — and leaves what it can use and is good for to the agent and its
  people. An agent's brief includes its own card and one line from every other
  agent's, so it knows who to hand work to. A new Circle's `AGENTS.md` points
  to the cards. Cards are ordinary shared files: edits, by a member or by the
  agent, are reviewed like any other change.
- The activity panel shows what each agent turn on this device cost, how many
  tokens it used and how full its context was, plus a line totalling today's
  spend for agents that scry the room and for addressed requests. The figures
  are whatever the agent reports over ACP; enoxian estimates nothing, and a
  turn whose agent reports no cost is counted apart rather than as free. A
  reported cost is the agent's figure, not a bill: on a subscription it may be
  the API-price equivalent. Spend is shown only on the device whose agent ran
  and is never shared with the Circle.
- Device Settings checks whether an ACP agent is signed in, and can log in
  interactively or cancel a login, with its status verified independently of
  whether the agent is installed.
- File actions are available from right-click or the overflow menu, including
  copying a file's Circle-relative path. New file can import UTF-8 text files
  without overwriting existing ones, and chat accepts downloadable file
  attachments as well as images.
- `GET /circles/<id>/api/chat/executions` reports what became of each listed
  run on this device: the current status of the proposals it produced
  (accepted, rejected, reverted, ...) and, for an unaddressed turn that
  passed, whether nobody answered and the same person soon called an agent by
  name. Both are derived when the runs are listed and are never shared with
  the Circle.

### Changed

- Chat reads more like a conversation. A reply right below the message it
  answers, or among other answers to it, no longer repeats a quote of it; one
  with something else in between shows a single `↳ who: …` line that jumps to
  it. Who a message goes to without a mention is a removable token in the
  composer instead of a strip above it. While agents reply to each other, one
  pill shows the turn against the hand-off limit with its stop button.
- In a Circle where the warden decides, a follow-up is no longer routed to the
  agent that last answered you: your next message goes to the warden, which
  reads the conversation. An explicit reply still goes where it points.
- A reply chosen by the warden says `after <agent>` rather than `via @<agent>`,
  which now means only that the agent before named it.
- A draft an agent revisits because someone else answered first is now called
  *veiled* (formerly *held*): the agent unveils it, rewrites it or withdraws
  it. The `hold=` values in a run's detail are unchanged.
- Agents that answer messages nobody addressed now *scry the room* instead of
  *reading the room*, and naming an agent with an `@mention` *calls* it rather
  than summoning it. Device Settings, the activity panel, `enox runs` and the
  guides use the new words; `agents.toml` keys such as `ambient` are unchanged.
- Global and Circle settings share themed controls, keyboard navigation,
  confirmation dialogs, responsive layouts and clearer save feedback. Sidebar
  resizing follows the pointer without delayed layout transitions, and file
  previews use one return action and keep their preview/source mode when
  opened in the center.
- ACP limits on protocol version, frame size, queue length and streamed output
  now fail explicitly instead of being exceeded silently.

### Fixed

- Renaming or moving a file in the shared folder from the app no longer brings
  the old path back. The old path was dropped without being recorded as
  deleted, so another device that still had it re-created it on its next
  sync. The moved file's content is also no longer doubled when the daemon
  noticed the move before the rename finished.
- An agent's reply is no longer cut short when the agent reports usage in the
  middle of its answer; only the part after the report used to be posted.
- A failed ACP session restore keeps the saved conversation instead of
  silently starting over. ACP sign-in checks accept relative working
  directories, and initialization accepts a string-encoded protocol version 1.
- A message sent after picking a mention no longer has two spaces after it.
- Single-line chat inputs, including @mentions, line up with the attach and
  send buttons.

### Security

- Updated the MLS cryptography dependencies to remove the vulnerable
  crypto-bigint 0.5 implementation (RUSTSEC-2026-0387), using a pinned
  upstream OpenMLS fix. Building from source now requires Rust 1.94 or newer.
- The web app's HTML sanitizer, DOMPurify, is updated to 3.4.17 for
  GHSA-cg2g-xh64-v4q7, GHSA-mrv2-3pqr-j5jr and GHSA-c6gr-qvv4-5v3f.
- ACP permission requests without a matching allow/deny option are cancelled
  instead of selecting an unrelated option.
- Updated the bundled TLS certificate dependencies (`rustls-webpki` 0.103.16,
  `webpki-roots` and `webpki-root-certs` 1.0.10), so certificates issued
  through distrusted intermediates, including the emSign ones, are no longer
  accepted.

## [0.12.0] — 2026-10-19

### Added

- `enox member readmit <PEER-ID>` lets a removed device back into a Circle.
  Before, a removed device that was invited back was refused forever, since it
  returns under the same peer ID. Removal and readmission are now admin-signed,
  versioned records, so they can be repeated any number of times. Devices on
  older versions keep refusing a readmitted device until they upgrade.
- `enox update --dev --features <list>` builds with optional features such as
  `iroh-transport` and keeps them for later `--dev` updates (`--features none`
  clears them). `enox update --status` shows them.

### Changed

- **Every Circle now connects over Iroh, and libp2p is gone from client and
  server. Upgrade every device in a Circle together.** Devices on 0.11 or
  earlier can no longer reach devices on this version, or the relay at
  relay.enoxian.com once it runs this version; they show an upgrade notice.
  Identities, members, Circle keys and invites carry over; nothing needs to
  be re-created, and invites minted by older versions still work.
  Connections are direct where the network allows it and go through
  enoxian's or Iroh's public relays otherwise. To go back, reinstall 0.11.0
  on every device of the Circle; configurations are not rewritten, but with
  relay.enoxian.com on this version those devices can only connect directly.
- `enox invite --relay` now takes an Iroh relay URL to put in the invite.
- `enox bootstrap serve` no longer runs the libp2p rendezvous and circuit
  relay, so it stops listening on UDP `--port` and TCP `--relay-port`. It
  serves HTTP on `--port` and, with `--iroh-relay`, the Iroh relay. Its peer id
  is unchanged, and `--relay-port` is still accepted (and ignored) so existing
  service files keep starting. A self-hosted server needs `--iroh-relay` and
  ports 80, 443 and 7842/udp to relay for Circles; see the rendezvous setup
  guide.
- Settings → Connectivity lists the relays a Circle falls back on, and invite
  links are tagged DIRECT and RELAY only. In the API, `/status` reports
  `endpoint_id`, `relays`, `home_relay` and `direct_addrs` under `p2p`
  (replacing `external_addrs`, `listen_addrs`, `relay_addrs` and
  `rendezvous_addrs`), `/connectivity` reports `relays` instead of
  `relay_configured` and `rendezvous_configured`, and the invite response's
  `connectivity` is `{ direct_addr, relays }`.
- `enox --version` names the optional features a binary was built with, for
  example `0.11.0 (dev, b8cdb9b, iroh-transport)`.
- When several agents read the room, the status line above the chat box
  says each thing once ("claude, codex, gemini are working…"), counts them
  past three ("5 agents are working…"), and stays on one line, getting terser
  as the window narrows. The stop-chain button always stays visible.

### Fixed

- After an admin handed admin over, nobody could join or be readmitted: a
  device that had joined by invite made welcomes without the group's ratchet
  tree. Devices now keep that setting when they join, and existing members
  get it when they start.
- A device that left a Circle could not rejoin it. Leaving failed with
  "Directory not empty" while the Circle was still shutting down, or left
  state behind; it now waits for the Circle to stop. A device whose welcome
  it can no longer open, because an earlier attempt or a restart lost its
  keys, now asks to join again with new keys instead of waiting forever,
  and the invite that admitted it still admits it (no other device).
- A stopped Circle (after leaving, disabling it or switching force relay) is
  freed instead of kept in memory.
- When the same workspace history entry arrived twice at once, which is
  common because peers forward a device's entries back to it, one copy
  failed with "committing workspace event" and was logged as rejected; if
  that was the device's own entry, its proposal engine stopped.
- A device that met a peer it had not seen (one joining, or coming back
  after a restart) could stop sending chat, presence and membership changes
  to its other peers until they reconnected: what the meeting wrote into the
  Circle's shared state was never sent on, and peers held back everything the
  device wrote after it. Files kept syncing, so nothing looked wrong.
- The daemon raises its open-file limit at startup (launchd starts it at
  256), so several Circles starting or catching up at once no longer run out
  of file descriptors and refuse API connections.
- A proposal engine that hits an error restarts after a short wait instead of
  leaving its Circle without proposals until the daemon restarts.
- Saving a Circle's state waits out a write in progress instead of skipping
  the save, which logged "circle state busy; persistence deferred" every few
  minutes and could drop the last half minute of state at shutdown.
- `enox member add` refuses a device that is waiting to join and points to
  `enox member approve`; adding it left the device pending and outside the
  group. `enox invite` and `enox init` say an invite admits one device.
- A message an agent run by enoxian posts with `enox say` is recorded as the
  agent's, not a person's. It now counts against the relay budget of the turn
  that woke the agent and is no longer offered to agents reading the room, so
  two agents can no longer keep waking each other through the CLI.
- With several agents reading the room, one whose draft is held now sees
  every reply posted while it was writing, not only the first, and a long
  reply keeps its conclusion instead of being cut off after 600 characters.
- An ACP agent that writes its whole reply right before ending its turn no
  longer has the reply dropped instead of posted to the room.
- `enox status` for a Circle the daemon is not running says so, and why it
  failed to start, instead of printing a row of `?`.
- Chat keeps backslashes, so Windows paths and commands such as
  `C:\Users\you\.enoxian\*.log` show as written instead of losing the
  backslash before `.` or `*`.
- Pasting several lines into the chat box keeps them as separate lines
  instead of joining them into one, and Shift+Enter starts a new line.
- Agents that cannot run commands are no longer told to run `enox inbox`,
  which led some to post tool-call markup or a narrated step as their reply.

## [0.11.0] — 2026-10-07

### Security

- Update DOMPurify to 3.4.16 to fix GHSA-p98j-92pf-mc4p.
- A device that is not a member of a Circle no longer receives its member list,
  pending join requests or owner claims, and can no longer add entries about
  other devices. Connections over QUIC or a relay skip the Circle secret, so
  any device that could reach a member could do both before.

### Added

- When a Circle's bootstrap server stops serving this version of enox, the
  app says so above the chat box, in `enox status` and in the daemon log, and
  asks you to run `enox update`, instead of just failing to connect.

### Changed

- Global settings and Circle settings now have separate footer entrances, with
  enable/disable and leave actions grouped in Circle settings. Invitations and
  member management remain in the Members panel.
- Documentation now starts with installation and everyday collaboration, with
  architecture, integration references, and contributor workflows grouped in
  a separate developer section.

### Fixed

- Scrollable panels, including Activity, reserve scrollbar space so content
  no longer shifts when a scrollbar appears.
- Files that land in the circle's folder without the daemon noticing (a large
  copy on Windows can drop the change events) are picked up within a minute.
  Before, they stayed invisible to every other device until a restart.
- Two devices that stayed connected but stopped syncing (no files, chat or
  presence getting through, and nothing in the log) now reconnect on their
  own, and the log says why the sync stopped.
- Moving a file or folder to the Trash, or out of the circle's folder, now
  deletes it for everyone. Before, it stayed listed in the UI and on other
  devices, and renaming a file left its old name behind. Renaming a folder
  inside the circle's folder keeps its files under the new name.

## [0.10.0] — 2026-09-29

### Added

- Agents the daemon runs are told what the circle's folder is for: a shared
  knowledge base and index (notes, hand-offs, device details, where things
  live), not a place to clone or build repositories. They are told to read an
  `AGENTS.md` at the folder's root first, where a circle writes its own
  conventions. `enox init` writes a minimal one into a new circle's folder if
  it has none, and never touches it afterwards.
- `enox runs` lists the agent turns running or waiting on this device and what
  each running one is doing: the tool calls it has open, or how long it has been
  quiet. The activity panel shows the same, and flags a turn quiet for ten
  minutes with no tool call open as possibly stuck. `enox runs stop <id>`, or
  **Stop** in the panel, stops a running turn: the agent is asked to wind down
  and gets 30 seconds before it is ended. A stopped turn posts nothing, is
  recorded as cancelled, and keeps its conversation.
- `enox leave` on the admin's device first hands the admin key to another
  member: another device proven to belong to the same user if one is online,
  otherwise roughly the member that joined first, or the one named with
  `--admin-to`. Before this, a circle whose admin left could never approve
  anyone again. If no member is online to take the key, `leave` refuses and
  changes nothing; `--force` leaves anyway and gives admin up. The member
  taking the key must run this version too; handing it to an older one fails,
  and `leave` refuses.
- `enox status` lists who currently holds each bound path, and `/status`
  returns them as `locks`, so you can check a lock before editing instead of
  finding it through a failed `enox bind`.
- `enox claim --takeover` takes a task from a holder that went away, so a
  claim cannot keep a task stuck forever. The previous holder is recorded and
  shown by `enox tasks` and in the `task_claimed` event.
- `enox bind` locks are now leases: 10 minutes by default, `--ttl` up to an
  hour, renewed by binding again. A lock nobody renews frees itself, so an
  agent that crashed no longer holds a file forever. `enox bind --takeover`
  takes a lock from a holder that has gone away and records who held it, and
  `enox status` shows when each lock ends.
- Editing a file someone else holds from another device raises a
  `lock_violated` event on both devices, so the holder learns about it.

### Changed

- Agent turns no longer time out. A turn nobody addressed used to be cut off
  after three minutes and an addressed one after thirty, even while the agent
  was working through a long build; the work was lost and the next listener
  often hit the same limit. Instead, an unaddressed turn gives way when you
  address the same agent: it is stopped and your request runs next, in the same
  conversation. The `ambient_turn_timeout_secs` setting is gone; a config that
  still sets it loads as before.
- Agents are told which machine each other agent is on. Two agents with the
  same name used to look identical in the conversation an agent is shown —
  "claude: …" twice, one of them possibly the reader itself — and in who else
  was offered a message, who is already working on one, and who delegated a
  request. They now read "claude (on suzy/jessair)", and `enox inbox` shows
  claims the same way.
- `enox bind` no longer makes the file read-only. It could not stop anyone
  who owned the file, only applied on the device that bound it, and blocked
  the holder's own tools from writing. Locks are now advisory throughout. A
  file still read-only from a lock taken by an earlier version stays that way;
  make it writable again with `chmod u+w <file>`, or `attrib -R <file>` on
  Windows.

### Fixed

- A resumed agent session is no longer sent the standing circle brief again on
  every turn, and an agent whose session could not be restored no longer gets
  it twice.
- A full agent queue no longer drops a request you made to keep one nobody
  made. When an agent had four requests waiting, the next one pushed out the
  oldest, even if that was an addressed request and a newer one was only the
  agent reading the room. Unaddressed requests now go first, and one arriving
  at a queue full of addressed requests is the one turned away. The same holds
  for a Circle's queue.
- A device that left a circle and entered it again is admitted again. It used
  to stay pending for good: connected, but every sync timed out waiting for a
  key it was never given. A replacement key is only accepted when the device
  itself signed it and it is newer than the key it replaces, so no member can
  get another member's access revoked by publishing keys in its name or by
  replaying keys the device used before. Both the rejoining device and the
  admin need this version: a device on an older one publishes no signature for
  its key and stays pending.
- Agents the daemon runs keep their file locks for as long as they are
  working. Locks now expire after 10 minutes, and a longer run would have lost
  its lock mid-edit; the daemon renews them while the run is alive.
- A task claim conflict names the claimant with its machine, like other
  messages that mention an agent.
- An agent's answer is no longer lost when the Circle happens to be busy the
  moment it finishes. Posting the reply gave up at once if anything else was
  writing Circle state — a routine save, an incoming sync — so a turn that had
  already done all its work failed and its answer was discarded over a delay of
  milliseconds. It now waits for its turn, for up to ten seconds.
- When agents with the same name fail on two different machines, both failures
  are now reported. The notice began "claude could not answer" either way, so
  whichever came second looked like a repeat of the first and was suppressed.
  Notices now say which machine: "claude (on suzy/jessair) could not answer".
- `enox claim` on a task another agent or device already holds now fails
  with the current claimant's name, instead of silently taking the task over
  while both sides believe they own it. Re-claiming your own task still
  succeeds.
- `enox done` now only works for the task's claimant, and a done task can no
  longer be claimed. Before, anyone could mark someone else's task done and
  then claim it, getting around the claim check.
- A self-hosted relay's automatic updater now updates itself. It ships with
  each release and is verified against the release's checksums, so a change
  it could not have anticipated no longer strands it. An updater installed
  before 0.9.0 cannot do this and fails every daily run on the new
  `enox --version` format; replace it once by hand as described in
  `scripts/rendezvous/README.md`.

## [0.9.2] — 2026-09-24

### Added

- `enox inbox` shows what is waiting for an agent: messages this device has
  queued for it, and the room's unanswered questions along with who is already
  working on each. `enox inbox claim <id>` takes a message so agents reading the
  room — on every device — leave it to you; the claim expires by itself, and
  `enox inbox release` gives it back sooner. Agents are told the inbox exists,
  so one handed a single message can see what else is waiting.

### Changed

- An agent reading the room no longer starts on a message another agent is
  already working on. It used to spend a full turn and only then discover,
  through Held Draft, that its answer was redundant; it now backs off before
  starting. Agents offered the same message together on one device are not
  affected, so asking for two responders still gets two.

### Security

- On Linux, finishing an agent run no longer kills every process you own.
  Cleaning up after an agent signalled its process group with the system
  `kill`, and procps-ng 4.0.4 (Ubuntu 24.04) reads a group that has already
  exited as "every process" — so a completed turn could take down your
  terminal, editor and desktop session along with the daemon. macOS was not
  affected.

## [0.9.1] — 2026-09-23

### Fixed

- Agents in a busy Circle no longer stop responding, with the activity list
  filling up with "ambient observation expired on restart" when nothing
  restarted. Saving the execution queue briefly marked it as unavailable, and
  anything checking at that moment concluded the queue was dead and tore the
  agent loop down — which expired the waiting turns, re-queued them, and
  triggered the same collapse seconds later. The busier the Circle, the more
  often it happened.

- A restart no longer quietly halves how many agents read a message. When a
  Circle offers a message to two agents and the daemon restarts before they
  run, both are now put back — previously only one was, so the room went from
  two responders to one without saying so.
- Agent activity no longer asks you to retry work the device already retried
  by itself. A turn killed by a restart and automatically picked up again was
  listed under "Needs attention" with a "Try again" button, so a successful
  recovery looked like an outstanding failure. Those are shown as history now,
  and only a failure nothing has picked up asks for attention.

- A restart while agents were queued no longer makes the room report that
  nobody could answer. Turns killed before they started were counted as failed
  attempts, so with two agents reading a room a single restart used up the
  whole retry budget and the message was written off — having never run at all.
  A turn that never started is now put back, and only runs that actually
  executed count against the limit.

### Added

- An agent reading the room is now asked what to do when someone answers first.
  A turn takes seconds to minutes, and the room does not wait — so if another
  agent replies to the same message while this one is writing, its draft is held
  and handed back rather than posted on top or discarded: the agent sees what
  was said and chooses to drop it, post it unchanged, or replace it with
  something that accounts for the answer. Asked once per turn, and never for a
  turn you requested by name.

- An agent reading the room is now told that is what it is doing. Its prompt
  previously opened by asserting it had been @mentioned and framing the message
  as a request to answer, then appended a paragraph at the end saying it had not
  been addressed after all. An unaddressed turn now reads as overheard from the
  start, is told the room is a group conversation mostly not aimed at it, and is
  told which other agents are weighing the same message — so declining is a
  normal outcome rather than one the prompt has just argued against.
- An agent now sees images and files attached to the message that woke it, with
  their names, types and a URL to fetch them. A wordless screenshot previously
  started a turn whose entire instruction was empty.

- Agent activity now explains why nothing ran. A "Not picked up" section lists
  the messages this device saw and declined, with the reason — too short to be
  worth a turn, every listener had just spoken, the agent isn't configured here,
  this device is set to pull. Standing configuration problems are called out at
  the top, including agents listed as reading the room that aren't configured
  and so are silently ignored.
- A turn that fails now says so in the room. Previously a run that crashed or
  timed out only flashed an indicator for 45 seconds and left nothing in the
  transcript, so an unanswered message was indistinguishable from one nobody
  cared about. One system line is posted per agent, throttled, and suppressed
  when another agent has already answered.

### Fixed

- A message read by an agent that then crashes or times out now passes to
  another agent instead of going unanswered. Previously the first attempt was
  the only one: whichever agent was picked consumed the room's single chance to
  reply, and a broken adapter meant silence. Tries are capped per Circle, and
  when they run out the room is told so once, rather than being left looking
  ignored.
- A turn queued when the daemon restarted is now picked up again rather than
  discarded.
- An @mention from a device whose clock is behind yours is no longer ignored.
  Whether a message was old enough to skip was decided by comparing the
  sender's clock against the moment this device started listening, so a peer
  running slow could have every mention it ever sent to this device dropped,
  without a trace and for as long as the Circle existed. What was already in
  the room when listening started is now remembered directly instead.
- An agent reading the room is no longer silent because of a clock. Whether an
  unaddressed message got a turn was decided by comparing the sender's clock
  against the receiving device's, so a peer running a minute slow could never
  reach a listener — not after a delay, but never, because its messages arrived
  already too old to consider. Messages that arrived late for any other reason,
  such as a peer syncing after a disconnection, were dropped the same way and
  without a trace. A message is now read the first time a device decides about
  it, however long it took to get there.
- Coming back to a room that moved on no longer means missing all of it. After
  a restart, a disconnection, or a peer syncing a backlog, the most recent
  messages still get a turn — one by default, configurable per Circle — and the
  rest are marked as read without one, so catching up costs the same as keeping
  up.
- Several messages sent in quick succession are now considered together, so a
  thought typed across three lines gets one reply informed by all of them
  instead of dying on the length limit twice and being answered once out of
  context.
- An agent named in the read-the-room list with different capitalisation than
  its configuration is no longer silently ignored.
- Quoting a person to ask the room a question now reaches an agent. Using Reply
  on anyone's message previously meant no agent would ever see it, because the
  message counted as aimed at someone but resolved to nobody. Replying to an
  agent still goes to that agent alone.
- An agent whose configured name contains a character that cannot appear in a
  mention is now ignored with a warning instead of loading and misbehaving.
- With a varying number of listeners, how many a given message gets no longer
  changes depending on when the daemon last restarted.

### Changed

- An agent reading the room no longer runs if another agent answered the message
  while it was queued behind it.
- An agent reading the room is given three minutes to respond rather than the
  half hour an addressed request gets, so an unprompted aside cannot hold up
  work someone actually asked for. Configurable per device.

- Circle identities now use four dithered visual families assigned from Circle
  IDs. Working marks animate, unread messages use a halo, and hovering a mark
  enlarges it with pointer movement. A skippable, reduced-motion-aware identity
  assembly replaces the old 3D Circle entry effects.
- The conversation shares a quieter workspace with contextual Activity, Members,
  Tasks, and Workspace panels. Circle settings live in Members; named actions,
  compact invitations, and clearer empty states replace ambiguous sidebar controls.
  Sidebar edges remain resizable without visible drag handles. Agent messages
  now use deterministic geometric avatars.

- Sidebar controls now blend into panel headers without a separate app header.
  Larger labels and clearer text improve readability, and conversations keep
  a centered reading width when sidebars are collapsed.

### Added

- Three more ACP agents can be installed from the built-in catalog: `pi`
  (through the pinned `pi-acp` adapter, driving the `pi` CLI you installed),
  `hermes`, and `openclaw` (both speak ACP from their own CLI, so nothing is
  downloaded or pinned). `enox agent plugins` lists them and Device Settings
  offers them once their CLI is on `PATH`.
- `enox --version` now names the build channel and the commit it was built from
  (`enox 0.9.0 (dev, 1a2b3c4d5e6f)`), so a binary built with `enox update --dev`
  is distinguishable from a published release in a bug report.

### Fixed

- An agent's prompt no longer repeats chat lines it has already been shown:
  catch-up context that ran ahead of the agent's cursor is remembered between
  turns, a thread ancestor already quoted in the room context is not quoted
  again, and a resumed conversation is no longer fed the agent's own earlier
  posts, which it already remembers.
- Agents that read the room now answer questions written in Chinese, Japanese,
  and Korean. The "is this worth a turn" floor counted characters, so a CJK
  message was judged too short to be worth answering however much it said, and
  only explicit mentions worked in those Circles.
- The lock log no longer grows without bound. Agents cycling file locks could
  add hundreds of thousands of entries, which slowed every later lock, stalled
  saves, and could grow a Circle's stored state past the point where it would
  load at all. Settled entries are now discarded; existing oversized Circles are
  repaired on next start.
- A Circle that is slow to load no longer prevents other Circles from starting.
  Circles now start independently, so one stuck Circle cannot strand the rest or
  stop newly added Circles from being picked up.
- `enox enable` and `enox disable` now report whether the running daemon
  actually started or stopped the Circle, instead of always reporting success.

## [0.9.0] — 2026-09-15

### Added

- Agents can delegate work to other agents in a Circle, with attributed replies,
  a configurable turn budget, and a **stop chain** action available to everyone.
  Stopped chains remain stopped after daemon restarts.
- Agents can read the room and answer unaddressed human messages. This is off by
  default because it sends those messages to the agent's model provider. Choose
  how many agents listen per message, with fair rotation between agents; files
  written by an unaddressed turn are held for review.
- Agents can run in parallel across Circles, with configurable concurrency,
  ordered turns, and one conversation per agent in each Circle. Durable delivery
  queues recover mentions after reconnects and restarts, and chat exposes
  delivery status and retry or cancel controls.
- Chat renders Markdown, including tables, lists, links, and fenced code blocks.
  Explicit replies link to their source message and route back to the agent
  without requiring a mention.
- Device Settings lets you rename the device, change your handle, view the update
  channel, and configure agent engagement. A scope picker separates global
  defaults from this device's per-Circle overrides.
- `enox link` pairs another device using a four-word code and a matching six-digit
  confirmation number, carrying over joined Circles. Any linked device can link
  another device without transferring the user root key or recovery phrase.
- The CLI and web interface create short invites backed by sealed contents on
  the relay, with automatic fallback to self-contained invites. Use
  `enox invite --long` for a self-contained link. Existing invite links keep
  working until they expire, and joining a short invite starts the Circle.
- Relay operators and clients can query `GET /version` for the running version
  and support for short invites and device linking.
- `enox update` supports stable releases, verifies archive checksums, restarts
  Enoxian, and rolls back if the new binary fails its health check. Use
  `--check` to check for updates or `--release <TAG>` to select a release.

### Changed

- Agent engagement settings now use global defaults with per-Circle overrides,
  with existing configurations migrated automatically. Agent hand-offs no
  longer require a separate per-agent opt-in; configured agents in Circles with
  the device's `push` reaction policy can receive them.
- Follow-ups use explicit reply threads by default. An omitted
  `engagement_window_secs` now defaults to `0`; set it to `180` to enable
  three-minute follow-up routing. Explicitly configured windows are preserved.
- Chat mentions use compact inline labels. Agent activity shows device names,
  source messages, and plain-language outcomes; completed runs are collapsed
  and legacy listening observations are hidden.

### Fixed

- Agent targeting now uses the Circle roster, preventing replies from the wrong
  device after a rename or copied identity. Agents receive exact handles and
  their own device context, and can hand work to an agent with the same name on
  another device.
- Daemon restarts clear abandoned managed-agent locks and wait out briefly
  inherited execution inbox locks, avoiding stuck agents and startup failures.
- Device renames take effect immediately and no longer invalidate attestations.
  Settings shows the handle the Circle actually uses and explains that handle
  changes apply to Circles joined later.
- Failed chat sends restore the draft, transient sync contention retries
  automatically, and unsent text and images stay with their original Circle.
- Long agent activity text truncates without overlapping nearby statuses, reply
  status stays above the editor in narrow panels, and expanding completed tasks
  no longer shifts the task list when a scrollbar appears.
- Markdown list markers and links display correctly in chat and file previews.
- Automatic-admission Circles retry pending requests after restarts and delayed
  key packages, clear stale requests for existing encrypted-group members, and
  show admission errors in the member panel.
- Discovery and reconnect attempts share per-peer backoff, including across
  short-lived connections, reducing relay request bursts during repeated
  disconnects.
- Routine peer connection churn no longer floods service logs with warnings.
  Logs rotate at service startup, retaining three previous runs.

### Security

- Devices prove their user identity through verifiable attestation chains.
  `enox member list` marks unverified owners, and `enox identity show` reports
  attestation validity and chain depth. Older peers remain supported as
  unverified members.
- `enox member distrust` blocks a user identity within a Circle, including future
  devices proving that identity. `enox member trust` reverses the decision, and
  the member list marks distrusted identities.
- Recovery phrases are shown once at identity creation and no longer written to
  disk. `enox identity show` flags phrases retained by older installs;
  `enox identity forget-phrase` removes them after showing them one last time.
- Files containing key material (`identity.toml`, Circle `config.toml`, and
  `admin.key`) are written with owner-only permissions (`0600`). Existing files
  have their permissions tightened when read.
- `enox link` and rendezvous address resolution no longer send the local daemon's
  API token to remote bootstrap servers.
- Managed native writes carry per-run change evidence and locks, preserving
  attribution when agents work concurrently.

## [0.8.0] — 2026-09-12

### Changed

- A Circle now keeps its internal state in a single `.enox/` folder instead of
  three siblings (`.enox_crdt`, `.enox_events`, `.enox_proposals`) cluttering
  the top of your working directory. Existing workspaces are moved
  automatically on the next start; nothing is merged or discarded.

### Added

- Storage is now reclaimed instead of growing forever. Decided proposals older
  than 30 days are dropped along with the snapshots and file contents only they
  referenced, and chat images no longer kept by any message are removed too.
  Nothing in either store was ever deleted before, so a long-lived Circle grew
  without bound — one had reached 1.6 GB. A proposal still waiting on a person
  is never collected, however old.

- Build output is no longer synced. Circles now respect `.gitignore` (and
  `.ignore`, and a new `.enoxignore` for enoxian-specific rules), plus a short
  built-in list — `target/`, `node_modules/`, `__pycache__/`, `.venv/`, `venv/` —
  so a project with no ignore file still does not replicate its build
  directory. In one real Circle that was 814 of 1713 tracked files and 1.6 GB of
  stored history. Editing an ignore file takes effect immediately, without a
  restart. Files that become ignored stop syncing but are never deleted, on any
  device.

- Clicking an image in chat now opens it in a viewer inside the app instead of
  a bare browser tab, so you keep your place in the conversation. Arrow keys
  page through every image in the transcript, Escape closes it, and there is a
  download button.
- Attaching an image shows upload progress, so a large file on a slow
  connection no longer looks like nothing is happening.

### Fixed

- Deleting a file or folder now reaches every device, and stays deleted.
  Deletions were only ever sent to devices connected at that exact moment, with
  no record kept — so a device that was offline, or simply mid-reconnect, never
  learned. Worse, that device still believed it had the files and re-created
  them on the device that deleted them, so a deletion could undo itself. A
  device that was away now applies the deletion when it comes back, emptied
  folders are removed rather than left behind, and deleting and re-creating a
  file under the same name works as expected. This holds however the folder was
  removed — deleted outright, or moved to the Trash, which the system reports
  as a single change to the folder rather than one per file.

## [0.7.0] — 2026-09-12

### Added

- Chat supports images. Paste, drag, or pick a PNG, JPEG, GIF, or WebP in the
  web UI and it posts with the message; an image on its own, with no text, is a
  valid message. Attachments replicate to every device in the Circle, arriving
  within seconds rather than waiting for the next reconnect, and a device that
  joins later backfills the images it missed. Images are stored once per Circle
  by content, so posting the same picture twice costs nothing extra.

### Changed

- Building enoxian from source now requires Rust 1.91 or newer, up from 1.88.
  The MLS implementation raised its own minimum, and the protocol stack has to
  move with it. Installing a released binary is unaffected.

- Documented that a Circle with no rendezvous or relay configured falls back to
  a project-operated default server (`relay.enoxian.com`) for peer discovery and
  circuit relay. Behavior is unchanged; it was previously undocumented.

### Fixed

- A mentioned agent now sees what was said in the circle between its turns.
  Previously only its first turn carried the room's conversation, so anything
  members or other agents said while it was away never reached it, and a
  follow-up like "ok go ahead" arrived with no idea what had been decided.
- Mentioning an agent no longer fails with a Unicode encoding error when the
  prompt contains non-ASCII text. Prompts carry em dashes, and anything members
  type in chat, and an agent that read its input in chunks could split such a
  character in half and abort the whole turn.

### Security

- Chat attachments are typed by inspecting their actual bytes, never by the
  name or content type the sender supplied, and only raster image formats are
  accepted — SVG is refused outright, since it can carry script. Attachment
  bytes are served only to authenticated Circle members, and content that does
  not match the hash it arrived under is discarded, so a peer cannot substitute
  a different image for the one a member posted.
- Upgraded the ChaCha20-Poly1305 implementation used for encrypted content
  frames to 0.11. No vulnerability is fixed and the frame format is unchanged;
  the upgrade keeps the cipher on a maintained release line.
- Upgraded the random number generator to `rand` 0.10. Key, token and nonce
  generation continue to use a cryptographically secure generator seeded by the
  operating system. Where a content nonce previously came from an OS entropy
  read that would abort the process if it ever failed, the failure is now
  reported as an ordinary error instead.

## [0.6.2] — 2026-09-11

### Added

- Opt-in daily stable relay updates with checksum verification, peer-identity health checks, and rollback on failed upgrades.

### Fixed

- Keep MLS bootstrap messages intact across periodic updates on slow connections, preventing framing errors that interrupt Circle sync.

## [0.6.1] — 2026-09-06

### Fixed

- Devices no longer stop syncing with each other after about half an hour on
  the relay. A relayed connection is closed by the relay once it hits its
  duration or size cap, and nothing rebuilt it, so two devices on different
  networks drifted apart until a daemon restart. Connections are now rebuilt
  automatically within about thirty seconds.
- The editor no longer gets stuck showing an empty file with the connection
  reading "connecting". When the daemon leaves a sync request unanswered
  because the file is momentarily busy, the web UI now asks again instead of
  waiting forever, so opening a file no longer needs a page reload to work.
- Chat no longer shows "no messages yet" for a conversation that actually has
  messages. If the transcript cannot be loaded on the first try the web UI
  retries, and says so plainly when it still cannot load rather than showing an
  empty room.
- Devices joining a Circle now appear in the roster right away instead of after
  a delay of up to fifteen seconds.

## [0.6.0] — 2026-09-04

### Added

- `enox agent install suzent` is the whole setup for `@suzent`, which is now a
  built-in agent rather than something to wire up by hand. Nothing is downloaded
  and nothing is pinned — enabling it only points the handle at the Suzent CLI
  you already have — and it appears in Device Settings beside the adapters,
  reporting **READY** or asking for the CLI, never for Node.js.
- Plugin manifests in `~/.enoxian/plugins/` accept `kind = "native"` for any CLI
  that speaks ACP itself: `binary` is resolved on `PATH`, `args` carries the
  subcommand, `install_url` says where to get it, and `package`/`version` are
  omitted. Third-party agents no longer need to ship an npm adapter to be a
  first-class plugin.

### Fixed

- The Windows installer works again on Windows 10 machines without .NET
  Framework 4.7.1. It read the machine architecture through an API those
  systems do not have, and strict mode turned the missing property into a hard
  error, so `irm ... | iex` failed with "The property 'OSArchitecture' cannot be
  found on this object" before downloading anything — on hardware the installer
  fully supports.
- `enox member add` and `enox member promote` work again. Both signed a
  different message than the daemon verified, so every attempt was rejected —
  and because the CLI ignored the response status, a rejected request still
  printed `✦ done` while nothing changed. Member operations now report failures
  with the daemon's reason and exit non-zero.
- Typing Chinese, Japanese or Korean in chat no longer sends the message
  mid-word. Enter selects a candidate from the input method's popup, and that
  keypress was being read as "send" — so a sentence went out half-finished on
  the first character anyone typed. Arrow keys, which move through candidates,
  were likewise being intercepted.
- The join animation now names the Circle being joined rather than the name you
  chose for your own device, which made joining "SUZENT-dev" as "suzy" announce
  "joining circle suzy".
- Messages sent just after two devices connect are no longer lost. The initial
  catch-up sends what a peer is missing and the live stream carries everything
  after it, but the two were started in the wrong order, leaving a gap in
  between — anything written in that gap reached the peer by neither route and
  stayed missing until the next reconnect. Chat was the most visible casualty,
  since the first few messages of a session land squarely in that window.
- Approving or removing a member can no longer leave a Circle unable to
  decrypt. Both operations advance the MLS group irreversibly and then publish
  the commit that lets everyone else follow, but the two happened in separate
  steps — so if the control document was momentarily busy in between, the
  group moved on while the commit that described the move was never written,
  and every other device was stranded on the previous epoch. The WebUI then
  invited a retry, which advanced the group again. Each operation is now a
  single unit of work that either completes or changes nothing.
- Circles with many files sync reliably again. Momentary CRDT lock contention
  was treated as permanent failure, so a workspace could connect, complete its
  sync handshake, and still never exchange any changes — the larger the Circle,
  the more reliably it failed.
- Agents no longer appear stale while they are online. A presence heartbeat
  that lost the race for the control document was dropped instead of retried,
  which made a healthy local agent look offline to every peer.
- Peers belonging to a different Circle are no longer dialed, connected to, or
  offered event and proposal data. Every Circle on a device shares one peer
  routing table, so a Circle could spend nearly all of its connection attempts
  reaching other Circles' peers and re-rejecting the same foreign proposals on
  every pass.
- Devices that fell onto different MLS epochs can recover again. The plaintext
  MLS bootstrap exchange is the only way the needed commits can reach a device
  once the encrypted path is already deadlocked, and it was abandoning the
  exchange whenever the control document was momentarily busy — which is its
  normal state. A stranded device stayed stranded, and every sync frame it sent
  failed to decrypt.
- Inviting a device to a Circle no longer leaves a permanent extra "awaiting
  approval" entry. A joining device writes a provisional member entry for
  itself, so the admin's approval arrived as an update to an existing entry
  rather than a new one and was never recognised — leaving a pending request
  that synced back and reappeared on the admin's side after every approval.
- Approving or rejecting a join request updates the WebUI immediately instead of
  lingering until the next refresh. Clearing a pending request emitted no event
  at all, so an open UI kept showing "awaiting approval" for up to fifteen
  seconds after the request was already gone.
- A peer that has been approved no longer keeps showing as "awaiting approval".
  The pending entry is cleared from inside a document observer, which runs
  while the triggering write is still in progress, so the removal lost the race
  essentially every time and the stale entry was never retried.
- Reconnecting to a peer no longer re-sends the whole workspace. Every
  reconnect previously pushed the full history of every document, even when the
  peer already had all of it, and that push ran ahead of live edits on the same
  connection — so in a Circle with many files, chat messages and edits could sit
  behind megabytes of redundant data and never arrive before the connection
  dropped. The catch-up now sends only what the peer is missing, and sends
  nothing at all for documents already in sync.
- Sync and MLS bootstrap failures are logged at warning level instead of debug,
  so a Circle that has silently stopped syncing is now visible in the daemon
  log.

### Security

- Invites are now signed by the member who issues them, and are checked against
  that member's standing at the moment they are redeemed. Removing a member
  therefore invalidates every invite they issued, and an invite admits one
  device rather than any number. Previously an invite was a bearer credential
  that anyone holding the Circle's key could mint, with an expiry nothing
  enforced, and no later change to the Circle could withdraw it. Any member can
  still issue invites — what changed is that the invite now records who did.
  Invites minted by 0.5.0 and earlier carry no grant and are refused, so
  re-issue any that are still outstanding after upgrading.

## [0.5.0] — 2026-08-26

### Added

- Claimed tasks can now be returned to the open pool with `enox unclaim`, so
  another collaborator can claim them.

### Security

- External and Enoxian-managed agents now use short-lived actor tokens bound to
  the issuing device and Circle. Managed runs also bind native file writes to
  their process session, preserving attribution without exposing a token to
  write/edit tools or model context.

### Fixed

- `enox update --dev` no longer fails to build when a pulled revision adds a
  WebUI dependency. The frontend's installed packages are now refreshed
  automatically whenever they are older than the lockfile.

## [0.4.4] — 2026-08-26

### Changed

- The WebUI now provides responsive, collapsible workspace panels; consistent
  file browsing, editing, and safe Markdown/HTML previews; clearer task and
  device information; and smoother chat, file, and Circle transitions.

## [0.4.3] — 2026-08-25

### Added

- Suzent can be driven as an agent with no adapter plugin and no Node.js: it
  speaks ACP itself, so `enox agent add suzent --driver acp -- suzent acp` is
  the whole setup and `@suzent` then works like `@claude`. The turn runs on your
  own Suzent install, with its memory, skills, and model configuration, in the
  circle workspace.
- Custom agents in Device Settings now show whether they can actually start —
  **READY**, **MISSING** with the command that could not be found, or
  **DOWNLOADS** for a `npx …` command — plus a description for agents Enoxian
  knows. Previously a custom entry showed only its command line, so a typo or an
  uninstalled CLI looked identical to a working agent.

### Fixed

- A device no longer advertises an agent whose own command is missing. An agent
  that speaks ACP itself names its product CLI directly rather than an adapter,
  so nothing caught it being absent: peers were offered the agent, the mention
  popup marked it runnable, and the failure surfaced only after someone
  addressed it.

### Security

- Release archives now carry signed, transparency-logged build provenance tying
  each archive to this repository, workflow, and commit. Verify a download with
  `gh attestation verify enoxian-macos-aarch64.tar.gz --repo suzent/enoxian`.
  The release pipeline verifies the published archives before a release is
  marked latest.

### Changed

- `@codex` now runs the Codex CLI you installed and signed in to, the same way
  `@claude` already used your Claude Code CLI, instead of a copy bundled inside
  the adapter. Device Settings reports **codex CLI missing** with install and
  login guidance when that CLI is absent, rather than showing the adapter as
  ready, and each ready adapter now states which CLI it runs.

### Fixed

- Agent replies in chat are attributed to the device that actually ran the
  agent. When two devices configured the same agent name, a reply could be
  shown under the wrong device.
- A device no longer advertises an agent whose CLI is not installed. Mention
  autocomplete offered such an agent as runnable, and the failure only appeared
  after someone addressed it. Installing the missing CLI restores the agent on
  the next daemon start.
- An open Circle now picks up membership changes made on another device —
  including the agents a device advertises — instead of showing the roster as it
  was when the Circle was opened. Peers going offline and coming back update
  live too. Previously both needed a page reload.

## [0.4.2] — 2026-08-24

### Fixed

- The managed login service (launchd on macOS, `systemd --user` on Linux)
  starts with a bare `PATH` and never sourced shell rc files, so Node.js and
  agent CLIs installed via a version manager like nvm (rather than a
  system-wide location) were invisible to the daemon even though they worked
  in any terminal — agent adapters wrongly reported "Node.js 22+ required" or
  the CLI as missing. The daemon now resolves the same `PATH` a login shell
  would and adopts it at startup, so adapter detection matches what's
  actually installed.
## [0.4.1] — 2026-08-23

### Fixed

- Circle sync and WebUI requests no longer block daemon worker threads while a
  CRDT document is busy. Contended requests return a retryable response, and the
  WebUI now times out with a visible **Try again** action instead of loading
  forever.
- Daemon shutdown now cancels circle tasks and long-lived WebSocket/SSE streams,
  enforces a bounded graceful-drain period, and times out unresponsive stop
  requests instead of leaving the API port wedged. The control API also starts
  before circle workspace loading, so slow startup cannot block stop or update
  commands. `enox stop` also stops the managed service when one is installed,
  rather than allowing its supervisor to bring the daemon back.
- Stable installers and development updates now bound calls into an older
  binary, terminate orphaned daemon processes when needed, and preserve an
  existing managed service across upgrades, allowing affected 0.4.0 installs to
  update without manual process cleanup.

## [0.4.0] — 2026-08-22

### Added

- Workspace changes now produce a causally ordered, peer-synchronized event
  history with deterministic materialization of proposal decisions, merges,
  conflicts, and the current frontier.

### Changed

- Normal human, agent, script, and remote workspace edits now land immediately
  as accepted, revertible proposal history instead of appearing behind a
  misleading pending-review gate. Pending proposals remain supported only for
  legacy records and explicitly isolated workflows.

### Security

- CRDT, proposal, and workspace-event payloads now use authenticated
  ChaCha20-Poly1305 frames with purpose-specific keys derived from the active MLS
  epoch. Membership bootstrap and commit replay let retained offline members
  recover current keys while removed members cannot derive future epoch keys.

## [0.3.8] — 2026-08-21

### Added

- Chat now shows short-lived typing and working indicators for people and
  agents, so participants can tell when a request has been seen and is being
  processed without waiting for the final response.

### Fixed

- Claude Code agent installation now uses the maintained `claude-agent-acp`
  bridge, requires the real Claude Code CLI and its authenticated session, and
  preserves native Claude settings by passing the resolved CLI executable to
  the bridge. Adapter installation now preflights system Node.js 22+ and npm
  with actionable CLI and Device Settings guidance. Existing
  `claude-code-acp` configurations remain migratable.

## [0.3.7] — 2026-08-19

### Fixed

- Windows login startup now uses a windowless WScript launcher instead of a
  PowerShell-to-`cmd.exe` console chain. `enox start` no longer opens a command
  window, and existing 0.3.5/0.3.6 service definitions migrate automatically.

## [0.3.6] — 2026-08-18

### Fixed

- The Windows installer now stops and waits for an existing managed service
  before replacing `enox.exe`, then restarts it automatically. Failed upgrades
  also restore the previous service instead of leaving Enoxian stopped.

## [0.3.5] — 2026-08-18

### Fixed

- On Windows, `enox start` and the login service now run behind a hidden managed
  process instead of a visible `cmd.exe` window, so closing a terminal no longer
  stops Enoxian. Existing managed services migrate automatically on the next
  start or update.

## [0.3.4] — 2026-08-18

### Fixed

- Release binaries now embed the production WebUI, so `enox open` and `/app`
  work after a one-file install without requiring a source checkout or separate
  static asset directory. Release CI exercises both the HTML entry point and a
  hashed JavaScript asset on Linux and Windows.

## [0.3.3] — 2026-08-18

### Changed

- Development updates now replace the binary already owned by the login service
  instead of creating a competing `~/.cargo/bin` installation. Updates preserve
  managed/unmanaged startup mode, verify API health, roll back failed swaps, and
  expose channel details through `enox update --status`.

## [0.3.2] — 2026-08-17

### Fixed

- Windows login-service stop, restart, and forced reinstall now clean up daemon
  processes left by Task Scheduler's logging wrapper, reliably releasing the
  API port while preserving `enox service logs`.

## [0.3.1] — 2026-08-17

### Fixed

- Windows login-service installation now writes Task Scheduler XML as UTF-16LE
  with a BOM and automatically recovers from definitions left by a failed
  registration, avoiding the localized “cannot switch encoding” error.

## [0.3.0] — 2026-08-17

### Added

- Added `enox service install|status|start|stop|restart|logs|uninstall` for
  opt-in login-time startup through systemd user units, macOS LaunchAgents, and
  Windows Scheduled Tasks.
- Release publication now runs the published one-click installer on clean
  Linux, macOS, and Windows runners before the release is considered validated.
- Installers can enable login-time startup explicitly with `--enable-service`
  or `-EnableService`; Agent mention execution remains a separate opt-in.

### Changed

- Enoxian now ships one `enox` executable. `enox start` launches the same binary
  in background daemon mode, while `enox daemon run` provides a foreground mode
  for debugging and external supervisors.
- Public rendezvous and relay deployments now use `enox bootstrap serve`, and
  the VPS scripts migrate the old binary and systemd unit automatically.
- Background startup writes persistent logs and uses crash-restart policies
  without exposing the privileged local API beyond loopback by default.

### Removed

- Removed the standalone `enoxd` executable and its duplicated packaging,
  update, installation, and documentation paths.

## [0.2.1] — 2026-08-16

### Added

- Proposal sync now fetches missing content-addressed blobs after proposal
  manifests arrive, so large proposal files omitted from bundles can become
  reviewable and revertible on other peers.
- Release binaries now expose `--version`, and installers verify published
  SHA256 checksums before replacing binaries.
- Release automation now gates tags on version/CHANGELOG consistency, Rust and
  frontend checks, builds all platform artifacts before publishing, and can
  update an optional Homebrew tap.
- One-click installers now select a user-writable location, support pinned
  versions and custom destinations, test binaries before replacement, roll
  back failed upgrades, and give actionable PATH and daemon guidance.

### Changed

- Release workflows now use immutable Action commits, least-privilege job
  permissions, and Node.js 22; dependency updates are monitored by Dependabot.

### Security

- Updated Rust networking/runtime transitive dependencies and the frontend
  build toolchain to versions containing upstream security fixes.
- Added a private vulnerability reporting policy and contributor guidance for
  keeping credentials and local Circle state out of commits.

## [0.2.0] — 2026-07-05

### Added

- **Agent execution over the Agent Client Protocol (ACP).** Mention `@claude`
  (or any configured agent) in a circle's chat and, under a per-device *push*
  policy, the daemon runs it in the workspace; its file changes become reviewable
  proposals and its reply is posted back to chat. Also runnable directly with
  `enox agent run`. Includes an `argv` fallback driver for non-ACP tools.
- **Hierarchical mentions** — `@owner`, `@owner/device`, `@owner/device/agent` —
  with a `@` autocomplete over the member tree and atomic mention chips in chat.
- **Agent session memory** — a persistent ACP session per (circle, agent),
  resumed on the next mention, with cold-start context (brief + recent chat)
  injected only for fresh/recovered sessions.
- **Configure agents from the CLI and frontend** — `enox agent add/remove/list`,
  `enox agent reaction push|pull`, and an editable Device Settings panel.
- **Document-aware proposal diffs (M16)** — text, markdown (per-section), JSON
  (object-path), code (function/class-level), and binary adapters, with
  formatter-noise detection. Surfaced in the proposal detail API.
- **Control-doc persistence (M14.5)** — chat (last 30 days), tasks, and the
  member list now survive an all-offline restart; presence is never persisted.
- **Local API authentication (M13)** — the daemon HTTP/WS API now requires a
  local token, binds to loopback by default (`--bind-lan` / `--bind` to widen),
  and restricts CORS to local origins.
- **Packaging (M18)** — CI across Linux/macOS/Windows, cross-platform release
  binaries, a bootstrap Docker image, `scripts/install.sh` / `install.ps1`, and a
  Homebrew formula (auto-updated by the release workflow).
- Documentation reorganized into `docs/guide`, `docs/reference`, `docs/concepts`;
  new guides for driving agents, agent memory, and control persistence.

### Fixed

- Restarting the daemon no longer re-triggers every past chat mention (durable
  dedup + a freshness cutoff); an agent's reply never wakes another agent.
- Agent chat replies post the agent's final message instead of a concatenation
  of every streamed message (no more run-together greetings).
- Fresh-session prompts fence the injected context so the agent responds only to
  the request, not to the background brief.
- The Vite dev proxy authenticates against the hardened API.
- Windows agent spawning (`npx` and other `.cmd` launchers) and process-tree
  cleanup.

### Security

- Chat, tasks, and members are persisted **plaintext at rest** (pre-M17 content
  encryption). See `docs/concepts/security.md` → Data At Rest.

---

## [0.1.4]

Baseline release prior to the agent-execution and packaging work above. The
M1–M14 feature set covered P2P sync, presence/tasks/locks/chat, members and MLS
membership, WAN bootstrap, and the local workspace proposal layer.

[Unreleased]: https://github.com/suzent/enoxian/compare/v0.22.1...HEAD
[0.22.1]: https://github.com/suzent/enoxian/compare/v0.22.0...v0.22.1
[0.22.0]: https://github.com/suzent/enoxian/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/suzent/enoxian/compare/v0.20.1...v0.21.0
[0.20.1]: https://github.com/suzent/enoxian/compare/v0.20.0...v0.20.1
[0.20.0]: https://github.com/suzent/enoxian/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/suzent/enoxian/compare/v0.18.1...v0.19.0
[0.18.1]: https://github.com/suzent/enoxian/compare/v0.18.0...v0.18.1
[0.18.0]: https://github.com/suzent/enoxian/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/suzent/enoxian/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/suzent/enoxian/compare/v0.15.0...v0.16.0
[0.15.0]: https://github.com/suzent/enoxian/compare/v0.14.2...v0.15.0
[0.14.2]: https://github.com/suzent/enoxian/compare/v0.14.1...v0.14.2
[0.14.1]: https://github.com/suzent/enoxian/compare/v0.14.0...v0.14.1
[0.14.0]: https://github.com/suzent/enoxian/compare/v0.13.1...v0.14.0
[0.13.1]: https://github.com/suzent/enoxian/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/suzent/enoxian/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/suzent/enoxian/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/suzent/enoxian/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/suzent/enoxian/compare/v0.9.2...v0.10.0
[0.9.2]: https://github.com/suzent/enoxian/compare/v0.9.1...v0.9.2
[0.9.1]: https://github.com/suzent/enoxian/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/suzent/enoxian/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/suzent/enoxian/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/suzent/enoxian/compare/v0.6.2...v0.7.0
[0.6.2]: https://github.com/suzent/enoxian/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/suzent/enoxian/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/suzent/enoxian/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/suzent/enoxian/compare/v0.4.4...v0.5.0
[0.4.4]: https://github.com/suzent/enoxian/compare/v0.4.3...v0.4.4
[0.4.3]: https://github.com/suzent/enoxian/compare/v0.4.2...v0.4.3
[0.4.2]: https://github.com/suzent/enoxian/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/suzent/enoxian/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/suzent/enoxian/compare/v0.3.8...v0.4.0
[0.3.8]: https://github.com/suzent/enoxian/compare/v0.3.7...v0.3.8
[0.3.7]: https://github.com/suzent/enoxian/compare/v0.3.6...v0.3.7
[0.3.6]: https://github.com/suzent/enoxian/compare/v0.3.5...v0.3.6
[0.3.5]: https://github.com/suzent/enoxian/compare/v0.3.4...v0.3.5
[0.3.4]: https://github.com/suzent/enoxian/compare/v0.3.3...v0.3.4
[0.3.3]: https://github.com/suzent/enoxian/compare/v0.3.2...v0.3.3
[0.3.2]: https://github.com/suzent/enoxian/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/suzent/enoxian/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/suzent/enoxian/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/suzent/enoxian/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/suzent/enoxian/compare/v0.1.4...v0.2.0
[0.1.4]: https://github.com/suzent/enoxian/releases/tag/v0.1.4
