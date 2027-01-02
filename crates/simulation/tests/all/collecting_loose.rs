//! That what is left with no parent, and was never destroyed, is let go of once nothing can
//! come to it, and comes back whole when something does.

use placewright_core::{InstanceId, Value};
use placewright_testworld::World;

use crate::support::playing;

/// Longer than it takes for one to be looked at, and looked at again after Luau has gone
/// through its heap.
const LONG: usize = 1500;

fn count(world: &World) -> usize {
    world.model.borrow().instance_count()
}

/// Drops enough that Luau is made to look for what scripts have let go of.
fn pass_time(world: &World) {
    for _ in 0..2 {
        world.run("for i = 1, 100 do Instance.new('Part') end");
        world.steps(LONG);
    }
}

/// The model `m` of [`TREE`], wherever it is.
fn tree_of(world: &World) -> Option<InstanceId> {
    let model = world.model.borrow();
    let found = model
        .instances_of("Model")
        .find(|id| &*model.name(*id).unwrap() == "Loose");
    found
}

/// A model with things under it, that was in the game and was taken out of it.
const TREE: &str = "local m = Instance.new('Model') m.Name = 'Loose'
    local p = Instance.new('Part') p.Name = 'P' p.Anchored = true p.Parent = m
    local a = Instance.new('Attachment') a.Name = 'A' a.Parent = p
    local v = Instance.new('ObjectValue') v.Name = 'V' v.Value = p v.Parent = m
    m.PrimaryPart = p m.Parent = workspace task.wait() m.Parent = nil\n";

/// Runs `hold` with the model `m` of [`TREE`], its part `p`, the part's attachment `a` and
/// its value `v`, which has to keep the model whole until `let_go` has run. `check` runs
/// before that and says whether it gives the model again.
#[track_caller]
fn keeps(hold: &str, check: &str, let_go: &str) {
    let world = playing();
    world.run(&format!("{TREE}{hold}"));
    world.steps(5);
    pass_time(&world);
    let held = tree_of(&world).unwrap_or_else(|| panic!("gone too early: {hold}"));
    assert!(world.model.borrow().descendants(held).unwrap().len() >= 3);
    world.run(check);
    world.run(let_go);
    pass_time(&world);
    assert_eq!(tree_of(&world), None, "still there: {hold}");
    world.no_errors();
}

#[test]
fn what_is_made_and_dropped_does_not_pile_up() {
    for each in [
        "Instance.new('Part')",
        "Instance.new('Model', Instance.new('Folder'))",
        "Instance.fromExisting(shared.kit)",
        "shared.kit:Clone()",
        "local c = shared.kit:Clone() c.Parent = workspace task.wait() c.Parent = nil",
        "local c = shared.kit:Clone() c.Parent = workspace c:Remove()",
        "local c = shared.kit:Clone() c.Parent = workspace c.A.Parent = nil c:Destroy()",
        "local a, b = Instance.new('ObjectValue'), Instance.new('ObjectValue')
         a.Value = b b.Value = a",
        "local c = shared.kit:Clone() c.A.AttributeChanged:Once(print):Disconnect()",
        "local e = Instance.new('Explosion') e.Position = Vector3.yAxis * 500 e.Parent = workspace",
        "game:GetService('PathfindingService'):CreatePath()",
        "game:GetService('AssetService'):CreateEditableImage({ Size = Vector2.new(4, 4) })",
    ] {
        let world = playing();
        world.run(&format!(
            "local kit = Instance.new('Model')
            local a = Instance.new('Part') a.Name = 'A' a.Anchored = true a.Parent = kit
            local b = Instance.new('Part') b.Name = 'B' b.Anchored = true b.Parent = a
            local w = Instance.new('WeldConstraint') w.Part0 = a w.Part1 = b w.Parent = a
            Instance.new('Sound', b) Instance.new('Humanoid', kit) Instance.new('Script', kit)
            kit.PrimaryPart = a kit:AddTag('Kit') kit:SetAttribute('Known', 1)
            shared.kit = kit shared.go = true
            while shared.go do {each} task.wait() end"
        ));
        let before = count(&world);
        let most = |steps: usize| {
            let counts = (0..steps).map(|_| {
                world.steps(1);
                world.runtime.set_off_explosions(&|_| true);
                count(&world)
            });
            counts.max().unwrap()
        };
        let first = most(1800);
        let later = most(1800);
        assert!(first > before + 100, "{each}: {before} {first}");
        assert!(later <= first * 5 / 4, "{each}: {first} {later}");
        world.no_errors();
    }
}

#[test]
fn a_script_that_holds_any_of_it_keeps_all_of_it() {
    let whole = |of: &str| {
        format!(
            "local m = {of} assert(m.Name == 'Loose' and m.Parent == nil and #m:GetChildren() == 2)
            assert(m.V.Value == m.P and m.PrimaryPart == m.P and m.P.A.Parent == m.P)"
        )
    };
    keeps("shared.m = m", &whole("shared.m"), "shared.m = nil");
    keeps(
        "shared.a = a",
        &whole("shared.a.Parent.Parent"),
        "shared.a = nil",
    );
    keeps(
        "shared.v = v",
        &whole("shared.v:FindFirstAncestorOfClass('Model')"),
        "shared.v = nil",
    );
    // A thread that waits, and a function that can be called.
    keeps(
        "shared.e = Instance.new('BindableEvent')
        task.spawn(function() local q = a shared.e.Event:Wait() shared.q = q end)",
        "",
        "shared.e:Fire() task.wait() shared.q = nil",
    );
    keeps(
        "shared.c = workspace.ChildAdded:Connect(function() shared.got = a end)",
        &format!(
            "Instance.new('Folder', workspace) task.wait() {} shared.got = nil",
            whole("shared.got.Parent.Parent")
        ),
        "shared.c:Disconnect() shared.c = nil",
    );
    // An event taken from it, and what lists it.
    keeps("shared.s = a.Changed", "", "shared.s = nil");
    keeps(
        "local r = RaycastParams.new() r.FilterDescendantsInstances = {a} shared.r = r",
        &whole("shared.r.FilterDescendantsInstances[1].Parent.Parent"),
        "shared.r = nil",
    );
}

#[test]
fn what_the_game_names_or_listens_to_stays() {
    keeps(
        "local o = Instance.new('ObjectValue') o.Name = 'O' o.Value = a o.Parent = workspace",
        "assert(workspace.O.Value.Parent.Parent.Name == 'Loose')",
        "workspace.O.Value = nil",
    );
    // Named by one that has no parent either, and is held.
    keeps(
        "local o = Instance.new('ObjectValue') o.Value = m shared.o = o",
        "assert(shared.o.Value.P.A)",
        "shared.o = nil",
    );
    // Whether or not the function names it: only `Destroy` or `Disconnect` ends it.
    keeps(
        "shared.c = a.Changed:Connect(function() end)",
        "",
        "shared.c:Disconnect()",
    );
}

#[test]
fn what_the_engine_goes_on_with_stays() {
    keeps(
        "shared.t = game:GetService('TweenService'):Create(a, TweenInfo.new(200), {Position = Vector3.one})
        shared.t:Play()",
        "assert(shared.t.Instance.Parent.Parent.Name == 'Loose')
        assert(shared.t.PlaybackState == Enum.PlaybackState.Playing)",
        "shared.t:Cancel() shared.t = nil",
    );
    // One that no script holds moves it to its end.
    keeps(
        "game:GetService('TweenService'):Create(a, TweenInfo.new(60), {Position = Vector3.one}):Play()",
        "task.wait(20)",
        "",
    );
    keeps(
        "local e = Instance.new('BindableEvent') e.Parent = a
        game:GetService('StarterGui'):SetCore('ResetButtonCallback', e)
        e.Parent = m e.Parent = nil shared.none = e.Name
        e.Name = 'Reset' local o = Instance.new('ObjectValue') o.Name = 'O' o.Value = m
        o.Parent = e",
        "assert(game:GetService('StarterGui'):GetCore('ResetButtonCallback').O.Value.P)",
        "game:GetService('StarterGui'):SetCore('ResetButtonCallback', true)",
    );
}

#[test]
fn what_a_track_a_translator_or_an_effect_that_shakes_goes_by_stays() {
    keeps(
        "Instance.new('AnimationController', m).Name = 'C' Instance.new('Animator', m.C)
        m.Parent = workspace
        local n = Instance.new('Animation') n.AnimationId = 'rbxassetid://507777826'
        shared.t = m.C.Animator:LoadAnimation(n) shared.t.Looped = true shared.t:Play()
        m.Parent = nil",
        "assert(shared.t.IsPlaying)",
        "shared.t = nil",
    );
    // A `Translator` looks into the table it came from. An effect shakes on.
    for hold in [
        "local t = Instance.new('LocalizationTable', m)
        t:SetEntries({{ Key = 'K', Source = 'S', Values = { fr = 'Oui' } }})
        shared.t = t:GetTranslator('fr')",
        "local h = Instance.new('HapticEffect', m) h.Looped = true h:Play()",
    ] {
        let world = playing();
        world.run(&format!("{TREE}{hold}"));
        world.steps(5);
        pass_time(&world);
        assert!(tree_of(&world).is_some(), "gone too early: {hold}");
        world.run("assert(not shared.t or shared.t:FormatByKey('K') == 'Oui')");
        world.no_errors();
    }
}

#[test]
fn one_that_is_put_back_is_whole_and_heard_of_as_ever() {
    let world = playing();
    world.run(&format!(
        "{TREE} shared.a = a a:AddTag('T') p:SetAttribute('N', 3)
        m = nil p = nil v = nil"
    ));
    world.steps(5);
    pass_time(&world);
    world.clear_output();
    world.run(
        "local told = {}
        local tags = game:GetService('CollectionService')
        tags:GetInstanceAddedSignal('T'):Connect(function(i) table.insert(told, i.Name) end)
        shared.a.Parent.Parent.Parent = workspace shared.a = nil
        task.wait()
        print(told[1], #tags:GetTagged('T'), workspace.Loose.P:GetAttribute('N'))",
    );
    world.steps(5);
    assert_eq!(world.printed(), ["A 1 3"]);
    pass_time(&world);
    assert!(tree_of(&world).is_some(), "it is in the game");
    world.no_errors();
}

#[test]
fn nothing_is_heard_of_what_goes() {
    let world = playing();
    world.run(&format!(
        "{TREE} local tags = game:GetService('CollectionService') a:AddTag('T')
        tags:GetInstanceRemovedSignal('T'):Connect(function() print('removed') end)
        game.DescendantRemoving:Connect(function() print('leaves') end)"
    ));
    world.steps(5);
    world.clear_output();
    pass_time(&world);
    assert_eq!(tree_of(&world), None);
    assert_eq!(world.printed(), Vec::<String>::new());
}

#[test]
fn a_script_that_runs_on_keeps_what_it_is_in() {
    let mut model = placewright_testkit::tree::model();
    let workspace = model.create_service("Workspace").unwrap();
    let folder = placewright_testkit::tree::named(&mut model, "Folder", "F", workspace);
    let script = placewright_testkit::tree::named(&mut model, "Script", "S", folder);
    let source = "local parent = script.Parent script = nil parent = nil
        while true do task.wait() shared.ran = (shared.ran or 0) + 1 end";
    let source = Value::string(source);
    model.set_unchecked(script, "Source", source).unwrap();
    let world = World::over(model);
    world.runtime.start_scripts();
    world.steps(2);
    world.run("workspace.F.Parent = nil");
    pass_time(&world);
    assert!(world.model.borrow().contains(script));
    world.run("local n = shared.ran task.wait(0.1) print(shared.ran > n)");
    world.steps(20);
    assert_eq!(world.printed(), ["true"]);
}

#[test]
fn a_large_model_goes_whole_in_one_step_and_too_large_a_one_stays() {
    let world = playing();
    let before = count(&world);
    let make = |parts: usize| {
        world.run(&format!(
            "local f = Instance.new('Folder') f.Parent = workspace
            for i = 1, {parts} do local p = Instance.new('Part') p.Anchored = true p.Parent = f end
            f.Parent = nil"
        ));
    };
    make(8000);
    pass_time(&world);
    pass_time(&world);
    assert!(count(&world) <= before + 80, "{}", count(&world));
    make(8200);
    pass_time(&world);
    pass_time(&world);
    assert!(count(&world) > before + 8200, "{}", count(&world));
}
