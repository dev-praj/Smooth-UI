//! Events and bounded conversation history for the voice assistant.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    #[default]
    Idle,
    Listening,
    Thinking,
    Searching,
    Working,
    Speaking,
    Approval,
    Question,
    Finished,
    Error,
    Ratelimit,
    Sleeping,
    Dizzy,
    Love,
    Proud,
    Wink,
    Yawn,
    Happy,
    Annoyed,
}

impl Mood {
    pub fn caption(self) -> Option<&'static str> {
        use crate::i18n::tr;
        match self {
            Self::Listening => Some(tr("Listening....")),
            Self::Thinking | Self::Searching | Self::Working => Some(tr("Thinking....")),
            Self::Speaking => Some(tr("Speaking....")),
            Self::Error => Some(tr("Assistant error")),
            Self::Ratelimit => Some(tr("Rate limit reached")),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    Status { value: Mood },
    User { text: String },
    Reply { text: String },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Turn {
    pub at: i64,
    pub user: String,
    pub reply: String,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    pub turns: Vec<Turn>,
}

impl History {
    pub const LIMIT: usize = 200;
    pub const TEXT_LIMIT: usize = 16_384;
    pub const FILE_LIMIT: u64 = 64 * 1024 * 1024;

    pub fn from_turns(mut turns: Vec<Turn>) -> Self {
        let excess = turns.len().saturating_sub(Self::LIMIT);
        turns.drain(..excess);
        for turn in &mut turns {
            turn.user = turn.user.chars().take(Self::TEXT_LIMIT).collect();
            turn.reply = turn.reply.chars().take(Self::TEXT_LIMIT).collect();
        }
        Self { turns }
    }

    pub fn apply(&mut self, event: &Event, at: i64) {
        match event {
            Event::User { text } if !text.trim().is_empty() => {
                self.turns.push(Turn { at, user: text.chars().take(Self::TEXT_LIMIT).collect(), reply: String::new() });
                if self.turns.len() > Self::LIMIT {
                    self.turns.drain(..self.turns.len() - Self::LIMIT);
                }
            }
            Event::Reply { text } => {
                if let Some(turn) = self.turns.last_mut() {
                    let left = Self::TEXT_LIMIT.saturating_sub(turn.reply.chars().count());
                    let separator = usize::from(left > 0 && !turn.reply.is_empty());
                    if separator != 0 {
                        turn.reply.push(' ');
                    }
                    turn.reply.extend(text.chars().take(left.saturating_sub(separator)));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_bounds_and_joins() {
        let mut h = History::default();
        for n in 0..205 {
            h.apply(&Event::User { text: n.to_string() }, n);
        }
        h.apply(&Event::Reply { text: "Hello.".into() }, 0);
        h.apply(&Event::Reply { text: "There.".into() }, 0);
        assert_eq!(h.turns.len(), History::LIMIT);
        assert_eq!(h.turns[0].at, 5);
        assert_eq!(h.turns.last().unwrap().reply, "Hello. There.");
    }
}
