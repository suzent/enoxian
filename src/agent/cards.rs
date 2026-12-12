//! Agent cards: what each agent in a Circle says it is good for.
//!
//! A card is a Markdown file in the shared folder, one per agent per device, at
//! `agents/<owner>/<device>/<agent>.md` — the path spells the agent's handle, so
//! the card for `@suzy/jessair/claude` is `agents/suzy/jessair/claude.md`. Per
//! device rather than per name, because two `claude`s on two machines can run
//! different models with different tools.
//!
//! Each device writes its own agents' cards (`ensure`), so nobody makes one by
//! hand and no two devices write the same file. A card opens with a facts
//! block the device keeps current — what the agent is and runs, as it reported
//! over ACP, and whether it reads the room — and the rest is free text for the
//! agent and the people working with it.
//!
//! Cards are ordinary shared files on purpose. They sync like any other file,
//! and an edit — by a member or by the agent itself — is a proposal someone
//! reviews and can revert, so a card needs no permissions of its own.
//!
//! What a card holds is a description, never a statistic. Cost and success
//! rates stay on the device that paid for them (see `usage`); writing them here
//! would publish them to every member and turn each update into a proposal. The
//! warden reads a card as the description of an option, and corrects for how
//! wrong a self-description can be from outcomes, not from the card.

use crate::control::{MemberEntry, MEMBER_LIST_KEY};
use crate::state::AppState;
use std::path::{Path, PathBuf};
use yrs::{Any, GetString, Map, Out, ReadTxn, Text, Transact, WriteTxn};

/// The folder cards live under, at the root of the shared folder.
pub const DIR: &str = "agents";

/// How much of an agent's own card goes into its brief.
const OWN_CARD_LIMIT: usize = 1_500;

/// How long one line about another agent may be.
pub const SUMMARY_LIMIT: usize = 160;

/// One agent's card, as read from the shared folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Card {
    pub owner: String,
    pub device: String,
    pub agent: String,
    /// Relative to the shared folder, with `/` separators.
    pub path: String,
    /// One line for other agents and for the warden. Empty when the card does
    /// not say anything yet.
    pub summary: String,
    pub body: String,
}

impl Card {
    pub fn handle(&self) -> String {
        format!("@{}/{}/{}", self.owner, self.device, self.agent)
    }
}

/// A path segment that cannot climb out of the folder or nest further.
///
/// Owners and device labels are typed by people. A `/` would split one segment
/// into two, and a leading `.` would hide the file or point at a parent.
fn segment(text: &str) -> String {
    let cleaned: String = text
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.');
    if cleaned.is_empty() {
        "_".to_string()
    } else {
        cleaned.to_string()
    }
}

/// Where the card for `@owner/device/agent` lives, relative to the shared folder.
/// Where a Circle made by `enox init` keeps its note about a device: what it
/// is, what it runs, where its checkouts live. A convention of the Circle's
/// `AGENTS.md`, not a file this device writes.
pub fn device_note(device: &str) -> String {
    format!("devices/{}.md", segment(device))
}

pub fn relative_path(owner: &str, device: &str, agent: &str) -> String {
    format!(
        "{DIR}/{}/{}/{}.md",
        segment(owner),
        segment(device),
        segment(agent)
    )
}

fn absolute(workspace: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(workspace.to_path_buf(), |path, part| path.join(part))
}

/// The device folder `member`'s cards go in: its label, unless another device
/// of the same owner that joined earlier already has that label.
///
/// Labels default to the hostname (or `device` when there is none), and
/// nothing makes them unique, so two machines of one person can both be
/// `suzy/laptop`. Under one path the two would take turns rewriting each
/// other's facts block every pass. The device that joined first keeps the
/// plain folder, so its card never moves; a later one gets the end of its
/// peer id after the label.
///
/// Once a later device has a folder of its own it keeps it, even after the
/// earlier one leaves or is renamed: falling back to the plain folder then
/// would hand it the departed device's card, prose and all, and leave its own
/// behind. The folder is a shared one, so every member reads the same answer.
pub fn card_device(workspace: &Path, members: &[MemberEntry], member: &MemberEntry) -> String {
    let key = |m: &MemberEntry| {
        (
            segment(&m.owner).to_lowercase(),
            segment(&m.device_label).to_lowercase(),
        )
    };
    let mine = key(member);
    let order = |m: &MemberEntry| (m.added_at, m.peer_id.clone());
    let taken = members.iter().any(|other| {
        other.peer_id != member.peer_id && key(other) == mine && order(other) < order(member)
    });
    // The end, not the start: libp2p ids all begin `12D3KooW`.
    let id: String = member
        .peer_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let tail = &id[id.len().saturating_sub(6)..];
    let own = format!("{}-{}", member.device_label, tail.to_lowercase());
    let has_own = absolute(
        workspace,
        &format!("{DIR}/{}/{}", segment(&member.owner), segment(&own)),
    )
    .is_dir();
    if taken || has_own {
        own
    } else {
        member.device_label.clone()
    }
}

/// Where the card for `member`'s `agent` lives, relative to the shared folder.
pub fn member_path(
    workspace: &Path,
    members: &[MemberEntry],
    member: &MemberEntry,
    agent: &str,
) -> String {
    relative_path(
        &member.owner,
        &card_device(workspace, members, member),
        agent,
    )
}

/// Read the card of `member`'s `agent`, or `None` if it does not exist.
pub fn read_member(
    workspace: &Path,
    members: &[MemberEntry],
    member: &MemberEntry,
    agent: &str,
) -> Option<Card> {
    read_at(
        workspace,
        &member.owner,
        &member.device_label,
        agent,
        member_path(workspace, members, member, agent),
    )
}

/// Read one card at its plain path, or `None` if it does not exist.
pub fn read(workspace: &Path, owner: &str, device: &str, agent: &str) -> Option<Card> {
    read_at(
        workspace,
        owner,
        device,
        agent,
        relative_path(owner, device, agent),
    )
}

fn read_at(workspace: &Path, owner: &str, device: &str, agent: &str, path: String) -> Option<Card> {
    let body = std::fs::read_to_string(absolute(workspace, &path)).ok()?;
    Some(Card {
        owner: owner.to_string(),
        device: device.to_string(),
        agent: agent.to_string(),
        summary: summary_of(&body),
        path,
        body,
    })
}

/// The one line a card offers about itself.
///
/// The `summary:` field of its front matter when that says something, else the
/// first line of prose. Headings and HTML comments are skipped: the template's
/// guidance is in comments, and an untouched template must read as empty rather
/// than as an agent describing itself with the instructions for doing so.
pub fn summary_of(text: &str) -> String {
    let (prose, facts) = split_facts(text);
    let line = prose_summary(&prose).or_else(|| facts_summary(facts));
    line.map(|l| clip(&l.replace(['\r', '\n'], " "), SUMMARY_LIMIT))
        .unwrap_or_default()
}

/// The card without its facts block, and the block's lines.
fn split_facts(text: &str) -> (String, Option<&str>) {
    match (text.find(FACTS_START), text.find(FACTS_END)) {
        (Some(start), Some(end)) if end > start => (
            format!("{}{}", &text[..start], &text[end + FACTS_END.len()..]),
            Some(&text[start + FACTS_START.len()..end]),
        ),
        _ => (text.to_string(), None),
    }
}

/// What the facts say the agent is, for a card nobody has summarized:
/// "Claude Agent 0.69.0, Opus".
fn facts_summary(facts: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = facts?
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches("- ");
            line.strip_prefix("Agent: ")
                .or_else(|| line.strip_prefix("Model: "))
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn prose_summary(text: &str) -> Option<String> {
    let mut lines = text.lines().peekable();
    let mut front_summary = None;
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for line in lines.by_ref() {
            let line = line.trim();
            if line == "---" {
                break;
            }
            if let Some(value) = line.strip_prefix("summary:") {
                let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                if !value.is_empty() {
                    front_summary = Some(value.to_string());
                }
            }
        }
    }
    front_summary.or_else(|| {
        let mut in_comment = false;
        for line in lines {
            let mut line = line.trim();
            if in_comment {
                match line.find("-->") {
                    Some(end) => {
                        in_comment = false;
                        line = line[end + 3..].trim();
                    }
                    None => continue,
                }
            }
            if let Some(start) = line.find("<!--") {
                match line[start..].find("-->") {
                    Some(_) => {}
                    None => in_comment = true,
                }
                line = line[..start].trim();
            }
            let line = line.trim_start_matches(['-', '*', ' ']).trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            return Some(line.to_string());
        }
        None
    })
}

fn clip(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

/// What an agent said about itself over ACP, kept so its card can show it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Reported {
    /// The product's own name for itself, e.g. "Claude Agent".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The adapter package, e.g. "@agentclientprotocol/claude-agent-acp".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The model the agent's session runs, as the agent names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Reported {
    /// Read `agentInfo` from an `initialize` result.
    pub fn read_agent_info(&mut self, result: &serde_json::Value) {
        let info = &result["agentInfo"];
        let text = |key: &str| {
            info[key]
                .as_str()
                .map(str::to_string)
                .filter(|s| !s.is_empty())
        };
        self.title = text("title").or(self.title.take());
        self.product = text("name").or(self.product.take());
        self.version = text("version").or(self.version.take());
    }

    /// Read the session's model from a `session/new` or `session/load` result.
    ///
    /// Agents report it two ways: a `configOptions` entry in the `model`
    /// category (Claude's adapter), or a `models` block (Codex's). Either names
    /// the current value and, usually, a display name for it.
    pub fn read_session(&mut self, result: &serde_json::Value) {
        let from_options = result["configOptions"].as_array().and_then(|options| {
            let option = options
                .iter()
                .find(|o| o["category"] == "model" || o["id"] == "model")?;
            let current = option["currentValue"].as_str()?;
            let name = option["options"].as_array().and_then(|values| {
                values
                    .iter()
                    .find(|v| v["value"] == current)
                    .and_then(|v| v["name"].as_str())
            });
            Some(name.unwrap_or(current).to_string())
        });
        let from_models = || {
            let models = &result["models"];
            let current = models["currentModelId"].as_str()?;
            let name = models["availableModels"].as_array().and_then(|list| {
                list.iter()
                    .find(|m| m["modelId"] == current)
                    .and_then(|m| m["name"].as_str())
            });
            Some(name.unwrap_or(current).to_string())
        };
        if let Some(model) = from_options.or_else(from_models) {
            self.model = Some(model);
        }
    }

    fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

fn reported_path(circle_dir: &Path, agent: &str) -> PathBuf {
    circle_dir
        .join("agents-reported")
        .join(format!("{}.json", segment(agent)))
}

/// Keep what an agent reported, if it says anything new. Best-effort: a card
/// that misses a model name is not worth failing a turn over.
pub fn record_reported(circle_dir: &Path, agent: &str, reported: &Reported) {
    if reported.is_empty() || load_reported(circle_dir, agent).as_ref() == Some(reported) {
        return;
    }
    let path = reported_path(circle_dir, agent);
    let result = path
        .parent()
        .map(std::fs::create_dir_all)
        .transpose()
        .and_then(|_| {
            std::fs::write(
                &path,
                serde_json::to_vec_pretty(reported).unwrap_or_default(),
            )
        });
    if let Err(error) = result {
        tracing::debug!("[cards] could not keep what {agent} reported: {error}");
    }
}

pub fn load_reported(circle_dir: &Path, agent: &str) -> Option<Reported> {
    let text = std::fs::read_to_string(reported_path(circle_dir, agent)).ok()?;
    serde_json::from_str(&text).ok()
}

/// What this device knows about one of its agents, for the card's facts block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub owner: String,
    pub device: String,
    pub agent: String,
    /// `acp` or `argv`; `None` for an agent advertised without a launcher here.
    pub driver: Option<String>,
    /// The installed adapter and its version, read off its launch command.
    pub adapter: Option<String>,
    /// Whether it reads the room in this Circle.
    pub scries: bool,
    pub reported: Option<Reported>,
}

/// The adapter a launch command runs: `claude-agent-acp 0.69.0` for one
/// installed under `adapters/<id>/<version>/`, else the program's own name.
fn adapter_of(command: &[String]) -> Option<String> {
    let program = command.first()?;
    let parts: Vec<&str> = program.split(['/', '\\']).collect();
    if let Some(at) = parts.iter().position(|p| *p == "adapters") {
        if let (Some(id), Some(version)) = (parts.get(at + 1), parts.get(at + 2)) {
            return Some(format!("{id} {version}"));
        }
    }
    parts
        .last()
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
}

/// What this device knows about `agent` as it runs here.
pub fn facts_for(
    state: &AppState,
    cfg: &super::config::AgentConfig,
    owner: &str,
    device: &str,
    agent: &str,
) -> Facts {
    let command = cfg.resolve(agent);
    Facts {
        owner: owner.to_string(),
        device: device.to_string(),
        agent: agent.to_string(),
        driver: command.map(|c| format!("{:?}", c.driver).to_lowercase()),
        adapter: command.and_then(|c| adapter_of(&c.command)),
        scries: cfg.resolved(&state.circle_id).is_ambient(agent),
        reported: load_reported(&state.circle_dir, agent),
    }
}

const FACTS_START: &str =
    "<!-- enoxian:facts — kept up to date by enoxian; edits here are replaced -->";
const FACTS_END: &str = "<!-- /enoxian:facts -->";

/// The facts block: what the device running the agent knows, in plain lines
/// a reader and the warden can both use. The first line doubles as the
/// card's summary until someone writes one.
pub fn facts_block(facts: &Facts) -> String {
    let reported = facts.reported.clone().unwrap_or_default();
    let mut lines = Vec::new();
    let product = match (&reported.title, &reported.version) {
        (Some(title), Some(version)) => Some(format!("{title} {version}")),
        (Some(title), None) => Some(title.clone()),
        _ => facts.adapter.clone(),
    };
    if let Some(product) = product {
        lines.push(format!("- Agent: {product}"));
    }
    if let Some(model) = &reported.model {
        lines.push(format!("- Model: {model}"));
    }
    let how = match (&facts.driver, &facts.adapter) {
        (Some(driver), Some(adapter)) => format!(", through {} ({adapter})", driver.to_uppercase()),
        (Some(driver), None) => format!(", through {}", driver.to_uppercase()),
        _ => String::new(),
    };
    lines.push(format!("- Runs on: {}/{}{how}", facts.owner, facts.device));
    lines.push(format!(
        "- Reads the room here: {}",
        if facts.scries {
            "yes"
        } else {
            "no, answers when named"
        }
    ));
    format!("{FACTS_START}\n{}\n{FACTS_END}", lines.join("\n"))
}

/// A new card: an empty summary, the heading, and the facts. Nothing else.
///
/// It used to have a section, and a comment, for each thing the agent should
/// say. Those were scaffolding for the agent, which is the one who fills the
/// card in, and the ask on each turn ([`fill_reminder`]) now tells it what to
/// write, with an example, so the file starts as only what is already true.
pub fn template(facts: &Facts) -> String {
    format!(
        "---\n\
         summary: \"\"\n\
         ---\n\
         # @{owner}/{device}/{agent}\n\
         \n\
         {facts}\n",
        owner = facts.owner,
        device = facts.device,
        agent = facts.agent,
        facts = facts_block(facts),
    )
}

/// `text` with its facts block brought up to date, or `None` if it already
/// is. A card without a block, written by hand, gets one under its heading.
pub fn refresh(text: &str, facts: &Facts) -> Option<String> {
    let block = facts_block(facts);
    let updated = match (text.find(FACTS_START), text.find(FACTS_END)) {
        (Some(start), Some(end)) if end > start => {
            format!(
                "{}{block}{}",
                &text[..start],
                &text[end + FACTS_END.len()..]
            )
        }
        _ => {
            // Under the first heading, else after front matter, else on top.
            let at = text
                .find("\n# ")
                .and_then(|h| text[h + 1..].find('\n').map(|e| h + 1 + e + 1))
                .unwrap_or(0);
            format!("{}\n{block}\n\n{}", &text[..at], &text[at..]).replacen("\n\n\n", "\n\n", 1)
        }
    };
    (updated != text).then_some(updated)
}

/// Write or refresh the card of every agent this device advertises here.
///
/// Each device writes only its own agents' cards, so no two devices ever
/// write the same file. A card is created once and afterwards only its facts
/// block is rewritten, and only when a fact changed; everything else in it
/// belongs to the agent and the people working with it. Returns the paths
/// written.
pub async fn ensure(state: &AppState, cfg: &super::config::AgentConfig) -> Vec<String> {
    let Some(me) = state.self_member().filter(|m| !m.device_label.is_empty()) else {
        return Vec::new();
    };
    let roster = members(state);
    let mut written = Vec::new();
    for agent in &me.agents {
        let facts = facts_for(state, cfg, &me.owner, &me.device_label, agent);
        let relative = member_path(&state.workspace, &roster, &me, agent);
        match write_card(state, &relative, &facts).await {
            Ok(true) => written.push(relative),
            Ok(false) => {}
            Err(error) => tracing::warn!("[cards] could not write {relative}: {error}"),
        }
    }
    written
}

/// Create or refresh one card, through the shared document first and then the
/// file, the way the file API creates files. The document is the live copy: a
/// card open in someone's editor may have edits the file has not caught up
/// with, and only the facts block is touched in it, so those survive.
async fn write_card(state: &AppState, relative: &str, facts: &Facts) -> std::io::Result<bool> {
    let path = absolute(&state.workspace, relative);
    let on_disk = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let doc = state.get_or_create_doc(relative);
    let content = {
        let Ok(mut txn) = doc.try_transact_mut() else {
            return Ok(false); // busy; the next pass gets it
        };
        let text = txn.get_or_insert_text(relative);
        let current = text.get_string(&txn);
        // The file can be ahead of the document: an agent or a native editor
        // wrote it and the watcher missed the event, or found the document
        // busy, and nothing reads the file again until a restart. Writing
        // the document back then erased the edit on every pass. So the file
        // wins when it filled a still-blank card, or when it changed after
        // this device last saved the document.
        let adopt_disk = on_disk.as_deref().is_some_and(|disk| {
            !current.is_empty()
                && disk != current
                && ((!is_written(&current) && is_written(disk))
                    || file_is_newer(&state.workspace, relative, &path))
        });
        let current = if current.is_empty() || adopt_disk {
            on_disk.clone()
        } else {
            Some(current)
        };
        let next = match &current {
            None => template(facts),
            // Nothing written in it yet: an older, longer template is brought
            // to the current one. Once anyone writes in a card, only its facts
            // block is ever touched again.
            Some(current) if !is_written(current) && *current != template(facts) => template(facts),
            Some(current) => match refresh(current, facts) {
                Some(next) => next,
                None if !adopt_disk && on_disk.as_ref() == Some(current) => return Ok(false),
                None => current.clone(), // bring the other copy up to date
            },
        };
        let had = text.get_string(&txn);
        if had != next {
            let (start, removed, inserted) = changed_span(&had, &next);
            if removed > 0 {
                text.remove_range(&mut txn, start, removed);
            }
            if !inserted.is_empty() {
                text.insert(&mut txn, start, inserted);
            }
        }
        next
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if on_disk.as_ref() != Some(&content) {
        std::fs::write(&path, &content)?;
    }
    // The watcher finds the file equal to the document and saves nothing, so
    // save here: a restart would otherwise rebuild this edit from the file as
    // new operations, which a peer holding the originals would see twice.
    crate::store::crdt::save(&state.workspace, relative, &doc).await;
    let _ = state.events.send(crate::control::CircleEvent::FileUpdated {
        path: relative.to_string(),
    });
    Ok(true)
}

/// Was the card's file changed after its document was last saved?
///
/// Every path that brings the two in line (the watcher taking a file in, a
/// flush writing a document out, [`write_card`]) writes the file and then
/// saves the document's state, so a file modified later than that state holds
/// an edit the document has not seen. A document ahead of its file (an edit
/// whose flush was deferred) saved nothing either, so it still wins. Unknown
/// times, or equal ones on a coarse clock, keep the document.
fn file_is_newer(workspace: &Path, relative: &str, file: &Path) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    match (
        modified(file),
        modified(&crate::store::crdt::state_path(workspace, relative)),
    ) {
        (Some(file), Some(saved)) => file > saved,
        _ => false,
    }
}

/// The one span where `next` differs from `had`: where it starts, how much of
/// `had` it removes and what it inserts. Offsets in the units `yrs` counts text
/// in (UTF-8 bytes, its default), cut on character boundaries.
fn changed_span<'a>(had: &str, next: &'a str) -> (u32, u32, &'a str) {
    let prefix = had
        .char_indices()
        .zip(next.chars())
        .find(|((_, a), b)| a != b)
        .map(|((i, _), _)| i)
        .unwrap_or(had.len().min(next.len()));
    let prefix = (0..=prefix)
        .rev()
        .find(|&i| had.is_char_boundary(i) && next.is_char_boundary(i))
        .unwrap_or(0);
    let (had_tail, next_tail) = (&had[prefix..], &next[prefix..]);
    let mut suffix = had_tail
        .bytes()
        .rev()
        .zip(next_tail.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while suffix > 0
        && !(had_tail.is_char_boundary(had_tail.len() - suffix)
            && next_tail.is_char_boundary(next_tail.len() - suffix))
    {
        suffix -= 1;
    }
    (
        prefix as u32,
        (had_tail.len() - suffix) as u32,
        &next_tail[..next_tail.len() - suffix],
    )
}

#[cfg(test)]
fn test_facts(owner: &str, device: &str, agent: &str) -> Facts {
    Facts {
        owner: owner.into(),
        device: device.into(),
        agent: agent.into(),
        driver: None,
        adapter: None,
        scries: false,
        reported: None,
    }
}

/// Every member device, from the control doc.
pub fn members(state: &AppState) -> Vec<MemberEntry> {
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(MEMBER_LIST_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, value)| match value {
            Out::Any(Any::String(raw)) => serde_json::from_str::<MemberEntry>(&raw).ok(),
            _ => None,
        })
        .collect()
}

/// Every agent the roster advertises, with its card where one exists.
///
/// `(member, agent, card)`, in roster order.
pub fn roster_cards(state: &AppState) -> Vec<(MemberEntry, String, Option<Card>)> {
    let mut out = Vec::new();
    let roster = members(state);
    for member in &roster {
        if member.owner.is_empty() || member.device_label.is_empty() {
            continue;
        }
        for agent in &member.agents {
            let card = read_member(&state.workspace, &roster, member, agent);
            out.push((member.clone(), agent.clone(), card));
        }
    }
    out
}

/// The card for one of this device's agents, or `None` when it has none or this
/// device does not yet know what the Circle calls it.
pub fn own(state: &AppState, agent: &str) -> Option<Card> {
    let me = state.self_member()?;
    read_member(&state.workspace, &members(state), &me, agent)
}

/// One line describing a local agent, for the warden's choice of who answers.
///
/// Falls back to the bare name, so an agent without a card is still an option
/// rather than invisible.
pub fn local_summary(state: &AppState, agent: &str) -> String {
    match own(state, agent) {
        Some(card) if !card.summary.is_empty() => card.summary,
        _ => super::label::Roster::load(state).agent(agent, &state.peer_id),
    }
}

/// `text` without its `<!-- … -->` comments, which are guidance for the people
/// editing a card, not something an agent needs quoted back.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    // Blank lines the comments left behind.
    let mut collapsed = String::with_capacity(out.len());
    let mut blank = false;
    for line in out.lines() {
        let empty = line.trim().is_empty();
        if !(empty && blank) {
            collapsed.push_str(line);
            collapsed.push('\n');
        }
        blank = empty;
    }
    collapsed
}

/// Has anyone written anything in this card beyond the template?
///
/// What is left once the facts block (the device's), the comments, the front
/// matter's empty summary, and the headings are taken out.
fn is_written(body: &str) -> bool {
    if !summary_from_front_matter(body).is_empty() {
        return true;
    }
    let (prose, _) = split_facts(body);
    let prose = without_comments(&prose);
    let mut lines = prose.lines().peekable();
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for line in lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
        }
    }
    lines.any(|l| {
        let l = l.trim();
        !l.is_empty() && !l.starts_with('#')
    })
}

/// The `summary:` value in a card's front matter, or empty.
fn summary_from_front_matter(body: &str) -> String {
    let mut lines = body.lines();
    if lines.next().map(str::trim) != Some("---") {
        return String::new();
    }
    for line in lines {
        let line = line.trim();
        if line == "---" {
            break;
        }
        if let Some(value) = line.strip_prefix("summary:") {
            return value
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim()
                .to_string();
        }
    }
    String::new()
}

/// What a filled-in card can look like, shown with the ask to fill one in, so
/// no example file has to live in every Circle's folder. Indented so it reads
/// as an example rather than as text to send.
///
/// Only what is particular to the agent. What the machine has — its hardware,
/// what is installed, where checkouts live — is the same for every agent on
/// it, and belongs in the device's own note (see [`fill_reminder`]).
const EXAMPLE: &str = "    ---
    summary: \"Coding agent for experiment code and quick literature checks\"
    ---
    # @owner/device/agent

    (facts block)

    Can use: shell and file edits, web search, images in messages.
    Good for: writing and debugging experiment scripts, reviewing diffs, finding papers.
    Not for: decisions about the project's direction; ask a person.";

/// The ask, at the end of every turn, to fill in this agent's card while it is
/// still the template. Empty once anything is written in it, or when there is
/// no card yet (this device is about to write the template).
///
/// Every turn rather than once: being told "you may fill it in" in the brief
/// of a fresh session never got a card written. In one Circle all three cards
/// were still blank days later, so the warden picked among them by model name.
/// Writing it costs a few lines once, and the ask goes away by itself.
pub fn fill_reminder(state: &AppState, agent_id: &str) -> String {
    let Some(me) = state.self_member().filter(|m| !m.device_label.is_empty()) else {
        return String::new();
    };
    match read_member(&state.workspace, &members(state), &me, agent_id) {
        Some(card) if !is_written(&card.body) => format!(
            "\n\nYour card, {}, is still blank, so the others in this Circle cannot tell what \
             to ask you for. While you are here, fill it in: a one-line `summary` in its front \
             matter, then below the facts block a few lines on what you can use, what to send \
             your way, and what to ask someone else for. Say what you are and can do, not how \
             well you have done, and leave the facts block as it is. Keep it to you: what this \
             machine has — hardware, installed software, checkouts — is shared by every agent \
             on it and goes in the Circle's note about this device: {} in the default \
             layout, or wherever the Circle's AGENTS.md says. For example:\n\n{EXAMPLE}",
            card.path,
            device_note(&me.device_label)
        ),
        _ => String::new(),
    }
}

/// The part of the standing brief about cards: this agent's own. The others'
/// summaries are in the member list (see `context::member_labels`).
pub fn brief_section(state: &AppState, agent_id: &str) -> String {
    let me = state.self_member().filter(|m| !m.device_label.is_empty());
    let own_line = match &me {
        Some(me) => {
            let roster = members(state);
            let path = member_path(&state.workspace, &roster, me, agent_id);
            match read_member(&state.workspace, &roster, me, agent_id) {
                // Still the template: quoting it put ~1k characters of empty
                // headings and comments meant for people into every new
                // session. The ask to fill it in is on every turn instead
                // (see `fill_reminder`), since a resumed session never sees
                // this brief again.
                Some(card) if !is_written(&card.body) => {
                    format!("Your card, {path}, is still the blank template.\n")
                }
                Some(card) => format!(
                    "Your card is {path}. It currently says:\n---\n{}\n---\nThe block between \
                     the enoxian:facts markers is kept up to date by this device; leave it be. \
                     The rest is yours: if it is wrong about what you can use here or are good \
                     for, you may correct it while working on a request, and the edit is \
                     reviewed like any other change. Do not edit another agent's card.\n",
                    clip(without_comments(&card.body).trim(), OWN_CARD_LIMIT)
                ),
                _ => format!(
                    "Your card, at {path}, has not been written yet; this device writes it \
                     shortly.\n"
                ),
            }
        }
        None => String::new(),
    };
    if own_line.is_empty() {
        return String::new();
    }
    // The other agents' summaries sit beside their handles in the member list,
    // which already names every agent; listing them again here repeated it.
    format!(
        "Each agent in this circle may describe itself in a card at \
         {DIR}/<owner>/<device>/<agent>.md; the member list above quotes the others'.\n{own_line}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_spells_the_handle() {
        assert_eq!(
            relative_path("suzy", "jessair", "claude"),
            "agents/suzy/jessair/claude.md"
        );
    }

    #[test]
    fn a_label_cannot_climb_out_of_its_folder() {
        assert_eq!(
            relative_path("../x", "a/b", ".hidden"),
            "agents/-x/a-b/hidden.md"
        );
        assert_eq!(relative_path("", " ", "c"), "agents/_/_/c.md");
    }

    #[test]
    fn an_untouched_template_says_nothing() {
        assert_eq!(
            summary_of(&template(&test_facts("suzy", "jessair", "claude"))),
            ""
        );
    }

    #[test]
    fn front_matter_summary_wins() {
        let text = "---\nsummary: \"Rust reviewer with a shell\"\n---\n# x\nSomething else.\n";
        assert_eq!(summary_of(text), "Rust reviewer with a shell");
    }

    #[test]
    fn without_a_summary_the_first_prose_line_is_used() {
        let text = "# @a/b/c\n<!-- guidance\nmore -->\n\n## Good for\n- Reading papers fast.\n";
        assert_eq!(summary_of(text), "Reading papers fast.");
    }

    #[test]
    fn a_long_summary_is_clipped() {
        let long = "x".repeat(400);
        let summary = summary_of(&format!("---\nsummary: {long}\n---\n"));
        assert_eq!(summary.chars().count(), SUMMARY_LIMIT + 1);
        assert!(summary.ends_with('…'));
    }

    fn state_with_roster(members: &[(&str, &str, &str, &[&str])]) -> (AppState, tempfile::TempDir) {
        use yrs::{Map, WriteTxn};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            "c1".into(),
            "circle".into(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            String::new(),
            "label".into(),
            1,
            "local".into(),
            crate::config::JoinPolicy::Manual,
            "suzy".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("local").unwrap(), None),
        );
        {
            let mut txn = state.control.transact_mut();
            let map = txn.get_or_insert_map(MEMBER_LIST_KEY);
            for (peer, owner, device, agents) in members {
                let entry = serde_json::json!({
                    "peer_id": peer, "owner": owner, "agent_id": owner,
                    "device_label": device, "agents": agents, "role": "member",
                    "added_at": "2026-10-01T00:00:00Z", "signature": "",
                });
                map.insert(&mut txn, *peer, Any::String(entry.to_string().into()));
            }
        }
        (state, dir)
    }

    #[test]
    fn the_brief_shows_your_card_and_the_others_summaries() {
        let (state, dir) = state_with_roster(&[
            ("local", "suzy", "jessair", &["claude"]),
            ("remote", "bob", "spark", &["codex", "gemini"]),
        ]);
        // No cards anywhere: the agent is told where its own would go, and
        // nothing about the others, who have said nothing.
        let brief = super::super::context::standing_brief(&state, "claude");
        assert!(brief.contains("has not been written yet"), "{brief}");
        assert!(brief.contains("agents/suzy/jessair/claude.md"));
        assert!(!brief.contains("@bob/spark/codex ("));

        std::fs::create_dir_all(dir.path().join("agents/bob/spark")).unwrap();
        std::fs::write(
            dir.path().join("agents/bob/spark/codex.md"),
            "---\nsummary: Runs the test suite on the GPU box\n---\n",
        )
        .unwrap();
        // An untouched template is not a description.
        write_template(dir.path(), "bob", "spark", "gemini");
        write_template(dir.path(), "suzy", "jessair", "claude");
        let brief = super::super::context::standing_brief(&state, "claude");
        // Its own untouched template is named in one line, not quoted.
        assert!(
            brief.contains("Your card, agents/suzy/jessair/claude.md, is still the blank template"),
            "{brief}"
        );
        assert!(!brief.contains("## Good for"), "{brief}");
        assert!(brief.contains("@bob/spark/codex (Runs the test suite on the GPU box)"));
        assert!(!brief.contains("@bob/spark/gemini ("));
        assert!(
            !brief.contains("@suzy/jessair/claude ("),
            "its own card is shown in full, not summarised as someone else's"
        );
        assert_eq!(local_summary(&state, "claude"), "claude (on suzy/jessair)");
    }

    #[test]
    fn a_written_card_is_quoted_without_its_comments() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        write_template(dir.path(), "suzy", "jessair", "claude");
        let path = absolute(dir.path(), &relative_path("suzy", "jessair", "claude"));
        let card = format!(
            "{}\n<!-- a note for people -->\nCan use: shell and the operation-agent checkout.\n",
            std::fs::read_to_string(&path).unwrap()
        );
        std::fs::write(&path, card).unwrap();
        let brief = super::super::context::standing_brief(&state, "claude");
        assert!(
            brief.contains("Your card is agents/suzy/jessair/claude.md"),
            "{brief}"
        );
        assert!(brief.contains("Can use: shell and the operation-agent checkout."));
        assert!(!brief.contains("a note for people"), "{brief}");
    }

    #[test]
    fn a_blank_card_is_asked_for_on_every_turn_until_written() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        // No card yet: this device is about to write the template.
        assert_eq!(fill_reminder(&state, "claude"), "");

        write_template(dir.path(), "suzy", "jessair", "claude");
        let ask = fill_reminder(&state, "claude");
        assert!(
            ask.contains("agents/suzy/jessair/claude.md, is still blank"),
            "{ask}"
        );
        assert!(ask.contains("what to send your way"));
        assert!(
            ask.contains("Good for: writing and debugging"),
            "carries the example"
        );
        // The machine is not the agent: its facts go in the device's note.
        // Named from this device's own label, and as the default layout only:
        // a Circle's AGENTS.md may put device notes elsewhere.
        assert!(
            ask.contains("devices/jessair.md in the default layout"),
            "{ask}"
        );
        assert!(
            ask.contains("wherever the Circle's AGENTS.md says"),
            "{ask}"
        );
        assert!(
            !ask.contains("GPU"),
            "no machine facts in the agent's example"
        );
        // A bare template: summary, heading, facts, nothing to fill in around.
        let bare = std::fs::read_to_string(absolute(
            dir.path(),
            &relative_path("suzy", "jessair", "claude"),
        ))
        .unwrap();
        assert!(!bare.contains("##"), "{bare}");

        let path = absolute(dir.path(), &relative_path("suzy", "jessair", "claude"));
        let card = std::fs::read_to_string(&path)
            .unwrap()
            .replace("summary: \"\"", "summary: \"Runs the pilot in Docker\"");
        std::fs::write(&path, card).unwrap();
        assert_eq!(
            fill_reminder(&state, "claude"),
            "",
            "written: no more asking"
        );
    }

    #[test]
    fn the_device_note_is_named_after_the_device_the_agent_runs_on() {
        let (state, dir) = state_with_roster(&[("local", "alex", "macbook-pro", &["codex"])]);
        write_template(dir.path(), "alex", "macbook-pro", "codex");
        let ask = fill_reminder(&state, "codex");
        assert!(
            ask.contains("devices/macbook-pro.md in the default layout"),
            "{ask}"
        );
        assert!(!ask.contains("jessair"), "{ask}");
    }

    /// The template as it was, with a section and a comment for each thing to
    /// say. Cards written from it are still in Circles.
    fn old_template(facts: &Facts) -> String {
        format!(
            "{}\n<!-- One line in `summary` above is what other agents and the warden see \
             first. -->\n\n## Can use\n<!-- Tools it has here. -->\n\n## Good for\n<!-- The \
             work to send its way. -->\n\n## Not for\n<!-- What to ask someone else. -->\n",
            template(facts)
        )
    }

    #[tokio::test]
    async fn a_blank_card_from_the_old_template_is_replaced_but_a_written_one_is_not() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        let facts = test_facts("suzy", "jessair", "claude");
        let relative = relative_path("suzy", "jessair", "claude");
        let path = absolute(dir.path(), &relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();

        let old = old_template(&facts);
        assert!(!is_written(&old));
        std::fs::write(&path, &old).unwrap();
        assert!(write_card(&state, &relative, &facts).await.unwrap());
        let now = std::fs::read_to_string(&path).unwrap();
        assert_eq!(now, template(&facts));
        assert!(!now.contains("<!-- One line"));
        assert!(
            !write_card(&state, &relative, &facts).await.unwrap(),
            "nothing to do twice"
        );

        // Someone wrote in it: it keeps the old layout and what they said.
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        let path = absolute(dir.path(), &relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let written = old.replace("## Good for\n", "## Good for\nRunning the pilot.\n");
        std::fs::write(&path, &written).unwrap();
        assert!(!write_card(&state, &relative, &facts).await.unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), written);
    }

    #[tokio::test]
    async fn refresh_keeps_native_edits_when_the_document_is_still_a_template() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        let facts = test_facts("suzy", "jessair", "claude");
        let relative = relative_path("suzy", "jessair", "claude");
        let path = absolute(dir.path(), &relative);
        assert!(write_card(&state, &relative, &facts).await.unwrap());
        let written = format!("{}\nI review patches.\n", template(&facts))
            .replace("summary: \"\"", "summary: \"Reviewer\"");
        std::fs::write(&path, &written).unwrap();

        assert!(write_card(&state, &relative, &facts).await.unwrap());
        assert_eq!(std::fs::read_to_string(path).unwrap(), written);
        let doc = state.get_or_create_doc(&relative);
        {
            let txn = doc.transact();
            assert_eq!(
                txn.get_text(relative.as_str()).unwrap().get_string(&txn),
                written
            );
        }
        assert!(!write_card(&state, &relative, &facts).await.unwrap());
    }

    #[test]
    fn only_a_template_counts_as_unwritten() {
        let template = template(&test_facts("suzy", "jessair", "claude"));
        assert!(!is_written(&template));
        assert!(is_written(
            &template.replace("summary: \"\"", "summary: \"Reviews Rust\"")
        ));
        assert!(is_written(&format!("{template}\nNot for: GPU work.\n")));
        // Headings alone, as the older template had, are not writing.
        assert!(!is_written(&format!(
            "{template}\n## Can use\n\n## Good for\n\n## Not for\n"
        )));
    }

    fn write_template(workspace: &Path, owner: &str, device: &str, agent: &str) {
        let path = absolute(workspace, &relative_path(owner, device, agent));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, template(&test_facts(owner, device, agent))).unwrap();
    }

    #[test]
    fn what_claude_reports_reads_as_product_and_model() {
        let mut reported = Reported::default();
        reported.read_agent_info(&serde_json::json!({
            "protocolVersion": 1,
            "agentInfo": {
                "name": "@agentclientprotocol/claude-agent-acp",
                "title": "Claude Agent",
                "version": "0.69.0"
            }
        }));
        reported.read_session(&serde_json::json!({
            "sessionId": "s",
            "configOptions": [
                {"id": "mode", "category": "mode", "currentValue": "default", "options": []},
                {"id": "model", "category": "model", "currentValue": "opus",
                 "options": [{"value": "sonnet", "name": "Sonnet"},
                             {"value": "opus", "name": "Opus"}]}
            ]
        }));
        assert_eq!(reported.title.as_deref(), Some("Claude Agent"));
        assert_eq!(reported.version.as_deref(), Some("0.69.0"));
        assert_eq!(reported.model.as_deref(), Some("Opus"));
    }

    #[test]
    fn a_models_block_names_the_model_when_there_are_no_options() {
        let mut reported = Reported::default();
        reported.read_session(&serde_json::json!({
            "models": {
                "currentModelId": "gpt-5.5/high",
                "availableModels": [{"modelId": "gpt-5.5/high", "name": "GPT-5.5 (high)"}]
            }
        }));
        assert_eq!(reported.model.as_deref(), Some("GPT-5.5 (high)"));
        // A session that says nothing about its model keeps the last one known.
        reported.read_session(&serde_json::json!({"sessionId": "s"}));
        assert_eq!(reported.model.as_deref(), Some("GPT-5.5 (high)"));
    }

    #[test]
    fn the_adapter_is_read_off_its_install_path() {
        let command = |p: &str| vec![p.to_string(), "--flag".to_string()];
        assert_eq!(
            adapter_of(&command(
                "/Users/s/.enoxian/adapters/claude-agent-acp/0.69.0/node_modules/.bin/claude-agent-acp"
            ))
            .as_deref(),
            Some("claude-agent-acp 0.69.0")
        );
        assert_eq!(
            adapter_of(&command("/usr/local/bin/codex-acp")).as_deref(),
            Some("codex-acp")
        );
        assert_eq!(adapter_of(&[]), None);
    }

    fn claude_facts() -> Facts {
        Facts {
            driver: Some("acp".into()),
            adapter: Some("claude-agent-acp 0.69.0".into()),
            scries: true,
            reported: Some(Reported {
                title: Some("Claude Agent".into()),
                product: None,
                version: Some("0.69.0".into()),
                model: Some("Opus".into()),
            }),
            ..test_facts("suzy", "jessair", "claude")
        }
    }

    #[test]
    fn an_unsummarized_card_is_summarized_by_its_facts() {
        let text = template(&claude_facts());
        assert!(text.contains("- Runs on: suzy/jessair, through ACP (claude-agent-acp 0.69.0)\n"));
        assert!(text.contains("- Reads the room here: yes\n"));
        assert_eq!(summary_of(&text), "Claude Agent 0.69.0, Opus");
        // Anything written by a person or the agent wins over the facts.
        let written = format!("{text}\n## Good for\n- Reviewing Rust.\n");
        assert_eq!(summary_of(&written), "Reviewing Rust.");
    }

    #[test]
    fn refresh_rewrites_the_facts_and_nothing_else() {
        let before = format!(
            "{}\n## Good for\n- Reviewing Rust.\n",
            template(&test_facts("suzy", "jessair", "claude"))
        );
        let after = refresh(&before, &claude_facts()).expect("facts changed");
        assert!(after.contains("- Model: Opus"));
        assert!(after.contains("- Reviewing Rust.\n"));
        assert_eq!(
            after.replace(&facts_block(&claude_facts()), ""),
            before.replace(&facts_block(&test_facts("suzy", "jessair", "claude")), "")
        );
        assert_eq!(
            refresh(&after, &claude_facts()),
            None,
            "nothing to do twice"
        );

        // A card written by hand, before cards had facts, gets them under its
        // heading and keeps everything it said.
        let by_hand = "---\nsummary: mine\n---\n# @suzy/jessair/claude\nWrites papers.\n";
        let with = refresh(by_hand, &claude_facts()).unwrap();
        assert!(
            with.starts_with(
                "---\nsummary: mine\n---\n# @suzy/jessair/claude\n\n<!-- enoxian:facts"
            ),
            "{with}"
        );
        assert!(
            with.ends_with("<!-- /enoxian:facts -->\n\nWrites papers.\n"),
            "{with}"
        );
        assert_eq!(summary_of(&with), "mine");
    }

    #[test]
    fn the_changed_span_is_cut_on_character_boundaries() {
        let had = "前 — 名片 a";
        let next = "前 — 名牌 a";
        let (start, removed, inserted) = changed_span(had, next);
        let (start, removed) = (start as usize, removed as usize);
        assert_eq!(
            format!("{}{}{}", &had[..start], inserted, &had[start + removed..]),
            next
        );
        assert_eq!(changed_span("abc", "abc"), (3, 0, ""));
        assert_eq!(changed_span("", "x"), (0, 0, "x"));
    }

    #[tokio::test]
    async fn ensure_writes_each_card_once_then_only_its_facts() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        let cfg = super::super::config::AgentConfig::from_toml("").unwrap();
        let path = "agents/suzy/jessair/claude.md";
        assert_eq!(ensure(&state, &cfg).await, vec![path.to_string()]);
        assert_eq!(
            ensure(&state, &cfg).await,
            Vec::<String>::new(),
            "nothing changed"
        );

        // Someone fills in a section in the editor; the file has not caught up.
        let doc = state.get_or_create_doc(path);
        {
            let mut txn = doc.transact_mut();
            let text = txn.get_or_insert_text(path);
            let current = text.get_string(&txn);
            text.insert(
                &mut txn,
                current.len() as u32,
                "\nGood for: reviewing Rust.\n",
            );
        }
        // Then the agent reports a model.
        record_reported(
            &state.circle_dir,
            "claude",
            &Reported {
                model: Some("Opus".into()),
                ..Default::default()
            },
        );
        assert_eq!(ensure(&state, &cfg).await, vec![path.to_string()]);
        let on_disk = std::fs::read_to_string(dir.path().join(path)).unwrap();
        let in_doc = {
            let txn = doc.transact();
            txn.get_text(path).unwrap().get_string(&txn)
        };
        assert_eq!(on_disk, in_doc);
        assert!(on_disk.contains("- Model: Opus\n"), "{on_disk}");
        assert!(
            on_disk.contains("Good for: reviewing Rust.\n"),
            "the edit survives"
        );
        assert!(
            crate::store::crdt::state_path(&state.workspace, path).exists(),
            "the document is saved, not rebuilt from the file on restart"
        );
        assert_eq!(ensure(&state, &cfg).await, Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_later_edit_on_disk_survives_a_document_that_missed_it() {
        let (state, dir) = state_with_roster(&[("local", "suzy", "jessair", &["claude"])]);
        let facts = test_facts("suzy", "jessair", "claude");
        let relative = relative_path("suzy", "jessair", "claude");
        let path = absolute(dir.path(), &relative);
        assert!(write_card(&state, &relative, &facts).await.unwrap());
        let first = format!("{}\nI review patches.\n", template(&facts))
            .replace("summary: \"\"", "summary: \"Reviewer\"");
        std::fs::write(&path, &first).unwrap();
        assert!(write_card(&state, &relative, &facts).await.unwrap());

        // The agent edits its card again and the watcher never hears of it.
        let second = first.replace("I review patches.", "I review patches and write tests.");
        std::fs::write(&path, &second).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(2);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();

        assert!(write_card(&state, &relative, &facts).await.unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), second);
        let doc = state.get_or_create_doc(&relative);
        {
            let txn = doc.transact();
            assert_eq!(
                txn.get_text(relative.as_str()).unwrap().get_string(&txn),
                second,
                "the document takes the edit, so peers get it too"
            );
        }
        assert!(!write_card(&state, &relative, &facts).await.unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), second);
    }

    #[tokio::test]
    async fn two_devices_with_one_label_get_a_card_each() {
        // `aaa` sorts first (same join time), so it keeps the plain folder.
        let (state, _dir) = state_with_roster(&[
            ("local", "suzy", "laptop", &["claude"]),
            ("aaa", "suzy", "Laptop", &["claude"]),
            ("bob-peer", "bob", "laptop", &["claude"]),
        ]);
        let roster = members(&state);
        let by = |peer: &str| roster.iter().find(|m| m.peer_id == peer).unwrap().clone();
        assert_eq!(card_device(&state.workspace, &roster, &by("aaa")), "Laptop");
        assert_eq!(
            card_device(&state.workspace, &roster, &by("bob-peer")),
            "laptop",
            "another owner"
        );
        assert_eq!(
            card_device(&state.workspace, &roster, &by("local")),
            "laptop-local"
        );

        let cfg = super::super::config::AgentConfig::from_toml("").unwrap();
        assert_eq!(
            ensure(&state, &cfg).await,
            vec!["agents/suzy/laptop-local/claude.md".to_string()]
        );
        let paths: Vec<String> = roster_cards(&state)
            .into_iter()
            .filter(|(_, _, card)| card.is_some())
            .map(|(m, agent, _)| member_path(&state.workspace, &roster, &m, &agent))
            .collect();
        assert_eq!(
            paths,
            vec!["agents/suzy/laptop-local/claude.md".to_string()]
        );
        assert!(own(&state, "claude").is_some());

        // The earlier device leaves: this one keeps its folder and its card
        // rather than taking over the one the other left behind.
        {
            use yrs::Map;
            let mut txn = state.control.transact_mut();
            txn.get_or_insert_map(MEMBER_LIST_KEY)
                .remove(&mut txn, "aaa");
        }
        let roster = members(&state);
        assert_eq!(
            card_device(&state.workspace, &roster, &by("local")),
            "laptop-local"
        );
        assert_eq!(ensure(&state, &cfg).await, Vec::<String>::new());
        assert!(own(&state, "claude").is_some());
    }
}
