//! Where objects come to lie.

mod support;

use placewright_core::Value;
use support::{dim, dim2, px, World};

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
