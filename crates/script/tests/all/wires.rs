//! The methods of a `WireframeHandleAdornment`.

mod support;

use placewright_core::adorn::WireShape;
use support::World;

#[test]
fn a_wireframe_holds_what_is_drawn_into_it_until_it_is_cleared() {
    let world = World::real();
    world.runtime.run_source(
        "test",
        r#"
        local wire = Instance.new("WireframeHandleAdornment", workspace)
        local v = Vector3.new
        wire.Color3 = Color3.new(1, 0, 0)
        wire.Thickness = 3
        wire:AddLine(v(0, 0, 0), v(1, 0, 0))
        wire.Color3 = Color3.new(0, 1, 0)
        wire:AddLines({v(0, 0, 0), v(2, 0, 0), v(3, 0, 0), v(4, 0, 0), v(5, 0, 0)})
        wire:AddPath({v(0, 0, 0), v(0, 1, 0), v(0, 2, 0)}, true)
        wire:AddText(v(0, 5, 0), "here")
        wire:AddText(v(0, 5, 0), "there", 30)
        print(pcall(function() wire:AddLine(v(0, 0, 0)) end))
        print(pcall(function() workspace:AddLine(v(0, 0, 0), v(0, 0, 0)) end))
        _G.wire = wire
        "#,
    );
    let printed: Vec<String> = world
        .output
        .take()
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    assert!(
        printed.iter().all(|line| line.starts_with("false")),
        "{printed:?}"
    );
    assert_eq!(printed.len(), 2);
    {
        let wires = world.runtime.wires();
        let marks = wires.values().next().unwrap();
        assert_eq!(marks.len(), 1 + 2 + 3 + 2);
        assert_eq!((marks[0].color, marks[0].thickness), ([1.0, 0.0, 0.0], 3.0));
        assert_eq!(marks[1].color, [0.0, 1.0, 0.0]);
        let back = WireShape::Line {
            from: [0.0, 2.0, 0.0],
            to: [0.0; 3],
        };
        assert_eq!(marks[5].shape, back);
        let label = |text: &str, size| WireShape::Text {
            at: [0.0, 5.0, 0.0],
            text: text.into(),
            size,
        };
        assert_eq!(marks[6].shape, label("here", 12.0));
        assert_eq!(marks[7].shape, label("there", 30.0));
    }
    world.runtime.run_source("test", "_G.wire:Clear()");
    assert!(world.runtime.wires().is_empty());
}
