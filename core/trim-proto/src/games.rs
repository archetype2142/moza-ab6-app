//! The games on the PC (remote-desk host/src/games_win.rs, every ~3 s while a stream listens; the Mac's Play page).
//! `{"games":[{"id","name","installed","running","starting","via"}],"s":session}` → 47615.

/// One game. Defaults as SimLink.swift's `PCGame`: `name` = `id`, flags false, `via` "".
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PcGame {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub running: bool,
    /// The PC launched it and is waiting for its process (up to ~3 minutes).
    pub starting: bool,
    /// How it is launched (the store's label), "" when the PC sent none.
    pub via: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GameList {
    pub games: Vec<PcGame>,
    /// `"s"`: the sender's session.
    pub session: Option<i64>,
    /// The packet as received (each game's own keys too).
    pub extra: crate::Extra,
}
