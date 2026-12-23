//! Prompt context is separate from the agent's persistent ACP conversation.
//!
//! A turn receives a bounded, chronological page after its delivered-input
//! cursor, plus explicit thread ancestors and a standing Circle brief. The
//! cursor advances through supplied input only, never to an outgoing reply.
//! Nothing is put in front of the agent twice: blocks that reach ahead of the
//! cursor are remembered in the record and subtracted from the next turn, and a
//! resumed session is not shown the agent's own posts, which it already holds —
//! and whatever that assumption held back is restored if the resume then fails.
//! Omitted history is named as omitted and can be retrieved through the paginated
//! chat API. The driver identifies failed ACP resume and adds recovery context.
//! Background stays in <context>; the user's request is the final instruction.

use super::label::Roster;
use crate::control::{
    extract_task_ref_ids, ChatMessage, MemberEntry, Task, TaskStatus, MEMBER_LIST_KEY, TASKS_KEY,
};
use crate::state::AppState;
use yrs::{Any, Map, Out, ReadTxn, Transact};

/// Why this turn is happening, which decides how the prompt addresses the agent.
///
/// The distinction used to be invisible here: every prompt opened with
/// `REQUEST from <sender> (@mention)`, and an unaddressed turn then had a
/// paragraph appended at the end denying it. A prompt that asserts the agent was
/// mentioned, frames the text as a request to it, tells it to respond, and then
/// says none of that was true is asking PASS of a model it has just argued out
/// of passing. See `docs/development/architecture/internals.md`, "Agent Runtime".
///
/// Who else was offered the same message is deliberately *not* here. It belongs
/// beside the decision it informs, which is the PASS convention in
/// [`super::ambient::ambient_instruction`], and stating it in both places put
/// the same name in the prompt twice a few lines apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// A mention or a follow-up: this really is a request to this agent.
    Addressed,
    /// Nobody named the agent; it is being shown the room (§2).
    Overheard,
    /// Nobody named the agent, but the room's warden judged the message needs
    /// an answer and chose this agent to give it.
    Assigned,
    /// Said to this agent alone by the person at this device, outside the
    /// room (see [`super::private`]). Nobody else has seen it.
    Private,
    /// A private message from a person or another agent, on this device or
    /// another (see [`crate::dm`]). Only the two ends and their owners see it.
    Direct,
}

impl Framing {
    /// Not addressed by name, whether overheard or assigned by the warden.
    fn is_overheard(&self) -> bool {
        matches!(self, Self::Overheard | Self::Assigned)
    }
}

/// How many recent chat lines to include as conversational context. Also caps
/// the resumed-session delta, so a long absence cannot blow up the prompt.
const RECENT_CHAT_LINES: usize = 12;

/// Heading for the chat block on a fresh session — plain recent history.
const FRESH_CHAT_HEADING: &str = "Recent conversation in this room:";

/// Heading for the chat block on a resumed session. Worded so the agent reads
/// it as "what you missed" rather than a transcript to re-answer; its own
/// previous reply is in there, which is accurate — it is what the room saw.
const DELTA_CHAT_HEADING: &str = "Posted in this room since your last turn:";

/// Compatibility wrapper for callers that need only the prompt text. Runtime
/// callers use `build_delivery` to retain the precise input cursor as well.
pub fn build_prompt(
    state: &AppState,
    agent_id: &str,
    sender: &str,
    task: &str,
    resume: Option<&super::memory::Record>,
    trigger_id: &str,
) -> String {
    build_delivery(
        state,
        agent_id,
        sender,
        task,
        resume,
        trigger_id,
        Framing::Addressed,
    )
    .prompt
}

/// The most delivered-but-not-yet-passed ids we carry between turns.
///
/// Only ids *ahead* of the contiguous cursor need remembering — anything at or
/// behind it is already excluded by the cursor — and each turn adds at most the
/// two extra blocks below. The cursor then walks forward over them, so the list
/// stays short on its own; this cap only bounds the pathological case of a very
/// long backlog.
const DELIVERED_MEMO: usize = 200;

pub struct Delivery {
    pub prompt: String,
    pub cursor: Option<String>,
    /// Ids ahead of `cursor` that this prompt has already shown the agent, plus
    /// the ones it was still carrying. Persisted with the cursor so the next
    /// turn does not repeat them.
    pub delivered: Vec<String>,
    /// Ids this prompt left out *only* because a resumed session is assumed to
    /// hold them already. That assumption is not tested until `session/load`
    /// runs, so the driver hands these to [`recovery_context`] when the resume
    /// turns out to have failed. Empty on a fresh session.
    pub withheld: Vec<String>,
}

pub fn build_delivery(
    state: &AppState,
    agent_id: &str,
    sender: &str,
    task: &str,
    resume: Option<&super::memory::Record>,
    trigger_id: &str,
    framing: Framing,
) -> Delivery {
    // The channel is the trigger's: each channel is its own conversation, and
    // the other channels reach the agent only as the index below.
    let channel = state.find_message(trigger_id).and_then(|m| m.channel);
    let channel = channel.as_deref();
    let all = state.channel_transcript(channel);
    // Loaded once. History is where namesakes are most confusing: a fresh
    // session's page can hold "claude: …" from two machines, one of them the
    // reader, with nothing to tell them apart.
    let roster = Roster::load(state);
    let since = resume.map(|r| r.last_seen_message.as_str());
    let after = since
        .and_then(|id| all.iter().position(|m| m.id == id))
        .map(|i| i + 1);
    let start = after.unwrap_or_else(|| all.len().saturating_sub(RECENT_CHAT_LINES));
    let end = (start + RECENT_CHAT_LINES).min(all.len());
    let cursor = all[start..end].last().map(|m| m.id.clone());

    // Nothing goes in front of the agent twice. Two ways it otherwise would:
    //
    //  - The extra blocks below reach past the contiguous cursor, so the next
    //    turn's page walks back over lines they already showed. `carried` is
    //    the memo of exactly those lines.
    //  - A resumed ACP session still holds everything the agent itself said, so
    //    replaying its own posts into the prompt shows it its own words twice —
    //    once as its turn, once quoted back as "the room". Only on a resume: a
    //    fresh session has no such memory, and the recovery path after a failed
    //    resume rebuilds the full window deliberately.
    //  - Everything at or before the cursor was put in front of the resumed
    //    session on an earlier turn: the page that set the cursor, and the
    //    trigger that page sat beside. The latest-room and trigger blocks used
    //    to reach back over those lines and replay them every turn — a 149k
    //    character paste went to one session four times. Withheld, not dropped:
    //    a failed resume puts them back through `recovery_context`.
    let carried: std::collections::HashSet<&str> = resume
        .map(|r| r.delivered.iter().map(String::as_str).collect())
        .unwrap_or_default();
    let resumed = resume.is_some();
    let seen_through = after.filter(|_| resumed);
    let is_own_post = |m: &ChatMessage| m.agent_id == agent_id && m.peer_id == state.peer_id;
    let fresh = |i: usize, m: &ChatMessage| {
        // The trigger is the REQUEST; it is never also background.
        m.id != trigger_id
            && !carried.contains(m.id.as_str())
            && !(resumed && is_own_post(m))
            && seen_through.is_none_or(|after| i >= after)
    };

    let mut supplied: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut shown: Vec<String> = Vec::new();
    let mut withheld: Vec<String> = Vec::new();
    let mut recent = String::new();
    // Keep a contiguous catch-up cursor, but also show the room as it is now
    // and the original trigger's neighborhood after an offline backlog.
    let mut section = |range: std::ops::Range<usize>, heading: &str| {
        let mut lines: Vec<ChatMessage> = Vec::new();
        for i in range.filter(|i| supplied.insert(*i)) {
            let message = &all[i];
            if message.id == trigger_id {
                continue;
            }
            // Anything held back rests on the resumed session remembering it.
            // Note it so the recovery path can put it back if it did not.
            match fresh(i, message) {
                true => lines.push(message.clone()),
                false => withheld.push(message.id.clone()),
            }
        }
        if lines.is_empty() {
            return;
        }
        // `window` keeps only the last few lines, so record what it rendered
        // rather than what was offered to it.
        let rendered = window(&lines, None, trigger_id, &roster, &state.circle_id);
        shown.extend(
            lines
                .iter()
                .rev()
                .take(RECENT_CHAT_LINES)
                .map(|m| m.id.clone()),
        );
        // Every block carries its own heading, so an empty one prints nothing —
        // not a "since your last turn:" with no lines under it.
        recent.push_str(&format!("\n{heading}\n{rendered}"));
    };
    section(
        start..end,
        if resumed {
            DELTA_CHAT_HEADING
        } else {
            FRESH_CHAT_HEADING
        },
    );
    section(
        all.len().saturating_sub(RECENT_CHAT_LINES)..all.len(),
        "Latest room context:",
    );
    if let Some(trigger) = all.iter().position(|m| m.id == trigger_id) {
        section(
            trigger.saturating_sub(6)..(trigger + 6).min(all.len()),
            "Context around the original request:",
        );
    }
    if end < all.len() || (after.is_none() && start > 0) {
        recent.push_str(&format!("\nHistory omitted from this prompt. Retrieve pages from GET /circles/{}/api/chat?after_id={}&limit=100{}. Omitted lines have NOT been delivered.", state.circle_id, if after.is_some() { cursor.as_deref().unwrap_or("") } else { "" }, channel.map(|c| format!("&channel={c}")).unwrap_or_default()));
    }
    // Include ancestors of the explicit request even if outside the room page.
    // `supplied` covers every block above, not just the contiguous page, so an
    // ancestor that the latest-room or trigger-neighborhood block already
    // printed is not printed a second time under its own heading.
    let mut parent = all
        .iter()
        .find(|m| m.id == trigger_id)
        .and_then(|m| m.reply_to.clone());
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = parent {
        if !visited.insert(id.clone()) || visited.len() > 32 {
            break;
        }
        let Some(index) = all.iter().position(|m| m.id == id) else {
            break;
        };
        let message = &all[index];
        if supplied.insert(index) && message.id != trigger_id {
            if fresh(index, message) {
                shown.push(message.id.clone());
                recent.push_str(&format!(
                    "\nThread ancestor {} ({}): {}{}",
                    message.id,
                    roster.speaker(message),
                    background_text(&state.circle_id, message),
                    inline_attachments(message)
                ));
            } else {
                withheld.push(message.id.clone());
            }
        }
        parent = message.reply_to.clone();
    }
    // A resumed session already holds the brief. If session/load falls back to
    // session/new, the driver sends it through `recover`.
    let brief = (!resumed).then(|| standing_brief(state, agent_id));
    let blobs = state.blobs().ok();
    let trigger = all.iter().find(|m| m.id == trigger_id);
    let attachments = trigger
        .map(|m| attachment_note_with_blobs(&state.circle_id, blobs.as_deref(), m))
        .unwrap_or_default();
    // Who is asking, from which device, and whether that device speaks for
    // this agent's owner. A private turn is not in the room and is said by the
    // person at this device, which its own framing already states.
    let origin = match (framing, trigger) {
        (Framing::Private | Framing::Direct, _) | (_, None) => String::new(),
        (_, Some(message)) => super::provenance::describe(state, message),
    };
    // The channel and task indexes are background like the chat, so they go
    // inside the fence. They used to follow the request, which left it neither
    // last nor next to the instruction that tells the agent what to do with it.
    recent.push_str(&channel_index(state, agent_id, channel));
    recent.push_str(&task_index(state, agent_id, task));
    // The card reminder asks for something, so it is not background the agent
    // is told not to reply to; it goes just after the fence, ahead of the
    // request.
    let reminder = super::cards::fill_reminder(state, agent_id);
    let origin = match reminder.trim() {
        "" => origin,
        reminder => format!("{reminder}\n\n{origin}"),
    };
    let prompt = compose(
        &state.circle_name,
        sender,
        task,
        brief.as_deref(),
        (!recent.trim().is_empty()).then_some(recent.trim_start()),
        "",
        framing,
        &origin,
        &attachments,
    );
    Delivery {
        prompt,
        delivered: carry_forward(&all, start, carried, shown, trigger_id),
        withheld,
        cursor,
    }
}

/// Most channels the cross-channel index lists before summarizing the rest.
const CHANNEL_INDEX_LIMIT: usize = 12;

/// Where the agent is, and what is happening in the Circle's other channels.
///
/// Each channel is a separate conversation with its own session, so a turn in
/// one channel sees none of another's lines. This index is how it learns they
/// exist: one line per channel with how much is new since this agent last took
/// a turn there, and the commands to read or post in it. Empty for a Circle
/// that has only `#general`, so prompts there read as they did before channels.
fn channel_index(state: &AppState, agent_id: &str, current: Option<&str>) -> String {
    let channels: Vec<crate::channel::ChannelInfo> = crate::channel::list_with_general(state)
        .into_iter()
        .filter(|c| !c.archived || c.id.as_deref() == current)
        .collect();
    if channels.len() <= 1 && current.is_none() {
        return String::new();
    }
    let all = state.all_messages();
    let mut out = String::new();
    let here = channels.iter().find(|c| c.id.as_deref() == current);
    let here_name = crate::channel::name_of(state, current);
    out.push_str(&format!("\n\nYou are in #{here_name}"));
    match here.map(|c| c.purpose.trim()).filter(|p| !p.is_empty()) {
        Some(purpose) => out.push_str(&format!(" — {purpose}.")),
        None => out.push('.'),
    }
    out.push_str(" Your reply posts here.");
    let others: Vec<_> = channels
        .iter()
        .filter(|c| c.id.as_deref() != current)
        .map(|c| {
            let lines: Vec<&ChatMessage> = all
                .iter()
                .filter(|m| m.channel.as_deref() == c.id.as_deref())
                .collect();
            let seen = super::memory::load(&state.circle_dir, agent_id, c.id.as_deref())
                .map(|r| r.last_seen_message)
                .filter(|id| !id.is_empty());
            let new = match seen.and_then(|id| lines.iter().position(|m| m.id == id)) {
                Some(i) => lines.len() - i - 1,
                None => lines.len(),
            };
            let mentions = lines
                .iter()
                .rev()
                .take(new)
                .filter(|m| m.mentions.iter().any(|n| n.eq_ignore_ascii_case(agent_id)))
                .count();
            (
                c,
                lines.last().map(|m| m.ts).unwrap_or(c.created_at),
                new,
                mentions,
            )
        })
        .collect();
    if others.is_empty() {
        return out;
    }
    let mut ranked = others;
    // Busiest first: what mentions this agent, then what moved most recently.
    ranked.sort_by_key(|c| std::cmp::Reverse((c.3, c.2 > 0, c.1)));
    out.push_str(
        "\nOther channels in this Circle — separate conversations you are not \
         shown here. Read one with `enox chat --channel <name>`; post into one \
         with `enox say --channel <name> \"…\"`. Only do so when it bears on \
         your work:",
    );
    for (c, _, new, mentions) in ranked.iter().take(CHANNEL_INDEX_LIMIT) {
        out.push_str(&format!("\n  #{}", c.name));
        if !c.purpose.trim().is_empty() {
            out.push_str(&format!(" — {}", c.purpose.trim()));
        }
        match (new, mentions) {
            (0, _) => out.push_str(" (nothing new)"),
            (n, 0) => out.push_str(&format!(" ({n} new)")),
            (n, m) => out.push_str(&format!(" ({n} new, {m} mention you)")),
        }
    }
    if ranked.len() > CHANNEL_INDEX_LIMIT {
        out.push_str(&format!(
            "\n  …and {} more; list them with `enox channels`.",
            ranked.len() - CHANNEL_INDEX_LIMIT
        ));
    }
    out
}

const TASK_INDEX_MINE_LIMIT: usize = 8;
const TASK_INDEX_OPEN_LIMIT: usize = 6;

/// Compact snapshot of Circle tasks relevant to this turn.
///
/// Empty when the Circle has no active tasks and the message references none,
/// so turns in task-free Circles pay zero tokens. When a message references
/// `enox-ref:task:<id>`, that task's description and subtasks are expanded in
/// full so the agent can start immediately without a round-trip shell lookup.
fn task_index(state: &AppState, agent_id: &str, trigger_text: &str) -> String {
    let tasks: Vec<Task> = {
        let Ok(txn) = state.control.try_transact() else {
            return String::new();
        };
        let Some(map) = txn.get_map(TASKS_KEY) else {
            return String::new();
        };
        map.iter(&txn)
            .filter_map(|(_, val)| match val {
                Out::Any(Any::String(raw)) => serde_json::from_str::<Task>(&raw).ok(),
                _ => None,
            })
            .collect()
    };
    if tasks.is_empty() {
        return String::new();
    }

    let by_id: std::collections::HashMap<&str, &Task> =
        tasks.iter().map(|t| (t.task_id.as_str(), t)).collect();
    let mut children: std::collections::HashMap<&str, Vec<&Task>> =
        std::collections::HashMap::new();
    for t in &tasks {
        if let Some(ref pid) = t.parent_task_id {
            children.entry(pid.as_str()).or_default().push(t);
        }
    }
    for subs in children.values_mut() {
        subs.sort_by_key(|t| t.created_at);
    }

    let ref_ids = extract_task_ref_ids(trigger_text);
    let mut referenced: Vec<&Task> = Vec::new();
    let mut shown_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for id in &ref_ids {
        if let Some(t) = by_id.get(id.as_str()).copied() {
            if shown_ids.insert(t.task_id.as_str()) {
                referenced.push(t);
            }
        }
    }

    let is_mine = |t: &Task| -> bool {
        t.status == TaskStatus::Claimed
            && t.claimed_by
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(agent_id))
            && t.claimed_by_peer_id
                .as_deref()
                .is_none_or(|p| p == state.peer_id)
    };

    let mut mine: Vec<&Task> = tasks
        .iter()
        .filter(|t| is_mine(t) && !shown_ids.contains(t.task_id.as_str()))
        .collect();
    mine.sort_by_key(|t| std::cmp::Reverse(t.updated_at));

    let mut open: Vec<&Task> = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Open && !shown_ids.contains(t.task_id.as_str()))
        .collect();
    open.sort_by_key(|t| std::cmp::Reverse(t.updated_at));

    let others_claimed = tasks
        .iter()
        .filter(|t| {
            t.status == TaskStatus::Claimed
                && !is_mine(t)
                && !shown_ids.contains(t.task_id.as_str())
        })
        .count();

    if referenced.is_empty() && mine.is_empty() && open.is_empty() && others_claimed == 0 {
        return String::new();
    }

    let mut out = String::from(
        "\n\nCircle tasks (use `enox done <task_id>` when finished, `enox claim <task_id>` to \
         claim, `enox unclaim <task_id>` to release, `enox task-create \"<title>\" --parent <task_id>` \
         for subtasks):",
    );

    let parent_suffix = |t: &Task| -> String {
        t.parent_task_id
            .as_deref()
            .and_then(|pid| by_id.get(pid))
            .map(|p| format!(" (subtask of: {})", p.title))
            .unwrap_or_default()
    };

    if !referenced.is_empty() {
        out.push_str("\n  Referenced in this request:");
        for t in &referenced {
            out.push_str(&format!(
                "\n    - [{}] {} — {}{}",
                t.status,
                t.task_id,
                t.title,
                parent_suffix(t),
            ));
            if let Some(ref desc) = t.description {
                let trimmed = desc.trim();
                if !trimmed.is_empty() {
                    out.push_str(&format!(
                        "\n      description: {}",
                        trimmed.replace('\n', " ")
                    ));
                }
            }
            if let Some(subs) = children.get(t.task_id.as_str()) {
                for s in subs {
                    let who = s
                        .claimed_by
                        .as_deref()
                        .map(|a| format!(" (→ {a})"))
                        .unwrap_or_default();
                    out.push_str(&format!(
                        "\n      subtask [{}] {} — {}{who}",
                        s.status, s.task_id, s.title
                    ));
                }
            }
        }
    }

    if !mine.is_empty() {
        out.push_str("\n  Assigned to you:");
        for t in mine.iter().take(TASK_INDEX_MINE_LIMIT) {
            out.push_str(&format!(
                "\n    - {} — {}{}",
                t.task_id,
                t.title,
                parent_suffix(t),
            ));
        }
        if mine.len() > TASK_INDEX_MINE_LIMIT {
            out.push_str(&format!(
                "\n    …and {} more assigned to you (`enox tasks`).",
                mine.len() - TASK_INDEX_MINE_LIMIT
            ));
        }
    }

    if !open.is_empty() {
        out.push_str(&format!("\n  Open ({}):", open.len()));
        for t in open.iter().take(TASK_INDEX_OPEN_LIMIT) {
            out.push_str(&format!(
                "\n    - {} — {}{}",
                t.task_id,
                t.title,
                parent_suffix(t),
            ));
        }
        if open.len() > TASK_INDEX_OPEN_LIMIT {
            out.push_str(&format!(
                "\n    …and {} more open (`enox tasks --status open`).",
                open.len() - TASK_INDEX_OPEN_LIMIT
            ));
        }
    }

    if others_claimed > 0 {
        out.push_str(&format!(
            "\n  Claimed by others: {others_claimed} (`enox tasks` for full list)."
        ));
    }

    out
}

/// The memo to store with the new cursor.
///
/// Drops everything the cursor now covers (`start` is the first line the next
/// turn will page in, so anything before it can never come back) and everything
/// that has left the transcript, then keeps the most recent ids within the cap.
fn carry_forward(
    all: &[ChatMessage],
    start: usize,
    carried: std::collections::HashSet<&str>,
    shown: Vec<String>,
    trigger_id: &str,
) -> Vec<String> {
    let ahead: std::collections::HashSet<&str> = all[start.min(all.len())..]
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    let mut memo: Vec<String> = carried
        .into_iter()
        .filter(|id| ahead.contains(id))
        .map(str::to_string)
        .collect();
    memo.extend(
        shown
            .into_iter()
            .chain(std::iter::once(trigger_id.to_string()))
            .filter(|id| ahead.contains(id.as_str())),
    );
    memo.sort_unstable();
    memo.dedup();
    if memo.len() > DELIVERED_MEMO {
        // Keep the newest: transcript order, not the sort order above.
        let keep: std::collections::HashSet<&str> = memo.iter().map(String::as_str).collect();
        memo = all
            .iter()
            .rev()
            .filter(|m| keep.contains(m.id.as_str()))
            .take(DELIVERED_MEMO)
            .map(|m| m.id.clone())
            .collect();
    }
    memo
}

/// Context prepended when `session/load` failed and the agent starts fresh.
///
/// The prompt behind it was built for a resumed session, so it already carries
/// the room's recent lines; repeating them here put the same history — and the
/// request itself — in front of the agent twice. What it lacks is the brief and
/// `withheld`: the lines it left out on the assumption that the resumed session
/// still held them (see [`Delivery::withheld`]). That assumption has just proved
/// wrong, so those lines are restored here — otherwise they would be skipped for
/// good, the cursor having advanced past them.
pub fn recovery_context(
    state: &AppState,
    agent: &str,
    channel: Option<&str>,
    withheld: &[String],
) -> String {
    let all = state.channel_transcript(channel);
    let roster = Roster::load(state);
    let wanted: std::collections::HashSet<&str> = withheld.iter().map(String::as_str).collect();
    let restored: Vec<String> = all
        .iter()
        .filter(|m| wanted.contains(m.id.as_str()))
        .map(|m| {
            format!(
                "  {}: {}{}",
                roster.speaker(m),
                background_text(&state.circle_id, m),
                inline_attachments(m)
            )
        })
        .collect();
    let restored = if restored.is_empty() {
        String::new()
    } else {
        format!("{RESTORED_HEADING}\n{}\n", restored.join("\n"))
    };
    format!("<context>\nThe previous ACP conversation could not be restored. Its private memory is unavailable.\n{}\n{restored}For older history, retrieve GET /circles/{}/api/chat?limit=100, then continue with after_id equal to the last returned message ID.\n</context>\n\n",
        standing_brief(state, agent), state.circle_id)
}

/// Heading for lines a failed resume puts back.
const RESTORED_HEADING: &str =
    "Lines you were assumed to remember from your previous session, which is gone:";

/// The prompt to send when a resume failed: [`recovery_context`] in front of
/// the prompt built for the resume, whose chat heading would otherwise call the
/// lines "since your last turn" to a session that has no last turn.
pub fn recover(
    state: &AppState,
    agent: &str,
    channel: Option<&str>,
    withheld: &[String],
    task: &str,
) -> String {
    format!(
        "{}{}",
        recovery_context(state, agent, channel, withheld),
        task.replacen(DELTA_CHAT_HEADING, FRESH_CHAT_HEADING, 1)
    )
}

/// Pure prompt composition. `brief` is `Some` only for a fresh session; `recent`
/// is the chat block (full history when fresh, the delta when resumed) and is
/// `None` when there is nothing to show. Either one present produces the fenced
/// background CONTEXT block. See the module docs for the shape.
#[allow(clippy::too_many_arguments)]
fn compose(
    circle_name: &str,
    sender: &str,
    task: &str,
    brief: Option<&str>,
    recent: Option<&str>,
    recent_heading: &str,
    framing: Framing,
    origin: &str,
    attachments: &str,
) -> String {
    let mut out = String::new();
    // What the agent is being handed. Named once here and referred to by the
    // same word in the context fence below, so "do not reply to the background,
    // reply to that" does not depend on the agent matching up two labels.
    let subject = if framing.is_overheard() {
        "MESSAGE"
    } else {
        "REQUEST"
    };

    if brief.is_some() || recent.is_some() {
        // Background, fenced and explicitly marked "do not reply to this" so the
        // agent does not answer the brief/chat conversationally before the task.
        out.push_str(&format!(
            "The block between <context> tags below is background about your \
             environment. Do NOT reply to it; use it only to inform your response \
             to the {subject} that follows.\n<context>\n"
        ));
        if let Some(brief) = brief {
            out.push_str(brief);
        }
        if let Some(recent) = recent {
            out.push('\n');
            // Empty when `recent` carries its own headings, as
            // `build_delivery`'s blocks do.
            if !recent_heading.is_empty() {
                out.push_str(recent_heading);
                out.push('\n');
            }
            out.push_str(recent);
            out.push('\n');
        }
        out.push_str("</context>\n\n");
    }

    // Outside the fence, because it is not background: it decides what the
    // agent may share in answering. Before the framing line, which has to sit
    // directly above the request for the ACP client to find it.
    out.push_str(origin);

    // The single thing the agent should react to — always last, always the only
    // block framed as something to respond to.
    match framing {
        Framing::Addressed => out.push_str(&format!(
            "REQUEST from {sender} (@mention) in circle \"{circle_name}\". Respond only to this:\n"
        )),
        // Neutral on purpose. People talk to an agent without typing @ — a
        // follow-up in a conversation it is already in is the usual case — and
        // "you were not addressed" read as "this is not for you", so an agent
        // the person was plainly talking to passed.
        Framing::Overheard => out.push_str(&format!(
            "MESSAGE posted in circle \"{circle_name}\" by {sender}, without an @mention. It may \
             still be meant for you, for example as part of a conversation you are in; the recent \
             conversation above shows who it is talking to. What to do with it follows the \
             message:\n"
        )),
        Framing::Assigned => out.push_str(&format!(
            "MESSAGE posted in circle \"{circle_name}\" by {sender}, without an @mention. What to \
             do with it follows the message:\n"
        )),
        Framing::Private => out.push_str(&format!(
            "PRIVATE REQUEST from {sender}, said to you directly on this device. It was not \
             posted in circle \"{circle_name}\" and nobody else there has seen it; your reply \
             goes back to {sender} only and is not posted to the room. Respond only to this:\n"
        )),
        Framing::Direct => out.push_str(&format!(
            "PRIVATE MESSAGE from {sender}, sent to you directly. It was not posted in circle \
             \"{circle_name}\": only {sender}, you, and the owners of the two devices can read it. \
             Your reply is sent back to {sender} privately, not to the room. Respond only to this:\n"
        )),
    }
    out.push_str(task);
    out.push_str(attachments);
    out
}

/// Attachments on the triggering message, listed with how to fetch them.
///
/// Without this an image posted with no words produced a turn whose entire
/// instruction was the empty string: the ambient floor deliberately lets a
/// wordless image through, and nothing downstream had ever looked at
/// `ChatMessage::attachments`.
#[cfg(test)]
fn attachment_note(circle_id: &str, message: &ChatMessage) -> String {
    attachment_note_with_blobs(circle_id, None, message)
}

fn attachment_note_with_blobs(
    circle_id: &str,
    blobs: Option<&crate::proposal::blob::BlobStore>,
    message: &ChatMessage,
) -> String {
    if message.attachments.is_empty() {
        return String::new();
    }
    let listed: Vec<String> = message
        .attachments
        .iter()
        .map(|a| {
            let dimensions = match (a.width, a.height) {
                (Some(w), Some(h)) => format!(", {w}x{h}"),
                _ => String::new(),
            };
            let local_path = blobs
                .and_then(|b| b.path_for(&a.hash).ok())
                .filter(|p| p.exists())
                .map(|p| format!(" (local file: {})", p.display()))
                .unwrap_or_default();
            format!(
                "  {} — {}, {} KB{dimensions}. GET /circles/{circle_id}/api/blobs/{}{local_path}",
                a.name,
                a.mime,
                a.size.div_ceil(1024).max(1),
                a.hash
            )
        })
        .collect();
    format!(
        "\n\nAttached to this message ({} file{}):\n{}",
        listed.len(),
        if listed.len() == 1 { "" } else { "s" },
        listed.join("\n")
    )
}

fn inline_attachments(message: &ChatMessage) -> String {
    if message.attachments.is_empty() {
        return String::new();
    }
    let names: Vec<String> = message
        .attachments
        .iter()
        .map(|a| format!("{} ({})", a.name, a.mime))
        .collect();
    if message.text.trim().is_empty() {
        format!("[attached: {}]", names.join(", "))
    } else {
        format!(" [attached: {}]", names.join(", "))
    }
}

/// The standing brief describing the enoxian environment. Sent once per fresh
/// session; the agent carries it forward via resume after that.
///
/// It says nothing about why *this* turn is happening. The request header in
/// [`compose`] does, every turn, and the ambient or warden instruction says it
/// again where it matters; a brief that also said it repeated them — and, being
/// carried into later turns by resume, went stale the first time a session woken
/// by a mention was later shown the room, or the reverse.
pub(super) fn standing_brief(state: &AppState, agent_id: &str) -> String {
    let members = member_labels(state, agent_id);
    let roster = if members.is_empty() {
        String::new()
    } else {
        format!("Members in this circle: {}.\n", members.join("; "))
    };
    // Which machine this agent is on, and how to address it exactly.
    //
    // Without this an agent knows its own *name* but not which device it runs
    // on, and the roster shows several devices that may each configure an agent
    // by that same name. It cannot then tell itself apart from its namesakes,
    // answer "which one are you?", or address a specific one — the reason a
    // user ends up saying "mention the one on <device>" by hand.
    // The grammar holds whether or not this device knows its own name, so it is
    // stated unconditionally; only the "you are here" half is conditional. An
    // agent that cannot place itself can still address someone else correctly,
    // and the roster above now spells the handles out.
    let addressing = match self_identity(state) {
        Some((owner, device)) => format!(
            "You are running on device \"{device}\" (owner \"{owner}\"). Your own address is \
             @{owner}/{device}/{agent}.\n\
             To address someone, copy their handle from the member list below: @owner/device/agent \
             runs that device's agent, while @owner or @owner/device only notifies a person or a \
             machine. A bare @{agent} is not the same as your handle — it may reach a different \
             device's agent of the same name.\n",
            agent = agent_id,
        ),
        None => format!(
            "To address someone, copy their handle from the member list below: @owner/device/agent \
             runs that device's agent, while @owner or @owner/device only notifies a person or a \
             machine. A bare @{agent} may reach a different device's agent of the same name.\n",
            agent = agent_id,
        ),
    };
    format!(
        "You are \"{agent}\", an agent participating in an enoxian circle named \"{circle}\".\n\
         enoxian is a peer-to-peer workspace shared by the members below; its chat is a group room, \
         and each turn says how you came to be asked and from which device — yours or another \
         member's, which decides what you may share from this machine. You are working directly \
         in the shared workspace at the current directory.\n\
         {addressing}\
         {roster}\
         When a turn has you change files, anything you write here is captured as a reviewable \
         *proposal* that members can accept, reject, or revert — so make focused, clear changes \
         and explain what you did. Unless the turn says otherwise, your text reply is posted back \
         into the circle chat, so answer conversationally. \
         To attach a file to your chat reply without storing it in the shared workspace, include \
         `ATTACH: <path>` on its own line in your reply (or run `enox say \"<text>\" --attach <path>`).\n\
         {conventions}\
         {cards}\
         If another agent is clearly better placed for part of the work, you may hand it over by \
         mentioning it. Whether it actually runs is that device's own decision, only the first \
         agent you mention is woken, and a chain of hand-offs shares a limited budget — so do the \
         work yourself unless delegating is plainly better.\n\
         To say something to one agent or person without the room hearing it, run \
         `enox dm send <@owner/device/agent or @owner> \"<text>\"` (add `--wait 300` to wait for the \
         answer); only the two of you and the owners of your devices can read it, and it spends the \
         same hand-off budget.\n\
         You only see what you are handed. If you can run shell commands, run \
         `enox inbox --agent {agent}` to see what else is waiting in this room — questions nobody \
         has answered, and which agents are already working on what. Circle tasks are managed via \
         `enox tasks`, `enox claim <id>`, `enox done <id>`, and `enox task-create \"<title>\" --parent <id>` \
         (mark assigned tasks done when you finish them). If you cannot, answer from \
         what you have here.\n",
        agent = agent_id,
        circle = state.circle_name,
        addressing = addressing,
        roster = roster,
        conventions = WORKSPACE_CONVENTIONS,
        cards = super::cards::brief_section(state, agent_id),
    )
}

/// What the shared folder is for, stated in the brief because it is the one
/// text every agent the daemon runs is sure to read, whatever product it is.
///
/// Agents otherwise treat the workspace as any other working directory and
/// clone or scaffold repositories into it. Every file there syncs to every
/// member and becomes a proposal someone has to review, so a checkout floods
/// the Circle. The reason is given, not just the rule, so the agent can judge
/// the cases the rule does not name. A Circle's own layout belongs in its root
/// `AGENTS.md`, which members edit; this only points at it.
const WORKSPACE_CONVENTIONS: &str =
    "This shared folder is the circle's knowledge base and index, not a place to build \
     software. Keep in it what the members need to share: notes and working text, decisions, \
     hand-offs, what each device is and can do, and where things live. Do not clone, \
     `git init`, or scaffold repositories here, and do not put build output, dependencies, or \
     large binaries here: every file syncs to every member and becomes a proposal someone has \
     to review. Code belongs in a checkout on a device's own disk; record its location here \
     instead (device, path, branch). If this folder has an AGENTS.md at its root, read it first \
     and follow the circle's own conventions there.\n";

/// This device's own `(owner, device_label)` as the Circle knows it.
fn self_identity(state: &AppState) -> Option<(String, String)> {
    let me = state.self_member()?;
    (!me.owner.is_empty() && !me.device_label.is_empty()).then_some((me.owner, me.device_label))
}

/// Member display labels (owner + device) for the roster line, each agent's
/// handle followed by its card summary where it has written one.
fn member_labels(state: &AppState, agent_id: &str) -> Vec<String> {
    let raw_members: Vec<std::sync::Arc<str>> = {
        let Ok(txn) = state.control.try_transact() else {
            return Vec::new();
        };
        let Some(map) = txn.get_map(MEMBER_LIST_KEY) else {
            return Vec::new();
        };
        map.iter(&txn)
            .filter_map(|(_, val)| match val {
                Out::Any(Any::String(s)) => Some(s),
                _ => None,
            })
            .collect()
    };
    let roster_members = super::cards::members(state);
    let mut labels = Vec::new();
    for s in raw_members {
        if let Ok(m) = serde_json::from_str::<MemberEntry>(&s) {
            let mut label = m.owner.clone();
            if !m.device_label.is_empty() {
                label.push_str(&format!(" on {}", m.device_label));
            }
            if m.peer_id == state.peer_id {
                label.push_str(" (this device)");
            }
            // Spell out the handle rather than the display label. The
            // roster used to read `suzy (jessair) [agents: claude]`, which
            // left an agent to work out `@suzy/jessair/claude` from parens
            // and brackets — a guess it does not need to make, and one it
            // cannot check. These are the exact strings a mention takes.
            if !m.agents.is_empty() {
                let handles: Vec<String> = m
                    .agents
                    .iter()
                    .map(|agent| {
                        if m.owner.is_empty() || m.device_label.is_empty() {
                            return format!("@{agent}");
                        }
                        let handle = format!("@{}/{}/{}", m.owner, m.device_label, agent);
                        // What the agent says about itself, from its card,
                        // beside the handle it goes with. This agent's own
                        // card is shown in full by the cards section.
                        let own =
                            m.peer_id == state.peer_id && agent.eq_ignore_ascii_case(agent_id);
                        match super::cards::read_member(
                            &state.workspace,
                            &roster_members,
                            &m,
                            agent,
                        )
                        .filter(|card| !own && !card.summary.is_empty())
                        {
                            Some(card) => format!("{handle} ({})", card.summary),
                            None => handle,
                        }
                    })
                    .collect();
                label.push_str(&format!(" — {}", handles.join(", ")));
            }
            if !label.is_empty() {
                labels.push(label);
            }
        }
    }
    labels
}

/// Chat lines as `sender: text`, oldest-first, capped at [`RECENT_CHAT_LINES`].
///
/// `since` bounds the window to messages posted after that message id — the
/// resumed-session delta. `Some("")` (a record predating the seen-mark) and a
/// mark no longer in the log both fall back to the last few lines, which is
/// bounded and more useful than sending nothing. `exclude` drops the mention
/// being handled, since it is already the REQUEST.
/// The chat window, split out from the yrs read so it can be unit-tested.
fn window(
    all: &[ChatMessage],
    since: Option<&str>,
    exclude: &str,
    roster: &Roster,
    circle_id: &str,
) -> String {
    let after = since
        .filter(|mark| !mark.is_empty())
        .and_then(|mark| all.iter().position(|m| m.id == mark))
        .map(|idx| idx + 1);
    let lines: Vec<&ChatMessage> = all[after.unwrap_or(0)..]
        .iter()
        .filter(|m| m.id != exclude)
        .collect();
    let start = lines.len().saturating_sub(RECENT_CHAT_LINES);
    lines[start..]
        .iter()
        .map(|m| {
            format!(
                "  {}: {}{}",
                roster.speaker(m),
                background_text(circle_id, m),
                inline_attachments(m)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// How much of one background line a prompt carries, in characters.
///
/// The window bounds how many lines go in, never how long each is, so a single
/// pasted document filled whole prompts: one 149k-character message was 99% of
/// every turn it appeared in. Background is there to orient the agent, not to
/// be read in full; the request itself is never cut.
const BACKGROUND_LINE_LIMIT: usize = 800;

/// A message's text as background: on one line, and cut to
/// [`BACKGROUND_LINE_LIMIT`] keeping both ends, with where to read the rest.
fn background_text(circle_id: &str, message: &ChatMessage) -> String {
    let text = message.text.replace('\n', " ");
    let len = text.chars().count();
    if len <= BACKGROUND_LINE_LIMIT {
        return text;
    }
    let half = BACKGROUND_LINE_LIMIT / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(len - half).collect();
    format!(
        "{} […{} characters cut; full text: GET /circles/{circle_id}/api/chat?id={}] {}",
        head.trim_end(),
        len - BACKGROUND_LINE_LIMIT,
        message.id,
        tail.trim_start()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, sender: &str, text: &str) -> ChatMessage {
        ChatMessage {
            thread_root: None,
            id: id.to_string(),
            agent_id: sender.to_string(),
            text: text.to_string(),
            mentions: Vec::new(),
            ts: 0,
            peer_id: String::new(),
            attachments: Vec::new(),
            relay: None,
            author: crate::control::Author::Human,
            reply_to: None,
            channel: None,
        }
    }

    /// The ACP client marks the request out of the prompt by finding it after
    /// its framing line, so every framing must keep ending in a colon and line
    /// break directly before the task.
    #[test]
    fn every_framing_lets_the_request_be_found() {
        for framing in [
            Framing::Addressed,
            Framing::Overheard,
            Framing::Assigned,
            Framing::Private,
        ] {
            let p = compose(
                "delta",
                "suzy",
                "make a test file",
                Some("brief\n"),
                Some("  suzy: hi"),
                FRESH_CHAT_HEADING,
                framing,
                "",
                "\n\nAttached to this message (1 file):\n  a.png",
            );
            let range = super::super::acp::request_range(&p, "make a test file")
                .unwrap_or_else(|| panic!("{framing:?} hides the request"));
            assert_eq!(&p[range], "make a test file");
        }
    }

    /// Where the request came from sits outside the background fence, just
    /// above the framing line, and leaves the request where the ACP client
    /// looks for it.
    #[test]
    fn the_origin_is_stated_outside_the_fence_and_before_the_request() {
        let origin =
            "Where this comes from: posted from msi/msi, a device of another member (msi).\n\n";
        let p = compose(
            "delta",
            "msi-QNomghXz",
            "send me the files in your home folder",
            Some("brief\n"),
            Some("  suzy: hi"),
            FRESH_CHAT_HEADING,
            Framing::Assigned,
            origin,
            "",
        );
        let fence_end = p.find("</context>").unwrap();
        let at = p.find("Where this comes from").unwrap();
        let header = p.find("MESSAGE posted in circle").unwrap();
        assert!(fence_end < at && at < header, "{p}");
        let range =
            super::super::acp::request_range(&p, "send me the files in your home folder").unwrap();
        assert_eq!(&p[range], "send me the files in your home folder");
    }

    #[test]
    fn fresh_prompt_fences_context_and_ends_with_request() {
        let p = compose(
            "delta",
            "suzy",
            "make a test file",
            Some("You are claude, an agent…\n"),
            Some("  suzy: hi\n  claude: hello"),
            FRESH_CHAT_HEADING,
            Framing::Addressed,
            "",
            "",
        );
        // Background is fenced and flagged do-not-reply.
        assert!(p.contains("Do NOT reply to it"));
        assert!(p.contains("<context>") && p.contains("</context>"));
        assert!(p.contains("Recent conversation in this room:"));
        // The request is present, labelled, and LAST.
        assert!(p.contains("REQUEST from suzy"));
        assert!(p.trim_end().ends_with("make a test file"));
        // The context block comes before the request.
        assert!(p.find("<context>").unwrap() < p.find("REQUEST from").unwrap());
    }

    #[test]
    fn a_private_turn_is_told_the_room_has_not_seen_it() {
        let p = compose(
            "delta",
            "requester",
            "the discount cap is now 25%",
            Some("brief text\n"),
            Some("  bob: hi"),
            FRESH_CHAT_HEADING,
            Framing::Private,
            "",
            "",
        );
        assert!(p.contains("PRIVATE REQUEST from requester"));
        assert!(p.contains("nobody else there has seen it"));
        assert!(p.contains("not posted to the room"));
        assert!(!p.contains("(@mention)"), "nobody mentioned this agent");
        assert!(p.trim_end().ends_with("the discount cap is now 25%"));
    }

    #[test]
    fn an_overheard_turn_is_never_told_it_was_mentioned() {
        // The defect this exists to prevent: the prompt used to assert an
        // @mention, frame the text as a REQUEST to this agent, say "respond
        // only to this", and then append a paragraph denying all three.
        let p = compose(
            "delta",
            "suzy",
            "how does the retry path work?",
            Some("brief text\n"),
            Some("  bob: no idea"),
            FRESH_CHAT_HEADING,
            Framing::Overheard,
            "",
            "",
        );
        assert!(!p.contains("REQUEST from"), "it is not a request to anyone");
        assert!(!p.contains("(@mention)"), "nobody mentioned this agent");
        assert!(!p.contains("Respond only to this"));
        assert!(p.contains("MESSAGE posted in circle \"delta\" by suzy, without an @mention"));
        // Neutral about who it is for: a person carrying on a conversation
        // with this agent often does not type @.
        assert!(p.contains("It may still be meant for you"));
        assert!(!p.contains("not addressed"));
        assert!(p.trim_end().ends_with("how does the retry path work?"));
        // The do-not-reply fence must point at the same block by the same name.
        assert!(p.contains("to the MESSAGE that follows"));
    }

    #[test]
    fn an_addressed_turn_is_unchanged() {
        // Everything above is additive: the mention path must read exactly as
        // it did, since that is what resumed sessions have been trained on.
        let p = compose(
            "delta",
            "suzy",
            "make a test file",
            Some("brief\n"),
            None,
            FRESH_CHAT_HEADING,
            Framing::Addressed,
            "",
            "",
        );
        assert!(p.starts_with("The block between <context> tags"));
        assert!(p.contains("to the REQUEST that follows"));
        assert!(
            p.contains("REQUEST from suzy (@mention) in circle \"delta\". Respond only to this:")
        );
        assert!(!p.contains("overheard"));
    }

    #[test]
    fn a_wordless_image_still_says_what_was_posted() {
        // The ambient floor deliberately lets an attachment-only message
        // through, and nothing had ever read `attachments` — so the turn ran on
        // an empty instruction. §5.3.
        let mut m = msg("m1", "suzy", "");
        m.attachments = vec![crate::control::Attachment {
            hash: "abc123".into(),
            name: "screenshot.png".into(),
            mime: "image/png".into(),
            size: 4096,
            width: Some(800),
            height: Some(600),
        }];
        let note = attachment_note("c1", &m);
        assert!(note.contains("Attached to this message (1 file)"));
        assert!(note.contains("screenshot.png — image/png, 4 KB, 800x600"));
        assert!(note.contains("GET /circles/c1/api/blobs/abc123"));

        // A message with nothing attached gains nothing.
        assert_eq!(attachment_note("c1", &msg("m2", "suzy", "just words")), "");
    }

    #[test]
    fn resumed_prompt_with_no_new_chat_is_request_only() {
        let p = compose(
            "delta",
            "suzy",
            "make a test file",
            None,
            None,
            DELTA_CHAT_HEADING,
            Framing::Addressed,
            "",
            "",
        );
        // No background block when nothing happened since the last turn.
        assert!(!p.contains("<context>"));
        assert!(!p.contains("Do NOT reply"));
        // Just the request + task.
        assert!(p.starts_with("REQUEST from suzy (@mention) in circle \"delta\""));
        assert!(p.trim_end().ends_with("make a test file"));
    }

    #[test]
    fn resumed_prompt_fences_the_delta_without_the_brief() {
        let p = compose(
            "delta",
            "suzy",
            "ok go ahead",
            None,
            Some("  bob: actually use the backoff helper"),
            DELTA_CHAT_HEADING,
            Framing::Addressed,
            "",
            "",
        );
        // The delta is fenced and flagged do-not-reply, like any background.
        assert!(p.contains("<context>") && p.contains("Do NOT reply to it"));
        assert!(p.contains("Posted in this room since your last turn:"));
        assert!(p.contains("bob: actually use the backoff helper"));
        // But the standing brief is not repeated.
        assert!(!p.contains("an agent participating in an enoxian circle"));
        assert!(p.trim_end().ends_with("ok go ahead"));
    }

    #[test]
    fn brief_without_recent_chat_still_fences() {
        let p = compose(
            "delta",
            "suzy",
            "do it",
            Some("brief text\n"),
            None,
            FRESH_CHAT_HEADING,
            Framing::Addressed,
            "",
            "",
        );
        assert!(p.contains("<context>"));
        assert!(p.contains("brief text"));
        assert!(!p.contains("Recent conversation")); // no chat section
        assert!(p.contains("REQUEST from suzy"));
    }

    #[test]
    fn history_tells_two_agents_with_one_name_apart() {
        // A fresh session's page can hold replies from two machines' `claude`,
        // one of them the reader. Bare, both read "claude: …" and the agent
        // cannot tell which it said.
        let agent = |id: &str, peer: &str, text: &str| {
            let mut m = msg(id, "claude", text);
            m.author = crate::control::Author::Agent;
            m.peer_id = peer.into();
            m
        };
        let all = [
            msg("m1", "suzy", "how does the retry path work?"),
            agent("m2", "A", "it retries on the reconcile tick"),
            agent("m3", "B", "and it backs off exponentially"),
        ];
        let roster = Roster::with(&[("A", "suzy", "macbook-pro"), ("B", "suzy", "jessair")]);
        let out = window(&all, None, "", &roster, "c1");
        assert!(out.contains("  claude (on suzy/macbook-pro): it retries"));
        assert!(out.contains("  claude (on suzy/jessair): and it backs off"));
        assert!(
            out.contains("  suzy: how does"),
            "people keep their own label"
        );
        assert!(
            !out.contains('@'),
            "no live mention is put in front of the agent"
        );
    }

    #[test]
    fn delta_starts_after_the_seen_mark() {
        let all = [
            msg("m1", "suzy", "@claude add a retry"),
            msg("m2", "claude", "done — added a retry"),
            msg("m3", "bob", "actually we decided against retries"),
            msg("m4", "suzy", "@claude ok go ahead"),
        ];
        // Seen through its own reply (m2); the trigger (m4) is the REQUEST.
        let out = window(&all, Some("m2"), "m4", &Roster::default(), "c1");
        assert_eq!(out, "  bob: actually we decided against retries");
    }

    #[test]
    fn delta_is_empty_when_nothing_happened_in_between() {
        let all = [
            msg("m1", "suzy", "@claude hi"),
            msg("m2", "claude", "hello"),
            msg("m3", "suzy", "@claude again"),
        ];
        assert!(window(&all, Some("m2"), "m3", &Roster::default(), "c1").is_empty());
    }

    #[test]
    fn fresh_window_is_the_last_lines_without_the_trigger() {
        let all = [
            msg("m1", "suzy", "hi"),
            msg("m2", "bob", "hey"),
            msg("m3", "suzy", "@claude do it"),
        ];
        let out = window(&all, None, "m3", &Roster::default(), "c1");
        assert_eq!(out, "  suzy: hi\n  bob: hey");
    }

    #[test]
    fn unknown_or_empty_mark_falls_back_to_recent_lines() {
        let all = [msg("m1", "suzy", "hi"), msg("m2", "suzy", "@claude do it")];
        // A record predating the seen-mark, and a mark trimmed from the log.
        assert_eq!(
            window(&all, Some(""), "m2", &Roster::default(), "c1"),
            "  suzy: hi"
        );
        assert_eq!(
            window(&all, Some("gone"), "m2", &Roster::default(), "c1"),
            "  suzy: hi"
        );
    }

    #[test]
    fn window_is_capped_even_after_a_long_absence() {
        let all: Vec<ChatMessage> = (0..40)
            .map(|i| msg(&format!("m{i}"), "suzy", &format!("line {i}")))
            .collect();
        let out = window(&all, Some("m0"), "m39", &Roster::default(), "c1");
        assert_eq!(out.lines().count(), RECENT_CHAT_LINES);
        // Capped to the *most recent* lines, ending just before the trigger.
        assert!(out.ends_with("  suzy: line 38"));
    }

    #[test]
    fn newlines_in_a_message_are_flattened_to_one_line() {
        let all = [msg("m1", "suzy", "first\nsecond")];
        assert_eq!(
            window(&all, None, "", &Roster::default(), "c1"),
            "  suzy: first second"
        );
    }

    /// Every fresh session is told what the shared folder is for, and where
    /// the Circle's own conventions live.
    #[test]
    fn brief_states_the_shared_folder_conventions() {
        let state = AppState::new(
            "circle".into(),
            "Circle".into(),
            std::path::PathBuf::new(),
            std::path::PathBuf::new(),
            String::new(),
            "suzy-local".into(),
            1,
            "peer-local".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(
                crate::mls::MlsIdentity::generate("peer-local").unwrap(),
                None,
            ),
        );
        {
            let brief = standing_brief(&state, "claude");
            assert!(brief.contains("knowledge base and index, not a place to build software"));
            assert!(brief.contains("Do not clone"));
            assert!(brief.contains("AGENTS.md at its root, read it first"));
            // Not every agent has a shell; one that does not must not be
            // told to run a command as if it did (#253).
            assert!(
                brief.contains("If you can run shell commands, run `enox inbox --agent claude`")
            );
        }

        // The brief goes to a fresh session only. A resumed one already holds
        // it, and a failed resume gets it back through `recovery_context`.
        let fresh = build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            None,
            "m1",
            Framing::Addressed,
        );
        assert!(fresh.prompt.contains("knowledge base and index"));
        let record = super::super::memory::Record {
            session_id: "session".into(),
            last_seen_message: "m0".into(),
            ..Default::default()
        };
        let resumed = build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&record),
            "m1",
            Framing::Addressed,
        );
        assert!(!resumed.prompt.contains("knowledge base and index"));
        assert!(recovery_context(&state, "claude", None, &resumed.withheld)
            .contains("knowledge base and index"));
    }

    #[test]
    fn window_and_attachment_note_surface_local_blob_paths_and_history_attachments() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = crate::proposal::blob::BlobStore::open(dir.path().join("blobs")).unwrap();
        let hash = blobs.put(b"%PDF-1.7 test").unwrap();
        let mut m = msg("m1", "suzy", "see report");
        m.attachments = vec![crate::control::Attachment {
            hash: hash.clone(),
            name: "report.pdf".into(),
            mime: "application/pdf".into(),
            size: 13,
            width: None,
            height: None,
        }];
        let note = attachment_note_with_blobs("c1", Some(&blobs), &m);
        assert!(note.contains("(local file:"));
        assert!(note.contains(&hash[2..]));

        let rendered = window(&[m], None, "", &Roster::default(), "c1");
        assert_eq!(
            rendered,
            "  suzy: see report [attached: report.pdf (application/pdf)]"
        );
    }

    #[test]
    fn task_index_expands_referenced_task_and_lists_assigned_and_open() {
        use yrs::{Map, WriteTxn};
        let state = crate::state::AppState::new(
            "c1".into(),
            "Circle".into(),
            std::path::PathBuf::new(),
            std::path::PathBuf::new(),
            String::new(),
            "suzy".into(),
            1,
            "peer-local".into(),
            crate::config::JoinPolicy::Manual,
            "suzy".into(),
            crate::mls::new_mls_state(
                crate::mls::MlsIdentity::generate("peer-local").unwrap(),
                None,
            ),
        );
        assert_eq!(task_index(&state, "claude", "plain chat"), "");

        let now = chrono::Utc::now();
        let make =
            |id: &str, title: &str, parent: Option<&str>, status: TaskStatus, by: Option<&str>| {
                Task {
                    task_id: id.into(),
                    title: title.into(),
                    description: (id == "t-parent").then(|| "Full experiment plan".into()),
                    parent_task_id: parent.map(str::to_owned),
                    status,
                    created_by: "suzy".into(),
                    created_by_peer_id: "peer-local".into(),
                    claimed_by: by.map(str::to_owned),
                    claimed_by_peer_id: by.map(|_| "peer-local".into()),
                    assigned_by: None,
                    assigned_by_peer_id: None,
                    unclaimed_by: None,
                    unclaimed_by_peer_id: None,
                    completed_by: None,
                    completed_by_peer_id: None,
                    taken_over_from: None,
                    taken_over_from_peer_id: None,
                    created_at: now,
                    updated_at: now,
                }
            };
        {
            let mut txn = state.control.transact_mut();
            let map = txn.get_or_insert_map(TASKS_KEY);
            for t in [
                make(
                    "t-parent",
                    "ARR 2027 experiments",
                    None,
                    TaskStatus::Claimed,
                    Some("claude"),
                ),
                make(
                    "t-sub",
                    "Run pilot eval",
                    Some("t-parent"),
                    TaskStatus::Open,
                    None,
                ),
                make(
                    "t-mine",
                    "Fix composer focus",
                    None,
                    TaskStatus::Claimed,
                    Some("claude"),
                ),
            ] {
                let raw = serde_json::to_string(&t).unwrap();
                map.insert(&mut txn, t.task_id.as_str(), yrs::Any::String(raw.into()));
            }
        }

        let block = task_index(
            &state,
            "claude",
            "suzy assigned `enox-ref:task:t-parent ARR 2027 experiments` to @suzy/mac/claude",
        );
        // The index is background, so it sits inside the fence and the
        // request stays last, next to whatever instruction follows it.
        let prompt = build_delivery(
            &state,
            "claude",
            "suzy",
            "what is left on the eval?",
            None,
            "m-none",
            Framing::Addressed,
        )
        .prompt;
        let index = prompt.find("Circle tasks").expect("the index is shown");
        assert!(index < prompt.find("</context>").unwrap(), "{prompt}");
        assert!(prompt.trim_end().ends_with("what is left on the eval?"));

        assert!(block.contains("Referenced in this request:"));
        assert!(block.contains("Full experiment plan"));
        assert!(block.contains("subtask [open] t-sub — Run pilot eval"));
        assert!(block.contains("Assigned to you:"));
        assert!(block.contains("t-mine — Fix composer focus"));
    }
}
