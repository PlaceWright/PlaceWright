//! The place in `fixtures/places/20-ik`, joined: its chains reach their targets, here and
//! on the server, and its buttons change them.

use placewright_script::Key;

use super::*;

const PLACE: &str = "20-ik/IK.rbxlx";

/// What a side's every control does: how far its effector is from where its target has it.
const MEASURE: &str = r#"
    _G.read = Instance.new("NumberValue")
    _G.read.Name = if game:GetService("RunService"):IsServer() then "Server" else "Client"
    _G.read.Parent = workspace
    function _G.off(path)
        local ik = workspace.Stations
        for name in path:gmatch("[^.]+") do ik = ik[name] end
        local last = ik.EndEffector
        local at = if last:IsA("Bone") then last.TransformedWorldCFrame
            elseif last:IsA("Attachment") then last.WorldCFrame else last.CFrame
        at *= ik.EndEffectorOffset
        local goal = ik.Target.CFrame * ik.Offset
        return (at.Position - goal.Position).Magnitude, at, goal
    end
    function _G.turned(path)
        local _, at, goal = _G.off(path)
        return math.deg(select(2, at.Rotation:ToObjectSpace(goal.Rotation):ToAxisAngle()))
    end
    function _G.looks(path)
        local _, at, goal = _G.off(path)
        return math.deg(at.LookVector:Angle(goal.Position - at.Position))
    end
"#;

struct Visit {
    pair: Pair,
}

impl Visit {
    fn new() -> Visit {
        let mut pair = Pair::on(places::load(PLACE));
        pair.join();
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.whole_frames(60);
        pair.server.runtime().run_source("measure", MEASURE);
        pair.client.runtime.run_source("measure", MEASURE);
        Visit { pair }
    }

    /// Stops the script that moves the targets, and lets the smoothing come to rest.
    fn hold(&mut self) {
        let stop = "game.ServerScriptService.Stations.Enabled = false";
        self.pair.server.runtime().run_source("hold", stop);
        self.pair.whole_frames(120);
    }

    fn number(&self, on_server: bool, source: &str) -> f32 {
        let (runtime, side) = match on_server {
            true => (self.pair.server.runtime(), "Server"),
            false => (&self.pair.client.runtime, "Client"),
        };
        runtime.run_source("read", &format!("_G.read.Value = {source}"));
        let model = runtime.model().borrow();
        let read = find(&model, &format!("Workspace.{side}")).unwrap();
        model.read(read).number("Value", f32::NAN)
    }

    fn press(&mut self, station: &str) {
        self.pair.server.runtime().run_source(
            "stand",
            &format!(
                "local at = workspace.Stations.{station}.Button.Position
                game.Players.Ada.Character:PivotTo(CFrame.new(at + Vector3.new(0, 2, 3)))"
            ),
        );
        self.pair.whole_frames(30);
        for event in [InputEvent::KeyDown(Key::E), InputEvent::KeyUp(Key::E)] {
            self.pair.client.runtime.push_input(event);
            self.pair.whole_frames(2);
        }
        self.pair.whole_frames(60);
    }
}

#[test]
fn its_chains_reach_their_targets_on_both_sides() {
    let mut visit = Visit::new();
    visit.hold();
    let reaching = [
        "Transform.Rig.AnimationController.IKControl",
        "Position.Rig.AnimationController.IKControl",
        "Pole.Rig.AnimationController.IKControl",
        "SmoothTime.Rig.AnimationController.IKControl",
        "Priority.Rig.Humanoid.ToRed",
        "Offsets.Rig.AnimationController.Stick",
        "Offsets.Rig.AnimationController.Above",
        "Steps.Rig.Humanoid.Left",
        "Steps.Rig.Humanoid.Right",
        "Limits.Free.AnimationController.IKControl",
        "Tail.Snake.AnimationController.IKControl",
    ];
    for on_server in [true, false] {
        for path in reaching {
            // A `Position` keeps the turn its hand had before, so what turns the hand first
            // leaves it a little off: the sway on the client, and here the other control.
            let within = match path {
                "Priority.Rig.Humanoid.ToRed" => 0.3,
                _ if on_server => 0.03,
                _ => 0.3,
            };
            let off = visit.number(on_server, &format!("_G.off('{path}')"));
            assert!(
                off < within,
                "{path} is {off} off, on the server: {on_server}"
            );
        }
        for path in [reaching[0], "Rotation.Rig.AnimationController.IKControl"] {
            let turned = visit.number(on_server, &format!("_G.turned('{path}')"));
            assert!(turned < 1.0, "{path} is turned {turned} degrees");
        }
        let looks = "_G.looks('LookAt.Rig.AnimationController.IKControl')";
        let looks = visit.number(on_server, looks);
        assert!(looks < 1.0, "the head looks {looks} degrees off");
    }
    // The client alone has the mesh that bends, and the animation the weight works over.
    let bones = "_G.off('Bones.Tentacle.AnimationController.IKControl')";
    let off = visit.number(false, bones);
    assert!(off < 0.03, "the mesh's tip is {off} off");
    let half = "_G.off('Weight.Rig.AnimationController.IKControl')";
    let half = visit.number(false, half);
    assert!(half > 0.4, "half the weight leaves the hand {half} off");
}

#[test]
fn its_buttons_change_the_controls() {
    let mut visit = Visit::new();
    visit.press("Priority");
    let red = "_G.off('Priority.Rig.Humanoid.ToRed')";
    let blue = "_G.off('Priority.Rig.Humanoid.ToBlue')";
    assert!(visit.number(false, blue) < 0.3);
    assert!(visit.number(false, red) > 0.5);

    visit.press("Weight");
    let weight = "_G.off('Weight.Rig.AnimationController.IKControl')";
    assert!(visit.number(false, weight) < 0.3);

    visit.press("Transform");
    let hand = "_G.off('Transform.Rig.AnimationController.IKControl')";
    assert!(visit.number(false, hand) > 0.5);
}

#[test]
fn a_limited_arm_stops_where_a_free_one_goes_on() {
    let mut visit = Visit::new();
    let [mut limited, mut free] = [0.0_f32; 2];
    for _ in 0..20 {
        visit.pair.whole_frames(24);
        let off = |rig: &str| {
            let path = format!("_G.off('Limits.{rig}.AnimationController.IKControl')");
            visit.number(false, &path)
        };
        limited = limited.max(off("Limited"));
        free = free.max(off("Free"));
    }
    assert!(
        limited > 0.5,
        "the limited arm was never over {limited} off"
    );
    assert!(free < 0.3, "the free arm was {free} off");
}

#[test]
fn a_players_own_character_looks_and_points_at_the_lamp() {
    let mut visit = Visit::new();
    let look = "game.Players.Ada.Character.Humanoid.LookAtLamp.Weight";
    let looks = "math.deg(game.Players.Ada.Character.Head.CFrame.LookVector:Angle(
        workspace.Stations.You.Lamp.Position - game.Players.Ada.Character.Head.Position))";
    visit.pair.whole_frames(60);
    for on_server in [true, false] {
        assert_eq!(visit.number(on_server, look), 1.0);
        let off = visit.number(on_server, looks);
        assert!(off < 6.0, "the head looks {off} degrees off the lamp");
    }
    visit.press("You");
    let arm = "(function()
        local character = game.Players.Ada.Character
        local arm = character.RightHand.Position - character.RightUpperArm.RightShoulder.Part0.CFrame
            :PointToWorldSpace(character.RightUpperArm.RightShoulder.C0.Position)
        local lamp = workspace.Stations.You.Lamp.Position - character.RightHand.Position
        return math.deg(arm:Angle(lamp))
    end)()";
    for on_server in [true, false] {
        let off = visit.number(on_server, arm);
        assert!(off < 15.0, "the arm points {off} degrees off the lamp");
    }
}
