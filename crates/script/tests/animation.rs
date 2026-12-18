//! Animation from scripts: `Animator:LoadAnimation`, the track it gives, and the
//! default rig moving under it.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{DataModel, Value};
use placewright_script::{OutputLevel, Runtime};

const STEP: f64 = 1.0 / 60.0;

/// A tree with the real class data, a runtime over it and what it printed.
struct World {
    runtime: Runtime,
    output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
}

/// Puts the default rig in the workspace with its root part held still, and shares
/// the things the tests use through `_G`.
const SETUP: &str = r#"
    local rig = PlaceWrightDev.DefaultRig()
    rig.HumanoidRootPart.Anchored = true
    rig.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, 0)
    rig.Parent = workspace
    local animator = rig.Humanoid.Animator
    _G.rig, _G.animator = rig, animator
    function _G.load(name)
        local animation = Instance.new("Animation")
        animation.AnimationId = "placewright://animations/" .. name
        return animator:LoadAnimation(animation), animation
    end
    -- Waits until a step has posed the joints and placed the parts.
    function _G.frame()
        game:GetService("RunService").Heartbeat:Wait()
    end
    function _G.at(part)
        local p = rig[part].Position
        return string.format("%.3f %.3f %.3f", p.X, p.Y, p.Z)
    end
"#;

/// What every test chunk starts with: the setup's names as locals, on one line so
/// line numbers in errors stay the chunk's own.
const PRELUDE: &str =
    "local rig, animator, load, at, frame = _G.rig, _G.animator, _G.load, _G.at, _G.frame; ";

impl World {
    /// A world in deferred mode, as the Baseplate is.
    fn new() -> World {
        Self::with_behavior("Deferred")
    }

    fn with_behavior(behavior: &str) -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let item = model.class_db().enum_item("SignalBehavior", behavior);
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
        .expect("the runtime starts");
        let world = World { runtime, output };
        world.runtime.run_source("setup", SETUP);
        world
    }

    /// Runs a chunk that sees the setup's names.
    fn run(&self, source: &str) {
        let chunk = format!("{PRELUDE}{source}");
        self.runtime.run_source("test", &chunk);
    }

    fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
        }
    }

    fn of(&self, level: OutputLevel) -> Vec<String> {
        let output = self.output.borrow();
        let of_level = output.iter().filter(|(l, _)| *l == level);
        of_level.map(|(_, text)| text.clone()).collect()
    }

    fn prints(&self) -> Vec<String> {
        self.of(OutputLevel::Print)
    }

    fn assert_no_errors(&self) {
        assert_eq!(self.of(OutputLevel::Error), Vec::<String>::new());
    }
}

#[test]
fn a_script_plays_the_walk_and_a_foot_moves_and_comes_back() {
    let world = World::new();
    world.run(
        r#"
        local track = load("walk")
        print(track.ClassName, track.Length, track.Looped, track.Priority, track.IsPlaying)
        track:Play(0)
        print(track.IsPlaying, track.WeightCurrent, track.Speed)
        _G.track = track
        _G.seen = {}
        game:GetService("RunService").Heartbeat:Connect(function()
            table.insert(_G.seen, rig.LeftFoot.Position)
        end)
        track.DidLoop:Connect(function() print("looped") end)
    "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "AnimationTrack 0.5 true Enum.AnimationPriority.Movement false",
            "true 1 1"
        ]
    );
    // The walk is half a second: 30 steps, and one more to come back to the first.
    world.steps(31);
    world.run(
        r#"
        local seen = _G.seen
        local function far(a, b) return (seen[a] - seen[b]).Magnitude end
        print(far(1, 8) > 0.5, far(8, 16) > 0.5, far(1, 31) < 0.001)
        local nearest = math.huge
        for i = 2, 30 do nearest = math.min(nearest, far(i - 1, i)) end
        print(nearest > 0.01)
        print(string.format("%.3f", _G.track.TimePosition))
    "#,
    );
    world.assert_no_errors();
    let prints = world.prints();
    assert_eq!(prints[2], "looped");
    assert_eq!(prints[3], "true true true");
    // The foot never rests in a walk, though it slows where its swing turns round.
    assert_eq!(prints[4], "true");
    assert_eq!(prints[5], "0.017");
    assert_eq!(prints.len(), 6, "it looped once");
}

#[test]
fn a_track_at_rest_leaves_the_rig_in_its_rest_pose() {
    let world = World::new();
    world.steps(2);
    world.run(r#"print(at("LeftFoot"), at("Head"), at("RightHand"))"#);
    world.run(
        r#"
        local track = load("fall")
        track:Play(0)
        frame()
        print(at("RightHand") ~= "1.473 2.325 0.000")
        track:Stop(0)
        frame()
        print(at("RightHand"))
    "#,
    );
    world.steps(4);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "-0.498 0.156 0.000 0.000 4.865 0.000 1.473 2.325 0.000",
            "true",
            "1.473 2.325 0.000"
        ]
    );
}

#[test]
fn stopping_fades_out_and_fires_stopped_then_ended() {
    let world = World::new();
    world.run(
        r#"
        local track = load("idle")
        track.Stopped:Connect(function() print("stopped", track.IsPlaying) end)
        track.Ended:Connect(function() print("ended", track.WeightCurrent) end)
        track:Play(0.1, 0.8)
        print(track.WeightCurrent, track.WeightTarget)
        for _ = 1, 3 do frame() end
        print(string.format("%.2f", track.WeightCurrent))
        for _ = 1, 6 do frame() end
        print(track.WeightCurrent, #animator:GetPlayingAnimationTracks())
        track:Stop(0.05)
        print(track.IsPlaying, #animator:GetPlayingAnimationTracks())
        track:Stop()
    "#,
    );
    world.steps(20);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0 0.8",
            "0.40",
            "0.8 1",
            "false 0",
            "stopped false",
            "ended 0"
        ]
    );
}

#[test]
fn the_jump_stops_by_itself_at_its_end() {
    let world = World::new();
    world.run(
        r#"
        local track = load("jump")
        print(track.Length, track.Looped, track.Priority)
        track.Stopped:Connect(function()
            print("stopped", string.format("%.2f", os.clock()), track.TimePosition)
        end)
        track.Ended:Connect(function() print("ended", string.format("%.2f", os.clock())) end)
        track.DidLoop:Connect(function() print("looped") end)
        track:Play(0)
    "#,
    );
    world.steps(40);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0.3 false Enum.AnimationPriority.Action",
            "stopped 0.30 0.3",
            "ended 0.42"
        ]
    );
}

#[test]
fn a_script_sets_time_speed_weight_loop_and_priority() {
    let world = World::new();
    world.run(
        r#"
        local track = load("walk")
        track:Play(0, 1, 0)
        track.TimePosition = 0.25
        frame()
        local half = at("RightFoot")
        print(track.TimePosition, track.Speed)
        track.TimePosition = 0
        frame()
        -- Half a cycle on, the right foot is where the left one was, mirrored.
        local left = rig.LeftFoot.Position
        print(half == string.format("%.3f %.3f %.3f", -left.X, left.Y, left.Z))

        track:AdjustSpeed(2)
        frame()
        print(string.format("%.4f", track.TimePosition), track.Speed)
        track:AdjustWeight(0.5, 0)
        print(track.WeightCurrent, track.WeightTarget)
        track.Looped = false
        track.Priority = Enum.AnimationPriority.Action2
        task.wait(0.3)
        print(track.IsPlaying, track.TimePosition, track.Priority)
    "#,
    );
    world.steps(30);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0.25 0",
            "true",
            "0.0333 2",
            "0.5 0.5",
            "false 0.5 Enum.AnimationPriority.Action2"
        ]
    );
}

#[test]
fn a_higher_priority_track_hides_a_lower_one() {
    let world = World::new();
    world.run(
        r#"
        local idle, fall = load("idle"), load("fall")
        idle:Play(0)
        frame()
        local standing = at("LeftHand")
        fall:Play(0)
        frame()
        local falling = at("LeftHand")
        print(standing ~= falling, rig.LeftHand.Position.Y > 3)
        fall:Stop(0)
        frame()
        print(rig.LeftHand.Position.Y < 2.5)
    "#,
    );
    world.steps(6);
    world.assert_no_errors();
    assert_eq!(world.prints(), ["true true", "true"]);
}

#[test]
fn a_script_may_pose_a_joint_after_the_animation_and_before_the_parts_are_placed() {
    // In immediate mode a listener of `Stepped` runs inside the step, between the
    // animation and the placing of the parts. In deferred mode it runs after both.
    let world = World::with_behavior("Immediate");
    world.run(
        r#"
        local track = load("idle")
        track:Play(0)
        local shoulder = rig.LeftUpperArm.LeftShoulder
        print(shoulder.ClassName, shoulder.Part0.Name, shoulder.Part1.Name, shoulder.Transform)
        game:GetService("RunService").Stepped:Connect(function()
            shoulder.Transform = CFrame.Angles(math.rad(90), 0, 0)
        end)
        frame()
        print(at("LeftHand"))
    "#,
    );
    world.steps(2);
    world.assert_no_errors();
    let prints = world.prints();
    assert_eq!(
        prints[0],
        "Motor6D UpperTorso LeftUpperArm 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1"
    );
    // The arm points forward from the shoulder; the idle only bends the elbow a little.
    let hand: Vec<f32> = prints[1].split(' ').map(|n| n.parse().unwrap()).collect();
    assert!(hand[2] < -1.5 && hand[1] > 3.4, "{hand:?}");
}

#[test]
fn an_unknown_animation_warns_and_gives_an_empty_track() {
    let world = World::new();
    world.run(
        r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "rbxassetid://1"
        local track = animator:LoadAnimation(animation)
        print(track.Length, track.IsPlaying, track.Animation == animation)
        track:Play()
        frame()
        print(track.IsPlaying)
        print(pcall(animator.LoadAnimation, animator))
        print(pcall(animator.LoadAnimation, animator, workspace))
        print(pcall(function() return workspace.LoadAnimation end))
        print(pcall(function() return rig.Humanoid.Play end))
    "#,
    );
    world.steps(3);
    world.assert_no_errors();
    assert_eq!(
        world.of(OutputLevel::Warn),
        ["Animation \"rbxassetid://1\" is not known; its track is empty"]
    );
    assert_eq!(
        world.prints(),
        [
            "0 false true",
            "false",
            "false Argument 1 missing or nil",
            "false Unable to cast Instance to Animation",
            "false test:11: LoadAnimation is not a valid member of Workspace \"Workspace\"",
            "false test:12: Play is not a valid member of Humanoid \"Workspace.DefaultRig.Humanoid\"",
        ]
    );
}

#[test]
fn the_host_can_add_a_clip_under_its_own_name() {
    let world = World::new();
    let clip = placewright_rig::Clip::parse(
        "placewright-animation 1\nname nod\nlength 1\nat 0\n Head rot 30 0 0\nat 1\n Head rot 30 0 0\n",
    )
    .unwrap();
    world
        .runtime
        .add_animation("placewright://animations/nod", clip);
    world.run(
        r#"
        local track = load("nod")
        track:Play(0)
        frame()
        print(track.Length, rig.Head.Position.Z > 0.2)
    "#,
    );
    world.steps(2);
    world.assert_no_errors();
    assert_eq!(world.prints(), ["1 true"]);
}

#[test]
fn an_asset_id_finds_its_clip_however_it_is_written_and_named_keyframes_are_reached() {
    let world = World::new();
    let mut clip = placewright_rig::Clip::parse(
        "placewright-animation 1\nname wave\nlength 1\nlooped true\nat 0\n  Head rot 0 0 0\nat 1\n  Head rot 0 30 0\n",
    )
    .unwrap();
    clip.markers.push(placewright_rig::Marker {
        time: 0.5,
        name: "Halfway".to_owned(),
        value: None,
    });
    world.runtime.add_animation("rbxassetid://123", clip);
    world.run(
        r#"
        local animation = Instance.new("Animation")
        animation.AnimationId = "http://www.roblox.com/asset/?id=123"
        local track = animator:LoadAnimation(animation)
        track.KeyframeReached:Connect(function(name) print("reached", name) end)
        track:Play(0)
        print(track.Length)
    "#,
    );
    world.steps(40);
    world.assert_no_errors();
    assert_eq!(world.prints(), ["1", "reached Halfway"]);
}
