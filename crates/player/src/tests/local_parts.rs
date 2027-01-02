//! Parts a client's own scripts make: the client alone simulates them, and nothing of them
//! reaches the server. What each should do was read in Studio.

use placewright_testkit::links::CountSent;

use super::*;

/// What both sides' scripts here make parts with.
const MAKE: &str = r#"
    local function make(name, at, size, more)
        local part = Instance.new("Part")
        part.Name, part.Position, part.Size = name, at, size or Vector3.one * 2
        for key, value in more or {} do part[key] = value end
        part.Parent = workspace
        return part
    end
    local function weld(one, two)
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = one, two, two
        return weld
    end
    local function near(one, two) return (one - two).Magnitude < 0.3 end
"#;

/// A pair that plays, with what the server's `source` makes.
fn pair(source: &str) -> Pair {
    let mut pair = Pair::playing(30);
    assert_eq!(pair.make(source), Vec::<String>::new());
    pair.frames(60);
    pair
}

impl Pair {
    fn make(&mut self, source: &str) -> Vec<String> {
        self.on_server(&format!("{MAKE}{source}"))
    }

    fn local(&mut self, source: &str) -> Vec<String> {
        self.on_client(&format!("{MAKE}{source}"))
    }
}

/// The script of the gap this closes.
#[test]
fn a_part_a_client_makes_falls_on_that_client_alone() {
    let mut pair = pair("");
    pair.client.runtime.run_source(
        "gap",
        "local part = Instance.new('Part') part.Position = Vector3.new(40, 100, 0) part.Parent = workspace
         task.wait(1) print(part.Position.Y)",
    );
    pair.frames(63);
    let printed = pair.printed();
    let y: f32 = printed[0].parse().expect("a height");
    assert!((-5.0..10.0).contains(&y), "{y}");
    pair.frames(120);
    let rests = pair.local(
        "local part = workspace.Part
         print(math.abs(part.Position.Y - part.Size.Y / 2) < 0.1, part.AssemblyLinearVelocity.Magnitude < 0.01)",
    );
    assert_eq!(rests, ["true true"]);
    assert_eq!(
        pair.on_server("print(workspace:FindFirstChild('Part'))"),
        ["nil"]
    );
    let owner = pair.local(
        "print(pcall(function() return workspace.Part:GetNetworkOwner() end))
         print(workspace.Part:CanSetNetworkOwnership())",
    );
    assert!(owner[0].contains("can only be called from the Server."));
    assert!(owner[1].starts_with("false"));
}

#[test]
fn nothing_of_a_local_part_is_sent() {
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let told = Rc::clone(&counts);
    let mut pair = Pair::over(place(), move |connection| {
        Box::new(CountSent {
            inner: connection,
            counts: told,
        })
    });
    pair.enter();
    pair.frames(120);
    *counts.borrow_mut() = (0, 0, 0);
    pair.frames(60);
    let before = *counts.borrow();
    pair.local(
        "for index = 1, 20 do make('Bit', Vector3.new(40 + index * 3, 20, 30)) end
         local one, two = make('One', Vector3.new(40, 30, 40)), make('Two', Vector3.new(44, 30, 40))
         weld(one, two)",
    );
    *counts.borrow_mut() = (0, 0, 0);
    pair.frames(60);
    assert_eq!(*counts.borrow(), before);
}

#[test]
fn a_local_part_meets_what_others_have_and_moves_none_of_it() {
    let mut pair = pair(
        "make('Server', Vector3.new(60, 2, 0), Vector3.one * 4):SetNetworkOwner(nil)
         make('Fixed', Vector3.new(60, 2, 20), Vector3.one * 4, {Anchored = true})
         make('Given', Vector3.new(60, 2, 40), Vector3.one * 4):SetNetworkOwner(game.Players.Ada)
         _G.touched = {}
         for _, name in {'Server', 'Fixed', 'Given'} do
            workspace[name].Touched:Connect(function(by) table.insert(_G.touched, by.Name) end)
         end",
    );
    pair.local(
        "_G.touched = {}
         for _, name in {'Server', 'Fixed', 'Given'} do
            local part = workspace[name]
            local bullet = make('Bullet', part.Position - Vector3.new(10, 0, 0), Vector3.one * 4)
            bullet.AssemblyLinearVelocity = Vector3.new(40, 0, 0)
            bullet.Touched:Connect(function(by) _G.touched[by.Name] = true end)
         end",
    );
    pair.frames(90);
    assert_eq!(
        pair.local(
            "print(_G.touched.Server, _G.touched.Fixed, _G.touched.Given)
             print(near(workspace.Server.Position, Vector3.new(60, 2, 0)), near(workspace.Fixed.Position, Vector3.new(60, 2, 20)),
                workspace.Given.Position.X > 61)"
        ),
        ["true true true", "true true true"]
    );
    // What a client owns it may move with what it likes, and the server hears that alone.
    assert_eq!(
        pair.on_server(
            "print(workspace.Server.Position.X < 60.1, workspace.Given.Position.X > 61, table.find(_G.touched, 'Bullet'))"
        ),
        ["true true nil"]
    );
}

#[test]
fn a_local_part_pushes_the_clients_own_character_and_no_other() {
    let mut pair = pair(
        "local npc = game.Players.Ada.Character:Clone()
         npc.Name = 'Npc'
         npc.Parent = workspace
         npc:PivotTo(CFrame.new(60, 3, 30))
         npc.HumanoidRootPart:SetNetworkOwner(nil)",
    );
    let pushes = |who: &str| {
        format!(
            "local root = {who}.HumanoidRootPart
             _G.from = root.Position
             local ball = make('Ball', root.Position - Vector3.new(12, 0, 0), Vector3.one * 4)
             ball.CustomPhysicalProperties = PhysicalProperties.new(5, 0.3, 0)
             ball.AssemblyLinearVelocity = Vector3.new(60, 0, 0)"
        )
    };
    pair.local(&pushes("game.Players.Ada.Character"));
    pair.frames(60);
    let moved = "print((game.Players.Ada.Character.HumanoidRootPart.Position - _G.from).X > 2)";
    assert_eq!(pair.local(moved), ["true"]);
    pair.local(&pushes("workspace.Npc"));
    pair.frames(60);
    let moved = "print((workspace.Npc.HumanoidRootPart.Position - _G.from).Magnitude < 0.3)";
    assert_eq!(pair.local(moved), ["true"]);
}

/// A server's platform that goes along.
const PLATFORM: &str = "
    local platform = make('Platform', Vector3.new(60, 1, 30), Vector3.new(10, 2, 10))
    platform:SetNetworkOwner(nil)
    local seat = Instance.new('Attachment', platform)
    local drive = Instance.new('LinearVelocity', platform)
    drive.Attachment0, drive.MaxForce, drive.VectorVelocity = seat, 1e7, Vector3.zero";

#[test]
fn a_servers_platform_takes_local_parts_along_and_shoves_them() {
    let mut pair = pair(PLATFORM);
    pair.local(
        "make('Rider', Vector3.new(60, 3, 30))
         make('Ahead', Vector3.new(70, 2, 30), Vector3.one * 4)
         make('Hung', Vector3.new(60, 8, 30))
         weld(workspace.Platform, workspace.Hung)
         print(workspace.Hung.AssemblyRootPart)",
    );
    assert_eq!(pair.printed(), ["Platform"]);
    pair.frames(30);
    pair.on_server("workspace.Platform.LinearVelocity.VectorVelocity = Vector3.new(10, 0, 0)");
    pair.frames(120);
    let printed = pair.local(
        "local platform = workspace.Platform.Position
         local rider, ahead = workspace.Rider, workspace.Ahead
         print(platform.X > 70, near(workspace.Hung.Position, platform + Vector3.new(0, 7, 0)))
         print(math.abs(rider.Position.X - platform.X) < 4.5, math.abs(rider.AssemblyLinearVelocity.X - 10) < 1,
            math.abs(rider.Position.Y - 3) < 0.2)
         print(ahead.Position.X > platform.X + 6.5, ahead.Position.Y < 2.5)",
    );
    assert_eq!(printed, ["true true", "true true true", "true true"]);
}

/// A body is whose its root part is: the larger part's.
#[test]
fn a_local_part_welded_to_a_servers_goes_by_the_larger_of_the_two() {
    let mut pair = pair(
        "local platform = make('Platform', Vector3.new(60, 1, 30), Vector3.new(10, 2, 10))
         platform:SetNetworkOwner(nil)",
    );
    pair.local(
        "local big = make('Big', Vector3.new(60, 10, 30), Vector3.new(16, 4, 16))
         _G.weld = weld(workspace.Platform, big)
         print(workspace.Platform.AssemblyRootPart)
         big.AssemblyLinearVelocity = Vector3.new(0, 0, 40)",
    );
    assert_eq!(pair.printed(), ["Big"]);
    pair.on_server("workspace.Platform.AssemblyLinearVelocity = Vector3.new(0, 10, 0)");
    pair.frames(30);
    // The client has both go by its own simulation, and the server never hears of it.
    let printed = pair.local(
        "local platform, big = workspace.Platform.Position, workspace.Big.Position
         print(near(big, platform + Vector3.new(0, 9, 0)), platform.Z > 31)",
    );
    assert_eq!(printed, ["true true"]);
    assert_eq!(
        pair.on_server("print(math.abs(workspace.Platform.Position.Z - 30) < 0.1)"),
        ["true"]
    );
    // Once they part, it is where the server has it.
    pair.local("_G.weld:Destroy()");
    pair.frames(60);
    let printed = pair.local("print(math.abs(workspace.Platform.Position.Z - 30) < 0.1)");
    assert_eq!(printed, ["true"]);
}

#[test]
fn what_a_client_is_given_goes_by_a_local_part_it_is_welded_to_and_is_not_told_of() {
    let mut pair = pair(
        "make('Given', Vector3.new(60, 2, 40), Vector3.one * 4):SetNetworkOwner(game.Players.Ada)",
    );
    pair.local(
        "local hat = make('Hat', Vector3.new(60, 6, 40))
         weld(workspace.Given, hat)
         workspace.Given.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(8);
    let high = "print(workspace.Given.Position.Y > 3)";
    assert_eq!(pair.on_server(high), ["true"]);
    assert_eq!(
        pair.local(
            "print(near(workspace.Hat.Position, workspace.Given.Position + Vector3.new(0, 4, 0)))"
        ),
        ["true"]
    );
    pair.frames(90);
    pair.local(
        "workspace.Hat:Destroy()
         local big = make('Big', workspace.Given.Position + Vector3.new(0, 5, 0), Vector3.new(8, 2, 8))
         weld(workspace.Given, big)
         big.AssemblyLinearVelocity = Vector3.new(0, 30, 0)",
    );
    pair.frames(8);
    assert_eq!(pair.local(high), ["true"]);
    assert_eq!(pair.on_server(high), ["false"]);
}

#[test]
fn a_local_part_welded_to_a_hand_goes_with_it() {
    let mut pair = pair("");
    pair.local(
        "local hand = game.Players.Ada.Character.RightHand
         weld(hand, make('Glove', hand.Position + Vector3.new(0, 0, 2), Vector3.one))
         _G.apart = hand.CFrame:ToObjectSpace(workspace.Glove.CFrame)",
    );
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.frames(60);
    let printed = pair.local(
        "local hand = game.Players.Ada.Character.RightHand
         local apart = hand.CFrame:ToObjectSpace(workspace.Glove.CFrame)
         print(near(apart.Position, _G.apart.Position), hand.AssemblyLinearVelocity.Magnitude > 10)",
    );
    assert_eq!(printed, ["true true"]);
}

/// Roblox simulates no mechanism that is in part another side's.
#[test]
fn a_local_part_tied_to_a_servers_stands_still_until_it_is_let_go() {
    let mut pair = pair(
        "make('Server', Vector3.new(60, 2, 0), Vector3.one * 4):SetNetworkOwner(nil)
         make('Given', Vector3.new(60, 2, 40), Vector3.one * 4):SetNetworkOwner(game.Players.Ada)
         make('Fixed', Vector3.new(60, 20, 20), Vector3.one * 4, {Anchored = true})",
    );
    pair.local(
        "local function tie(name, to, at)
            local part = at and make(name, at) or workspace[name]
            local rope = Instance.new('RopeConstraint')
            rope.Attachment0 = Instance.new('Attachment', to)
            rope.Attachment1 = Instance.new('Attachment', part)
            rope.Length, rope.Parent = 60, part
            return rope
         end
         _G.rope = tie('Tied', workspace.Server, Vector3.new(60, 12, 0))
         tie('Hung', workspace.Fixed, Vector3.new(66, 20, 20))
         tie('Mine', workspace.Given, Vector3.new(60, 12, 40))
         _G.other = tie('Given', workspace.Server)
         workspace.Given.AssemblyLinearVelocity = Vector3.new(0, 40, 0)",
    );
    pair.frames(60);
    let heights = "print(workspace.Tied.Position.Y > 11.5, workspace.Hung.Position.Y < 5,
        workspace.Mine.Position.Y > 11.5, workspace.Given.Position.Y < 2.5)";
    assert_eq!(pair.local(heights), ["true true true true"]);
    pair.local("_G.rope:Destroy() _G.other:Destroy()");
    pair.frames(60);
    assert_eq!(pair.local(heights), ["false true false true"]);
}

#[test]
fn a_local_part_keeps_its_speed_while_it_is_anchored_or_out_of_the_world() {
    let mut pair = pair("make('Fixed', Vector3.new(60, 20, 20), nil, {Anchored = true})");
    pair.local("make('Falls', Vector3.new(60, 200, 0))");
    pair.frames(18);
    for (stop, go) in [
        ("part.Anchored = true", "part.Anchored = false"),
        (
            "part.Parent = game:GetService('ReplicatedStorage')",
            "part.Parent = workspace",
        ),
    ] {
        pair.local(&format!(
            "_G.part = _G.part or workspace.Falls local part = _G.part
             _G.at, _G.speed = part.Position.Y, part.AssemblyLinearVelocity.Y {stop}"
        ));
        pair.frames(18);
        let stood = "print(math.abs(_G.part.Position.Y - _G.at) < 0.01, _G.speed < -40)";
        assert_eq!(pair.local(stood), ["true true"]);
        pair.local(&format!("local part = _G.part {go}"));
        pair.frames(12);
        let went = "print(_G.part.Position.Y < _G.at + _G.speed * 0.2)";
        assert_eq!(pair.local(went), ["true"], "{go}");
    }
    // The server's stays the server's, whatever a script here lets go of.
    pair.local("workspace.Fixed.Anchored = false");
    pair.frames(30);
    let stayed = "print(near(workspace.Fixed.Position, Vector3.new(60, 20, 20)))";
    assert_eq!(pair.local(stayed), ["true"]);
}

#[test]
fn a_local_part_that_falls_out_of_the_world_goes_and_leaves_the_servers_model() {
    let mut pair = pair("Instance.new('Model', workspace).Name = 'Theirs'");
    pair.local(
        "local ours = Instance.new('Model', workspace)
         ours.Name = 'Ours'
         make('One', Vector3.new(3000, -400, 0)).Parent = ours
         make('Two', Vector3.new(3000, -400, 9)).Parent = workspace.Theirs",
    );
    pair.frames(90);
    let left = "print(workspace:FindFirstChild('Ours'), workspace.Theirs, #workspace.Theirs:GetChildren())";
    assert_eq!(pair.local(left), ["nil Theirs 0"]);
    // What is in a model of the server's goes with it.
    pair.local("make('Kept', Vector3.new(60, 1, 0)).Parent = workspace.Theirs");
    pair.on_server("workspace.Theirs:Destroy()");
    pair.frames(10);
    let gone = "print(workspace:FindFirstChild('Kept', true))";
    assert_eq!(pair.local(gone), ["nil"]);
}

#[test]
fn forces_impulses_and_explosions_move_a_local_part() {
    let mut pair = pair("");
    pair.local(
        "local lifted = make('Lifted', Vector3.new(60, 30, 0))
         local lift = Instance.new('BodyVelocity')
         lift.MaxForce, lift.Velocity, lift.Parent = Vector3.one * 1e6, Vector3.new(0, 5, 0), lifted
         local pushed = make('Pushed', Vector3.new(60, 1, 20))
         pushed:ApplyImpulse(Vector3.new(0, pushed.AssemblyMass * 60, 0))
         make('Blown', Vector3.new(60, 1, 40))
         local blast = Instance.new('Explosion')
         blast.Position, blast.BlastRadius, blast.DestroyJointRadiusPercent = Vector3.new(58, 1, 40), 10, 0
         blast.Parent = workspace",
    );
    pair.whole_frames(15);
    let moved = "print(workspace.Lifted.Position.Y > 30.5, workspace.Pushed.Position.Y > 4,
        (workspace.Blown.Position - Vector3.new(60, 1, 40)).Magnitude > 1)";
    assert_eq!(pair.local(moved), ["true true true"]);
}

#[test]
fn a_local_copy_of_a_character_stands_walks_and_dies_on_the_client_that_made_it() {
    let mut pair = pair("game.Players.Ada.Character.Archivable = true");
    pair.local(
        "local npc = game.Players.Ada.Character:Clone()
         npc.Name = 'Mine'
         npc:PivotTo(CFrame.new(60, 12, 0))
         npc.Parent = workspace
         npc.Humanoid.MoveToFinished:Connect(function(there) _G.there = there end)
         npc.Humanoid.Died:Connect(function() _G.died = true end)",
    );
    pair.frames(60);
    let stands = "local root = workspace.Mine.HumanoidRootPart
         print(math.abs(root.Position.Y - 3.19) < 0.2)
         workspace.Mine.Humanoid:MoveTo(Vector3.new(72, 3, 0))";
    assert_eq!(pair.local(stands), ["true"]);
    pair.frames(75);
    let walked = "print(workspace.Mine.HumanoidRootPart.Position.X > 70, _G.there)
        workspace.Mine.Humanoid.Health = 0";
    assert_eq!(pair.local(walked), ["true true"]);
    pair.frames(30);
    let died = "local head = workspace.Mine:FindFirstChild('Head')
        print(_G.died, not head or (head.Position - workspace.Mine.HumanoidRootPart.Position).Magnitude > 2)
        print(game.Players.Ada.Character.Humanoid.Health)";
    assert_eq!(pair.local(died), ["true true", "100"]);
}

/// Where a place streams the ground may not be there: a local part waits for it.
#[test]
fn a_local_part_stands_still_where_the_place_has_not_come() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    for (name, value) in [
        ("StreamingEnabled", Value::Bool(true)),
        ("StreamingMinRadius", Value::Number(64.0)),
        ("StreamingTargetRadius", Value::Number(128.0)),
    ] {
        place.set_unchecked(workspace, name, value).unwrap();
    }
    let mut pair = Pair::on(place);
    pair.enter();
    pair.frames(60);
    pair.local("make('Near', Vector3.new(60, 60, 0)) make('Far', Vector3.new(400, 60, 0))");
    pair.frames(30);
    let fell = "print(workspace.Near.Position.Y < 50, workspace.Far.Position.Y < 50)";
    assert_eq!(pair.local(fell), ["true false"]);
    pair.on_server("game.Players.Ada.Character:PivotTo(CFrame.new(380, 5, 0))");
    pair.frames(120);
    assert_eq!(pair.local(fell), ["true true"]);
}

#[test]
fn a_local_part_falls_wherever_in_the_world_it_is_and_lies_on_terrain() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    tree::named(&mut place, "Terrain", "Terrain", workspace);
    let mut pair = Pair::on(place);
    pair.enter();
    pair.frames(30);
    let made = pair.make(
        "workspace.Terrain:FillBlock(CFrame.new(100, 2, 0), Vector3.new(40, 12, 40), Enum.Material.Grass)
         local model = Instance.new('Model', workspace)
         model.Name = 'Theirs'
         make('Of', Vector3.new(60, 20, 20), nil, {Anchored = true}).Parent = model",
    );
    assert_eq!(made, Vec::<String>::new());
    pair.frames(60);
    pair.local(
        "make('Lies', Vector3.new(100, 20, 0))
         make('In', Vector3.new(60, 20, 0)).Parent = workspace.Theirs
         make('Under', Vector3.new(60, 20, 10)).Parent = workspace.Theirs.Of
         _G.inside = workspace.Theirs.In",
    );
    pair.frames(120);
    let printed = pair.local(
        "local lies = workspace.Lies
         local params = RaycastParams.new()
         params.FilterDescendantsInstances = {lies}
         local under = workspace:Raycast(lies.Position, Vector3.new(0, -5, 0), params)
         print(under.Instance == workspace.Terrain and math.abs(under.Distance - 1) < 0.2 or under.Distance, lies.AssemblyLinearVelocity.Magnitude < 0.1)
         print(math.abs(_G.inside.Position.Y - 1) < 0.1, math.abs(workspace.Theirs.Of.Under.Position.Y - 1) < 0.1)",
    );
    assert_eq!(printed, ["true true", "true true"]);
    // The model it is in goes on the server, and leaves the world here.
    pair.on_server("workspace.Theirs:Destroy()");
    pair.frames(10);
    let gone = "print(workspace:FindFirstChild('Theirs'), _G.inside:IsDescendantOf(workspace))";
    assert_eq!(pair.local(gone), ["nil false"]);
}

/// A weld a client makes joins the server's parts on that client alone.
#[test]
fn a_local_weld_between_a_servers_parts_moves_nothing_on_the_server() {
    let mut pair = pair(
        "make('Large', Vector3.new(60, 2, 0), Vector3.one * 4):SetNetworkOwner(nil)
         make('Small', Vector3.new(70, 1, 0)):SetNetworkOwner(nil)",
    );
    pair.local("weld(workspace.Large, workspace.Small)");
    pair.on_server("workspace.Large.AssemblyLinearVelocity = Vector3.new(0, 40, 0)");
    pair.frames(15);
    let printed = pair.local(
        "print(workspace.Large.Position.Y > 4,
            near(workspace.Small.Position, workspace.Large.Position + Vector3.new(10, -1, 0)))",
    );
    assert_eq!(printed, ["true true"]);
    let printed =
        pair.on_server("print(workspace.Large.Position.Y > 4, workspace.Small.Position.Y < 1.1)");
    assert_eq!(printed, ["true true"]);
}

/// What a client anchors of what it was given stands still there; the server is told
/// nothing of it.
#[test]
fn a_part_a_client_is_given_can_be_anchored_on_that_client() {
    let mut pair = pair(
        "make('Given', Vector3.new(60, 60, 0)):SetNetworkOwner(game.Players.Ada)
         _G.given = workspace.Given",
    );
    pair.on_server(
        "_G.given.Position = Vector3.new(60, 60, 0) _G.given.AssemblyLinearVelocity = Vector3.zero",
    );
    pair.frames(15);
    pair.local("_G.at = workspace.Given.Position.Y workspace.Given.Anchored = true");
    pair.frames(60);
    assert_eq!(
        pair.local("print(_G.at > 20, math.abs(workspace.Given.Position.Y - _G.at) < 0.1)"),
        ["true true"]
    );
    assert_eq!(pair.on_server("print(_G.given.Anchored)"), ["false"]);
}
