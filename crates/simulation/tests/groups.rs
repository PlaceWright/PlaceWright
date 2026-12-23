//! Collision groups and `NoCollisionConstraint`, as scripts set them.

mod support;

use support::passes;

#[test]
fn groups_are_registered_named_and_told_apart() {
    passes(
        r#"
        local groups = game:GetService("PhysicsService")
        check("most", groups:GetMaxCollisionGroups(), 32)
        local first = groups:GetRegisteredCollisionGroups()
        check("only the first", { #first, first[1].name, first[1].mask }, { 1, "Default", -1 })
        groups:RegisterCollisionGroup("Doors")
        groups:RegisterCollisionGroup("Players")
        check("registered", groups:IsCollisionGroupRegistered("Doors"), true)
        check("not", groups:IsCollisionGroupRegistered("Windows"), false)
        check("collide", groups:CollisionGroupsAreCollidable("Doors", "Players"), true)
        groups:CollisionGroupSetCollidable("Doors", "Players", false)
        check("either way round", groups:CollisionGroupsAreCollidable("Players", "Doors"), false)
        groups:RenameCollisionGroup("Doors", "Gates")
        check("renamed", groups:CollisionGroupsAreCollidable("Players", "Gates"), false)
        check("twice", pcall(groups.RegisterCollisionGroup, groups, "Gates"), false)
        check("unknown", pcall(groups.CollisionGroupSetCollidable, groups, "Gates", "Windows", true), false)
        check("the first stays", pcall(groups.UnregisterCollisionGroup, groups, "Default"), false)
        groups:UnregisterCollisionGroup("Gates")
        check("gone", groups:IsCollisionGroupRegistered("Gates"), false)

        -- The calls by number that games still make.
        local number = groups:CreateCollisionGroup("Older")
        check("number", groups:GetCollisionGroupId("Older"), number)
        check("name", groups:GetCollisionGroupName(number), "Older")
        local one = part { Anchored = true }
        groups:SetPartCollisionGroup(one, "Older")
        check("part's", one.CollisionGroup, "Older")
        check("part's number", one.CollisionGroupId, number)
        check("holds", groups:CollisionGroupContainsPart("Older", one), true)
        groups:RemoveCollisionGroup("Older")
        for n = 1, 30 do groups:RegisterCollisionGroup("G" .. n) end
        check("full", pcall(groups.RegisterCollisionGroup, groups, "One more"), false)
        print("done")
        "#,
        0,
    );
}

#[test]
fn parts_of_groups_that_do_not_collide_fall_through_each_other() {
    passes(
        r#"
        local groups = game:GetService("PhysicsService")
        groups:RegisterCollisionGroup("Shelves")
        groups:RegisterCollisionGroup("Rain")
        groups:CollisionGroupSetCollidable("Shelves", "Rain", false)
        local shelf = part { Anchored = true, Position = Vector3.new(0, 10, 0), Size = Vector3.new(20, 1, 20), CollisionGroup = "Shelves" }
        local through = part { Position = Vector3.new(-6, 15, 0), CollisionGroup = "Rain" }
        local kept = part { Position = Vector3.new(0, 15, 0) }
        local passing = part { Position = Vector3.new(6, 15, 0) }
        local apart = Instance.new("NoCollisionConstraint")
        apart.Part0, apart.Part1 = passing, shelf
        apart.Parent = passing
        check("says so", { through:CanCollideWith(shelf), kept:CanCollideWith(shelf), passing:CanCollideWith(shelf) }, { false, true, false })
        check("constraints", passing:GetNoCollisionConstraints(), { apart })
        task.wait(2)
        near("through", through.Position.Y, 2, 0.05)
        near("kept", kept.Position.Y, 12.5, 0.05)
        near("passing", passing.Position.Y, 2, 0.05)
        -- A change counts for parts already there.
        groups:CollisionGroupSetCollidable("Shelves", "Default", false)
        task.wait(1.5)
        near("no longer kept", kept.Position.Y, 2, 0.05)
        print("done")
        "#,
        260,
    );
}
