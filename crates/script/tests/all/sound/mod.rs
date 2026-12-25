//! Sounds from scripts: what `Sound` and the audio instances do as scripts see them, and
//! the mix the host's output is given for them.

#[path = "../support/mod.rs"]
mod support;

mod audio;
mod groups;
mod playing;
mod service;
mod space;
mod wires;

use std::cell::RefCell;

use placewright_sound::mix::{Kind, Link, Place, Voice};
use placewright_sound::{Command, Mix, NodeId, Reading};

const STEP: f64 = 1.0 / 60.0;
const BELL: &str = "placewright://sounds/bell";

/// A world whose host hears its sounds, with the mix it was last given.
struct World {
    inner: support::World,
    mix: RefCell<Mix>,
}

impl World {
    /// A world in which nobody plays.
    fn new() -> World {
        World::over(support::World::real())
    }

    /// One in which somebody does.
    fn played() -> World {
        World::over(support::World::played())
    }

    fn over(inner: support::World) -> World {
        inner.runtime.hear_sounds();
        World {
            inner,
            mix: RefCell::default(),
        }
    }

    #[track_caller]
    fn printed(&self, source: &str) -> Vec<String> {
        self.inner.printed(source)
    }

    /// Runs a script that sees `sound`, a loaded `Sound` called `Bell` in the workspace
    /// made the first time, whose clip is of ten seconds.
    #[track_caller]
    fn sound(&self, source: &str) -> Vec<String> {
        self.loaded(BELL, 10.0);
        self.printed(&format!(
            r#"
            local sound = workspace:FindFirstChild("Bell", true)
            if not sound then
                sound = Instance.new("Sound")
                sound.Name = "Bell"
                sound.SoundId = "{BELL}"
                sound.Volume = 0.8
                sound.Parent = workspace
            end
            {source}
            "#
        ))
    }

    fn loaded(&self, content: &str, seconds: f64) {
        self.inner.runtime.sound_loaded(content, seconds);
    }

    fn seconds(&self, seconds: f64) {
        self.inner.steps((seconds / STEP).round() as usize);
        self.inner.assert_no_errors();
    }

    /// The commands since the last look, but for the mix, which is kept.
    fn commands(&self) -> Vec<Command> {
        let mut others = Vec::new();
        for command in self.inner.runtime.take_sound_commands() {
            match command {
                Command::Mix(mix) => {
                    self.mix.replace(mix);
                }
                other => others.push(other),
            }
        }
        others
    }

    fn mix(&self) -> Mix {
        self.commands();
        self.mix.borrow().clone()
    }

    /// The one voice there is.
    #[track_caller]
    fn voice(&self) -> (NodeId, Voice) {
        let mix = self.mix();
        let voices: Vec<_> = mix.voices().collect();
        assert_eq!(voices.len(), 1, "{mix:?}");
        (voices[0].0, voices[0].1.clone())
    }

    /// How the one thing that is heard from a place is.
    #[track_caller]
    fn place(&self) -> Place {
        let mix = self.mix();
        let places: Vec<Place> = mix.links.iter().filter_map(|link| link.place).collect();
        assert_eq!(places.len(), 1, "{mix:?}");
        places[0]
    }

    fn measured(&self, reading: Reading) {
        self.inner.runtime.sound_measured(Some(reading));
    }
}

/// The kinds of the nodes from one on to the output, by the first way out of each.
fn path(mix: &Mix, from: NodeId) -> Vec<Kind> {
    let mut found = Vec::new();
    let mut at = from;
    while let Some(link) = mix.links.iter().find(|link| link.from == at) {
        at = link.to;
        found.push(mix.node(at).expect("a link leads to a node").clone());
    }
    found
}

fn links_from(mix: &Mix, from: NodeId) -> Vec<&Link> {
    mix.links.iter().filter(|link| link.from == from).collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.002
}
