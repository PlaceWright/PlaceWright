use std::rc::Rc;

use placewright_core::world::{Filter, PartHit, PartWorld};
use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::{Effect, Kind};

use super::{near, World};

/// The sound plays in a part 20 studs in front of the camera, at the origin.
const AHEAD: &str = r#"
    local part = Instance.new("Part")
    part.Name = "Source"
    part.Size = Vector3.new(2, 2, 2)
    part.Anchored = true
    part.CFrame = CFrame.new(0, 0, -20)
    part.Parent = workspace
    sound.Parent = part
    workspace.CurrentCamera.CFrame = CFrame.new()
    sound:Play()
"#;

fn ahead(more: &str) -> World {
    let world = World::played();
    world.sound(&format!("{AHEAD} {more}"));
    world
}

#[test]
fn a_sound_in_a_part_is_heard_from_there_by_each_way_of_fading() {
    let world = ahead("");
    let place = world.place();
    assert!(near(place.gain, 0.5), "{place:?}");
    assert_eq!(place.direction, [0.0, 0.0, -20.0]);
    for (mode, gain) in [
        ("Linear", 0.8889),
        ("LinearSquare", 0.7901),
        ("InverseTapered", 0.5),
        ("Inverse", 0.5),
    ] {
        world.sound(&format!(
            "sound.RollOffMaxDistance = 100 sound.RollOffMode = Enum.RollOffMode.{mode}"
        ));
        let heard = world.place().gain;
        assert!(near(heard, gain), "{mode}: {heard}");
    }
    world.sound("sound.RollOffMaxDistance = 15");
    assert_eq!(world.place_or_none(), None);
    // In a folder or the workspace itself it is everywhere.
    world.sound("sound.Parent = workspace");
    assert_eq!(world.place_or_none(), None);
    assert_eq!(world.mix().voices().count(), 1);
}

#[test]
fn an_attachment_and_the_turn_of_the_camera_count() {
    let world = ahead("");
    world.sound(
        r#"
        local at = Instance.new("Attachment")
        at.Position = Vector3.new(0, 0, 10)
        at.Parent = sound.Parent
        sound.Parent = at
        workspace.CurrentCamera.CFrame = CFrame.Angles(0, math.rad(90), 0)
        "#,
    );
    // The camera looks to the left of it, so it is on the right.
    let place = world.place();
    assert!(
        near(place.gain, 1.0) && near(place.direction[0], 10.0),
        "{place:?}"
    );
}

#[test]
fn the_rolloff_scale_makes_everything_fade_sooner() {
    let world = ahead("game:GetService('SoundService').RolloffScale = 3");
    assert!(near(world.place().gain, 0.25));
}

#[test]
fn the_listener_may_be_anything_with_a_place() {
    let world = ahead("");
    let gain = |source: &str| {
        world.printed(&format!(
            "local s = game:GetService('SoundService') local T = Enum.ListenerType {source}"
        ));
        world.place().gain
    };
    assert!(near(
        gain("s:SetListener(T.CFrame, CFrame.new(0, 0, -60))"),
        0.25
    ));
    let object =
        "local p = Instance.new('Part', workspace) p.Name = 'Ear' p.CFrame = CFrame.new(0, 0, 60)";
    assert!(near(
        gain(&format!("{object} s:SetListener(T.ObjectPosition, p)")),
        0.125
    ));
    assert!(near(
        gain("s:SetListener(T.ObjectCFrame, workspace.Ear)"),
        0.125
    ));
    assert!(near(gain("s:SetListener(T.Camera)"), 0.5));
    assert_eq!(
        world.printed("print(game:GetService('SoundService'):GetListener())"),
        ["Enum.ListenerType.Camera nil"]
    );
    world.inner.refuses(&[
        (
            "game:GetService('SoundService'):SetListener(Enum.ListenerType.CFrame)",
            "SoundService:SetListener value given is not a valid CFrame when given Enum.ListenerType.CFrame",
        ),
        (
            "game:GetService('SoundService'):SetListener(Enum.ListenerType.ObjectCFrame)",
            "SoundService:SetListener value given is not a valid instance",
        ),
        (
            "game:GetService('SoundService'):SetListener(Enum.ListenerType.ObjectCFrame, game.Players)",
            "SoundService:SetListener value given does not have a location",
        ),
    ]);
}

#[test]
fn the_properties_say_where_the_listener_is_until_it_is_set() {
    let world = ahead(
        r#"
        local s = game:GetService("SoundService")
        s.ListenerType = Enum.ListenerType.CFrame
        s.ListenerCFrame = CFrame.new(0, 0, -100)
        "#,
    );
    assert!(near(world.place().gain, 0.125));
}

#[test]
fn a_sound_that_comes_nearer_is_higher_and_one_that_goes_is_lower() {
    let world = ahead("");
    let pitch = |by: f32| {
        // A step's move for each step, as the simulation makes.
        for _ in 0..3 {
            world.sound(&format!("sound.Parent.CFrame += Vector3.new(0, 0, {by})"));
            world.inner.steps(1);
        }
        world.voice().1.speed
    };
    // A stud a step is 60 a second, of the 1132 sound goes.
    let nearer = pitch(1.0);
    assert!((nearer - 1132.2 / 1072.2).abs() < 0.003, "{nearer}");
    let further = pitch(-1.0);
    assert!((further - 1132.2 / 1192.2).abs() < 0.003, "{further}");
    world.printed("game:GetService('SoundService').DopplerScale = 0");
    assert!((pitch(-1.0) - 1.0).abs() < 1e-6);
    world.printed("game:GetService('SoundService').DopplerScale = 1");
    // What is put somewhere else did not travel there.
    world.sound("sound.Parent.CFrame = CFrame.new(0, 0, -500)");
    world.inner.steps(1);
    assert_eq!(world.voice().1.speed, 1.0);
}

#[test]
fn a_volumetric_sound_is_heard_from_the_nearest_of_its_part() {
    let world = ahead("sound.Parent.Size = Vector3.new(4, 4, 30)");
    assert!(near(world.place().gain, 0.5));
    let service = world.inner.service("SoundService");
    let on = placewright_core::Value::enum_item("VolumetricAudio", 2);
    let mut model = world.inner.model.borrow_mut();
    model.set_unchecked(service, "VolumetricAudio", on).unwrap();
    drop(model);
    let place = world.place();
    assert!(near(place.gain, 1.0) && place.spread > 100.0, "{place:?}");
}

/// A wall without an end across the way, ten studs in front.
pub(super) struct Wall(pub(super) InstanceId);

impl PartWorld for Wall {
    fn cast(
        &self,
        _: &DataModel,
        from: [f32; 3],
        way: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        let along = (-10.0 - from[2]) / way[2];
        ((0.0..=1.0).contains(&along) && !(filter.skip)(self.0)).then(|| PartHit {
            part: self.0,
            material: None,
            distance: along * way.iter().map(|n| n * n).sum::<f32>().sqrt(),
            point: std::array::from_fn(|i| from[i] + way[i] * along),
            normal: [0.0, 0.0, 1.0],
        })
    }
}

#[test]
fn a_wall_muffles_what_is_behind_it_where_that_is_simulated() {
    let world = ahead(
        r#"
        local function wall(name, size, at)
            local part = Instance.new("Part")
            part.Name, part.Size, part.Position = name, size, at
            part.Anchored = true
            part.Parent = workspace
        end
        wall("Wall", Vector3.new(400, 400, 2), Vector3.new(0, 0, -10))
        "#,
    );
    let wall = {
        let model = world.inner.model.borrow();
        let workspace = model.service("Workspace").unwrap();
        model.find_first_child(workspace, "Wall").unwrap().unwrap()
    };
    world.inner.runtime.set_world(Rc::new(Wall(wall)));
    assert_eq!(world.place().muffled, None);
    let set = |property: &str, on: bool| {
        world.printed(&format!(
            "game:GetService('SoundService').{property} = {on}"
        ));
    };
    set("ReverbEnabled", false);
    set("AcousticSimulationEnabled", true);
    let place = world.place();
    assert!(near(place.gain, 0.5 * 0.35), "{place:?}");
    assert!(place.muffled.is_some_and(|clear| clear < 1000.0));
    // With a wall that lets sound through, it is as it was.
    world.printed("workspace.Wall.AudioCanCollide = false");
    world.inner.steps(1);
    for _ in 0..60 {
        world.mix();
    }
    assert!(near(world.place().gain, 0.5));
    // And all round there are walls, which echo it.
    world.printed("workspace.Wall.AudioCanCollide = true");
    set("OcclusionEnabled", false);
    set("ReverbEnabled", true);
    let mix = world.mix();
    let echoes = mix.nodes.iter().filter(|node| {
        matches!(&node.kind, Kind::Effect { effect: Effect::Reverb(room), .. } if room.dry == -80.0)
    });
    assert_eq!(echoes.count(), 1);
    assert_eq!(
        mix.links.iter().filter(|link| link.place.is_some()).count(),
        2
    );
}

impl World {
    fn place_or_none(&self) -> Option<placewright_sound::mix::Place> {
        self.mix().links.iter().find_map(|link| link.place)
    }
}
