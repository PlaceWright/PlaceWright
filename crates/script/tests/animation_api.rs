//! The rest of the animation API: markers, animations built and fetched by scripts,
//! clips that come later, tracks of another side, and the curve classes.

mod support;

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};
use placewright_rig::{build_sequence, Clip};
use placewright_script::{AnimationAsset, OutputLevel, Priority, TrackMirror};
use support::rig::World;

/// Builds a `KeyframeSequence` that lifts the head by two studs in a second, with a
/// marker and a named keyframe half way.
const BUILD: &str = r#"
    local function build()
        local sequence = Instance.new("KeyframeSequence")
        sequence.Name = "Lift"
        sequence.Loop = false
        sequence.Priority = Enum.AnimationPriority.Movement
        for _, at in { { 0, 0 }, { 0.5, 1 }, { 1, 2 } } do
            local keyframe = Instance.new("Keyframe")
            keyframe.Time = at[1]
            local pose = Instance.new("Pose")
            pose.Name = "Head"
            pose.CFrame = CFrame.new(0, at[2], 0)
            keyframe:AddPose(pose)
            if at[1] == 0.5 then
                keyframe.Name = "Half"
                local marker = Instance.new("KeyframeMarker")
                marker.Name = "Step"
                marker.Value = "left"
                keyframe:AddMarker(marker)
            end
            sequence:AddKeyframe(keyframe)
        end
        return sequence
    end
    local function animation(id)
        local made = Instance.new("Animation")
        made.AnimationId = id
        return made
    end
"#;

impl World {
    fn build(&self, source: &str) {
        self.run(&format!("{} {source}", BUILD.replace('\n', " ")));
    }
}

#[test]
fn a_script_builds_an_animation_registers_it_and_plays_it() {
    let world = World::new();
    world.build(
        r#"
        rig.Humanoid.HipHeight = 2
        local sequence = build()
        print(#sequence:GetKeyframes(), sequence.Length, #sequence:GetKeyframes()[2]:GetPoses())
        print(#sequence:GetKeyframes()[2]:GetMarkers())
        local id = game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(sequence)
        print(typeof(id))
        local track = rig.Humanoid:LoadAnimation(animation(id))
        track.KeyframeReached:Connect(function(name) print("keyframe", name) end)
        track:GetMarkerReachedSignal("Step"):Connect(function(value) print("marker", value) end)
        track:GetMarkerReachedSignal("Other"):Connect(function() print("never") end)
        print(track.Length, track.Priority, track:GetTimeOfKeyframe("Half"))
        print(pcall(track.GetTimeOfKeyframe, track, "None"))
        local before = rig.Head.Position.Y
        track:Play(0)
        task.wait(0.55)
        track:AdjustSpeed(0)
        track.TimePosition = 0.75
        frame()
        print(string.format("%.3f", rig.Head.Position.Y - before))
        sequence:RemoveKeyframe(sequence:GetKeyframes()[3])
        print(sequence.Length, track.Length)
    "#,
    );
    world.steps(60);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "3 1 1",
            "1",
            "string",
            "1 Enum.AnimationPriority.Movement 0.5",
            "false Could not find a keyframe by that name: None",
            "keyframe Half",
            "marker left",
            "1.500",
            "0.5 1",
        ]
    );
    // Its id means nothing on another side, so no other side is told of the track.
    let animator = world.runtime.animators()[0];
    assert!(world.runtime.animator_tracks(animator).is_empty());
}

#[test]
fn an_animator_lists_finds_and_announces_its_tracks() {
    let world = World::new();
    world.run(
        r#"
        animator.AnimationPlayed:Connect(function(track) print("animator", track.Name) end)
        rig.Humanoid.AnimationPlayed:Connect(function(track) print("humanoid", track.Name) end)
        local track = load("idle")
        track.Name = "Idle"
        print(animator:GetTrackByAnimationId("placewright://animations/idle") == track)
        print(animator:GetTrackByAnimationId("rbxassetid://5"))
        track:Play()
        frame()
        track:Play()
        print(track.TimePosition)
        print(#rig.Humanoid:GetPlayingAnimationTracks())
        print(animator.RootMotionWeight, animator.EvaluationThrottled, animator.PreferLodEnabled)
        track:SetParameter("Speed", 3)
        print(track:GetParameter("Speed"), track:GetParameter("None"), next(track:GetParameterDefaults()))
    "#,
    );
    world.steps(3);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "true",
            "nil",
            "animator Idle",
            "humanoid Idle",
            "0",
            "1",
            "0 false true",
            "3 nil nil",
            "animator Idle",
            "humanoid Idle",
        ]
    );
}

#[test]
fn an_animation_controller_makes_an_animator_that_must_be_in_the_game() {
    let world = World::new();
    world.run(
        r#"
        local model = Instance.new("Model")
        local controller = Instance.new("AnimationController", model)
        local animation = Instance.new("Animation")
        animation.AnimationId = "placewright://animations/idle"
        print((pcall(controller.LoadAnimation, controller, animation)))
        model.Parent = workspace
        local track = controller:LoadAnimation(animation)
        print(track.Length, controller:FindFirstChildOfClass("Animator") ~= nil)
    "#,
    );
    world.assert_no_errors();
    assert_eq!(world.prints(), ["false", "3 true"]);
}

/// The head held a stud up for a second, as an asset of the game.
fn asset(looped: bool) -> AnimationAsset {
    let mut clip = Clip::parse(
        "placewright-animation 1\nname Held\nlength 1\npriority Idle\nat 0\n Head pos 0 1 0\nat 1\n Head pos 0 1 0\n",
    )
    .unwrap();
    clip.looped = looped;
    let written = clip.clone();
    AnimationAsset {
        clip,
        graph: None,
        tree: Some(Rc::new(move || -> Option<(DataModel, InstanceId)> {
            let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
            let id = build_sequence(&mut model, &written).ok()?;
            Some((model, id))
        })),
    }
}

#[test]
fn a_track_waits_for_an_animation_the_host_loads() {
    let world = World::new();
    world.runtime.feed_animations();
    world.build(
        r#"
        local track = animator:LoadAnimation(animation("rbxassetid://77"))
        local other = animator:LoadAnimation(animation("rbxassetid://78"))
        _G.track = track
        print(track.Length, track.Looped, track.Priority)
        track.Priority = Enum.AnimationPriority.Action3
        _G.before = rig.Head.Position.Y
        track:Play(0)
        task.spawn(function()
            local provider = game:GetService("AnimationClipProvider")
            local clip = provider:GetAnimationClipAsync("http://www.roblox.com/asset/?id=77")
            print("got", clip.ClassName, clip.Name, clip.Length, #clip:GetKeyframes())
            print(pcall(provider.GetAnimationClipAsync, provider, "rbxassetid://78"))
            print(pcall(provider.GetAnimationsAsync, provider, 1))
        end)
    "#,
    );
    assert_eq!(
        world.runtime.take_wanted_animations(),
        ["rbxassetid://77", "rbxassetid://78"]
    );
    world.steps(90);
    world.run("print(_G.track.IsPlaying, _G.track.TimePosition)");
    world
        .runtime
        .animation_loaded("rbxassetid://77", Ok(asset(true)));
    world
        .runtime
        .animation_loaded("rbxassetid://78", Err("not in the pack".to_owned()));
    world.steps(2);
    world.run(
        r#"
        local track = _G.track
        print(track.Length, track.Looped, track.Priority, rig.Head.Position.Y - _G.before > 0.9)
    "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0 false Enum.AnimationPriority.Action",
            "true 0",
            "got KeyframeSequence Held 1 2",
            "false the game has no animation \"rbxassetid://78\"",
            "false a user's animations are kept by the platform, which this game is not on",
            "1 true Enum.AnimationPriority.Action3 true",
        ]
    );
    assert_eq!(
        world.of(OutputLevel::Warn),
        ["Animation \"rbxassetid://78\" could not be loaded: not in the pack"]
    );
    assert!(world.runtime.take_wanted_animations().is_empty());
}

#[test]
fn a_default_animation_of_the_platform_is_ours() {
    let world = World::new();
    world.runtime.feed_animations();
    world.build(
        r#"
        local track = animator:LoadAnimation(animation("http://www.roblox.com/asset/?id=507777826"))
        print(track.Length, load("walk").Length)
    "#,
    );
    world.assert_no_errors();
    assert_eq!(world.prints(), ["0.5 0.5"]);
    assert!(world.runtime.take_wanted_animations().is_empty());
}

#[test]
fn a_copy_of_another_sides_track_plays_and_is_not_told_back() {
    let world = World::new();
    world.run(
        r#"
        _G.id = nil
        animator.AnimationPlayed:Connect(function(track)
            print("played", track.Animation.AnimationId)
            track.Stopped:Connect(function() print("stopped") end)
        end)
        load("idle"):Play()
    "#,
    );
    let animator = {
        let model = world.runtime.model().borrow();
        let found = model.instances_of("Animator").next();
        found.unwrap()
    };
    let mut report = TrackMirror {
        key: 4,
        animation: "placewright://animations/walk".to_owned(),
        playing: true,
        looped: true,
        priority: Priority::Movement,
        time: 0.1,
        speed: 1.0,
        weight: 1.0,
        target: 1.0,
        fade_rate: 0.0,
        parameters: Vec::new(),
    };
    let runtime = &world.runtime;
    runtime.mirror_tracks(animator, std::slice::from_ref(&report));
    world.steps(3);
    assert_eq!(runtime.own_animator_tracks(animator).len(), 1);
    assert_eq!(runtime.animator_tracks(animator).len(), 2);
    report.playing = false;
    report.target = 0.0;
    report.fade_rate = 10.0;
    runtime.mirror_tracks(animator, &[report]);
    world.steps(1);
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "played placewright://animations/idle",
            "played placewright://animations/walk",
            "stopped",
        ]
    );
    // Once it has faded out and nobody holds it, it is forgotten.
    runtime.mirror_tracks(animator, &[]);
    world.run("collectgarbage('count')");
    assert_eq!(runtime.animators(), [animator]);
}

#[test]
fn a_joint_no_track_moves_is_the_scripts_to_pose() {
    let world = World::new();
    world.run(
        r#"
        local track = load("fall")
        track:Play(0)
        local neck = rig.Head.Neck
        neck.Transform = CFrame.new(0, 1, 0)
        frame() frame()
        print(neck.Transform.Y)
        game:GetService("RunService").PreAnimation:Once(function(dt)
            print("before", string.format("%.4f", dt))
        end)
    "#,
    );
    world.steps(4);
    world.assert_no_errors();
    let prints = world.prints();
    assert!(prints.contains(&"before 0.0167".to_owned()), "{prints:?}");
}

#[test]
fn a_joint_let_go_moves_on_as_the_animation_moved_it() {
    let world = World::new();
    world.build(
        r#"
        rig.Humanoid.HipHeight = 2
        local id = game:GetService("KeyframeSequenceProvider"):RegisterKeyframeSequence(build())
        local track = animator:LoadAnimation(animation(id))
        track:Play(0)
        frame() frame()
        local neck = rig.Head.Neck
        animator:ApplyJointVelocities({ neck })
        print(rig.Head.AssemblyLinearVelocity.Y)
        neck.Enabled = false
        animator:ApplyJointVelocities({ neck })
        print(string.format("%.2f", rig.Head.AssemblyLinearVelocity.Y))
        local time = track.TimePosition
        animator:StepAnimations(0.1)
        print(string.format("%.2f", track.TimePosition - time))
    "#,
    );
    world.steps(4);
    world.assert_no_errors();
    assert_eq!(world.prints(), ["0", "2.00", "0.10"]);
}

#[test]
fn a_float_curve_is_built_key_by_key() {
    let world = World::new();
    world.run(
        r#"
        local curve = Instance.new("FloatCurve")
        print(curve.Length, curve:GetValueAtTime(1), unpack(curve:GetKeyIndicesAtTime(1)))
        local linear = Enum.KeyInterpolationMode.Linear
        local a = FloatCurveKey.new(0, 1, linear)
        local b = FloatCurveKey.new(0.123, 3)
        print(typeof(a), a.Time, a.Value, a.Interpolation, a.LeftTangent, b.Interpolation)
        print(pcall(function() a.RightTangent = 1 end))
        b.RightTangent = 2
        b.LeftTangent = -1
        print(b.RightTangent, b.LeftTangent)
        b.Interpolation = linear
        print(b.RightTangent, b.LeftTangent)
        print(curve:SetKeys({ b, a, a }), curve.Length)
        print(curve:GetKeyAtIndex(2).Time, #curve:GetKeys(), curve:GetValueAtTime(0.0615))
        local added = curve:InsertKey(FloatCurveKey.new(0.123, 5, linear))
        print(added[1], added[2], curve:GetKeyAtIndex(2).Value)
        added = curve:InsertKey(FloatCurveKey.new(1, 6, linear))
        print(added[1], added[2], unpack(curve:GetKeyIndicesAtTime(0.5)))
        local copy = curve:Clone()
        print(copy.Length, copy:GetKeyAtIndex(3).Value)
        print(curve:RemoveKeyAtIndex(2, 9), curve.Length, copy.Length)
        print(pcall(curve.GetKeyAtIndex, curve, 5))
        print(pcall(curve.InsertKey, curve, 5))
    "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0 nil 0 0",
            "FloatCurveKey 0 1 Enum.KeyInterpolationMode.Linear nil Enum.KeyInterpolationMode.Cubic",
            "false test:8: RightTangent can only be set on a key whose Interpolation is Cubic",
            "2 -1",
            "nil -1",
            "2 2",
            "0.12300000339746475 2 2",
            "false 2 5",
            "true 3 2 3",
            "3 6",
            "2 1 3",
            "false Index 5 is out of range: there are 1 keys",
            "false Unable to cast double to FloatCurveKey",
        ]
    );
}

#[test]
fn rotation_vector_and_marker_curves_read_at_a_time() {
    let world = World::new();
    world.run(
        r#"
        local function show(frame)
            local x, y, z = frame:ToEulerAnglesXYZ()
            -- Adding nought makes a rounded -0 a 0.
            local function deg(v) return math.round(math.deg(v) * 100) / 100 + 0 end
            return string.format("%.2f %.2f %.2f", deg(x), deg(y), deg(z))
        end
        local linear = Enum.KeyInterpolationMode.Linear
        local turn = Instance.new("RotationCurve")
        print(turn:GetValueAtTime(0) == CFrame.identity)
        turn:SetKeys({
            RotationCurveKey.new(0, CFrame.identity, linear),
            RotationCurveKey.new(1, CFrame.Angles(0, math.rad(90), 0), linear),
        })
        print(turn.Length, show(turn:GetValueAtTime(0.5)), show(turn:GetKeyAtIndex(2).Value))

        local euler = Instance.new("EulerRotationCurve")
        euler:X():InsertKey(FloatCurveKey.new(0, math.rad(30)))
        euler:Y():InsertKey(FloatCurveKey.new(0, math.rad(40)))
        print(euler:X() == euler:X(), #euler:GetChildren(), euler:GetAnglesAtTime(0)[3])
        print(show(euler:GetRotationAtTime(0)))
        euler.RotationOrder = Enum.RotationOrder.YXZ
        local x, y = euler:GetRotationAtTime(0):ToEulerAnglesYXZ()
        print(string.format("%.2f %.2f", math.deg(x), math.deg(y)))

        local place = Instance.new("Vector3Curve")
        place:Z():InsertKey(FloatCurveKey.new(0, 4))
        local at = place:GetValueAtTime(3)
        print(at[1], at[2], at[3])

        local marks = Instance.new("MarkerCurve")
        marks:InsertMarkerAtTime(1, "b")
        local added = marks:InsertMarkerAtTime(0.5, "a")
        print(added[1], added[2], marks.Length, marks:GetMarkerAtIndex(1).Value, marks:GetMarkers()[2].Time)
        print(marks:RemoveMarkerAtIndex(1), marks.Length)
    "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "true",
            "2 0.00 45.00 0.00 0.00 90.00 0.00",
            "true 2 nil",
            "30.00 40.00 0.00",
            "30.00 40.00",
            "nil nil 4",
            "true 1 2 a 1",
            "1 1",
        ]
    );
}

#[test]
fn a_curve_animation_a_script_builds_plays() {
    let world = World::new();
    world.build(
        r#"
        local clip = Instance.new("CurveAnimation")
        clip.Loop = false
        local head = Instance.new("Folder", clip)
        head.Name = "Head"
        local place = Instance.new("Vector3Curve", head)
        place.Name = "Position"
        place:Y():SetKeys({ FloatCurveKey.new(0, 1), FloatCurveKey.new(2, 1) })
        local marks = Instance.new("MarkerCurve", clip)
        marks.Name = "Step"
        marks:InsertMarkerAtTime(0, "first")
        local provider = game:GetService("AnimationClipProvider")
        local id = provider:RegisterActiveAnimationClip(clip)
        print(id:sub(1, 9), clip.Length)
        local track = animator:LoadAnimation(animation(id))
        track:GetMarkerReachedSignal("Step"):Connect(function(value) print("marker", value) end)
        local before = rig.Head.Position.Y
        track:Play(0)
        frame()
        print(track.Length, string.format("%.2f", rig.Head.Position.Y - before))
        print(provider:GetAnimationClipAsync(id).ClassName)
        local keyframes = game:GetService("KeyframeSequenceProvider")
        print(pcall(keyframes.GetKeyframeSequenceAsync, keyframes, id))
    "#,
    );
    world.steps(3);
    world.assert_no_errors();
    let mut prints = world.prints();
    let marker = prints.iter().position(|line| line == "marker first");
    prints.remove(marker.expect("the marker at the start is reached"));
    assert_eq!(
        prints,
        [
            "active:// 2",
            "2 1.00",
            "CurveAnimation",
            "false the animation is not a KeyframeSequence",
        ]
    );
}

#[test]
fn tracks_nobody_can_play_again_are_let_go() {
    let world = World::new();
    world.run(
        r#"
        for _ = 1, 20 do
            local track = load("jump")
            track:Play(0)
            track:Stop(0)
        end
        _G.kept = load("jump")
    "#,
    );
    let tracks = || {
        let model = world.runtime.model().borrow();
        let all = model.instances_of("AnimationTrack");
        all.filter(|id| model.is_destroyed(*id) == Ok(false))
            .count()
    };
    assert_eq!(tracks(), 21);
    // Luau collects what scripts dropped as they go on making things.
    world.run(
        r#"
        task.spawn(function()
            while true do
                local waste = {}
                for i = 1, 20000 do waste[i] = { i } end
                frame()
            end
        end)
    "#,
    );
    world.steps(300);
    world.assert_no_errors();
    assert_eq!(tracks(), 1);
    world.run("_G.kept:Play() print(_G.kept.IsPlaying)");
    assert_eq!(world.prints(), ["true"]);
}

#[test]
fn a_value_curve_holds_values_of_one_type_and_blends_what_can_be_blended() {
    let world = World::new();
    world.run(
        r#"
        local mode = Enum.KeyInterpolationMode
        local curve = Instance.new("ValueCurve")
        print(curve.Length, curve.ValueType, curve:GetValueAtTime(1))
        local key = ValueCurveKey.new(0, Vector3.new(0, 0, 0))
        print(typeof(key), key.Time, key.Value, key.Interpolation, key.LeftTangent, key.RightTangent)
        print(pcall(function() key.RightTangent = 1 end))
        key.Interpolation = mode.Linear
        print(unpack(curve:InsertKey(key)))
        print(unpack(curve:InsertKeyValue(2, Vector3.new(4, 0, 2), mode.Constant)))
        print(unpack(curve:InsertKeyValue(1, "no", mode.Linear)))
        print(curve.Length, curve.ValueType, curve:GetValueAtTime(0.5), curve:GetValueAtTime(9))
        print(unpack(curve:GetKeyIndicesAtTime(1)))
        local copy = curve:Clone()
        print(curve:RemoveKeyAtIndex(1), curve.Length, copy.Length, copy:GetKeyAtIndex(2).Value)

        local words = Instance.new("ValueCurve")
        print(words:SetKeys({
            ValueCurveKey.new(1, "b", mode.Linear),
            ValueCurveKey.new(0, "a", mode.Cubic),
        }), words:SetKeys({ ValueCurveKey.new(0, 1), ValueCurveKey.new(1, true) }))
        print(words:GetValueAtTime(0.9), words:GetValueAtTime(1), #words:GetKeys())

        local numbers = Instance.new("ValueCurve")
        numbers:InsertKeyValue(0, 0, mode.Cubic)
        numbers:InsertKeyValue(1, 1, mode.Cubic)
        print(numbers.ValueType, numbers:GetValueAtTime(0.5), numbers:GetValueAtTime(0.25))
    "#,
    );
    world.assert_no_errors();
    assert_eq!(world.of(OutputLevel::Warn).len(), 2);
    assert_eq!(
        world.prints(),
        [
            "0 Nil nil",
            "ValueCurveKey 0 0, 0, 0 Enum.KeyInterpolationMode.Constant nil nil",
            "false test:7: RightTangent can only be set on a key whose Interpolation is Cubic",
            "true 1",
            "true 2",
            "false -1",
            "2 Vector3 1, 0, 0.5 4, 0, 2",
            "1 2",
            "1 1 2 4, 0, 2",
            "2 0",
            "a b 2",
            "number 0.5 0.15625",
        ]
    );
}

#[test]
fn a_curve_of_several_parts_gives_a_value_of_its_type() {
    let world = World::new();
    world.run(
        r#"
        local function curve(kind, values)
            local made = Instance.new("CompositeValueCurve")
            made.CurveType = Enum.CompositeValueCurveType[kind]
            for name, value in values do
                local part = Instance.new("FloatCurve")
                part.Name = name
                part:InsertKey(FloatCurveKey.new(0, 0, Enum.KeyInterpolationMode.Linear))
                part:InsertKey(FloatCurveKey.new(1, value))
                part.Parent = made
            end
            return made:GetValueAtTime(0.5)
        end
        print(curve("ColorRGB", { G = 1 }))
        print(curve("ColorHSV", { S = 2, V = 2 }))
        print(curve("NumberRange", { Min = 1, Max = 4 }))
        print(curve("Rect", { MinX = 2, MaxX = 4, MinY = 6, MaxY = 8 }))
        print(curve("UDim", { Scale = 1, Offset = 10 }))
        print(curve("UDim2", { ScaleX = 1, OffsetX = 10, ScaleY = 2, OffsetY = 20 }))
        print(curve("Vector2", { X = 1, Y = 4 }))
        print(curve("Vector3", { X = 1, Z = 4 }))

        local made = Instance.new("CompositeValueCurve")
        made.CurveType = Enum.CompositeValueCurveType.Rect
        local names = {}
        for index, part in made:GetComponentCurves() do
            assert(part:IsA("FloatCurve") and part.Parent == made and part.Length == 0)
            names[index] = part.Name
        end
        print(table.concat(names, " "), made:GetComponentCurves()[1] == made.MinX)
        "#,
    );
    world.assert_no_errors();
    assert_eq!(
        world.prints(),
        [
            "0, 0.5, 0",
            "1, 0, 0",
            "0.5 2",
            "1, 3, 2, 4",
            "0.5, 5",
            "{0.5, 5}, {1, 10}",
            "0.5, 2",
            "0.5, 0, 2",
            "MinX MaxX MinY MaxY true",
        ]
    );
}
