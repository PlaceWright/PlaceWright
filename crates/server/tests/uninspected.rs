//! A built game is served by this program, which has nothing of the inspector that
//! `placewright-cli dev` shows in its window: not what it greets by either.

const MAGIC: &[u8] = include_bytes!("../../inspect/src/magic.txt");

#[test]
fn the_server_of_a_built_game_has_no_inspector_in_it() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_placewright-server")).unwrap();
    assert!(!program.windows(MAGIC.len()).any(|bytes| bytes == MAGIC));
}
