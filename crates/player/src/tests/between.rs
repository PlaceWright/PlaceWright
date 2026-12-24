//! What a display faster than the steps shows between two of them: whatever moved in the
//! last step part of the way through it, and what another side moves by its word.

use super::*;

fn pair() -> Pair {
    let mut pair = Pair::new();
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(60);
    pair
}

impl Pair {
    /// A frame of the client alone.
    fn shown(&mut self, steps: u32, into_next: f64) {
        self.client.set_into_next(into_next);
        self.client.frame(steps, 0.004).unwrap();
    }

    fn at(&self, path: &str) -> CFrame {
        at(&self.client, path)
    }

    fn run(&self, source: &str) {
        self.client.runtime.run_source("test", source);
    }
}

fn at(client: &Client, path: &str) -> CFrame {
    let model = client.runtime.model().borrow();
    let id = find(&model, &format!("Workspace.{path}")).unwrap_or_else(|| panic!("no {path}"));
    model.read(id).cframe("CFrame").unwrap()
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    placewright_core::constraint::length([0, 1, 2].map(|axis| a[axis] - b[axis]))
}

/// How far apart two places are, the farther of the middle and a corner.
fn apart(a: &CFrame, b: &CFrame) -> f32 {
    let corner = [1.0; 3];
    far(a.position, b.position).max(far(a.point_to_world(corner), b.point_to_world(corner)))
}

/// Shows a step at a quarter, a half and all of its way, and checks that everything named
/// is that far between where it was and where the step put it.
fn goes_evenly(pair: &mut Pair, paths: &[&str], least: f32) {
    pair.shown(1, 1.0);
    let all = |pair: &Pair| -> Vec<CFrame> { paths.iter().map(|path| pair.at(path)).collect() };
    let was = all(pair);
    pair.shown(1, 0.25);
    let quarter = all(pair);
    pair.shown(0, 0.5);
    let half = all(pair);
    pair.shown(0, 1.0);
    let put = all(pair);
    for (index, path) in paths.iter().enumerate() {
        let moved = apart(&was[index], &put[index]);
        assert!(moved >= least, "{path} moved {moved}");
        for (shown, share) in [(quarter[index], 0.25), (half[index], 0.5)] {
            let wanted = was[index].lerp(&put[index], share);
            let off = apart(&wanted, &shown);
            assert!(off < 0.01, "{path} is {off} off at {share}");
        }
    }
}

const PLATFORM: &str = r#"
    local platform = Instance.new("Part")
    platform.Name, platform.Anchored = "Platform", true
    platform.Size = Vector3.new(8, 1, 8)
    platform.CFrame = CFrame.new(20, 0.5, 0)
    platform.Parent = workspace
"#;

#[test]
fn an_anchored_part_a_script_moves_is_shown_between_steps_and_is_back_before_the_next() {
    let mut pair = pair();
    pair.run(PLATFORM);
    pair.run(
        r#"
        local platform = workspace.Platform
        local steps, told = 0, 0
        platform:GetPropertyChangedSignal("CFrame"):Connect(function() told += 1 end)
        game:GetService("RunService").Stepped:Connect(function()
            -- What was shown is not what it finds, nor what a ray does.
            local wanted = CFrame.new(20 + steps / 2, 0.5, 0) * CFrame.Angles(0, steps / 20, 0)
            if platform.CFrame ~= wanted then print("astray", platform.CFrame, wanted) end
            local hit = workspace:Raycast(wanted.Position + Vector3.yAxis * 5, Vector3.yAxis * -10)
            if not hit or hit.Instance ~= platform then print("no hit") end
            if told ~= steps then print("told", told, steps) end
        end)
        game:GetService("RunService").Heartbeat:Connect(function()
            steps += 1
            platform.CFrame = CFrame.new(20 + steps / 2, 0.5, 0) * CFrame.Angles(0, steps / 20, 0)
        end)
        "#,
    );
    for _ in 0..5 {
        goes_evenly(&mut pair, &["Platform"], 0.4);
        // Several steps in a frame, of which the last counts.
        let before = pair.at("Platform").position[0];
        pair.shown(3, 0.5);
        let went = pair.at("Platform").position[0] - before;
        assert!((went - 1.25).abs() < 1e-3, "{went}");
        pair.shown(0, 0.9);
    }
    assert_eq!(pair.printed(), Vec::<String>::new());
}

#[test]
fn what_a_tween_moves_is_shown_between_steps() {
    let mut pair = pair();
    pair.run(PLATFORM);
    // With a part welded to it, and an attachment and the camera on their own way.
    pair.run(
        r#"
        local platform = workspace.Platform
        local rail = Instance.new("Part")
        rail.Name, rail.Anchored = "Rail", false
        rail.CFrame = platform.CFrame * CFrame.new(3, 2, 1)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = platform, rail, rail
        rail.Parent = workspace
        local seen = Instance.new("Attachment")
        seen.Name, seen.Parent = "Seen", platform
        local camera = workspace.CurrentCamera
        camera.CameraType = Enum.CameraType.Scriptable
        local info = TweenInfo.new(4, Enum.EasingStyle.Linear)
        local tweens = game:GetService("TweenService")
        local there = CFrame.new(20, 90, 0) * CFrame.Angles(0, 2, 0)
        for _, one in { platform, seen, camera } do
            tweens:Create(one, info, { CFrame = there }):Play()
        end
        "#,
    );
    for _ in 0..4 {
        goes_evenly(&mut pair, &["Platform", "Platform.Seen", "Camera"], 0.2);
    }
}

#[test]
fn what_is_put_far_away_is_shown_there_with_all_that_went_with_it() {
    let mut pair = pair();
    pair.run(
        r#"
        local model = Instance.new("Model")
        model.Name = "House"
        for index = 0, 9 do
            local part = Instance.new("Part")
            part.Name, part.Anchored = "Part" .. index, true
            part.CFrame = CFrame.new(20 + index * 4, 5, 0)
            part.Parent = model
        end
        model.PrimaryPart = model.Part0
        model.Parent = workspace
        "#,
    );
    // Turned about, so that some parts of it end near where they were.
    for (near, to) in [
        (true, "CFrame.new(56, 5, 0) * CFrame.Angles(0, math.pi, 0)"),
        (false, "CFrame.new(20, 500, 0)"),
    ] {
        pair.shown(1, 0.5);
        pair.run(&format!(
            "task.delay(0, function() workspace.House:PivotTo({to}) end)"
        ));
        let names: Vec<String> = (0..10).map(|index| format!("House.Part{index}")).collect();
        let all = |pair: &Pair| -> Vec<CFrame> { names.iter().map(|name| pair.at(name)).collect() };
        let was = all(&pair);
        pair.shown(1, 0.3);
        let shown = all(&pair);
        pair.shown(0, 1.0);
        assert_eq!(shown, all(&pair));
        assert_ne!(shown, was);
        let least = was
            .iter()
            .zip(&shown)
            .map(|(a, b)| far(a.position, b.position));
        assert_eq!(least.fold(f32::MAX, f32::min) < 20.0, near);
    }
    // What a script made or brought in within the step was nowhere before.
    pair.run(
        r#"
        local kept = Instance.new("Part")
        kept.Name, kept.Anchored, kept.Position = "Kept", true, Vector3.new(0, 50, 0)
        kept.Parent = game:GetService("ReplicatedStorage")
        task.delay(0, function()
            kept.Position = Vector3.new(0, 60, 0)
            kept.Parent = workspace
            local new = Instance.new("Part")
            new.Name, new.Anchored, new.Parent = "New", true, workspace
            new.Position = Vector3.new(0, 10, 0)
        end)
        "#,
    );
    pair.shown(1, 0.3);
    assert_eq!(pair.at("Kept").position, [0.0, 60.0, 0.0]);
    assert_eq!(pair.at("New").position, [0.0, 10.0, 0.0]);
}

/// How far every joint of a character is from holding its two parts at one place.
fn loosest_joint(client: &Client, character: &str) -> f32 {
    let model = client.runtime.model().borrow();
    let character = find(&model, &format!("Workspace.{character}")).unwrap();
    let joints = placewright_rig::joints::joints_under(&model, character);
    assert!(joints.len() > 10);
    let place = |part| model.read(part).cframe("CFrame").unwrap();
    // Not one that an animation moves along: where its parts meet is on its way too.
    let turning =
        |joint: &&placewright_rig::joints::Joint| far(joint.transform.position, [0.0; 3]) < 1e-4;
    let off = joints.iter().filter(turning).map(|joint| {
        let one = place(joint.part0).times(&joint.c0);
        far(one.position, place(joint.part1).times(&joint.c1).position)
    });
    off.fold(0.0, f32::max)
}

#[test]
fn the_limbs_of_who_walks_turn_between_steps_and_stay_joined() {
    let mut pair = pair();
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.shown(30, 1.0);
    let hand = |pair: &Pair| {
        pair.at("Ada.HumanoidRootPart")
            .inverse()
            .times(&pair.at("Ada.RightHand"))
    };
    for turn in 0..40 {
        // Turning about again and again.
        if turn % 10 == 5 {
            let key = [Key::D, Key::S][turn / 10 % 2];
            pair.client.runtime.push_input(InputEvent::KeyDown(key));
        }
        pair.shown(1, 1.0);
        let was = hand(&pair);
        let mut ways = Vec::new();
        for (steps, into_next) in [(1, 0.25), (0, 0.5), (0, 0.75), (0, 1.0)] {
            pair.shown(steps, into_next);
            let off = loosest_joint(&pair.client, "Ada");
            assert!(off < 0.01, "{off} at {into_next} of step {turn}");
            ways.push(apart(&was, &hand(&pair)));
        }
        let whole = ways[3];
        for (way, share) in ways.iter().zip([0.25, 0.5, 0.75]) {
            assert!((way - whole * share).abs() < 0.01, "{ways:?}");
        }
        if turn == 3 {
            assert!(whole > 0.02, "the arm swings: {whole}");
        }
    }
}

#[test]
fn who_stands_on_a_moving_platform_is_shown_on_it() {
    let mut pair = pair();
    pair.run(PLATFORM);
    pair.run(
        r#"
        workspace.Ada.HumanoidRootPart.CFrame = CFrame.new(20, 4, 0)
        local platform = workspace.Platform
        task.wait(1)
        game:GetService("RunService").Heartbeat:Connect(function()
            platform.CFrame += Vector3.new(0, 0.2, 0)
        end)
        "#,
    );
    pair.shown(120, 1.0);
    let gap = |pair: &Pair| {
        let [root, on] = ["Ada.HumanoidRootPart", "Platform"].map(|path| pair.at(path).position[1]);
        assert!(root > 8.0, "it carries her: {root}");
        root - on
    };
    for _ in 0..10 {
        pair.shown(1, 1.0);
        let was = gap(&pair);
        pair.shown(1, 0.5);
        let half = gap(&pair);
        pair.shown(0, 1.0);
        let put = gap(&pair);
        assert!(
            (half - (was + put) / 2.0).abs() < 0.01,
            "{was} {half} {put}"
        );
        assert!((was - put).abs() < 0.05, "{was} {put}");
    }
}

/// Turned by the render step, as a script that has a character face where the camera
/// looks does, it goes on being shown between steps and keeps the turn.
#[test]
fn what_the_render_step_turns_keeps_the_turn_and_its_way() {
    let mut pair = pair();
    pair.run(
        r#"
        local root = workspace.Ada.HumanoidRootPart
        local turn = 0
        game:GetService("RunService").RenderStepped:Connect(function()
            turn += 0.02
            root.CFrame = CFrame.new(root.Position) * CFrame.Angles(0, turn, 0)
        end)
        "#,
    );
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    // The first of them only hears the key.
    pair.shown(1, 1.0);
    pair.shown(30, 1.0);
    let mut last = None;
    for frame in 0..40 {
        pair.shown(u32::from(frame % 4 == 0), f64::from(frame % 4) / 4.0);
        let root = pair.at("Ada.HumanoidRootPart").position;
        if let Some(last) = last.replace(root) {
            let went = far(last, root);
            // 16 studs a second, 240 frames a second.
            assert!((went - 16.0 / 240.0).abs() < 0.01, "{frame}: {went}");
        }
        let off = loosest_joint(&pair.client, "Ada");
        assert!(off < 0.01, "{frame}: {off}");
    }
}

/// Four frames to a step: what the server moves goes as evenly as its words are apart,
/// and is where they say whatever share of a step has passed.
#[test]
fn what_the_server_moves_is_even_and_not_shown_behind_its_place() {
    let mut pair = pair();
    pair.server.run_source(
        "make",
        r#"
        workspace.Gravity = 0
        local far = Instance.new("Part")
        far.Name, far.CanCollide = "Far", false
        far.Position = Vector3.new(300, 20, 0)
        far.Parent = workspace
        local on = far:Clone()
        on.Name, on.Position = "On", Vector3.new(304, 20, 0)
        local joint = Instance.new("Motor6D")
        joint.C0, joint.Part0, joint.Part1, joint.Parent = CFrame.new(4, 0, 0), far, on, far
        on.Parent = workspace
        far:SetNetworkOwner(nil)
        far.AssemblyLinearVelocity = Vector3.new(0, 0, 24)
        "#,
    );
    let mut last = None;
    for frame in 0..200 {
        if frame % 4 == 0 {
            pair.server.pump_steps(1);
        }
        pair.shown(u32::from(frame % 4 == 0), f64::from(frame % 4) / 4.0);
        if frame < 80 {
            continue;
        }
        let [far_at, on] = ["Far", "On"].map(|path| pair.at(path).position);
        assert!((far(far_at, on) - 4.0).abs() < 0.01, "{far_at:?} {on:?}");
        if let Some(last) = last.replace(far_at) {
            let went = far(last, far_at);
            assert!((went - 0.1).abs() < 0.01, "{frame}: {went}");
        }
    }
}

/// An anchored part the server moves, whose words come between the client's steps: it
/// goes evenly with who stands on it, while a script finds it where the word put it.
#[test]
fn an_anchored_part_the_server_moves_is_even_with_who_stands_on_it() {
    let mut pair = pair();
    pair.server.run_source("make", PLATFORM);
    pair.server.run_source(
        "move",
        r#"
        local platform = workspace.Platform
        platform.CFrame = CFrame.new(0, 0.5, 40)
        local rail = Instance.new("Part")
        rail.Name, rail.Anchored = "Rail", true
        rail.CFrame = platform.CFrame * CFrame.new(3, 2, 1)
        rail.Parent = workspace
        local load = Instance.new("Part")
        load.Name, load.CFrame = "Load", platform.CFrame * CFrame.new(-3, 2, 1)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = platform, load, load
        load.Parent = workspace
        task.wait(1.5)
        game:GetService("RunService").Heartbeat:Connect(function()
            platform.CFrame += Vector3.new(0, 0.2, 0)
            rail.CFrame += Vector3.new(0, 0.2, 0)
        end)
        "#,
    );
    pair.frames(5);
    pair.run(
        r#"
        workspace.Ada.HumanoidRootPart.CFrame = CFrame.new(0, 4, 40)
        local platform = workspace.Platform
        local heard, at = 0, nil
        platform:GetPropertyChangedSignal("CFrame"):Connect(function()
            heard += 1
            at = platform.Position.Y
        end)
        game:GetService("RunService").Stepped:Connect(function()
            if at and platform.Position.Y ~= at then print("astray", platform.Position.Y, at) end
            if heard > 1 then print("heard", heard) end
            heard = 0
        end)
        "#,
    );
    let paths = ["Ada.HumanoidRootPart", "Platform", "Rail", "Load"];
    let mut last: Option<[f32; 4]> = None;
    for frame in 0..800 {
        // Every fifth turn is late: the next takes both steps, and has one word for them.
        let turns = match (frame % 4, frame / 4 % 5) {
            (2, 3) => 0,
            (2, 4) => 2,
            (2, _) => 1,
            _ => 0,
        };
        pair.server.pump_steps(turns);
        pair.shown(u32::from(frame % 4 == 0), f64::from(frame % 4) / 4.0);
        if frame < 600 {
            continue;
        }
        let now = paths.map(|path| pair.at(path).position[1]);
        assert!(now[0] > 4.0, "it carries her: {now:?}");
        if let Some(last) = last.replace(now) {
            for (at, path) in paths.iter().enumerate() {
                let went = now[at] - last[at];
                assert!((went - 0.05).abs() < 0.01, "{frame}: {path} went {went}");
            }
        }
    }
    assert_eq!(pair.printed(), Vec::<String>::new());
}

/// It is not seen on its way to a place far off, nor from where it was kept.
#[test]
fn an_anchored_part_the_server_puts_far_away_is_shown_there() {
    let mut pair = pair();
    pair.server.run_source("make", PLATFORM);
    pair.server.run_source(
        "keep",
        r#"
        local kept = workspace.Platform:Clone()
        kept.Name, kept.Parent = "Kept", game:GetService("ReplicatedStorage")
        "#,
    );
    pair.frames(5);
    pair.server.run_source(
        "put",
        r#"
        workspace.Platform.Position = Vector3.new(20, 90, 0)
        local kept = game:GetService("ReplicatedStorage").Kept
        kept.Parent = workspace
        kept.Position = Vector3.new(25, 0.5, 0)
        "#,
    );
    pair.server.pump_steps(1);
    pair.shown(1, 0.3);
    assert_eq!(pair.at("Platform").position, [20.0, 90.0, 0.0]);
    assert_eq!(pair.at("Kept").position, [25.0, 0.5, 0.0]);
}
