//! `Debris`, besides what `instance_methods.rs` tests.

use super::{check, world};

#[test]
fn debris_takes_nothing_and_refuses_what_is_no_instance() {
    check(
        &world(),
        r#"
        local debris = game:GetService("Debris")
        assert(debris.MaxItems == 1000)
        debris:AddItem(nil)
        debris:SetLegacyMaxItems(true)
        fails("Unable to cast value to Object", function() debris:AddItem(5) end)
        fails("to float", function() debris:AddItem(workspace, "soon") end)
        local part = Instance.new("Part", workspace)
        debris:addItem(part, 0)
        task.wait()
        assert(part.Parent == nil)
        "#,
    );
}

#[test]
fn what_debris_was_given_goes_though_its_script_is_gone() {
    let world = world();
    let scripts = world.service("ServerScriptService");
    let script = world.add_script(
        "Script",
        "Brief",
        scripts,
        "local part = Instance.new('Part', workspace)
        part.Name = 'Left'
        game:GetService('Debris'):AddItem(part, 0.2)
        script:Destroy()",
    );
    world.runtime.start_scripts();
    let left = || world.printed("print(workspace:FindFirstChild('Left'))");
    assert_eq!(left(), ["Left"]);
    assert_eq!(world.model.borrow().parent(script).ok().flatten(), None);
    world.steps(13);
    assert_eq!(left(), ["nil"]);
}
