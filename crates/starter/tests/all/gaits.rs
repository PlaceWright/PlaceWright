//! How the walk gives way to the run where a game gave them different animations.

use crate::support::World;
use placewright_rig::Clip;
use placewright_script::Key;

/// A looped clip of so many seconds.
fn clip(name: &str, length: f64) -> Clip {
    let mut clip = Clip::empty(name);
    (clip.looped, clip.length) = (true, length);
    clip
}

/// Each track of the walk and the run that plays.
#[derive(Debug, PartialEq)]
struct Gait {
    name: String,
    weight: f64,
    rate: f64,
    /// How far through its stride it is.
    phase: f64,
    length: f64,
}

fn gaits(world: &World) -> Vec<Gait> {
    let said = world.eval(
        r#"
        for _, track in game.Players.LocalPlayer.Character.Humanoid.Animator:GetPlayingAnimationTracks() do
            local state = track.Animation.Parent.Name
            if track.IsPlaying and (state == "walk" or state == "run") then
                print(state, track.WeightCurrent, track.Speed, track.TimePosition / track.Length, track.Length)
            end
        end
        "#,
    );
    let mut all: Vec<Gait> = said
        .iter()
        .map(|line| {
            let mut words = line.split(' ');
            let name = words.next().unwrap().to_owned();
            let mut number = || words.next().unwrap().parse().unwrap();
            Gait {
                name,
                weight: number(),
                rate: number(),
                phase: number(),
                length: number(),
            }
        })
        .collect();
    all.sort_by(|a, b| b.name.cmp(&a.name));
    all
}

/// A world whose character walks, with these for its walk and its run.
fn walking(walk: &str, run: &str) -> World {
    let world = World::new();
    world
        .runtime
        .add_animation("rbxassetid://71", clip("walk", 1.0));
    world
        .runtime
        .add_animation("rbxassetid://72", clip("run", 0.625));
    world.frames(30);
    world.eval(&format!(
        "local animate = game.Players.LocalPlayer.Character.Animate
        animate.walk.WalkAnim.AnimationId = '{walk}'
        animate.run.RunAnim.AnimationId = '{run}'"
    ));
    world.frames(2);
    world.key(Key::W, true);
    world
}

fn at(world: &World, speed: f64) -> Vec<Gait> {
    world.eval(&format!(
        "game.Players.LocalPlayer.Character.Humanoid.WalkSpeed = {speed}"
    ));
    world.frames(60);
    gaits(world)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.02
}

/// Whether two are as far through their strides, which begin again at 1.
fn in_step(all: &[Gait]) -> bool {
    let off = (all[0].phase - all[1].phase).rem_euclid(1.0);
    off.min(1.0 - off) < 0.001
}

#[test]
fn the_walk_gives_way_to_the_run_the_faster_it_goes_and_they_keep_in_step() {
    let world = walking("rbxassetid://71", "rbxassetid://72");
    for (speed, run) in [(3.0, 0.0), (6.0, 0.0), (13.0, 1.0), (16.0, 1.0)] {
        let all = at(&world, speed);
        let [only] = &all[..] else {
            panic!("{speed}: {all:?}");
        };
        let (name, made) = [("walk", 6.4), ("run", 12.8)][run as usize];
        assert_eq!(only.name, name);
        assert!(near(only.weight, 1.0), "{only:?}");
        assert!(near(only.rate, speed / made), "{speed}: {only:?}");
    }
    for speed in [12.0, 8.0, 9.6, 7.0] {
        let share = (speed - 6.4) / 6.4;
        let all = at(&world, speed);
        assert_eq!(all.len(), 2, "{speed}: {all:?}");
        let [walk, run] = [&all[0], &all[1]];
        assert!(near(run.weight, share), "{speed}: {all:?}");
        assert!(near(walk.weight, 1.0 - share), "{speed}: {all:?}");
        // A stride takes both the same time, and is as long as the ground that passes.
        let strides = [walk, run].map(|gait| gait.rate / gait.length);
        assert!(near(strides[0], strides[1]));
        let stride = (1.0 - share) * 6.4 * walk.length + share * 12.8 * run.length;
        assert!(near(strides[0] * stride, speed), "{speed}: {all:?}");
        for _ in 0..40 {
            world.frames(1);
            assert!(in_step(&gaits(&world)), "{speed}: {:?}", gaits(&world));
        }
    }
}

#[test]
fn they_are_in_step_from_the_start_and_as_one_takes_over() {
    let world = walking("rbxassetid://71", "rbxassetid://72");
    at(&world, 6.0);
    let before = gaits(&world)[0].phase;
    world.eval("game.Players.LocalPlayer.Character.Humanoid.WalkSpeed = 16");
    let mut after = before;
    let mut both = 0;
    for _ in 0..30 {
        world.frames(1);
        let all = gaits(&world);
        if all.len() == 2 {
            both += 1;
            assert!(in_step(&all), "{all:?}");
        }
        // The stride goes on, and never jumps.
        let went = (all[0].phase - after).rem_euclid(1.0);
        assert!(went < 0.06, "{went}: {all:?}");
        after = all[0].phase;
    }
    assert!(both > 1, "{both}");
    assert_eq!(gaits(&world).len(), 1);
}

#[test]
fn one_animation_for_both_plays_as_one_at_every_speed() {
    for id in ["placewright://animations/walk", "rbxassetid://71"] {
        let world = walking(id, id);
        for speed in [4.0, 9.0, 12.0, 20.0] {
            let all = at(&world, speed);
            let [only] = &all[..] else {
                panic!("{speed}: {all:?}");
            };
            assert_eq!(only.name, "walk");
            assert!(near(only.weight, 1.0));
            assert!(near(only.rate, speed / 16.0), "{speed}: {only:?}");
        }
    }
}

#[test]
fn a_run_changed_while_both_play_takes_the_others_place_in_the_stride() {
    let world = walking("placewright://animations/walk", "rbxassetid://72");
    assert_eq!(at(&world, 9.6).len(), 2);
    let put = |id: &str| {
        world.eval(&format!(
            "game.Players.LocalPlayer.Character.Animate.run.RunAnim.AnimationId = '{id}'"
        ));
        world.frames(30);
        gaits(&world)
    };
    let all = put("rbxassetid://71");
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(in_step(&all), "{all:?}");
    assert!(near(all[1].weight, 0.5), "{all:?}");
    assert_eq!(all[1].length, 1.0);
    // The run is the walk again.
    let all = put("placewright://animations/walk");
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(
        near(all[0].weight, 1.0) && near(all[0].rate, 0.6),
        "{all:?}"
    );
    // And none at all leaves the walk to do for it.
    world.eval("game.Players.LocalPlayer.Character.Animate.run.RunAnim:Destroy()");
    world.frames(30);
    assert_eq!(gaits(&world).len(), 1);
}

#[test]
fn a_run_that_comes_late_falls_in_with_the_walk() {
    let world = World::new();
    world
        .runtime
        .add_animation("rbxassetid://71", clip("walk", 1.0));
    world.runtime.feed_animations();
    world.frames(30);
    world.eval(
        "local animate = game.Players.LocalPlayer.Character.Animate
        animate.walk.WalkAnim.AnimationId = 'rbxassetid://71'
        animate.run.RunAnim.AnimationId = 'rbxassetid://72'",
    );
    world.key(Key::W, true);
    at(&world, 9.6);
    world
        .runtime
        .animation_loaded("rbxassetid://72", Ok(clip("run", 0.625).into()));
    world.frames(5);
    let all = gaits(&world);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(in_step(&all), "{all:?}");
    assert!(near(
        all[0].rate / all[0].length,
        all[1].rate / all[1].length
    ));
}
