//! Animation graphs as scripts build, load and drive them.

mod support;

use placewright_script::OutputLevel;
use support::rig::World;

/// Makes graphs: `node`, `wire` and `play`, and clips that hold the head up by some
/// studs.
const BUILD: &str = r#"
    rig.Humanoid.HipHeight = 2
    local clips = game:GetService("AnimationClipProvider")
    local graph = Instance.new("AnimationGraphDefinition")
    graph.Name = "Graph"
    local function attributes(on, all)
        for name, value in all or {} do on:SetAttribute(name, value) end
        return on
    end
    local function node(kind, all)
        local made = Instance.new("AnimationNodeDefinition")
        made.NodeId = `{kind} {#graph:GetChildren()}`
        made.NodeType = Enum.AnimationNodeType[kind]
        made.Parent = graph
        return attributes(made, all)
    end
    local function wire(to, pin, from, all)
        local made = Instance.new("ObjectValue")
        made.Name = pin
        made.Value = from
        made.Parent = to
        return attributes(made, all)
    end
    local function held(studs)
        local sequence = Instance.new("KeyframeSequence")
        for _, time in { 0, 1 } do
            local keyframe = Instance.new("Keyframe")
            keyframe.Time = time
            local pose = Instance.new("Pose")
            pose.Name = "Head"
            pose.CFrame = CFrame.new(0, studs, 0)
            keyframe:AddPose(pose)
            local marker = Instance.new("KeyframeMarker")
            marker.Name = "At"
            marker.Value = `{studs} {time}`
            keyframe:AddMarker(marker)
            sequence:AddKeyframe(keyframe)
        end
        return node("ClipNode", { AnimationId = clips:RegisterAnimationClip(sequence) })
    end
    local function formula(text)
        local made = Instance.new("AnimationValueNodeDefinition")
        made.NodeType = Enum.AnimationValueNodeType.Expression
        made.Parent = graph
        made:SetAttribute("Expression", text)
        local out = Instance.new("AnimationValueOutputDefinition")
        out.Parent = made
        return out
    end
    local function loaded(from)
        wire(node("GraphOutput"), "Pose", from)
        local animation = Instance.new("Animation")
        animation.AnimationId = clips:RegisterAnimationClip(graph)
        return animator:LoadAnimation(animation)
    end
    local function head() return string.format("%.2f", rig.Head.Neck.Transform.Y) end
"#;

impl World {
    fn graph(&self, source: &str) {
        self.run(&format!("{} {source}", BUILD.replace('\n', " ")));
    }
}

#[test]
fn a_script_drives_a_graph_by_its_parameters() {
    let world = World::new();
    world.graph(
        r#"
        graph.Priority = Enum.AnimationPriority.Action
        attributes(graph, { Speed = 0, Top = 10 })
        local blend = node("Blend1DNode")
        blend:SetOrderedInputPinNames({ "Low", "High" })
        wire(blend, "Low", held(0), { Position = 0 })
        wire(blend, "High", held(4), { Position = 1 })
        wire(blend, "Position", formula("math.clamp(Speed / Top, 0, 1)"))
        local track = loaded(blend)
        print(track.Priority, track.Length, track:GetParameter("Speed"))
        for name, value in track:GetParameterDefaults() do print(name, value) end
        track:SetParameter("Speed", 5)
        track:GetMarkerReachedSignal("At"):Connect(function(value) print("at", value) end)
        track:Play(0)
        frame()
        print(head(), track:GetParameter("Speed"), track.IsPlaying)
        track:SetParameter("Speed", 100)
        frame() frame()
        print(head())
        track:SetParameter("Speed", 0 / 0)
        frame() frame()
        print(head())
    "#,
    );
    world.steps(12);
    world.assert_no_errors();
    let prints = world.prints();
    assert_eq!(
        prints[..3],
        ["Enum.AnimationPriority.Action 1 nil", "Speed 0", "Top 10"]
    );
    let shown: Vec<&String> = prints[3..]
        .iter()
        .filter(|p| !p.starts_with("at"))
        .collect();
    assert_eq!(shown, ["2.00 5 true", "4.00", "0.00"], "{prints:?}");
    assert!(prints.iter().any(|line| line.starts_with("at ")));
}

#[test]
fn animations_are_fitted_to_the_rig_unless_retargeting_is_disabled() {
    let world = World::new();
    world.graph(
        r#"
        rig.Humanoid.HipHeight = 4
        local track = loaded(held(1))
        track:Play(0)
        print(workspace.Retargeting)
        for _, mode in { "Default", "Disabled", "Enabled" } do
            workspace.Retargeting = Enum.AnimatorRetargetingMode[mode]
            frame() frame()
            print(head())
        end
    "#,
    );
    world.steps(10);
    world.assert_no_errors();
    let default = "Enum.AnimatorRetargetingMode.Default";
    assert_eq!(world.prints(), [default, "2.00", "1.00", "2.00"]);
}

#[test]
fn expressions_take_every_form_documented() {
    let world = World::new();
    let forms = [
        (
            "if Speed > 10 then 3 elseif Speed > 2 then 2 else 1",
            "2.00",
        ),
        ("Grounded and Speed or 0", "5.00"),
        ("not Grounded and 1 or 3", "3.00"),
        ("Vector3.new(0, Speed, 0).Magnitude", "5.00"),
        (
            "CFrame.new(0, 2, 0).Position.Y + Color3.new(1, 0, 0).R",
            "3.00",
        ),
        ("Speed // 2 + Speed % 2 + 2 ^ 2", "7.00"),
        ("local half = Speed / 2\\nreturn half", "2.50"),
        (
            "local half = Speed / 2\\nif half > 2 then\\n  half * 2\\nelse\\n  0\\nend",
            "5.00",
        ),
    ];
    for (text, shown) in forms {
        world.graph(&format!(
            r#"
            attributes(graph, {{ Speed = 5, Grounded = true }})
            local over = node("AddNode")
            wire(over, "Additive", held(1))
            wire(over, "Weight", formula("{text}"))
            local track = loaded(over)
            track:Play(0)
            frame() frame()
            print(head())
            track:Stop(0)
            frame()
        "#
        ));
        world.steps(6);
        world.assert_no_errors();
        assert_eq!(world.prints().last().unwrap(), shown, "{text}");
    }
}

#[test]
fn an_expression_that_is_wrong_is_told_of_once_and_is_nil() {
    let world = World::new();
    world.graph(
        r#"
        attributes(graph, { Speed = 5 })
        local over = node("OverNode")
        wire(over, "Over", held(2))
        wire(over, "Weight", formula("Speed.X.Y"))
        local other = node("SpeedNode")
        wire(other, "Pose", over)
        wire(other, "Speed", formula("while true do end"))
        loaded(other):Play(0)
        frame() frame() frame()
        print(head())
    "#,
    );
    world.steps(6);
    // The weight is 1 where nothing says otherwise.
    assert_eq!(world.prints(), ["2.00"]);
    let warned = world.of(OutputLevel::Warn);
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(warned[0].contains("`while`"), "{warned:?}");
    assert!(warned[1].contains("Speed.X.Y"), "{warned:?}");
}

#[test]
fn a_node_keeps_its_input_pins_in_order() {
    let world = World::new();
    world.run(
        r#"
        local node = Instance.new("AnimationNodeDefinition")
        node.InputPinsChanged:Connect(function() print("changed") end)
        local function pins() return table.concat(node:GetOrderedInputPinNames(), " ") end
        node.NodeType = Enum.AnimationNodeType.SequenceNode
        node:AddInputPin("A") node:AddInputPin("B") node:AddInputPin("A")
        print(pins())
        node:RemoveInputPin("A") node:RemoveInputPin("None")
        print(pins())
        print(table.concat(node:Clone():GetOrderedInputPinNames(), " "))
        node.NodeType = Enum.AnimationNodeType.OverNode
        print(pins())
        node:SetOrderedInputPinNames({ "Over", "Base" })
        print(pins())
    "#,
    );
    world.steps(1);
    world.assert_no_errors();
    let mut prints = world.prints();
    let changed = prints.iter().filter(|line| *line == "changed").count();
    assert_eq!(changed, 7);
    prints.retain(|line| line != "changed");
    assert_eq!(prints, ["A B A", "B A", "B A", "Base Over", "Over Base"]);
}

#[test]
fn a_graph_that_may_not_load_is_refused_with_the_reason() {
    let world = World::new();
    world.graph("print(pcall(clips.RegisterAnimationClip, clips, graph))");
    world.steps(1);
    let printed = world.prints();
    assert!(printed[0].starts_with("false"), "{printed:?}");
    assert!(printed[0].contains("no GraphOutput node"), "{printed:?}");
}
