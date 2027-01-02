//! Where objects come to lie.

use crate::support::{dim, dim2, px, World};
use placewright_core::Value;

fn v2(x: f32, y: f32) -> Value {
    Value::Vector2([x, y])
}

#[test]
fn scale_offset_and_anchor_place_an_object_in_its_parent() {
    let mut w = World::new();
    let outer = w.put(
        w.screen,
        "Frame",
        &[
            ("Size", dim2(0.5, 100, 0.5, 0)),
            ("Position", dim2(1.0, 0, 1.0, -10)),
            ("AnchorPoint", v2(1.0, 1.0)),
        ],
    );
    let inner = w.put(
        outer,
        "Frame",
        &[
            ("Size", px(50, 20)),
            ("Position", dim2(0.5, 0, 0.5, 0)),
            ("AnchorPoint", v2(0.5, 0.5)),
        ],
    );
    assert_eq!(w.lies(outer), [300.0, 290.0, 500.0, 300.0]);
    assert_eq!(w.lies(inner), [525.0, 430.0, 50.0, 20.0]);
    // Only what is in it moves with it.
    w.set(outer, "Position", dim2(1.0, 0, 1.0, 0));
    assert_eq!(w.lies(inner), [525.0, 440.0, 50.0, 20.0]);
}

#[test]
fn a_gui_that_ignores_the_top_bar_starts_above_it() {
    let mut w = World::new();
    w.set(w.screen, "IgnoreGuiInset", Value::Bool(true));
    let whole = w.put(w.screen, "Frame", &[("Size", dim2(1.0, 0, 1.0, 0))]);
    assert_eq!(w.lies(whole), [0.0, -58.0, 800.0, 658.0]);
}

#[test]
fn a_child_turns_about_its_turned_parent() {
    let mut w = World::new();
    let outer = w.put(
        w.screen,
        "Frame",
        &[
            ("Size", px(100, 100)),
            ("Position", px(100, 100)),
            ("Rotation", Value::Number(90.0)),
        ],
    );
    let inner = w.put(outer, "Frame", &[("Size", px(20, 20))]);
    // Its middle was up and left of the parent's and is now up and right.
    assert_eq!(w.lies(inner), [180.0, 100.0, 20.0, 20.0]);
    assert_eq!(
        w.model.get(inner, "AbsoluteRotation"),
        Ok(Value::Number(90.0))
    );
}

#[test]
fn padding_scale_and_limits_change_the_room() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(200, 100))]);
    w.put(
        outer,
        "UIPadding",
        &[("PaddingLeft", dim(0.1, 0)), ("PaddingTop", dim(0.0, 10))],
    );
    let inner = w.put(outer, "Frame", &[("Size", dim2(1.0, 0, 1.0, 0))]);
    assert_eq!(w.lies(inner), [20.0, 10.0, 180.0, 90.0]);
    w.put(inner, "UISizeConstraint", &[("MaxSize", v2(50.0, 500.0))]);
    assert_eq!(w.lies(inner), [20.0, 10.0, 50.0, 90.0]);
    let scale = w.put(outer, "UIScale", &[("Scale", Value::Number(2.0))]);
    assert_eq!(w.lies(outer), [0.0, 0.0, 400.0, 200.0]);
    assert_eq!(w.lies(inner), [40.0, 20.0, 100.0, 180.0]);
    w.model.destroy(scale).unwrap();
    assert_eq!(w.lies(outer), [0.0, 0.0, 200.0, 100.0]);
}

#[test]
fn an_aspect_ratio_fits_in_the_size() {
    let mut w = World::new();
    let frame = w.put(w.screen, "Frame", &[("Size", px(200, 50))]);
    let ratio = w.put(
        frame,
        "UIAspectRatioConstraint",
        &[("AspectRatio", Value::Number(2.0))],
    );
    assert_eq!(w.lies(frame), [0.0, 0.0, 100.0, 50.0]);
    let value = w.item("AspectType", 1);
    w.set(ratio, "AspectType", value);
    assert_eq!(w.lies(frame), [0.0, 0.0, 200.0, 100.0]);
}

#[test]
fn a_list_puts_its_items_one_after_another() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(300, 200))]);
    let list = w.put(outer, "UIListLayout", &[("Padding", dim(0.0, 5))]);
    let order = w.item("SortOrder", 2);
    w.set(list, "SortOrder", order);
    let mut items = Vec::new();
    for order in [3, 1, 2] {
        items.push(w.put(
            outer,
            "Frame",
            &[("Size", px(40, 30)), ("LayoutOrder", Value::Int(order))],
        ));
    }
    assert_eq!(w.lies(items[1]), [0.0, 0.0, 40.0, 30.0]);
    assert_eq!(w.lies(items[2]), [0.0, 35.0, 40.0, 30.0]);
    assert_eq!(w.lies(items[0]), [0.0, 70.0, 40.0, 30.0]);
    assert_eq!(w.pair(list, "AbsoluteContentSize"), [40.0, 100.0]);
    // One that is hidden takes no room.
    w.set(items[1], "Visible", Value::Bool(false));
    assert_eq!(w.lies(items[2])[1], 0.0);
    // Along the other way, from the end, in the middle.
    for (name, of, number) in [
        ("FillDirection", "FillDirection", 0),
        ("HorizontalAlignment", "HorizontalAlignment", 2),
        ("VerticalAlignment", "VerticalAlignment", 0),
    ] {
        let value = w.item(of, number);
        w.set(list, name, value);
    }
    assert_eq!(w.lies(items[2]), [215.0, 85.0, 40.0, 30.0]);
    assert_eq!(w.lies(items[0]), [260.0, 85.0, 40.0, 30.0]);
}

#[test]
fn a_list_wraps_spreads_and_grows() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(100, 100))]);
    let list = w.put(outer, "UIListLayout", &[("Wraps", Value::Bool(true))]);
    let across = w.item("FillDirection", 0);
    w.set(list, "FillDirection", across);
    let items: Vec<_> = (0..3)
        .map(|_| w.put(outer, "Frame", &[("Size", px(40, 20))]))
        .collect();
    assert_eq!(w.lies(items[1]), [40.0, 0.0, 40.0, 20.0]);
    assert_eq!(w.lies(items[2]), [0.0, 20.0, 40.0, 20.0]);
    let between = w.item("UIFlexAlignment", 3);
    w.set(list, "HorizontalFlex", between);
    assert_eq!(w.lies(items[1])[0], 60.0);
    let none = w.item("UIFlexAlignment", 0);
    w.set(list, "HorizontalFlex", none);
    let grow = w.item("UIFlexMode", 1);
    w.put(items[1], "UIFlexItem", &[("FlexMode", grow)]);
    assert_eq!(w.lies(items[1]), [40.0, 0.0, 60.0, 20.0]);
}

#[test]
fn a_grid_fills_cells() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(100, 200))]);
    let grid = w.put(
        outer,
        "UIGridLayout",
        &[("CellSize", px(30, 20)), ("CellPadding", px(5, 4))],
    );
    let items: Vec<_> = (0..4).map(|_| w.put(outer, "Frame", &[])).collect();
    assert_eq!(w.lies(items[2]), [70.0, 0.0, 30.0, 20.0]);
    assert_eq!(w.lies(items[3]), [0.0, 24.0, 30.0, 20.0]);
    assert_eq!(w.pair(grid, "AbsoluteContentSize"), [100.0, 44.0]);
    assert_eq!(w.pair(grid, "AbsoluteCellCount"), [3.0, 2.0]);
    w.set(grid, "FillDirectionMaxCells", Value::Int(2));
    assert_eq!(w.lies(items[2]), [0.0, 24.0, 30.0, 20.0]);
    let corner = w.item("StartCorner", 1);
    w.set(grid, "StartCorner", corner);
    assert_eq!(w.lies(items[0]), [35.0, 0.0, 30.0, 20.0]);
}

#[test]
fn a_table_lines_its_cells_up() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(300, 200))]);
    w.put(outer, "UITableLayout", &[("Padding", px(2, 3))]);
    let mut cells = Vec::new();
    for sizes in [[(50, 20), (30, 10)], [(20, 10), (60, 40)]] {
        let row = w.put(outer, "Frame", &[]);
        for (x, y) in sizes {
            cells.push(w.put(row, "Frame", &[("Size", px(x, y))]));
        }
    }
    assert_eq!(w.lies(cells[0]), [0.0, 0.0, 50.0, 20.0]);
    assert_eq!(w.lies(cells[1]), [52.0, 0.0, 60.0, 20.0]);
    assert_eq!(w.lies(cells[3]), [52.0, 23.0, 60.0, 40.0]);
}

#[test]
fn automatic_size_grows_round_what_is_inside() {
    let mut w = World::new();
    let both = w.item("AutomaticSize", 3);
    let outer = w.put(
        w.screen,
        "Frame",
        &[("Size", px(0, 0)), ("AutomaticSize", both)],
    );
    w.put(outer, "UIListLayout", &[("Padding", dim(0.0, 10))]);
    w.put(
        outer,
        "UIPadding",
        &[("PaddingLeft", dim(0.0, 5)), ("PaddingBottom", dim(0.0, 7))],
    );
    let first = w.put(outer, "Frame", &[("Size", px(40, 30))]);
    w.put(outer, "Frame", &[("Size", px(80, 30))]);
    assert_eq!(w.lies(outer), [0.0, 0.0, 85.0, 77.0]);
    w.set(first, "Size", px(100, 50));
    assert_eq!(w.lies(outer), [0.0, 0.0, 105.0, 97.0]);
}

#[test]
fn automatic_height_follows_wrapped_words() {
    let mut w = World::new();
    let down = w.item("AutomaticSize", 2);
    let label = w.put(
        w.screen,
        "TextLabel",
        &[
            ("Size", px(100, 0)),
            ("AutomaticSize", down),
            ("TextWrapped", Value::Bool(true)),
            ("TextSize", Value::Number(20.0)),
            ("Font", Value::enum_item("Font", 1)),
            ("Text", Value::string("short")),
        ],
    );
    let one = w.lies(label)[3];
    assert!((20.0..30.0).contains(&one), "{one}");
    w.set(
        label,
        "Text",
        Value::string("several words that need more than a line"),
    );
    let more = w.lies(label)[3];
    assert!(more > one * 2.5, "{more}");
    assert_eq!(w.model.get(label, "TextFits"), Ok(Value::Bool(true)));
    assert!(w.pair(label, "TextBounds")[0] <= 100.0);
}

#[test]
fn clipping_narrows_as_it_goes_in_and_a_turned_frame_clips_nothing() {
    let mut w = World::new();
    let clips = [("ClipsDescendants", Value::Bool(true))];
    let outer = w.put(w.screen, "Frame", &clips);
    w.set(outer, "Size", px(100, 100));
    let inner = w.put(outer, "Frame", &clips);
    w.set(inner, "Size", px(100, 100));
    w.set(inner, "Position", px(60, 0));
    let leaf = w.put(inner, "Frame", &[("Size", px(300, 300))]);
    w.refresh();
    let clip_of = |w: &mut World, id| {
        let layer = w.gui.layers()[0].index;
        let steps = w.gui.steps(layer);
        let find = steps.iter().find_map(|step| match step {
            placewright_gui::Step::Object(index) => {
                let look = w.gui.look(*index)?;
                let at = w.pair(id, "AbsolutePosition");
                let size = w.pair(id, "AbsoluteSize");
                (look.place.position == at && look.place.size == size).then_some(look.place.clip)
            }
            _ => None,
        });
        find.unwrap()
    };
    assert_eq!(clip_of(&mut w, leaf), [60.0, 0.0, 100.0, 100.0]);
    w.set(inner, "Rotation", Value::Number(10.0));
    w.refresh();
    assert_eq!(clip_of(&mut w, leaf), [0.0, 0.0, 100.0, 100.0]);
}

#[test]
fn a_canvas_scrolls_within_its_reach_and_grows_with_its_items() {
    let mut w = World::new();
    let down = w.item("AutomaticSize", 2);
    let frame = w.put(
        w.screen,
        "ScrollingFrame",
        &[
            ("Size", px(100, 100)),
            ("CanvasSize", px(0, 0)),
            ("AutomaticCanvasSize", down),
        ],
    );
    w.put(frame, "UIListLayout", &[]);
    let items: Vec<_> = (0..5)
        .map(|_| w.put(frame, "Frame", &[("Size", px(50, 60))]))
        .collect();
    w.refresh();
    assert_eq!(w.pair(frame, "AbsoluteCanvasSize"), [0.0, 300.0]);
    w.set(frame, "CanvasPosition", v2(0.0, 1000.0));
    assert_eq!(w.lies(items[0]), [0.0, -200.0, 50.0, 60.0]);
    assert_eq!(w.pair(frame, "CanvasPosition"), [0.0, 200.0]);
}

#[test]
fn pages_slide_and_stop() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(100, 50))]);
    let layout = w.put(outer, "UIPageLayout", &[("TweenTime", Value::Number(1.0))]);
    let pages: Vec<_> = (0..2)
        .map(|_| w.put(outer, "Frame", &[("Size", dim2(1.0, 0, 1.0, 0))]))
        .collect();
    let left = w.item("HorizontalAlignment", 1);
    w.set(layout, "HorizontalAlignment", left);
    assert_eq!(w.lies(pages[1])[0], 100.0);
    let fires = w
        .gui
        .turn_page(&mut w.model, layout, placewright_gui::Turn::Next);
    assert_eq!(
        w.told(&fires),
        ["UIPageLayout.PageLeave", "UIPageLayout.PageEnter"]
    );
    assert!(w.gui.advance(0.25).is_empty());
    let part = w.lies(pages[1])[0];
    assert!(part > 0.0 && part < 100.0, "{part}");
    let fires = w.gui.advance(1.0);
    assert_eq!(w.told(&fires), ["UIPageLayout.Stopped"]);
    assert_eq!(w.lies(pages[1])[0], 0.0);
}

/// The numbers of this test and of those after it are what Studio made of the same objects.
#[test]
fn a_negative_size_extends_the_opposite_way_from_its_position() {
    let mut w = World::new();
    let outer = w.put(
        w.screen,
        "Frame",
        &[("Position", px(10, 20)), ("Size", px(200, 100))],
    );
    let top_right = w.put(
        outer,
        "ImageLabel",
        &[("Position", dim2(1.0, 0, 0.0, 0)), ("Size", px(-20, 20))],
    );
    let bottom_left = w.put(
        outer,
        "ImageLabel",
        &[("Position", dim2(0.0, 0, 1.0, 0)), ("Size", px(20, -20))],
    );
    let bottom_right = w.put(
        outer,
        "ImageLabel",
        &[("Position", dim2(1.0, 0, 1.0, 0)), ("Size", px(-20, -20))],
    );
    let anchored = w.put(
        outer,
        "Frame",
        &[
            ("Position", px(100, 50)),
            ("Size", px(-40, -20)),
            ("AnchorPoint", v2(0.5, 1.0)),
        ],
    );
    assert_eq!(w.lies(top_right), [210.0, 20.0, -20.0, 20.0]);
    assert_eq!(w.lies(bottom_left), [10.0, 120.0, 20.0, -20.0]);
    assert_eq!(w.lies(bottom_right), [210.0, 120.0, -20.0, -20.0]);
    assert_eq!(w.lies(anchored), [130.0, 90.0, -40.0, -20.0]);
}

#[test]
fn a_negative_parent_scales_its_children_in_its_own_box() {
    let mut w = World::new();
    let frame = w.put(w.screen, "Frame", &[("Size", px(200, 20))]);
    let relative_yy = w.item("SizeConstraint", 2);

    // Right-aligned text container: negative width from the right edge, glyphs laid out inside.
    let right = w.put(
        frame,
        "Frame",
        &[
            ("SizeConstraint", relative_yy.clone()),
            ("Position", dim2(1.0, 0, 0.0, 0)),
            ("Size", dim2(-4.0, 0, 1.0, 0)),
        ],
    );
    let right_a = w.put(
        right,
        "ImageLabel",
        &[
            ("Position", dim2(0.0, 0, 0.0, 0)),
            ("Size", dim2(0.375, 0, 1.0, 0)),
        ],
    );
    let right_b = w.put(
        right,
        "ImageLabel",
        &[
            ("Position", dim2(0.375, 0, 0.0, 0)),
            ("Size", dim2(0.625, 0, 1.0, 0)),
        ],
    );
    assert_eq!(w.lies(right), [200.0, 0.0, -80.0, 20.0]);
    assert_eq!(w.lies(right_a), [120.0, 0.0, 30.0, 20.0]);
    assert_eq!(w.lies(right_b), [150.0, 0.0, 50.0, 20.0]);

    // Centered text: parent of width -w/2 at x=0.5, child of scale 2, glyphs inside.
    let half = w.put(
        frame,
        "Frame",
        &[
            ("SizeConstraint", relative_yy),
            ("Position", dim2(0.5, 0, 0.0, 0)),
            ("Size", dim2(-2.0, 0, 1.0, 0)),
        ],
    );
    let full = w.put(half, "Frame", &[("Size", dim2(2.0, 0, 1.0, 0))]);
    let center_a = w.put(
        full,
        "ImageLabel",
        &[
            ("Position", dim2(0.0, 0, 0.0, 0)),
            ("Size", dim2(0.375, 0, 1.0, 0)),
        ],
    );
    let center_b = w.put(
        full,
        "ImageLabel",
        &[
            ("Position", dim2(0.375, 0, 0.0, 0)),
            ("Size", dim2(0.625, 0, 1.0, 0)),
        ],
    );
    assert_eq!(w.lies(half), [100.0, 0.0, -40.0, 20.0]);
    assert_eq!(w.lies(full), [60.0, 0.0, 80.0, 20.0]);
    assert_eq!(w.lies(center_a), [60.0, 0.0, 30.0, 20.0]);
    assert_eq!(w.lies(center_b), [90.0, 0.0, 50.0, 20.0]);
}

#[test]
fn a_negative_remainder_past_the_parent_extends_back() {
    let mut w = World::new();
    let outer = w.put(w.screen, "Frame", &[("Size", px(80, 40))]);
    let inner = w.put(
        outer,
        "Frame",
        &[("Position", px(0, 0)), ("Size", dim2(1.0, -100, 0.0, 20))],
    );
    assert_eq!(w.lies(inner), [0.0, 0.0, -20.0, 20.0]);
}

#[test]
fn a_negative_size_takes_from_a_list() {
    // `HorizontalAlignment` left, centre and right, and where each item starts across.
    for (align, across) in [
        (1, [0.0, 0.0, 0.0, 0.0]),
        (0, [75.0, 130.0, 75.0, 75.0]),
        (2, [150.0, 260.0, 150.0, 150.0]),
    ] {
        let mut w = World::new();
        let host = w.put(w.screen, "Frame", &[("Size", px(200, 100))]);
        let align = w.item("HorizontalAlignment", align);
        let list = [("HorizontalAlignment", align), ("Padding", dim(0.0, 4))];
        w.put(host, "UIListLayout", &list);
        let sizes = [(50, 20), (-60, 20), (50, -10), (50, 20)];
        let items = sizes.map(|(x, y)| w.put(host, "Frame", &[("Size", px(x, y))]));
        let down = [0.0, 24.0, 48.0, 42.0];
        for (at, item) in items.into_iter().enumerate() {
            let size = [sizes[at].0 as f32, sizes[at].1 as f32];
            assert_eq!(w.lies(item), [across[at], down[at], size[0], size[1]]);
        }
    }
}

#[test]
fn limits_and_ratios_of_a_negative_size() {
    let limit = |least: [f32; 2], most: [f32; 2]| {
        let props = vec![
            ("MinSize", v2(least[0], least[1])),
            ("MaxSize", v2(most[0], most[1])),
        ];
        ("UISizeConstraint", props)
    };
    let ratio = |ratio: f64, with_parent: u32, by_height: u32| {
        let props = vec![
            ("AspectRatio", Value::Number(ratio)),
            ("AspectType", Value::enum_item("AspectType", with_parent)),
            ("DominantAxis", Value::enum_item("DominantAxis", by_height)),
        ];
        ("UIAspectRatioConstraint", props)
    };
    let far = [f32::INFINITY; 2];
    let scale = ("UIScale", vec![("Scale", Value::Number(2.0))]);
    for (size, (class, props), wanted) in [
        ((-40, -20), limit([0.0; 2], far), [0.0, 0.0]),
        ((-40, -20), limit([50.0, 5.0], far), [50.0, 5.0]),
        ((-40, 20), limit([0.0; 2], [10.0; 2]), [0.0, 10.0]),
        ((-40, -20), ratio(1.0, 0, 0), [-20.0, -20.0]),
        ((-40, 30), ratio(2.0, 0, 0), [-40.0, -20.0]),
        ((40, -30), ratio(2.0, 0, 0), [40.0, 20.0]),
        ((-40, 10), ratio(2.0, 0, 0), [20.0, 10.0]),
        ((40, -10), ratio(2.0, 0, 0), [-20.0, -10.0]),
        ((-40, 30), ratio(2.0, 1, 0), [-40.0, -20.0]),
        ((40, -30), ratio(2.0, 1, 1), [-60.0, -30.0]),
        ((-300, 30), ratio(2.0, 1, 0), [200.0, 100.0]),
        ((-40, -20), scale, [-80.0, -40.0]),
    ] {
        let mut w = World::new();
        let host = w.put(w.screen, "Frame", &[("Size", px(200, 100))]);
        let props_of = [("Position", px(100, 50)), ("Size", px(size.0, size.1))];
        let object = w.put(host, "Frame", &props_of);
        w.put(object, class, &props);
        let found = w.lies(object);
        assert_eq!(
            found,
            [100.0, 50.0, wanted[0], wanted[1]],
            "{class} {size:?}"
        );
    }
}

#[test]
fn what_is_in_a_negative_size_lies_in_its_box() {
    let mut w = World::new();
    let host = w.put(w.screen, "Frame", &[("Size", px(200, 100))]);
    let props = [("Position", px(150, 80)), ("Size", px(-100, -60))];
    let padded = w.put(host, "Frame", &props);
    let edges = [("PaddingLeft", dim(0.0, 5)), ("PaddingTop", dim(0.1, 0))];
    w.put(padded, "UIPadding", &edges);
    let right = w.item("HorizontalAlignment", 2);
    w.put(padded, "UIListLayout", &[("HorizontalAlignment", right)]);
    let first = w.put(padded, "Frame", &[("Size", px(20, 10))]);
    let half = w.put(padded, "Frame", &[("Size", dim2(0.5, 0, 0.0, 10))]);
    assert_eq!(w.lies(first), [130.0, 26.0, 20.0, 10.0]);
    assert_eq!(w.lies(half), [102.5, 36.0, 47.5, 10.0]);

    let turned = w.put(
        host,
        "Frame",
        &[
            ("Position", px(100, 50)),
            ("Size", px(-40, -20)),
            ("Rotation", Value::Number(90.0)),
        ],
    );
    let inside = w.put(turned, "Frame", &[("Size", px(10, 10))]);
    assert_eq!(w.lies(turned), [100.0, 50.0, -40.0, -20.0]);
    assert_eq!(w.lies(inside), [80.0, 20.0, 10.0, 10.0]);
}

/// An editor, in which nobody plays, shows the interfaces a place is saved with.
#[test]
fn a_saved_places_interfaces_are_laid_out_with_no_player() {
    let mut w = World::new();
    let starter = w.model.create_service("StarterGui").unwrap();
    w.model.set_parent(w.screen, Some(starter)).unwrap();
    let frame = w.put(w.screen, "Frame", &[("Size", px(50, 20))]);
    let mut gui = placewright_gui::Gui::default();
    assert!(!gui.is_attached());
    gui.attach_saved(&mut w.model);
    assert!(gui.is_attached());
    gui.refresh(&mut w.model, &w.view);
    let size = w.model.get(frame, "AbsoluteSize").unwrap();
    assert_eq!(size, v2(50.0, 20.0));
    // What is changed later is laid out again.
    w.set(frame, "Size", px(70, 20));
    gui.refresh(&mut w.model, &w.view);
    let size = w.model.get(frame, "AbsoluteSize").unwrap();
    assert_eq!(size, v2(70.0, 20.0));
}
