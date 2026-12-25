//! Effects from scripts: their methods reach what shows them, their properties read
//! and write, and an explosion hits, throws and breaks what is near it.

mod support;

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::effects::EffectCommand;
use placewright_script::{OutputLevel, Runtime};

const STEP: f64 = 1.0 / 60.0;

struct World {
    runtime: Runtime,
    output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
}

impl World {
    fn new() -> World {
        let support::World {
            runtime, output, ..
        } = support::World::real();
        World { runtime, output }
    }

    /// Runs a script and gives what has been printed since the last time.
    fn run(&self, source: &str) -> Vec<String> {
        self.runtime.run_source("test", source);
        self.printed()
    }

    fn printed(&self) -> Vec<String> {
        self.output
            .take()
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
            self.runtime.set_off_explosions(&|_| true);
        }
    }
}

#[test]
fn what_a_script_asks_of_an_effect_is_told_once_to_whatever_shows_it() {
    let world = World::new();
    assert!(world.runtime.take_effect_commands().is_empty());
    let said = world.run(
        r#"
        local emitter = Instance.new("ParticleEmitter", workspace)
        emitter:Emit(5)
        emitter:Emit()
        emitter:Clear()
        Instance.new("Trail", workspace):Clear()
        Instance.new("Beam", workspace):SetTextureOffset(0.25)
        "#,
    );
    assert_eq!(said, Vec::<String>::new());
    let asked = world.runtime.take_effect_commands();
    let counts: Vec<_> = asked
        .iter()
        .filter_map(|command| match command {
            EffectCommand::Emit { count, .. } => Some(*count),
            _ => None,
        })
        .collect();
    assert_eq!(counts, [5, 16]);
    assert_eq!(asked.len(), 5);
    assert!(matches!(asked[2], EffectCommand::Clear { .. }));
    assert!(matches!(asked[3], EffectCommand::Clear { .. }));
    assert!(matches!(asked[4], EffectCommand::TextureOffset { offset, .. } if offset == 0.25));
    assert!(world.runtime.take_effect_commands().is_empty());
}

#[test]
fn a_script_reads_and_writes_what_an_effect_looks_like() {
    let world = World::new();
    let said = world.run(
        r#"
        local emitter = Instance.new("ParticleEmitter")
        emitter.Size = NumberSequence.new(1, 3)
        emitter.Color = ColorSequence.new(Color3.new(1, 0, 0), Color3.new(0, 0, 1))
        emitter.Lifetime = NumberRange.new(1, 2)
        emitter.SpreadAngle = Vector2.new(10, 20)
        emitter.Shape = Enum.ParticleEmitterShape.Sphere
        emitter.EmissionDirection = Enum.NormalId.Front
        emitter.FlipbookLayout = Enum.ParticleFlipbookLayout.Grid4x4
        print(emitter.Size.Keypoints[2].Value, emitter.Color.Keypoints[1].Value,
            emitter.Lifetime.Max, emitter.SpreadAngle.Y, emitter.Shape.Name,
            emitter.EmissionDirection.Name, emitter.FlipbookLayout.Name)
        local light = Instance.new("SpotLight")
        light.Angle, light.Range = 45, 20
        print(light.Angle, light.Range, light.Face.Name, light.Shadows)
        "#,
    );
    assert_eq!(
        said,
        ["3 1, 0, 0 2 20 Sphere Front Grid4x4", "45 20 Front false"]
    );
}

#[test]
fn an_explosion_hits_throws_and_breaks_what_is_near_it_and_goes() {
    let world = World::new();
    world.run(
        r#"
        local function block(name, x, anchored)
            local part = Instance.new("Part")
            part.Name, part.Size, part.Position = name, Vector3.new(2, 2, 2), Vector3.new(x, 0, 0)
            part.Anchored = anchored
            part.Parent = workspace
            return part
        end
        _G.free, _G.held, _G.far = block("free", 3, false), block("held", -3, true), block("far", 40, false)
        _G.weld = Instance.new("WeldConstraint", workspace)
        _G.weld.Part0, _G.weld.Part1 = _G.free, _G.held
        _G.blast = Instance.new("Explosion")
        _G.blast.Position, _G.blast.BlastRadius = Vector3.zero, 6
        _G.blast.Hit:Connect(function(part, distance) print("hit", part.Name, distance) end)
        _G.blast.Parent = workspace
        "#,
    );
    world.steps(2);
    let mut hits = world.printed();
    hits.sort();
    assert_eq!(hits, ["hit free 3", "hit held 3"]);
    let after = world.run(
        r#"
        print(_G.free.AssemblyLinearVelocity.X > 1, _G.held.AssemblyLinearVelocity.X, _G.far.AssemblyLinearVelocity.X)
        print(_G.weld.Parent, _G.blast.Parent)
        "#,
    );
    assert_eq!(after, ["true 0 0", "nil Workspace"]);
    world.steps(200);
    assert_eq!(world.run("print(_G.blast.Parent)"), ["nil"]);
}

#[test]
fn an_explosion_without_pressure_only_tells_and_one_kills_only_the_unshielded() {
    let world = World::new();
    world.run(
        r#"
        local function person(name, x)
            local model = Instance.new("Model")
            model.Name = name
            local part = Instance.new("Part")
            part.Position, part.Anchored, part.Parent = Vector3.new(x, 0, 0), true, model
            local humanoid = Instance.new("Humanoid", model)
            model.Parent = workspace
            return model, humanoid
        end
        local a, b
        a, _G.one = person("a", 2)
        b, _G.two = person("b", -2)
        Instance.new("ForceField", b)
        local blast = Instance.new("Explosion")
        blast.BlastPressure = 0
        blast.Hit:Connect(function(part) print(part.Parent.Name) end)
        blast.Parent = workspace
        "#,
    );
    world.steps(2);
    let mut hits = world.printed();
    hits.sort();
    assert_eq!(hits, ["a", "b"]);
    assert_eq!(
        world.run("print(_G.one.Health, _G.two.Health)"),
        ["100 100"]
    );
    world.run(r#"Instance.new("Explosion", workspace)"#);
    world.steps(2);
    assert_eq!(world.run("print(_G.one.Health, _G.two.Health)"), ["0 100"]);
}

#[test]
fn an_explosion_digs_a_crater_as_wide_as_it_reaches_and_leaves_the_water() {
    let world = World::new();
    {
        let mut model = world.runtime.model().borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, Some(workspace)).unwrap();
    }
    let dug = |set: &str| {
        world.run(&format!(
            r#"
            local terrain = workspace.Terrain
            terrain:Clear()
            terrain:FillBlock(CFrame.new(0, -16, 0), Vector3.new(96, 32, 96), Enum.Material.Rock)
            terrain:FillBlock(CFrame.new(-32, 8, 0), Vector3.new(16, 16, 16), Enum.Material.Water)
            local blast = Instance.new("Explosion")
            blast.Position, blast.BlastRadius = Vector3.zero, 12
            {set}
            blast.Parent = workspace
            "#
        ));
        world.steps(2);
        world.run(
            r#"
            local function at(x, y)
                local low = Vector3.new(x, y, 0)
                local material, solid = workspace.Terrain:ReadVoxels(Region3.new(low, low + Vector3.one * 4), 4)
                return material[1][1][1].Name .. " " .. math.floor(solid[1][1][1] * 10 + 0.5)
            end
            print(at(0, -8), at(0, -20), at(20, -4), at(-32, 4))
            "#,
        )
    };
    assert_eq!(dug(""), ["Air 0 Rock 10 Rock 10 Water 10"]);
    let whole = ["Rock 10 Rock 10 Rock 10 Water 10"];
    assert_eq!(
        dug("blast.ExplosionType = Enum.ExplosionType.NoCraters"),
        whole
    );
    assert_eq!(dug("blast.BlastPressure = 0"), whole);
    assert_eq!(dug("blast.Position = Vector3.new(-32, 8, 0)"), whole);
}

#[test]
fn an_effect_has_its_older_members_and_holds_how_faded_it_is() {
    let world = World::new();
    let said = world.run(
        r#"
        local emitter = Instance.new("ParticleEmitter")
        print(emitter.VelocitySpread)
        emitter.VelocitySpread = 10
        print(emitter.SpreadAngle)
        emitter.SpreadAngle = Vector2.new(3, 7)
        print(emitter.VelocitySpread)
        local fire = Instance.new("Fire")
        fire.size = 7
        print(fire.Size)
        local sparkles = Instance.new("Sparkles")
        sparkles.Color = Color3.new(1, 0, 0)
        print(sparkles.SparkleColor)
        for _, class in {"ParticleEmitter", "Beam", "Trail", "Fire", "Smoke", "Sparkles", "Explosion"} do
            local effect = Instance.new(class)
            local first = effect.LocalTransparencyModifier
            effect.LocalTransparencyModifier = 2
            local most = effect.LocalTransparencyModifier
            effect.LocalTransparencyModifier = -1
            print(first, most, effect.LocalTransparencyModifier)
        end
        print(emitter.OnEmitRequested, emitter.OnClearRequested, Instance.new("Trail").OnClearRequested)
        print(pcall(emitter.Emit, emitter, "x"))
        print(pcall(emitter.Emit, emitter, -5))
        local beam = Instance.new("Beam")
        print(pcall(beam.SetTextureOffset, beam, "x"))
        "#,
    );
    let mut expected = vec!["0", "10, 10", "3", "7", "1, 0, 0"];
    expected.extend(["0 1 0"; 7]);
    expected.extend([
        "Signal OnEmitRequested Signal OnClearRequested Signal OnClearRequested",
        "false Unable to cast string to int",
        "true nil",
        "false Unable to cast string to float",
    ]);
    assert_eq!(said, expected);
}
