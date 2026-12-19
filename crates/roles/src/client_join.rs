//! A client's own request to join: its build, its login and the place, taken in that
//! order by whatever carries it to the coordinator.

use std::fmt;

use crate::{
    build, Coordinator, GameId, Identity, JoinAnswer, JoinError, JoinRequest, Login, LoginError,
    LoginRefusal, PlaceId, UserRecord,
};

/// What a client asks of the coordinator to play a place. Unlike a [`JoinRequest`],
/// which trusts who it names, it names nobody: the user is whoever its login proves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientJoin {
    /// The client's [`build::BUILD_ID`].
    pub build: String,
    pub game: GameId,
    pub place: PlaceId,
    pub login: Login,
}

/// A client's join was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdmitError {
    /// The client is from another build than the coordinator.
    WrongBuild { client: String, coordinator: String },
    /// The login proved nobody.
    Login(LoginError),
    /// The login was good but no server could be given.
    Join(JoinError),
}

impl fmt::Display for AdmitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdmitError::WrongBuild {
                client,
                coordinator,
            } => f.write_str(&build::wrong_build(client, coordinator)),
            AdmitError::Login(error) => error.fmt(f),
            AdmitError::Join(error) => write!(f, "the join failed: {error}"),
        }
    }
}

impl std::error::Error for AdmitError {}

/// Takes a client's join: refuses another build before anything else, so no server
/// is started for it; then logs the client in; then has the coordinator answer the
/// join for the user the login proved. Returns that user with the answer.
pub fn admit(
    identity: &mut dyn Identity,
    coordinator: &mut dyn Coordinator,
    request: &ClientJoin,
) -> Result<(JoinAnswer, UserRecord), AdmitError> {
    if request.build != build::id() {
        return Err(AdmitError::WrongBuild {
            client: request.build.clone(),
            coordinator: build::id().to_owned(),
        });
    }
    // A guest's proof is made for one game; it is not good for another's places.
    if let Login::Guest(proof) = &request.login {
        if proof.game != request.game {
            return Err(AdmitError::Login(LoginError::Refused(
                LoginRefusal::WrongGame,
            )));
        }
    }
    let user = identity.login(&request.login).map_err(AdmitError::Login)?;
    let answer = coordinator
        .join(&JoinRequest {
            game: request.game,
            place: request.place,
            user: user.clone(),
        })
        .map_err(AdmitError::Join)?;
    Ok((answer, user))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::fake;
    use crate::ticket::fake::Issuer;
    use crate::{
        Challenge, GuestProof, GuestPublicKey, InProcessCoordinator, LocalIdentity, UserId,
    };

    const GAME: GameId = GameId(7);
    const PLACE: PlaceId = PlaceId(1);

    fn request(build: &str, login: Login) -> ClientJoin {
        ClientJoin {
            build: build.to_owned(),
            game: GAME,
            place: PLACE,
            login,
        }
    }

    #[test]
    fn the_same_build_joins_and_another_is_refused_before_a_server_starts() {
        let (launcher, started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, 2);
        let mut identity = LocalIdentity::default();

        let refused = admit(
            &mut identity,
            &mut coordinator,
            &request("someone-else", Login::Local),
        )
        .unwrap_err();
        assert_eq!(
            refused,
            AdmitError::WrongBuild {
                client: "someone-else".to_owned(),
                coordinator: build::BUILD_ID.to_owned(),
            }
        );
        let message = refused.to_string();
        assert!(message.contains("build someone-else"), "{message}");
        assert!(message.contains("Get the current version"), "{message}");
        assert!(started.specs().is_empty(), "no server was started");

        let (answer, user) = admit(
            &mut identity,
            &mut coordinator,
            &request(build::BUILD_ID, Login::Local),
        )
        .unwrap();
        assert_eq!(user.user, UserId(1));
        assert_eq!(coordinator.servers(GAME)[0].server, answer.server);
    }

    #[test]
    fn a_proof_for_another_game_is_refused_and_a_failed_login_starts_nothing() {
        let (launcher, started) = fake::launcher();
        let mut coordinator = InProcessCoordinator::new(Box::new(Issuer));
        coordinator.add_launcher(Box::new(launcher));
        coordinator.add_place(GAME, PLACE, 2);
        let proof = GuestProof {
            game: GameId(8),
            key: GuestPublicKey([1; 32]),
            challenge: Challenge([2; 32]),
            signature: [3; 64],
        };
        let refused = admit(
            &mut LocalIdentity::default(),
            &mut coordinator,
            &request(build::BUILD_ID, Login::Guest(proof.clone())),
        );
        assert_eq!(
            refused,
            Err(AdmitError::Login(LoginError::Refused(
                LoginRefusal::WrongGame
            )))
        );
        // The local identity takes no guest keys.
        let refused = admit(
            &mut LocalIdentity::default(),
            &mut coordinator,
            &request(
                build::BUILD_ID,
                Login::Guest(GuestProof {
                    game: GAME,
                    ..proof
                }),
            ),
        );
        assert_eq!(refused, Err(AdmitError::Login(LoginError::Unsupported)));
        assert!(started.specs().is_empty());
    }
}
