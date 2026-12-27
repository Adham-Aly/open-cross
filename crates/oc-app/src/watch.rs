//! Notices what happens without the app: programs that were opened in Finder, ends, problems, new Steam games.

use crate::{Core, failure::Logged};
use std::{sync::Arc, time::Duration};

const PAUSE: Duration = Duration::from_secs(1);
/// Steam's files are read every so many rounds while it runs.
const STEAM_ROUNDS: u32 = 5;

impl Core {
    /// Once a second until the app ends.
    pub fn watch(self: &Arc<Self>) {
        let (mut round, mut followed, mut noted) = (0, false, 0);
        let mut note_told = || {
            let until = self.told_until();
            if until != noted {
                self.note_told(until);
                noted = until;
            }
        };
        note_told();
        while !self.pause(PAUSE) {
            self.look();
            note_told();
            self.follow_attempts();
            round += 1;
            if round % STEAM_ROUNDS == 0
                && let Some(steam) = self.steam_bottle()
            {
                // We start it ourselves to have it delete a game.
                let runs =
                    self.is_open(steam.id).logged("look for Steam").unwrap_or(false) || self.commands.any_in(steam.id);
                // Once more after its end: what it did last, and that no game runs any more.
                if runs || followed || self.misses_games() {
                    self.look_for_games();
                    self.look_for_running_games(&steam);
                }
                followed = runs;
            }
        }
        // What was told in the last moment.
        note_told();
    }
}
