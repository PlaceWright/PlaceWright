//! Animations of a game's own, read from its pack as scripts name them.

use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Sides};
use placewright_simulation::animations::AnimationFeed;
use placewright_testkit::animations::RAISE;

use crate::support::playing;

/// A pack with [`RAISE`] as assets 1 to 3.
fn feed() -> AnimationFeed {
    let mut pack = PackBuilder::new();
    for id in 1..=3 {
        let animation = placewright_place::pack_animation(RAISE.as_bytes()).unwrap();
        let ours = format!("placewright://assets/{id}");
        pack.add(&ours, Kind::Animation, animation);
        pack.alias(&format!("rbxassetid://{id}"), &ours);
    }
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.build("test", Sides::BOTH).unwrap().folder());
    let location = Location::Folder("pack".to_owned());
    AnimationFeed::new(Loader::new(Box::new(fetch), location))
}

/// A world whose script has loaded all three, and says how many have come.
fn asking() -> placewright_testworld::World {
    let world = playing();
    world.runtime.feed_animations();
    world.run(
        r#"
        local rig = PlaceWrightDev.DefaultRig()
        rig.Parent = workspace
        local tracks = {}
        for id = 1, 3 do
            local animation = Instance.new("Animation")
            animation.AnimationId = "rbxassetid://" .. id
            tracks[id] = rig.Humanoid.Animator:LoadAnimation(animation)
        end
        function _G.come()
            local come = ""
            for id, track in tracks do
                if track.Length > 0 then come ..= id end
            end
            return come
        end
        "#,
    );
    world
}

#[test]
fn a_host_out_of_time_reads_one_animation_a_call_and_misses_none() {
    let (world, mut feed) = (asking(), feed());
    for come in ["1", "12", "123", "123"] {
        feed.run(&world.runtime, 0.0, &|| false);
        world.run(&format!("assert(_G.come() == '{come}', _G.come())"));
    }
}

#[test]
fn a_host_with_time_reads_all_that_have_come() {
    let (world, mut feed) = (asking(), feed());
    feed.run(&world.runtime, 0.0, &|| true);
    world.run("assert(_G.come() == '123', _G.come())");
}

#[test]
fn a_host_with_threads_reads_them_there_and_a_call_waits_for_none() {
    let world = asking();
    let (give, jobs) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let mut feed = feed().with_runner(Box::new(move |job| give.send(job).unwrap()));
    for _ in 0..3 {
        feed.run(&world.runtime, 0.0, &|| true);
    }
    world.run("assert(_G.come() == '', _G.come())");
    let all: Vec<_> = jobs.try_iter().collect();
    assert_eq!(all.len(), 1, "all that came are read in one piece of work");
    // Each may be sent to a thread, and may as well be done here.
    all.into_iter().for_each(|job| job());
    feed.run(&world.runtime, 0.0, &|| true);
    world.run("assert(_G.come() == '123', _G.come())");
    // They play as those read between the steps do, and have their instances.
    world.run(
        r#"
        local clips = game:GetService("AnimationClipProvider")
        assert(clips:GetAnimationClipAsync("rbxassetid://1"):IsA("AnimationClip"))
        "#,
    );
}
