//! Which PlaceWright this program is: its version, the commit it was built from and the
//! build of the game it serves.

use placewright_roles::build::{self, GAME_MARK};

/// Where a commit is looked at, before its hash.
const COMMITS: &str = "https://github.com/PlaceWright/PlaceWright/commit/";

/// What `scripts/commit.sh` puts after the hash when the source was not as committed.
const MODIFIED: &str = "-modified";

/// The commit this was built from, which the scripts that build the programs give as it is
/// compiled. A plain `cargo build` gives none.
const COMMIT: Option<&str> = option_env!("PLACEWRIGHT_COMMIT");

/// This program's version and source, and the build of the game once startup has read one.
pub(crate) fn version() -> String {
    described(COMMIT, build::id())
}

fn described(commit: Option<&str>, build: &str) -> String {
    let source = match commit.filter(|commit| !commit.is_empty()) {
        Some(commit) => match commit.strip_suffix(MODIFIED) {
            Some(commit) => format!("{COMMITS}{commit} with uncommitted changes"),
            None => format!("{COMMITS}{commit}"),
        },
        None => "commit unknown".to_owned(),
    };
    let game = match build.split_once(GAME_MARK) {
        Some((_, game)) => format!(", game build {game}"),
        None => String::new(),
    };
    format!("PlaceWright {}, {source}{game}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_links_the_commit_and_names_the_game_s_build() {
        let version = concat!("PlaceWright ", env!("CARGO_PKG_VERSION"), ", ");
        assert_eq!(
            described(Some("0123abcd"), "dev-wire1-game-4567"),
            format!("{version}{COMMITS}0123abcd, game build 4567")
        );
        assert_eq!(
            described(Some("0123abcd-modified"), "dev-wire1"),
            format!("{version}{COMMITS}0123abcd with uncommitted changes")
        );
        for none in [None, Some("")] {
            assert_eq!(
                described(none, "dev-wire1"),
                format!("{version}commit unknown")
            );
        }
    }
}
