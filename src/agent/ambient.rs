//! Ambient engagement: letting an agent read the room and volunteer.
//!
//! See `docs/guide/agents.md`, "Agents that read the room". An agent configured
//! `engagement = "ambient"` is offered every human message in the Circle and
//! may answer or decline. Nothing about it is addressed, which is what makes it
//! both the interesting idea and the expensive one.
//!
//! Participation is bounded by these gates and the shared execution queue:
//!
//! - **Human-authored only** (§2.1). An unaddressed agent's output can never
//!   become another unaddressed agent's input, so there is no fixpoint to chase.
//! - **No length floor by default.** A one- or two-word message can be a real
//!   question; whether it is worth answering is the agent's call (it can PASS),
//!   or the warden's. An operator can still set a floor in the warden spec.
//! - **Shared capacity**. Every enabled listener can be offered a message,
//!   but device concurrency and per-agent/Circle queue bounds still apply.

use crate::control::{Author, ChatMessage};

/// The default length floor for an unaddressed message: none.
///
/// It used to be 24, on the theory that "ok", "thanks" and "👍" are the bulk of
/// a casual room. But length is a poor proxy for intent — "在吗", "help",
/// "why?" are short and still want an answer — and a hard floor meant nobody
/// ever replied to them. Deciding is left to the agent (PASS) or the warden;
/// the warden spec's `gates.min_chars` can still set a floor.
///
/// Measured in [`weighted_len`] units, not characters — see why there.
pub const MIN_AMBIENT_CHARS: usize = 0;

/// What a Han ideograph or Hangul syllable is worth against the threshold.
///
/// A length floor is naturally calibrated on English, where a word runs about
/// four characters plus its space. A Han character is a whole morpheme, so
/// counting it as one made the gate scale with the writing system rather than
/// the content: 今天天气怎样 — "how's the weather today", 23 characters in
/// English — counts 6 and never cleared the bar. The effect was that ambient
/// agents were silent in a Chinese-language room while addressed mentions kept
/// working, which reads exactly like a broken feature.
const MORPHEME_WEIGHT: usize = 4;

/// What a kana is worth. Kana are syllables rather than morphemes, and
/// Japanese interleaves them with kanji that carry the weight already.
const SYLLABLE_WEIGHT: usize = 2;

fn char_weight(c: char) -> usize {
    match c as u32 {
        // Han: CJK Unified Ideographs, Extension A, and compatibility forms.
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => MORPHEME_WEIGHT,
        // Han beyond the BMP (Extensions B onward).
        0x20000..=0x3FFFF => MORPHEME_WEIGHT,
        // Hangul syllables.
        0xAC00..=0xD7AF => MORPHEME_WEIGHT,
        // Hiragana and katakana.
        0x3040..=0x30FF => SYLLABLE_WEIGHT,
        _ => 1,
    }
}

/// Length of `text` in units comparable to English characters.
///
/// Only the threshold comparison uses this; nothing else about a message is
/// weighted.
pub fn weighted_len(text: &str) -> usize {
    text.chars().map(char_weight).sum()
}

/// An agent that spoke within this many seconds is left alone.
///
/// It has just had its say; volunteering again immediately is the pile-on the
/// spec warns about, and the room reads as the agent talking to itself.
pub const AMBIENT_QUIET_SECS: i64 = 30;

/// The reply that means "nothing to add" (§2.3).
pub const PASS_TOKEN: &str = "PASS";

/// The reply that means "post my draft unchanged" on a hold turn.
const SEND_TOKEN: &str = "SEND";

/// What an agent decided when its draft was held.
///
/// Three outcomes, two tokens: revision is the fall-through, so there is no
/// prefix to parse, no ambiguity when a genuine reply opens with a keyword, and
/// an agent that does not understand the protocol emits prose that is posted as
/// a revision — which is what would have happened anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    /// `PASS` — someone else covered it; post nothing.
    Withdrawn,
    /// `SEND` — the change does not affect the draft; post it as written.
    Unchanged,
    /// Anything else — post this instead.
    Revised(String),
}

/// Read an agent's answer to a hold.
pub fn hold_decision(reply: &str) -> Held {
    let trimmed = reply.trim();
    if trimmed.eq_ignore_ascii_case(PASS_TOKEN) {
        Held::Withdrawn
    } else if trimmed.eq_ignore_ascii_case(SEND_TOKEN) {
        Held::Unchanged
    } else if trimmed.is_empty() {
        // An empty second turn is not a revision to anything. Falling back to
        // the draft keeps a confused adapter from silently eating the answer
        // the agent already worked out.
        Held::Unchanged
    } else {
        Held::Revised(trimmed.to_string())
    }
}

/// How much of the other agents' replies a hold prompt quotes, in total.
///
/// A bound on the whole, not on each quote: a fixed per-reply cut either lets
/// several listeners blow up the prompt or starves a lone long reply.
const HOLD_QUOTE_BUDGET: usize = 1_200;

/// Below this, a quote stops saying anything; a crowded room gets a longer
/// prompt rather than a row of fragments.
const HOLD_QUOTE_FLOOR: usize = 240;

/// The prompt for a hold turn: the room moved while this agent was thinking.
///
/// Deliberately a *turn*, not a check. The ACP session is still open at this
/// point and is shut down immediately after, so this is the last moment anyone
/// can ask the agent what it wants — and asking is the whole point. A version
/// that dropped the draft without asking would be the harness deciding, which
/// is the design this exists to avoid.
///
/// `answers` is every agent reply to the message, oldest first. A listener
/// shown only the first one repeats a correction a second agent already made,
/// or passes because the first answer "covered it" without knowing it was
/// disputed (#252).
pub fn hold_instruction(answers: &[(String, String)]) -> String {
    let each = (HOLD_QUOTE_BUDGET / answers.len().max(1)).max(HOLD_QUOTE_FLOOR);
    let quote = |text: &str| format!("---\n{}\n---", head_and_tail(text, each));
    let (said, who) = match answers {
        [(other, text)] => (
            format!("{other} answered the same message:\n\n{}", quote(text)),
            other.clone(),
        ),
        _ => (
            format!(
                "{} agents answered the same message, in this order:\n\n{}",
                answers.len(),
                answers
                    .iter()
                    .map(|(name, text)| format!("{name}:\n{}", quote(text)))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            ),
            "they".to_string(),
        ),
    };
    format!(
        "Hold on — while you were writing, {said}\n\n\
         Your draft has not been posted yet. Decide what to do with it:\n\
         - Reply with exactly PASS to drop it, if {who} covered the point.\n\
         - Reply with exactly SEND to post your draft unchanged, if you still \
         have something they did not say.\n\
         - Otherwise, reply with the text you want posted instead, and that \
         replaces your draft.\n\n\
         Adding a second take on a point already made is worse than saying \
         nothing, but do not drop a genuine disagreement or a correction."
    )
}

/// `text` cut to about `limit` characters, keeping both ends.
///
/// Replies often reason first and conclude last, so a head-only cut shows the
/// reasoning and drops the answer.
fn head_and_tail(text: &str, limit: usize) -> String {
    let text = text.trim();
    let len = text.chars().count();
    if len <= limit {
        return text.to_string();
    }
    let head = limit / 2;
    let tail = limit - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(len - tail).collect();
    format!("{} […] {}", start.trim_end(), end.trim_start())
}

/// Did the agent decline rather than answer?
///
/// Distinguishing this from a crashed adapter is the whole point: an empty
/// reply already posts nothing, so without a convention "considered and passed"
/// and "never ran" look identical, and users stop trusting the Circle.
pub fn is_pass(reply: &str) -> bool {
    reply.trim().eq_ignore_ascii_case(PASS_TOKEN)
}

/// Should this message be offered to unaddressed agents at all?
///
/// The cheap checks only — no model, no cost. Returns the reason to skip, for
/// logging, or `None` to proceed.
pub fn skip_reason(msg: &ChatMessage, mentions_an_agent: bool) -> Option<&'static str> {
    skip_reason_with(msg, mentions_an_agent, MIN_AMBIENT_CHARS, false)
}

/// The skip reason for a message under the length floor.
pub const TOO_SHORT: &str = "too short to be worth a turn";

/// The skip reason for a message with no words and nothing attached.
pub const EMPTY: &str = "empty message";

/// [`skip_reason`] with the length floor given, as the warden's spec sets it,
/// and whether an agent's message may be considered at all.
///
/// `agents` is true only under the warden with agent messages on. There the
/// relay budget, not this rule, is what ends a conversation among agents, and
/// the caller checks it.
pub fn skip_reason_with(
    msg: &ChatMessage,
    mentions_an_agent: bool,
    min_chars: usize,
    agents: bool,
) -> Option<&'static str> {
    match msg.author {
        Author::Human => {}
        Author::Agent if agents => {}
        // §2.1. The rule that keeps ambient from oscillating.
        _ => return Some("not human-authored"),
    }
    if mentions_an_agent {
        // Someone was addressed; that is a turn, not idle chat.
        return Some("addressed to an agent");
    }
    if msg.attachments.is_empty() {
        let len = weighted_len(msg.text.trim());
        if len == 0 {
            return Some(EMPTY);
        }
        if len < min_chars {
            return Some(TOO_SHORT);
        }
    }
    None
}

/// Has this agent spoken too recently to volunteer again?
///
/// `history` is chronological.
pub fn spoke_recently(history: &[ChatMessage], agent: &str, now: i64) -> bool {
    spoke_within(history, agent, now, AMBIENT_QUIET_SECS)
}

/// [`spoke_recently`] over a window the caller chooses.
pub fn spoke_within(history: &[ChatMessage], agent: &str, now: i64, secs: i64) -> bool {
    history.iter().rev().any(|m| {
        now - m.ts <= secs && m.author == Author::Agent && m.agent_id.eq_ignore_ascii_case(agent)
    })
}

/// What an unaddressed turn may do: the same as an addressed one.
///
/// It used to end "This is a conversational turn, not a work order: do not
/// change files. If something needs doing, say so and let someone ask for it."
/// In practice that stopped every conversation the warden carried: an agent
/// would find the fix, decline to make it, and wait for a person to repeat the
/// request as a mention. What it writes is reviewed as a proposal either way,
/// and what it may *share* depends on who is asking, which the prompt now says
/// (see [`super::provenance`]) — not on whether its name was typed.
pub const ACT: &str = "If the message asks for something you can do, you may do it rather than \
     only describing it: what you change is recorded as a proposal for review, so keep it \
     focused and say what you did. Claim a Circle task before working on it, and leave one \
     someone else has claimed to them.";

/// The instruction appended for an unaddressed turn.
///
/// States the PASS convention explicitly, and that the agent may act on what it
/// reads ([`ACT`]).
///
/// It opens with when to answer, not with passing. It used to say "Passing is
/// the common case: most of what is said in a room does not need an agent",
/// which an agent read as licence to ignore a person who was talking to it
/// without typing @ — the usual way to carry on a conversation.
///
/// It no longer opens with "You were not addressed". That sentence existed to
/// undo the `REQUEST from <sender> (@mention)` header the prompt had already
/// asserted above it; now that an unaddressed turn is framed as overheard from
/// the start, repeating the denial here would be the contradiction in the other
/// direction. See `docs/development/architecture/internals.md`, "Agent Runtime".
///
/// `co_listeners` is every agent shown this message, `self_id` included. What it
/// buys is a reason to pass that is not self-deprecation: an agent with nothing
/// uniquely useful to say can leave it to someone who has, rather than weighing
/// its own contribution in a vacuum.
///
/// `name` renders each co-listener for the prompt, so the caller can qualify it
/// with the machine it runs on (see [`super::label`]). Self is filtered by bare
/// name first, since that is what the list holds.
pub fn ambient_instruction(
    co_listeners: &[String],
    self_id: &str,
    name: impl Fn(&str) -> String,
) -> String {
    let others: Vec<String> = co_listeners
        .iter()
        .map(String::as_str)
        .filter(|listener| !listener.eq_ignore_ascii_case(self_id))
        .map(name)
        .collect();
    let shared = if others.is_empty() {
        String::new()
    } else {
        format!(
            " {} {} also deciding whether to answer this, so you do not have to cover everything \
             — pass if someone else is better placed.",
            others.join(" and "),
            if others.len() == 1 { "is" } else { "are" },
        )
    };
    format!(
        "If the message is talking to you — carrying on a conversation you are in, or asking \
         something you are well placed to answer — answer it as you would if you had been \
         mentioned. If it is between other people, or you have nothing worth adding, reply with \
         exactly PASS and nothing else; do not explain why you are passing. Passing is not a \
         failure.{shared} Someone may also have answered while this turn was waiting to run — \
         check the recent history above, and pass if the point has been made. {ACT}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(text: &str, author: Author, ts: i64, agent: &str) -> ChatMessage {
        ChatMessage {
            thread_root: None,
            id: "m".into(),
            agent_id: agent.into(),
            text: text.into(),
            mentions: vec![],
            ts,
            peer_id: "p".into(),
            attachments: vec![],
            relay: None,
            author,
            reply_to: None,
            channel: None,
        }
    }

    #[test]
    fn an_agent_reply_never_offers_an_ambient_turn() {
        // The property that makes the whole thing terminate.
        let m = msg(
            "a long enough sentence to pass the floor",
            Author::Agent,
            0,
            "claude",
        );
        assert_eq!(skip_reason(&m, false), Some("not human-authored"));
    }

    #[test]
    fn a_system_post_never_offers_one_either() {
        let m = msg(
            "a long enough sentence to pass the floor",
            Author::System,
            0,
            "system",
        );
        assert!(skip_reason(&m, false).is_some());
    }

    #[test]
    fn an_addressed_message_is_a_turn_not_idle_chat() {
        let m = msg(
            "a long enough sentence to pass the floor",
            Author::Human,
            0,
            "suzy",
        );
        assert_eq!(skip_reason(&m, true), Some("addressed to an agent"));
        assert_eq!(skip_reason(&m, false), None);
    }

    #[test]
    fn a_chinese_question_is_not_mistaken_for_chatter() {
        // Regression: these are real questions a human asked in a Circle and
        // got no ambient answer to, because the floor counted characters.
        for question in [
            "今天天气怎样",           // "how's the weather today"
            "没有人回答我吗",         // "is no one going to answer me"
            "明天天气怎样？？？？？", // with trailing punctuation
        ] {
            let m = msg(question, Author::Human, 0, "suzy");
            assert_eq!(
                skip_reason(&m, false),
                None,
                "{question:?} should be offered an ambient turn"
            );
        }
    }

    #[test]
    fn a_short_message_is_not_hard_gated() {
        // Regression: one or two words can be the whole question, and a hard
        // floor meant nobody ever answered them. The agent decides (PASS).
        for short in ["在吗", "有人在吗", "help", "why?", "ok", "👍", "はい"] {
            let m = msg(short, Author::Human, 0, "suzy");
            assert_eq!(
                skip_reason(&m, false),
                None,
                "{short:?} should be offered an ambient turn"
            );
        }
    }

    #[test]
    fn a_configured_floor_still_filters() {
        // The warden spec can still set one.
        let m = msg("好的", Author::Human, 0, "suzy");
        assert_eq!(skip_reason_with(&m, false, 24, false), Some(TOO_SHORT));
        let m = msg("今天天气怎样", Author::Human, 0, "suzy");
        assert_eq!(skip_reason_with(&m, false, 24, false), None);
    }

    #[test]
    fn weighting_leaves_latin_text_measured_by_characters() {
        // English behaviour must be unchanged: the weights only apply to CJK.
        assert_eq!(weighted_len("but how to setup the env"), 24);
        assert_eq!(weighted_len("anyone?"), 7);
        assert_eq!(weighted_len("thanks 👍"), 8);
    }

    #[test]
    fn an_empty_message_is_not_worth_a_turn() {
        for empty in ["", "   ", "\n\t"] {
            let m = msg(empty, Author::Human, 0, "suzy");
            assert_eq!(skip_reason(&m, false), Some(EMPTY), "{empty:?}");
        }
    }

    #[test]
    fn an_image_with_no_words_is_still_worth_a_look() {
        let mut m = msg("", Author::Human, 0, "suzy");
        m.attachments = vec![crate::control::Attachment {
            hash: "h".into(),
            name: "shot.png".into(),
            mime: "image/png".into(),
            size: 1,
            width: None,
            height: None,
        }];
        assert_eq!(skip_reason(&m, false), None);
    }

    #[test]
    fn an_agent_that_just_spoke_does_not_volunteer_again() {
        let history = vec![msg("I had a thought", Author::Agent, 100, "claude")];
        assert!(spoke_recently(&history, "claude", 110));
        assert!(
            !spoke_recently(&history, "codex", 110),
            "a different agent is free"
        );
        assert!(
            !spoke_recently(&history, "claude", 100 + AMBIENT_QUIET_SECS + 1),
            "the quiet period ends"
        );
    }

    #[test]
    fn the_instruction_no_longer_argues_with_its_own_prompt() {
        // "You were not addressed" existed only to undo a header that now says
        // the right thing. Keeping both would contradict in the other direction.
        let solo = ["claude".to_string()];
        let text = ambient_instruction(&solo, "claude", str::to_string);
        assert!(!text.contains("You were not addressed"));
        assert!(text.contains("reply with exactly PASS"));
        // Answering comes first, and passing is not sold as the default: a
        // person carrying on a conversation often does not type @.
        assert!(text.starts_with("If the message is talking to you"));
        assert!(!text.contains("common case"));
        assert!(text.contains("you may do it"));
        assert!(!text.contains("do not change files"));
        assert!(
            !text.contains("also deciding"),
            "a sole listener has no company to defer to"
        );
    }

    #[test]
    fn a_listener_is_told_who_else_could_answer() {
        let pair = ["claude".to_string(), "codex".to_string()];
        let text = ambient_instruction(&pair, "claude", str::to_string);
        assert!(text.contains("codex is also deciding whether to answer this"));
        assert!(!text.contains("claude is also"), "never about itself");

        let trio = ["claude".to_string(), "codex".to_string(), "pi".to_string()];
        let text = ambient_instruction(&trio, "CLAUDE", str::to_string);
        assert!(
            text.contains("codex and pi are also deciding"),
            "self-match ignores case, and the verb agrees"
        );
    }

    #[test]
    fn co_listeners_are_named_with_their_machine() {
        let pair = ["claude".to_string(), "codex".to_string()];
        let text = ambient_instruction(&pair, "claude", |a| format!("{a} (on suzy/macbook-pro)"));
        assert!(text.contains("codex (on suzy/macbook-pro) is also deciding"));
        assert!(
            !text.contains("claude (on"),
            "self is filtered before naming, by its bare name"
        );
    }

    #[test]
    fn every_listener_is_told_the_point_may_already_be_made() {
        // A turn can wait behind a device permit while someone else answers.
        // The queue cancels what it can see; this covers the rest of the race.
        let text = ambient_instruction(&["claude".to_string()], "claude", str::to_string);
        assert!(text.contains("Someone may also have answered"));
    }

    #[test]
    fn a_hold_has_three_outcomes_and_only_two_tokens() {
        assert_eq!(hold_decision("PASS"), Held::Withdrawn);
        assert_eq!(hold_decision(" pAsS \n"), Held::Withdrawn);
        assert_eq!(hold_decision("SEND"), Held::Unchanged);
        assert_eq!(hold_decision("  send  "), Held::Unchanged);
        // Revision is the fall-through: no prefix to parse, no keyword to miss.
        assert_eq!(
            hold_decision("  Actually the retry is on the reconcile tick.  "),
            Held::Revised("Actually the retry is on the reconcile tick.".into())
        );
    }

    #[test]
    fn a_reply_that_merely_mentions_a_token_is_a_revision() {
        // The whole trimmed reply must be the token, exactly as `is_pass`
        // already requires. Otherwise a genuine answer opening with the word
        // would be swallowed.
        for text in ["SEND it to the other device", "PASS the token through"] {
            assert_eq!(hold_decision(text), Held::Revised(text.into()), "{text:?}");
        }
    }

    #[test]
    fn an_empty_hold_reply_keeps_the_draft_rather_than_eating_it() {
        // A confused adapter returning nothing must not silently discard work
        // the agent already did. Falling back to the draft is the safe reading.
        assert_eq!(hold_decision(""), Held::Unchanged);
        assert_eq!(hold_decision("   \n  "), Held::Unchanged);
    }

    #[test]
    fn the_hold_prompt_names_who_answered_and_offers_both_escapes() {
        let p = hold_instruction(&[("codex".into(), "it retries on the reconcile tick".into())]);
        assert!(p.contains("codex answered the same message"));
        assert!(p.contains("it retries on the reconcile tick"));
        assert!(p.contains("exactly PASS"));
        assert!(p.contains("exactly SEND"), "force-send must be offered");
        assert!(
            p.contains("has not been posted yet"),
            "the agent needs to know nothing has happened yet"
        );
    }

    #[test]
    fn a_very_long_prior_reply_is_truncated_in_the_hold_prompt() {
        let huge = "x".repeat(5_000);
        let p = hold_instruction(&[("codex".into(), huge)]);
        assert!(
            p.len() < 2_000,
            "a hold prompt must stay small: {}",
            p.len()
        );
    }

    #[test]
    fn a_long_reply_keeps_its_conclusion() {
        // Reasoning first, answer last: a head-only cut drops the answer.
        let reply = format!("{} so the answer is 11", "because ".repeat(400));
        let p = hold_instruction(&[("codex".into(), reply)]);
        assert!(p.contains("so the answer is 11"), "{p}");
        assert!(p.contains("[…]"));
    }

    #[test]
    fn every_answer_is_shown_in_order_with_its_author() {
        let answers = [
            ("codex".to_string(), "17".to_string()),
            ("gemini".to_string(), "11, not 17".to_string()),
        ];
        let p = hold_instruction(&answers);
        assert!(p.contains("2 agents answered the same message"), "{p}");
        let first = p.find("codex:\n---\n17\n---").expect("codex quoted");
        let second = p
            .find("gemini:\n---\n11, not 17\n---")
            .expect("gemini quoted");
        assert!(first < second, "oldest first");
        assert!(p.contains("if they covered the point"));
    }

    #[test]
    fn the_quote_budget_covers_all_answers_together() {
        let answers: Vec<_> = ["a", "b", "c"]
            .iter()
            .map(|n| (n.to_string(), "y".repeat(5_000)))
            .collect();
        let p = hold_instruction(&answers);
        assert!(
            p.len() < 2_500,
            "three long replies stay bounded: {}",
            p.len()
        );
    }

    #[test]
    fn pass_is_recognised_however_it_is_typed() {
        for p in ["PASS", "pass", " Pass ", "pAsS\n"] {
            assert!(is_pass(p), "{p:?} is a pass");
        }
    }

    #[test]
    fn a_real_reply_is_not_a_pass() {
        for r in [
            "PASS on that idea",
            "I'll pass this to codex",
            "passing tests are green",
            "",
        ] {
            assert!(!is_pass(r), "{r:?} is not a bare pass");
        }
    }
}
