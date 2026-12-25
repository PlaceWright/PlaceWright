//! Attributes: setting, reading, their signals, and the ones that come with a place or
//! from the server.

mod support;

use placewright_classdata::opaque;
use placewright_core::Value;
use rbx_types::{Attributes, BinaryString, Variant};
use support::World;

const PART: &str = "local part = workspace:FindFirstChild('P') or Instance.new('Part', workspace)
    part.Name = 'P' ";

#[test]
fn every_type_comes_back_as_it_was_set() {
    let world = World::real();
    let printed = world.printed(&format!(
        "{PART}
        local all = {{
            'text', '', '\\255\\0', true, false, 0.1, Vector2.new(1, 2), Vector3.new(1, 2, 3),
            Color3.new(1, 0, 0.5), UDim.new(1, 2), UDim2.new(1, 2, 3, 4), Rect.new(1, 2, 3, 4),
            NumberRange.new(1, 2), CFrame.new(1, 2, 3) * CFrame.Angles(1, 2, 3),
            NumberSequence.new(1, 2), ColorSequence.new(Color3.new(1, 1, 1)),
            Font.fromName('Jura', Enum.FontWeight.Bold, Enum.FontStyle.Italic),
            BrickColor.new('Bright red'), Enum.Material.Wood,
        }}
        for i, value in all do
            part:SetAttribute('A', value)
            local back = part:GetAttribute('A')
            if back ~= value or typeof(back) ~= typeof(value) then print(i, back, value) end
        end
        part:SetAttribute('A', nil)
        print(part:GetAttribute('A'), part:GetAttribute('Never'), next(part:GetAttributes()))"
    ));
    assert_eq!(printed, ["nil nil nil"]);
}

#[test]
fn get_attributes_is_a_dictionary() {
    let world = World::real();
    let printed = world.printed(&format!(
        "{PART} part:SetAttribute('A', 1) part:SetAttribute('a.b-c/d_e', 'x')
        local all = part:GetAttributes() print(all.A, all['a.b-c/d_e'])
        all.A = 5 print(part:GetAttribute('A'))"
    ));
    assert_eq!(printed, ["1 x", "1"]);
}

#[test]
fn names_and_types_that_are_refused() {
    let set = |arguments: &str| format!("workspace:SetAttribute({arguments})");
    let long = format!("'{}', 1", "a".repeat(101));
    let characters = "Attribute names can only contain letters, digits, periods, hyphens, slashes and underscores, and cannot be empty";
    World::real().refuses(&[
        (&set("'a b', 1"), characters),
        (&set("'', 1"), characters),
        (&set("'RBXa', 1"), "Attribute names cannot start with RBX"),
        (
            &set(&long),
            "Attribute names cannot be longer than 100 characters",
        ),
        (&set("'a', {}"), "table is not a supported attribute type"),
        (
            &set("'a', workspace"),
            "Instance is not a supported attribute type",
        ),
    ]);
}

#[test]
fn the_signals_fire_for_a_change_and_only_then() {
    let world = World::real();
    let printed = world.printed(&format!(
        "{PART}
        part.AttributeChanged:Connect(function(name) print('any', name) end)
        part:GetAttributeChangedSignal('A'):Connect(function(...) print('A', select('#', ...)) end)
        part.Changed:Connect(function(name) print('Changed', name) end)
        part:SetAttribute('A', 1) part:SetAttribute('A', 1)
        part:SetAttribute('B', 1) part:SetAttribute('A', nil) part:SetAttribute('A', nil)"
    ));
    assert_eq!(printed, ["any A", "A 0", "any B", "any A", "A 0"]);
}

/// Attributes that arrive with the tree itself, as a place file's and a server's do.
#[test]
fn attributes_set_by_the_host() {
    let world = World::real();
    let workspace = world.service("Workspace");
    let arrive = |attributes: Attributes| {
        let value = opaque(&Variant::Attributes(attributes));
        let mut model = world.model.borrow_mut();
        model.set_unchecked(workspace, "Attributes", value).unwrap();
        drop(model);
        world.runtime.deliver();
    };
    let text = Variant::BinaryString(BinaryString::from(&b"hi"[..]));
    let first = Attributes::new()
        .with("Text", text)
        .with("N", Variant::Float32(2.0));
    arrive(first.clone());
    let printed = world.printed(
        "print(workspace:GetAttribute('Text'), workspace:GetAttribute('N'))
        workspace.AttributeChanged:Connect(function(name) print(name) end)
        workspace:GetAttributeChangedSignal('N'):Connect(function() print('N alone') end)",
    );
    assert_eq!(printed, ["hi 2"]);
    world.clear();
    let mut second = first;
    second.insert("N".to_owned(), Variant::Float64(3.0));
    second.remove("Text");
    arrive(second);
    assert_eq!(world.lines(), ["N", "N alone", "Text"]);
    assert!(matches!(
        world.model.borrow().get(workspace, "Attributes"),
        Ok(Value::Other(_))
    ));
}

#[test]
fn a_tween_info_and_a_point_of_a_path_are_attributes_too() {
    let world = World::real();
    let printed = world.printed(&format!(
        "{PART}
        part.AttributeChanged:Connect(function(name) print('any', name) end)
        part:GetAttributeChangedSignal('T'):Connect(function() print('one') end)
        local info = TweenInfo.new(2, Enum.EasingStyle.Sine, Enum.EasingDirection.In, 3, true, 0.5)
        part:SetAttribute('T', info)
        part:SetAttribute('T', info)
        part:SetAttribute('P', Path2DControlPoint.new(UDim2.new(0, 1, 0, 2)))
        part:SetAttribute('N', 1)
        local back = part:GetAttribute('T')
        print(back.Time, back.EasingStyle, back.EasingDirection, back.RepeatCount, back.Reverses, back.DelayTime)
        print(part:GetAttribute('P').Position)
        local count = 0
        for name in part:GetAttributes() do count += 1 end
        print(count, part:Clone():GetAttribute('T') == back)
        part:SetAttribute('T', 5)
        print(part:GetAttribute('T'))
        part:SetAttribute('P', nil)
        print(part:GetAttribute('P'))
        task.wait()"
    ));
    let mut told: Vec<&str> = printed.iter().map(String::as_str).collect();
    let signals = told.split_off(7.min(told.len()));
    assert_eq!(
        told,
        [
            "2 Enum.EasingStyle.Sine Enum.EasingDirection.In 3 true 0.5",
            "{0, 1}, {0, 2}",
            "3 true",
            "5",
            "nil",
            "any T",
            "one",
        ]
    );
    assert_eq!(signals, ["any P", "any N", "any T", "one", "any P"]);
}
