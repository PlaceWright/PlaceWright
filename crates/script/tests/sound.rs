//! Sounds from scripts: a `Sound`'s methods and properties become the commands the
//! host's output is given, and its time runs by the step once its clip's length is
//! known.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, Value};
use placewright_script::{OutputLevel, Runtime};
use placewright_sound::{Command, Settings, VoiceId};

const STEP: f64 = 1.0 / 60.0;

struct World {
    runtime: Runtime,
    output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
}

impl World {
    /// A world in deferred mode whose host hears its sounds.
    fn new() -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let item = model.class_db().enum_item("SignalBehavior", "Deferred");
        let item = Value::enum_item("SignalBehavior", item.unwrap().value);
        model.set(workspace, "SignalBehavior", item).unwrap();
        model.create_service("RunService").unwrap();
        model.take_pending();
        let output = Rc::new(RefCell::new(Vec::new()));
        let sink = output.clone();
        let runtime = Runtime::new(
            Rc::new(RefCell::new(model)),
            move |level: OutputLevel, text: &str| sink.borrow_mut().push((level, text.to_owned())),
        )
        .unwrap();
        runtime.hear_sounds();
        World { runtime, output }
    }

    fn run(&self, source: &str) {
        self.runtime.run_source("test", source);
        let errors: Vec<_> = self
            .output
            .borrow()
            .iter()
            .filter(|(level, _)| *level == OutputLevel::Error)
            .cloned()
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
    }

    fn printed(&self) -> Vec<String> {
        let output = self.output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
        }
    }

    fn commands(&self) -> Vec<Command> {
        self.runtime.take_sound_commands()
    }
}

const MAKE: &str = r#"
    local sound = Instance.new("Sound")
    sound.Name = "Bell"
    sound.SoundId = "placewright://sounds/bell"
    sound.Volume = 0.8
    sound.Looped = true
    sound.Parent = workspace
    _G.sound = sound
"#;

fn load() -> Command {
    Command::Load {
        content: "placewright://sounds/bell".to_owned(),
    }
}

#[test]
fn play_reaches_the_output_with_its_asset_volume_and_loop() {
    let world = World::new();
    world.run(MAKE);
    // A sound that names a clip has it fetched before it plays.
    assert_eq!(world.commands(), [load()]);
    world.run("_G.sound:Play() print(_G.sound.Playing, _G.sound.IsPlaying)");
    assert_eq!(
        world.commands(),
        [Command::Play {
            voice: VoiceId(1),
            content: "placewright://sounds/bell".to_owned(),
            settings: Settings {
                volume: 0.8,
                speed: 1.0,
                looped: true,
            },
            from: 0.0,
        }]
    );
    assert_eq!(world.printed(), ["true true"]);
    // A change of how it plays is told, and nothing more while nothing changes.
    world.run("_G.sound.PlaybackSpeed = 2 _G.sound.Volume = 20");
    world.steps(2);
    assert_eq!(
        world.commands(),
        [Command::Set {
            voice: VoiceId(1),
            settings: Settings {
                volume: 10.0,
                speed: 2.0,
                looped: true,
            },
        }]
    );
    world.steps(2);
    assert_eq!(world.commands(), []);
    world.run("_G.sound:Stop() print(_G.sound.Playing, _G.sound.IsPlaying)");
    assert_eq!(world.commands(), [Command::Stop { voice: VoiceId(1) }]);
    assert_eq!(world.printed()[1], "false false");
}

#[test]
fn playing_set_by_a_script_or_already_set_plays_and_play_again_starts_over() {
    let world = World::new();
    world.run(
        r#"
        local sound = Instance.new("Sound")
        sound.SoundId = "rbxassetid://0042"
        sound.Playing = true
        sound.Parent = workspace
        _G.sound = sound
        "#,
    );
    world.steps(1);
    let commands = world.commands();
    assert_eq!(
        commands[0],
        Command::Load {
            content: "rbxassetid://42".to_owned()
        }
    );
    assert!(matches!(
        &commands[1],
        Command::Play { voice: VoiceId(1), content, settings, .. }
            if content == "rbxassetid://42" && *settings == Settings { volume: 0.5, ..Settings::default() }
    ));
    world.run("_G.sound:Play()");
    let commands = world.commands();
    assert_eq!(commands[0], Command::Stop { voice: VoiceId(1) });
    assert!(matches!(commands[1], Command::Play { voice: VoiceId(2), from, .. } if from == 0.0));
    // Taken out of the game, it stops; destroyed, it is forgotten.
    world.run("_G.sound.Parent = nil");
    assert_eq!(world.commands(), [Command::Stop { voice: VoiceId(2) }]);
    world.run("_G.sound.Parent = workspace");
    world.steps(1);
    assert!(matches!(
        world.commands()[..],
        [Command::Play {
            voice: VoiceId(3),
            ..
        }]
    ));
    world.run("_G.sound:Destroy()");
    assert_eq!(world.commands(), [Command::Stop { voice: VoiceId(3) }]);
}

#[test]
fn a_sound_ends_once_its_clip_has_played_and_pause_keeps_its_place() {
    let world = World::new();
    world.run(&MAKE.replace("sound.Looped = true", ""));
    world.run(
        r#"
        local sound = _G.sound
        sound.Ended:Connect(function(id) print("ended " .. id) end)
        sound.Loaded:Connect(function() print("loaded " .. sound.TimeLength) end)
        sound:Play()
        "#,
    );
    // Until its length is known its time stands still.
    world.steps(30);
    assert!(world.printed().is_empty());
    world.runtime.sound_loaded("placewright://sounds/bell", 0.5);
    assert_eq!(world.printed(), ["loaded 0.5"]);
    world.steps(15);
    world.run("_G.sound:Pause() print(string.format('%.2f', _G.sound.TimePosition))");
    assert_eq!(world.printed()[1], "0.25");
    world.commands();
    world.run("_G.sound:Resume()");
    assert!(matches!(
        world.commands()[..],
        [Command::Play { from, .. }] if (from - 0.25).abs() < 1e-9
    ));
    world.steps(14);
    assert_eq!(world.printed().len(), 2);
    world.steps(2);
    assert_eq!(world.printed()[2], "ended placewright://sounds/bell");
    world.run("print(_G.sound.Playing, _G.sound.IsPlaying, _G.sound.TimePosition)");
    assert_eq!(world.printed()[3], "false false 0");
    assert!(matches!(world.commands()[..], [Command::Stop { .. }]));
    // It ended once.
    world.steps(60);
    assert_eq!(world.printed().len(), 4);
}

#[test]
fn a_host_that_does_not_hear_is_given_nothing() {
    let world = World::new();
    let quiet = World {
        runtime: Runtime::new(
            Rc::new(RefCell::new(DataModel::new(Rc::new(
                placewright_classdata::class_db(),
            )))),
            |_: OutputLevel, _: &str| {},
        )
        .unwrap(),
        output: world.output.clone(),
    };
    quiet.run(&format!("{MAKE} _G.sound:Play()"));
    quiet.steps(2);
    assert_eq!(quiet.commands(), []);
    quiet.run("assert(_G.sound.IsPlaying)");
}

#[test]
fn an_animation_track_still_plays_and_a_part_has_no_play() {
    let world = World::new();
    world.run(
        r#"
        local animator = Instance.new("Animator")
        local animation = Instance.new("Animation")
        animation.AnimationId = "placewright://animations/idle"
        local track = animator:LoadAnimation(animation)
        track:Play()
        print(track.IsPlaying)
        track:Stop()
        local sound = Instance.new("Sound")
        sound:Pause()
        print(pcall(function() return Instance.new("Part").Play end))
        "#,
    );
    let printed = world.printed();
    assert_eq!(printed[0], "true");
    assert!(
        printed[1].contains("Play is not a valid member of Part"),
        "{printed:?}"
    );
}
