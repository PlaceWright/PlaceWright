//! What `RunService` calls at a fixed rate, and its members of prediction.

mod support;

use support::World;

#[test]
fn a_bound_function_is_called_at_its_rate_in_order_until_it_is_disconnected() {
    let world = World::real();
    world.printed(
        r#"
        _G.calls, _G.order = {}, {}
        local RunService = game:GetService("RunService")
        local function count(name, rate, priority)
            return RunService:BindToSimulation(function(dt)
                _G.calls[name] = (_G.calls[name] or 0) + 1
                _G.dt = dt
                table.insert(_G.order, name)
            end, rate, priority)
        end
        _G.usual = count("usual")
        count("ten", Enum.StepFrequency.Hz10, 1)
        count("one", Enum.StepFrequency.Hz1)
        RunService:BindToAnimation(function() table.insert(_G.order, "animation") end)
        assert(typeof(_G.usual) == "RBXScriptConnection" and _G.usual.Connected)
        "#,
    );
    world.steps(6);
    world.printed(
        r#"
        assert(_G.calls.usual == 6 and _G.calls.ten == 1 and _G.calls.one == nil)
        local ten = table.find(_G.order, "ten")
        assert(_G.order[ten - 1] == "animation" and _G.order[ten + 1] == "usual")
        _G.usual:Disconnect()
        assert(not _G.usual.Connected)
        "#,
    );
    world.steps(54);
    world.printed("assert(_G.calls.usual == 6 and _G.calls.ten == 10 and _G.calls.one == 1)");
}

#[test]
fn a_function_goes_with_its_script() {
    let world = World::real();
    let scripts = world.service("ServerScriptService");
    world.add_script(
        "Script",
        "Brief",
        scripts,
        "_G.calls = 0
        game:GetService('RunService'):BindToSimulation(function() _G.calls += 1 end)
        task.wait(0.1)
        script:Destroy()",
    );
    world.runtime.start_scripts();
    world.steps(30);
    let calls = world.printed("print(_G.calls)");
    world.steps(10);
    assert_eq!(world.printed("print(_G.calls)"), calls);
}

#[test]
fn only_a_script_of_an_actor_binds_in_parallel() {
    let world = World::real();
    let scripts = world.service("ServerScriptService");
    let actor = world.model.borrow_mut().create("Actor").unwrap();
    let mut model = world.model.borrow_mut();
    model.set_parent(actor, Some(scripts)).unwrap();
    drop(model);
    let source = "_G[script.Name] = pcall(function()
        game:GetService('RunService'):BindToSimulationParallel(function() _G.ran = true end)
    end)";
    world.add_script("Script", "Within", actor, source);
    world.add_script("Script", "Without", scripts, source);
    world.runtime.start_scripts();
    world.steps(3);
    let said = world.printed("print(_G.Within, _G.Without, _G.ran)");
    assert_eq!(said, ["true false true"]);
}

#[test]
fn nothing_is_predicted() {
    let world = World::real();
    world.printed(
        r#"
        local RunService = game:GetService("RunService")
        assert(RunService:GetPredictionStatus(workspace) == Enum.PredictionStatus.None)
        RunService:SetPredictionMode(workspace, Enum.PredictionMode.On)
        assert(not pcall(RunService.SetPredictionMode, RunService, workspace, 5))
        assert(not pcall(RunService.GetPredictionStatus, RunService))
        assert(typeof(RunService.Rollback) == "RBXScriptSignal")
        assert(typeof(RunService.Misprediction) == "RBXScriptSignal")
        "#,
    );
}
