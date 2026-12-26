//! What an agent turn used, as recorded and shown. Reading it out of an
//! agent's reports is the desktop daemon's job (`agent::usage` there).

use serde::{Deserialize, Serialize};

/// A monetary amount as an agent reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cost {
    pub amount: f64,
    /// ISO 4217 code, e.g. `USD`.
    pub currency: String,
}

impl Cost {
    /// `self - earlier`, when both are in one currency and the difference is
    /// not negative (a negative one means the agent reset its own counter).
    pub fn since(&self, earlier: &Cost) -> Option<Cost> {
        let amount = self.amount - earlier.amount;
        (self.currency.eq_ignore_ascii_case(&earlier.currency) && amount >= 0.0).then(|| Cost {
            amount,
            currency: self.currency.clone(),
        })
    }
}

/// Tokens one `session/prompt` used, from its response's `usage`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cached_read: u64,
    #[serde(default)]
    pub cached_write: u64,
    pub total: u64,
}

impl Tokens {
    /// Both added up.
    pub fn plus(self, other: Tokens) -> Tokens {
        Tokens {
            input: self.input + other.input,
            output: self.output + other.output,
            cached_read: self.cached_read + other.cached_read,
            cached_write: self.cached_write + other.cached_write,
            total: self.total + other.total,
        }
    }
}

/// What one turn used, as recorded on its execution inbox entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnUsage {
    /// Tokens in the context window when the turn ended; 0 of 0 when the agent
    /// sent no `usage_update`.
    pub context_used: u64,
    pub context_size: u64,
    /// What the turn's prompts used, if the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<Tokens>,
    /// What the turn cost, if the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
}
