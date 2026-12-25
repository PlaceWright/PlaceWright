//! What a character does is heard by whoever plays, its own player and the others.

use placewright_sound::Recording;

use super::super::sound::{playing, sounds, times};
use super::*;

#[test]
fn steps_and_jumps_are_heard_by_everyone() {
    const RUNNING: &str = "placewright://sounds/running";
    const JUMPING: &str = "placewright://sounds/jumping";
    let mut game = Game::new(place());
    let mut recordings = Vec::new();
    for name in ["Ada", "Bob"] {
        let index = game.join(name);
        let recording = Recording::new();
        let client = &mut game.clients[index].client;
        client.set_sounds(sounds(&recording));
        recordings.push(recording);
    }
    game.frames(90);
    let steps = |recording: &Recording| playing(recording, RUNNING).len();
    assert_eq!(recordings.iter().map(steps).sum::<usize>(), 0);
    game.push_input(0, InputEvent::KeyDown(Key::W));
    game.frames(30);
    for recording in &recordings {
        assert_eq!(steps(recording), 1);
        let mix = recording.playing();
        assert!(mix.links.iter().any(|link| link.place.is_some()));
    }
    game.push_input(0, InputEvent::KeyUp(Key::W));
    game.frames(40);
    assert_eq!(recordings.iter().map(steps).sum::<usize>(), 0);
    game.push_input(0, InputEvent::KeyDown(Key::Space));
    game.frames(20);
    for recording in &recordings {
        assert_eq!(times(recording, JUMPING), 1);
    }
}
