//! What every host asks a coordinator to join, the steps from there to the world being
//! shown with the words a loading screen says of each, and how long the coordinator's
//! answer is waited for. The host polls, in its own way.

use placewright_client::limits;
use placewright_pack::Index;
use placewright_roles::{GameId, PlaceId};

/// The ids of a place file played by itself, which no project gives any.
pub const GAME: GameId = GameId(0);
pub const PLACE: PlaceId = PlaceId(0);

/// The game and the place a join asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub game: GameId,
    pub place: PlaceId,
}

impl Default for Target {
    fn default() -> Target {
        Target {
            game: GAME,
            place: PLACE,
        }
    }
}

impl Target {
    /// The start place of the game a pack was made for; for no pack, or one made for no
    /// game, the place that is played by itself.
    pub fn of(index: Option<&Index>) -> Target {
        let start = index.and_then(|index| Some((index.game_id, index.start_place()?.id)));
        start.map_or_else(Target::default, |(game, place)| Target {
            game: GameId(game),
            place: PlaceId(place),
        })
    }
}

/// The step a join is on, as a loading screen tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The coordinator is reached, the player logged in and the join asked.
    Joining,
    /// The coordinator's answer has taken over [`limits::SLOW_ANSWER`], as when it
    /// starts a game server first.
    StartingServer,
    /// The game server the coordinator named is connected to.
    Connecting,
    /// The connection is open and the server is sending the world.
    LoadingWorld,
    /// The player is let in and waits for the game's own files.
    LoadingFiles,
    /// The world has come and its terrain is being meshed and its body built.
    BuildingTerrain,
    /// The world is ready but for what the renderer readies to draw it: its
    /// pipelines, the terrain on the device and the grass near the camera.
    PreparingGraphics,
}

impl Step {
    /// The words a loading screen shows.
    pub fn words(self) -> &'static str {
        match self {
            Step::Joining => "Joining the game…",
            Step::StartingServer => {
                "Starting the game's server… The first player in waits a little longer."
            }
            Step::Connecting => "Connecting to the game server…",
            Step::LoadingWorld => "Loading the world…",
            Step::LoadingFiles => "Loading the game's files…",
            Step::BuildingTerrain => "Building the terrain…",
            Step::PreparingGraphics => "Preparing the graphics…",
        }
    }
}

/// The wait for the coordinator's answer to a join.
#[derive(Clone, Copy, Debug)]
pub struct AnswerWait {
    asked: f64,
}

impl AnswerWait {
    /// The join was asked at `now`, in seconds on the host's clock.
    pub fn from(now: f64) -> AnswerWait {
        AnswerWait { asked: now }
    }

    /// The step of a join still unanswered at `now`, or words for the player once it
    /// has been waited for too long. `unreached` is the coordinator's address for as
    /// long as it is known to have answered nothing at all; a link that cannot tell,
    /// or keeps a limit of its own for it, gives `None`.
    pub fn look(&self, now: f64, unreached: Option<&str>) -> Result<Step, String> {
        let waited = now - self.asked;
        if let Some(address) = unreached {
            if waited > limits::REACH_LIMIT.as_secs_f64() {
                return Err(limits::cannot_reach(&format!(
                    "{address} did not answer within {} seconds",
                    limits::REACH_LIMIT.as_secs()
                )));
            }
        }
        if waited > limits::JOIN_ANSWER_LIMIT.as_secs_f64() {
            return Err(limits::NO_ANSWER.to_owned());
        }
        let slow = waited > limits::SLOW_ANSWER.as_secs_f64();
        Ok(if slow && unreached.is_none() {
            Step::StartingServer
        } else {
            Step::Joining
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_waited_for_within_its_limits() {
        let wait = AnswerWait::from(100.0);
        assert_eq!(wait.look(103.0, None), Ok(Step::Joining));
        assert_eq!(wait.look(103.1, None), Ok(Step::StartingServer));
        assert_eq!(wait.look(190.0, None), Ok(Step::StartingServer));
        assert_eq!(wait.look(190.1, None), Err(limits::NO_ANSWER.to_owned()));
        // One not reached starts no server, and is given up sooner.
        let nobody = Some("https://nobody");
        assert_eq!(wait.look(110.0, nobody), Ok(Step::Joining));
        let words = wait.look(110.1, nobody).unwrap_err();
        assert!(
            words.contains("https://nobody did not answer within 10 seconds"),
            "{words}"
        );
    }
}
