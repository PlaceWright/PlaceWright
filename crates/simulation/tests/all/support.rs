//! A world whose scripts and physics run together, with a floor whose top is at Y = 0.

use placewright_character::{build_character, CharacterSettings};
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_testkit::tree;
use placewright_testkit::world::{floor, World};

/// What every script here starts with: `part` makes a part under `Workspace`, and
/// `check` fails the test with what was found when it is not what was expected.
const PRELUDE: &str = r#"
local function part(props, class)
    local made = Instance.new(class or "Part")
    made.Size = props.Size or Vector3.new(4, 4, 4)
    for key, value in props do
        if key ~= "Size" and key ~= "Parent" then made[key] = value end
    end
    made.Parent = props.Parent or workspace
    return made
end
local function text(value)
    if type(value) == "table" then
        local all = {}
        for _, one in value do table.insert(all, text(one)) end
        table.sort(all)
        return "{" .. table.concat(all, ",") .. "}"
    end
    return tostring(value)
end
local function check(what, got, want)
    if text(got) ~= text(want) then
        error(`{what}: {text(got)}, not {text(want)}`, 2)
    end
end
local function near(what, got, want, slack)
    local off = if typeof(got) == "Vector3" then (got - want).Magnitude else math.abs(got - want)
    if not (off <= (slack or 0.01)) then error(`{what}: {got}, not {want}`, 2) end
end
"#;

pub fn playing() -> World {
    let mut model = tree::model();
    floor(&mut model, "Floor");
    let world = World::over(model);
    placewright_simulation::attach(&world.runtime, |_, _| true);
    world.runtime.step(1.0 / 60.0);
    world
}

/// Runs a script after the prelude, then `steps` steps, and fails if anything did.
pub fn run(world: &World, source: &str, steps: usize) {
    world.run(&format!("{PRELUDE}{source}"));
    world.steps(steps);
    world.no_errors();
}

/// Runs a script in a world of its own for `steps` steps, and fails unless it got to
/// print `done`.
pub fn passes(source: &str, steps: usize) {
    passes_in(&playing(), source, steps);
}

/// As [`passes`], in a world that is there already.
pub fn passes_in(world: &World, source: &str, steps: usize) {
    run(world, source, steps);
    assert_eq!(world.printed(), ["done"]);
}

/// A world where the default character has landed at the middle of the floor. A script
/// finds it as `workspace.Walker`.
pub fn walking() -> World {
    let world = playing();
    {
        let mut model = world.model.borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        let at = CFrame::from_position([0.0, 4.0, 0.0]);
        let character = build_character(&mut model, &CharacterSettings::default(), at).unwrap();
        let name = Value::string("Walker");
        model.set(character.model, "Name", name).unwrap();
        model.set_parent(character.model, Some(workspace)).unwrap();
    }
    world.steps(60);
    world.no_errors();
    world
}
