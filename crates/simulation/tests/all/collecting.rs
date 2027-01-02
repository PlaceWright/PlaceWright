//! That what a game destroys is let go of once nothing can come to it, and not before.

use placewright_core::{InstanceId, Value};
use placewright_testkit::tree;
use placewright_testworld::World;

use crate::support::playing;

/// Longer than it takes for a destroyed instance to be looked at, and looked at again after
/// Luau has gone through its heap.
const LONG: usize = 1500;

fn count(world: &World) -> usize {
    world.model.borrow().instance_count()
}

fn there(world: &World, id: InstanceId) -> bool {
    world.model.borrow().contains(id)
}

/// Destroys enough that Luau is made to look for what scripts have let go of.
fn pass_time(world: &World) {
    world.run(
        "for i = 1, 100 do local p = Instance.new('Part') p.Parent = workspace p:Destroy() end",
    );
    world.steps(LONG);
}

/// Runs `hold` with a part `p` in `Workspace`, which has to keep the part once it is
/// destroyed, until `let_go` has run.
#[track_caller]
fn keeps(hold: &str, let_go: &str) {
    let world = playing();
    world.run(&format!(
        "local p = Instance.new('Part') p.Name = 'Held' p.Anchored = true p.Parent = workspace
        {hold}"
    ));
    let workspace = world.model.borrow().service("Workspace").unwrap();
    let held = world.child(workspace, "Held").expect("it is made");
    world.steps(2);
    world.run("workspace.Held:Destroy()");
    pass_time(&world);
    pass_time(&world);
    assert!(there(&world, held), "gone too early: {hold}");
    world.run(let_go);
    pass_time(&world);
    pass_time(&world);
    assert!(!there(&world, held), "still there: {hold}");
    world.no_errors();
}

#[test]
fn counts_level_off_however_long_a_game_destroys() {
    let world = playing();
    world.run(
        "local f = Instance.new('Model')
        for i = 1, 10 do
            local p = Instance.new('Part', f) p.Position = Vector3.new(i * 8, 50, 0)
            local w = Instance.new('WeldConstraint', p) w.Part0 = p w.Part1 = f:FindFirstChildOfClass('Part')
            local a, b = Instance.new('Attachment', p), Instance.new('Attachment', f:FindFirstChildOfClass('Part'))
            local h = Instance.new('HingeConstraint', p) h.Attachment0 = a h.Attachment1 = b
            Instance.new('Sound', p)
            f.PrimaryPart = p
        end
        Instance.new('Humanoid', f)
        shared.go = true
        while shared.go do
            local c = f:Clone() c.Parent = workspace
            c.PrimaryPart.Touched:Connect(function() print(c) end)
            task.wait()
            c:Destroy()
        end",
    );
    let before = count(&world);
    let mut most = Vec::new();
    for _ in 0..6 {
        let counts = (0..600).map(|_| {
            world.steps(1);
            count(&world)
        });
        most.push(counts.max().unwrap());
    }
    assert!(most[5] <= most[2] * 11 / 10, "{most:?}");
    world.run("shared.go = false");
    pass_time(&world);
    pass_time(&world);
    // Luau is not made to look for the few that may be left.
    assert!(
        count(&world) <= before + 80,
        "{} of {before}",
        count(&world)
    );
}

#[test]
fn what_a_script_holds_stays() {
    // By a name of its own, in a table, by one nobody looks at.
    keeps("shared.p = p", "shared.p = nil");
    keeps("shared.t = { deep = { [p] = 1 } }", "shared.t = nil");
    keeps(
        "local function f() return p end shared.f = f",
        "shared.f = nil",
    );
    // By a thread that waits.
    keeps(
        "shared.e = Instance.new('BindableEvent')
        task.spawn(function() local q = p shared.e.Event:Wait() q = nil end)",
        "shared.e:Fire()",
    );
    keeps(
        "shared.t = task.delay(10000, print, p)",
        "task.cancel(shared.t) shared.t = nil",
    );
    // By a listener of something that lives.
    keeps(
        "shared.c = workspace.ChildAdded:Connect(function(c) if c == p then print(p) end end)",
        "shared.c:Disconnect() shared.c = nil",
    );
}

#[test]
fn what_scripts_can_come_to_through_other_things_stays() {
    keeps("shared.s = p.Changed", "shared.s = nil");
    keeps(
        "local r = RaycastParams.new() r.FilterDescendantsInstances = {p} shared.r = r",
        "shared.r = nil",
    );
    keeps(
        "p.Position = Vector3.new(0, 50, 0) task.wait()
        shared.r = workspace:Raycast(Vector3.new(0, 60, 0), Vector3.new(0, -20, 0))
        assert(shared.r.Instance == p)",
        "shared.r = nil",
    );
    keeps(
        "local v = Instance.new('ObjectValue') v.Name = 'V' v.Value = p v.Parent = workspace",
        "assert(workspace.V.Value.Name == 'Held') workspace.V.Value = nil",
    );
    keeps(
        "shared.t = game:GetService('TweenService'):Create(p, TweenInfo.new(0.1), {Transparency = 1})
        shared.t:Play()",
        "assert(shared.t.Instance.Name == 'Held') shared.t = nil",
    );
    keeps(
        "local c = p:Clone() c.Name = 'Second' c.Parent = workspace
        local w = Instance.new('WeldConstraint') w.Name = 'W' w.Part0 = c w.Part1 = p w.Parent = c",
        "workspace.Second:Destroy()",
    );
    keeps(
        "local e = Instance.new('BindableEvent') e.Name = 'E' e.Parent = workspace
        shared.k = {} e.Event:Connect(function(q) shared.k[1] = q end) e:Fire(p)",
        "assert(shared.k[1].Name == 'Held') shared.k = nil",
    );
}

#[test]
fn a_destroyed_script_goes_with_what_it_ran() {
    let mut model = tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let script = tree::named(&mut model, "Script", "S", workspace);
    let source = "workspace.ChildAdded:Connect(function() script.Name = 'T' end)
        shared.runs = true
        while true do task.wait() script.Name = script.Name end";
    model
        .set_unchecked(script, "Source", Value::string(source))
        .unwrap();
    let world = World::over(model);
    world.runtime.start_scripts();
    world.steps(2);
    world.prints("print(shared.runs) workspace.S:Destroy()", &["true"]);
    assert!(there(&world, script));
    pass_time(&world);
    pass_time(&world);
    assert!(!there(&world, script));
    world.no_errors();
}

#[test]
fn a_held_one_is_as_it_was() {
    let world = playing();
    world.run(
        "local p = Instance.new('Part') p.Name = 'Held' p.Parent = workspace
        local inner = Instance.new('Folder') inner.Name = 'Inner' inner.Parent = p
        shared.names = setmetatable({}, {__mode = 'k'})
        shared.names[p] = 'known'
        shared.p = p
        p:Destroy()",
    );
    pass_time(&world);
    pass_time(&world);
    world.prints(
        "local p = shared.p
        print(p.Name, p.Parent, p.ClassName, shared.names[p], p == shared.p, #p:GetChildren())
        p.Name = 'Other' p.Transparency = 0.5
        print(p, p.Transparency, pcall(function() p.Parent = workspace end), p.Parent)",
        &["Held nil Part known true 0", "Other 0.5 false nil"],
    );
}

#[test]
fn a_circle_of_destroyed_ones_goes() {
    let world = playing();
    let before = count(&world);
    world.run(
        "for i = 1, 40 do
            local a, b = Instance.new('ObjectValue'), Instance.new('ObjectValue')
            a.Value = b b.Value = a a.Parent = workspace b.Parent = workspace
            a:Destroy() b:Destroy()
        end",
    );
    assert_eq!(count(&world), before + 80);
    pass_time(&world);
    pass_time(&world);
    assert_eq!(count(&world), before);
}

#[test]
fn many_destroyed_at_once_go_a_few_in_a_step() {
    let world = playing();
    let before = count(&world);
    world.run(
        "local f = Instance.new('Folder') f.Parent = workspace
        for i = 1, 20000 do local p = Instance.new('Part') p.Anchored = true p.Parent = f end
        f:Destroy()",
    );
    let mut last = count(&world);
    let mut most = 0;
    for _ in 0..2000 {
        world.steps(1);
        let now = count(&world);
        most = most.max(last.saturating_sub(now));
        last = now;
    }
    assert_eq!(last, before);
    assert!((50..=1000).contains(&most), "{most} in one step");
}

#[test]
fn a_content_gives_what_it_was_made_from_again() {
    let world = playing();
    world.run(
        "local images = game:GetService('AssetService')
        local image = images:CreateEditableImage({ Size = Vector2.new(4, 4) })
        shared.content = Content.fromObject(image)
        image:Destroy()",
    );
    pass_time(&world);
    pass_time(&world);
    world.prints("print(shared.content.Object.ClassName)", &["EditableImage"]);
}
