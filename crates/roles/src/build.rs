//! The build id: which build of the game a client, a game server or a coordinator is.
//! Two ends of different builds refuse each other with [`wrong_build`], so that a
//! player with an old copy of the game is told to get the current one instead of
//! meeting a server that misreads what it says.

/// The revision of everything that crosses between a client, a game server and a
/// coordinator: the frame, the replication messages, the ticket and the messages of
/// login and join. It is raised by one whenever any of them changes;
/// `crates/login/tests/wire_revision.rs` fails until it is.
macro_rules! wire_revision {
    () => {
        "1"
    };
}

/// See [`wire_revision!`]: the revision of the wire, as text.
pub const WIRE_REVISION: &str = wire_revision!();

/// The build id when the build does not give one: the workspace's version and the
/// wire's revision.
const DEFAULT_BUILD_ID: &str =
    concat!("dev-", env!("CARGO_PKG_VERSION"), "-wire", wire_revision!());

/// This build's id. `PLACEWRIGHT_BUILD_ID`, read when this crate is compiled, gives it,
/// as the packager will stamp one on every output of a build; without it, it is the
/// version and the wire's revision, so a client and a server built from the same
/// source agree.
pub const BUILD_ID: &str = match option_env!("PLACEWRIGHT_BUILD_ID") {
    Some(id) if !id.is_empty() => id,
    _ => DEFAULT_BUILD_ID,
};

/// The game's build id, when a packaged game's pack gave one at startup.
static GAME_BUILD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// What a game's build id carries after the runtime's: `<runtime build>-game-<hex>`,
/// the hex being the start of the SHA-256 of the game's content, which the packager
/// stamps on every pack of one build.
pub const GAME_MARK: &str = "-game-";

/// The build id a client, a game server and a coordinator say and compare: the
/// game's, if startup was given one with [`set_game`], else this runtime's
/// [`BUILD_ID`].
pub fn id() -> &'static str {
    GAME_BUILD.get().map_or(BUILD_ID, String::as_str)
}

/// Whether `build`, a pack's build id, can be read by this runtime: this runtime's
/// own id, or a game's build of it.
pub fn fits(build: &str) -> bool {
    build == BUILD_ID
        || build
            .strip_prefix(BUILD_ID)
            .and_then(|rest| rest.strip_prefix(GAME_MARK))
            .is_some_and(|hex| !hex.is_empty())
}

/// Makes `build`, the build id of the game's pack, the one this process says and
/// compares from now on. Called once, at startup, before anything joins or serves.
/// Fails for a build this runtime cannot read, or if a different one was set before.
pub fn set_game(build: &str) -> Result<(), String> {
    if !fits(build) {
        return Err(wrong_build(BUILD_ID, build));
    }
    let set = GAME_BUILD.get_or_init(|| build.to_owned());
    if set == build {
        Ok(())
    } else {
        Err(format!(
            "the game's build was set to {set}, and then to {build}"
        ))
    }
}

/// What a player is told when their copy of the game is from another build than the
/// server's: the same words whichever end found it out.
pub fn wrong_build(client: &str, server: &str) -> String {
    format!(
        "This copy of the game is a different version from the server's \
         (yours is build {client}, the server's is build {server}). \
         Get the current version of the game and try again."
    )
}

/// What a player is told when what their copy of the game sent could not be read at
/// all, which a copy of the same build never sends.
pub fn unreadable_build(server: &str) -> String {
    format!(
        "This copy of the game cannot talk to the server, which is build {server}: \
         it is probably a different version. Get the current version of the game and \
         try again."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_id_is_never_empty_and_the_message_names_both_builds() {
        assert!(!BUILD_ID.is_empty());
        let message = wrong_build("old", "new");
        assert!(message.contains("build old") && message.contains("build new"));
        assert!(message.contains("current version"));
    }

    #[test]
    fn a_game_build_fits_its_runtime_alone() {
        assert!(fits(BUILD_ID));
        assert!(fits(&format!("{BUILD_ID}{GAME_MARK}0123abcd")));
        assert!(!fits(&format!("{BUILD_ID}{GAME_MARK}")));
        assert!(!fits(&format!("other{GAME_MARK}0123abcd")));
        assert!(!fits(&format!("{BUILD_ID}x")));
    }

    #[test]
    fn without_a_stamp_the_id_carries_the_wire_revision() {
        if option_env!("PLACEWRIGHT_BUILD_ID").is_none_or(str::is_empty) {
            assert!(BUILD_ID.ends_with(&format!("-wire{WIRE_REVISION}")));
        }
    }
}
