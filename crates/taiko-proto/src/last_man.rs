use serde::{Deserialize, Serialize};

pub const FEATURE: &str = "last-man/1";
/// Ghost strikes and votes, twist rounds and the lobby-open announcement.
pub const GHOSTS_FEATURE: &str = "last-man/2";
pub const FULL_HP: u16 = 10_000;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct RoundRules {
    pub hp: u16,
    pub lives: u8,
    pub respawn_hp: u16,
    pub regen_scale: f64,
    pub miss_scale: f64,
    pub combo_step: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Standing {
    pub id: u32,
    pub name: String,
    pub hp: u16,
    pub lives: u8,
    pub eliminated: Option<u8>,
    pub accuracy: u16,
    pub done: bool,
    /// A ghost who struck this round already.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
    /// Alive but passed over by strikes this round (their round's strike cap, or sitting the
    /// round out).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shielded: bool,
    /// The round a ghost's curse makes their misses cost more in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curse: Option<u8>,
}

/// A twist round's rule for everyone: Hidden (HD), Sprint (+0.25x) or Precision (PR).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Twist {
    Hidden,
    Sprint,
    Precision,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub round: u8,
    pub rounds: u8,
    pub started: bool,
    pub finished: bool,
    pub players: Vec<Standing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<Twist>,
    /// What ghosts can vote for now, for the next round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub twists: Vec<Twist>,
    /// The round is a final duel: one life, no regeneration, faster strikes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub duel: bool,
    /// While the round's chart loads: the milliseconds left for it, when sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_left_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Report {
    pub round: u8,
    pub hp: u16,
    pub losses: u8,
    pub received: u32,
    pub combo: u32,
    pub streak_hits: u32,
    pub great: u32,
    pub ok: u32,
    pub miss: u32,
    pub finished: bool,
}
