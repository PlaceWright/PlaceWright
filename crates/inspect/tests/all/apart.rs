//! What tells that a built game has no inspector and stops no script can be told of a program at all: this one
//! has it. That the player and the server have not is checked where those are built, in
//! `crates/player/tests/all/uninspected.rs` and `crates/server/tests/uninspected.rs`.

const MAGICS: [&[u8]; 2] = [
    include_bytes!("../../src/magic.txt"),
    include_bytes!("../../src/debug/magic.txt"),
];

#[test]
fn the_program_that_has_the_inspector_is_known_by_it() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_placewright-dev-player")).unwrap();
    for magic in MAGICS {
        assert!(program.windows(magic.len()).any(|bytes| bytes == magic));
    }
}
