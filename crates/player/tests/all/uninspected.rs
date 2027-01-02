//! A built game is played by this program, which has nothing of the inspector that
//! `placewright-cli dev` shows in its window, and of what stops scripts at a line: not what
//! either greets by.

const MAGICS: [&[u8]; 2] = [
    include_bytes!("../../../inspect/src/magic.txt"),
    include_bytes!("../../../inspect/src/debug/magic.txt"),
];

#[test]
fn the_player_of_a_built_game_has_no_inspector_in_it() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_placewright-player")).unwrap();
    for magic in MAGICS {
        assert!(!program.windows(magic.len()).any(|bytes| bytes == magic));
    }
}
