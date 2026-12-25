//! Style sheets: what a rule matches, what it makes of it, and what it goes by.

mod support;

use placewright_classdata::kept::{write_kept, MORE_ATTRIBUTES};
use placewright_core::easing::EasingStyle;
use placewright_core::tween::TweenInfo;
use placewright_core::{InstanceId, Value};
use placewright_gui::{
    conditions, set_condition, set_transition, set_transitions, transitions, Step, EVERY, INSET,
};
use rbx_types::{Attributes, BinaryString, Color3, EnumItem, UDim, UDim2, Variant, Vector2};
use support::{open, px, World};

const RED: [f32; 3] = [1.0, 0.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

fn colour([r, g, b]: [f32; 3]) -> Variant {
    Variant::Color3(Color3::new(r, g, b))
}

fn token(name: &str) -> Variant {
    Variant::BinaryString(BinaryString::from(name.as_bytes()))
}

fn size(x: i32, y: i32) -> Variant {
    Variant::UDim2(UDim2::new(UDim::new(0.0, x), UDim::new(0.0, y)))
}

fn kept(values: &[(&str, Variant)]) -> Value {
    let mut all = Attributes::new();
    for (name, value) in values {
        all.insert((*name).to_owned(), value.clone());
    }
    placewright_classdata::opaque(&Variant::Attributes(all))
}

struct Styled {
    w: World,
    sheet: InstanceId,
    store: InstanceId,
}

impl Styled {
    /// A sheet in `ReplicatedStorage`, linked to the screen.
    fn new() -> Styled {
        let mut w = World::new();
        let store = w.model.create_service("ReplicatedStorage").unwrap();
        let sheet = w.put(store, "StyleSheet", &[]);
        let named = Value::Instance(Some(sheet));
        let screen = w.screen;
        w.put(screen, "StyleLink", &[("StyleSheet", named)]);
        Styled { w, sheet, store }
    }

    fn rule(&mut self, of: InstanceId, selector: &str, says: &[(&str, Variant)]) -> InstanceId {
        let rule = self.w.put(of, "StyleRule", &[]);
        self.w.set(rule, "Selector", Value::string(selector));
        self.says(rule, says);
        rule
    }

    fn says(&mut self, rule: InstanceId, says: &[(&str, Variant)]) {
        let model = &mut self.w.model;
        model.set_unchecked(rule, "Properties", kept(says)).unwrap();
    }

    fn tokens(&mut self, of: InstanceId, set: &[(&str, Variant)]) {
        let model = &mut self.w.model;
        model.set_unchecked(of, "Attributes", kept(set)).unwrap();
    }

    fn look(&mut self, id: InstanceId, name: &str) -> Value {
        self.w.refresh();
        self.w.gui.styled(&self.w.model, id, name).unwrap()
    }
}

#[test]
fn a_rule_dresses_what_it_matches_and_an_own_value_stands() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let rule = s.rule(
        sheet,
        "Frame",
        &[("BackgroundColor3", colour(RED)), ("Size", size(200, 100))],
    );
    let frame = s.w.put(screen, "Frame", &[]);
    let other = s.w.put(screen, "TextLabel", &[]);
    assert_eq!(s.look(frame, "BackgroundColor3"), Value::Color3(RED));
    assert_ne!(s.look(other, "BackgroundColor3"), Value::Color3(RED));
    assert_eq!(s.w.lies(frame), [0.0, 0.0, 200.0, 100.0]);
    // A script reads what the object itself says.
    let own = s.w.model.get(frame, "BackgroundColor3").unwrap();
    assert_ne!(own, Value::Color3(RED));
    s.w.set(frame, "Size", px(50, 40));
    assert_eq!(s.w.lies(frame), [0.0, 0.0, 50.0, 40.0]);
    // A change to the rule reaches it, and so does taking the rule away.
    s.says(rule, &[("BackgroundColor3", colour(BLUE))]);
    assert_eq!(s.look(frame, "BackgroundColor3"), Value::Color3(BLUE));
    s.w.model.destroy(rule).unwrap();
    assert_eq!(s.look(frame, "BackgroundColor3"), own);
}

#[test]
fn selectors_go_by_tag_name_state_and_what_it_is_in() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let set = |z: i32| [("ZIndex", Variant::Float64(z.into()))];
    s.rule(sheet, ".Menu > TextButton", &set(2));
    s.rule(sheet, ".Menu >> #Deep", &set(3));
    s.rule(sheet, "TextButton:Hover", &set(4));
    let menu = s.w.put(screen, "Frame", &[("Size", px(300, 300))]);
    let inside = s.w.put(menu, "TextButton", &[("Size", px(50, 50))]);
    let folder = s.w.put(menu, "Folder", &[]);
    let deep = s.w.put(folder, "Frame", &[("Name", Value::string("Deep"))]);
    let far = s.w.put(folder, "TextButton", &[("Position", px(100, 100))]);
    let z = |s: &mut Styled| [inside, deep, far].map(|id| s.look(id, "ZIndex"));
    let one = Value::Int(1);
    assert_eq!(z(&mut s), [one.clone(), one.clone(), one.clone()]);
    s.w.model.add_tag(menu, "Menu").unwrap();
    assert_eq!(z(&mut s), [Value::Int(2), Value::Int(3), one.clone()]);
    let World { model, gui, .. } = &mut s.w;
    gui.pointer_moved(model, [10.0, 10.0 + INSET], &open);
    assert_eq!(z(&mut s)[0], Value::Int(4), "the later rule wins");
    s.w.model.remove_tag(menu, "Menu").unwrap();
    assert_eq!(z(&mut s), [Value::Int(4), one.clone(), one]);
}

#[test]
fn priority_goes_before_order_and_derived_sheets_count_least() {
    let mut s = Styled::new();
    let (sheet, screen, store) = (s.sheet, s.w.screen, s.store);
    let base = s.w.put(store, "StyleSheet", &[]);
    let set = |z: i32| [("ZIndex", Variant::Float64(z.into()))];
    let strong = s.rule(base, "Frame", &set(7));
    s.rule(sheet, "Frame", &set(5));
    let frame = s.w.put(screen, "Frame", &[]);
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(5));
    let from = Value::Instance(Some(base));
    s.w.put(sheet, "StyleDerive", &[("StyleSheet", from)]);
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(5));
    s.w.set(strong, "Priority", Value::Int(1));
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(7));
}

#[test]
fn a_token_is_worth_what_the_theme_says() {
    let mut s = Styled::new();
    let (sheet, screen, store) = (s.sheet, s.w.screen, s.store);
    let tokens = s.w.put(store, "StyleSheet", &[]);
    s.tokens(tokens, &[("Red", colour(RED)), ("Blue", colour(BLUE))]);
    let theme = |s: &mut Styled, back: &str| {
        let theme = s.w.put(store, "StyleSheet", &[]);
        s.tokens(theme, &[("Back", token(back))]);
        let from = Value::Instance(Some(tokens));
        s.w.put(theme, "StyleDerive", &[("StyleSheet", from)]);
        theme
    };
    let (warm, cold) = (theme(&mut s, "$Red"), theme(&mut s, "$Blue"));
    let from = Value::Instance(Some(warm));
    let derive = s.w.put(sheet, "StyleDerive", &[("StyleSheet", from)]);
    s.rule(
        sheet,
        "Frame",
        &[
            ("BackgroundColor3", token("$Back")),
            ("Size", token("$Gone")),
        ],
    );
    let frame = s.w.put(screen, "Frame", &[]);
    assert_eq!(s.look(frame, "BackgroundColor3"), Value::Color3(RED));
    s.w.set(derive, "StyleSheet", Value::Instance(Some(cold)));
    assert_eq!(s.look(frame, "BackgroundColor3"), Value::Color3(BLUE));
}

#[test]
fn a_style_gives_components_that_are_not_in_the_tree() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let rule = s.rule(sheet, "Frame", &[]);
    let gap = Variant::UDim(UDim::new(0.0, 10));
    s.rule(rule, "::UIListLayout", &[("Padding", gap.clone())]);
    s.rule(rule, "::UICorner", &[("CornerRadius", gap)]);
    let thick = |n: f64| [("Thickness", Variant::Float64(n))];
    s.rule(rule, "::UIStroke #Outer", &thick(4.0));
    s.rule(rule, "::UIStroke #Inner", &thick(2.0));
    let list = s.w.put(screen, "Frame", &[("Size", px(300, 300))]);
    let small = [("Size", px(20, 20))];
    let first = s.w.put(list, "TextLabel", &small);
    let second = s.w.put(list, "TextLabel", &small);
    assert_eq!(s.w.lies(first), [0.0, 0.0, 20.0, 20.0]);
    assert_eq!(s.w.lies(second), [0.0, 30.0, 20.0, 20.0]);
    let layer = s.w.gui.layers()[0].index;
    let steps = s.w.gui.steps(layer);
    let gui = &s.w.gui;
    let looks: Vec<_> = steps
        .iter()
        .filter_map(|step| match step {
            placewright_gui::Step::Object(index) => Some(gui.look(*index)),
            _ => None,
        })
        .flatten()
        .filter(|look| look.id == list)
        .collect();
    let parts = looks[0].parts;
    assert_eq!(parts.corners.unwrap()[0].offset, 10);
    let widths: Vec<f32> = parts
        .strokes
        .iter()
        .map(|stroke| stroke.thickness)
        .collect();
    assert_eq!(widths, [4.0, 2.0]);
}

#[test]
fn a_query_holds_by_the_size_of_what_it_is_in_and_by_the_device() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let outer = s.rule(sheet, ".Box", &[]);
    let least = Variant::Vector2(Vector2::new(400.0, 0.0));
    s.rule(outer, "::StyleQuery #Wide", &[("MinSize", least)]);
    let red = [("BackgroundColor3", colour(RED))];
    s.rule(outer, "@Wide Frame > TextButton", &red);
    s.rule(
        sheet,
        "@PreferredInputTouch TextButton",
        &[("Size", size(90, 90))],
    );
    let host = s.w.put(screen, "Frame", &[("Size", px(300, 200))]);
    s.w.model.add_tag(host, "Box").unwrap();
    let button = s.w.put(host, "TextButton", &[]);
    assert_ne!(s.look(button, "BackgroundColor3"), Value::Color3(RED));
    s.w.set(host, "Size", px(500, 200));
    // In the same refresh that made it wider.
    assert_eq!(s.look(button, "BackgroundColor3"), Value::Color3(RED));
    s.w.gui.surroundings.input = 2;
    assert_eq!(s.w.lies(button)[2..], [90.0, 90.0]);
    // One in the tree says whether it holds.
    let query = s.w.put(host, "StyleQuery", &[]);
    let most = Value::Vector2([600.0, 600.0]);
    s.w.model.set_unchecked(query, "MaxSize", most).unwrap();
    s.w.refresh();
    let holds = |s: &Styled| s.w.model.get(query, "IsActive").unwrap();
    assert_eq!(holds(&s), Value::Bool(true));
    s.w.set(host, "Size", px(700, 200));
    s.w.refresh();
    assert_eq!(holds(&s), Value::Bool(false));
}

#[test]
fn a_view_of_a_property_is_styled_as_the_property_and_a_bad_rule_says_so() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let font = Variant::EnumItem(EnumItem {
        ty: "Font".to_owned(),
        value: 26,
    });
    s.rule(sheet, "TextLabel", &[("Font", font)]);
    let wrong = s.rule(sheet, "TextLabel >", &[("Size", size(1, 1))]);
    let label =
        s.w.put(screen, "TextLabel", &[("Text", Value::string("a"))]);
    assert_eq!(s.look(label, "Font"), Value::enum_item("Font", 26));
    assert_ne!(s.w.text(wrong, "SelectorError"), "");
}

fn tween(time: f64) -> TweenInfo {
    TweenInfo {
        time,
        style: EasingStyle::Linear,
        ..TweenInfo::default()
    }
}

fn number(value: Value) -> f64 {
    match value {
        Value::Number(n) => n,
        Value::Int(n) => n as f64,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_transition_changes_a_property_over_time() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let turned = |degrees: f64| [("Rotation", Variant::Float64(degrees))];
    let rule = s.rule(sheet, "TextButton", &turned(10.0));
    s.rule(sheet, "TextButton:Hover", &turned(50.0));
    let every = Value::TweenInfo(tween(1.0));
    set_transition(&mut s.w.model, rule, EVERY, every.clone()).unwrap();
    assert_eq!(transitions(&s.w.model, rule), [(EVERY.into(), every)]);
    let button = s.w.put(screen, "TextButton", &[("Size", px(50, 50))]);
    // What a style says the first time is there at once.
    assert_eq!(number(s.look(button, "Rotation")), 10.0);
    let World { model, gui, .. } = &mut s.w;
    gui.pointer_moved(model, [10.0, 10.0 + INSET], &open);
    assert_eq!(number(s.look(button, "Rotation")), 10.0);
    s.w.gui.glide(&mut s.w.model, 0.5);
    assert_eq!(number(s.look(button, "Rotation")), 30.0);
    // Going back starts from where it is.
    let World { model, gui, .. } = &mut s.w;
    gui.pointer_moved(model, [400.0, 400.0], &open);
    assert_eq!(number(s.look(button, "Rotation")), 30.0);
    s.w.gui.glide(&mut s.w.model, 0.5);
    assert_eq!(number(s.look(button, "Rotation")), 20.0);
    s.w.gui.glide(&mut s.w.model, 0.6);
    assert_eq!(number(s.look(button, "Rotation")), 10.0);
    // A property's own comes before the default, waits its delay, and none is at once.
    let slow = TweenInfo {
        delay: 1.0,
        repeat_count: 5,
        reverses: true,
        ..tween(2.0)
    };
    set_transition(&mut s.w.model, rule, "Rotation", Value::TweenInfo(slow)).unwrap();
    s.w.refresh();
    s.says(rule, &turned(20.0));
    s.w.refresh();
    s.w.gui.glide(&mut s.w.model, 1.0);
    assert_eq!(number(s.look(button, "Rotation")), 10.0);
    s.w.gui.glide(&mut s.w.model, 1.0);
    assert_eq!(number(s.look(button, "Rotation")), 15.0);
    s.w.gui.glide(&mut s.w.model, 5.0);
    assert_eq!(number(s.look(button, "Rotation")), 20.0);
    set_transitions(&mut s.w.model, rule, &[]).unwrap();
    s.w.refresh();
    s.says(rule, &turned(0.0));
    assert_eq!(number(s.look(button, "Rotation")), 0.0);
}

#[test]
fn a_transition_may_be_a_token_and_reaches_what_a_style_makes() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    let thick = |n: f64| [("Thickness", Variant::Float64(n))];
    let rule = s.rule(sheet, "Frame::UIStroke", &thick(2.0));
    // How a sheet with such a token comes out of a file.
    let more = write_kept(&[("Quick".into(), Value::TweenInfo(tween(1.0)))]);
    let model = &mut s.w.model;
    model
        .set_unchecked(sheet, MORE_ATTRIBUTES, Value::Bytes(more.into()))
        .unwrap();
    let token = Value::string("$Quick");
    set_transition(model, rule, "Thickness", token).unwrap();
    let frame = s.w.put(screen, "Frame", &[("Size", px(50, 50))]);
    let thickness = |s: &mut Styled| {
        s.w.refresh();
        let layer = s.w.gui.layers()[0].index;
        let steps = s.w.gui.steps(layer);
        let looks = steps.iter().filter_map(|step| match step {
            Step::Object(index) => s.w.gui.look(*index),
            _ => None,
        });
        let own = looks.into_iter().find(|look| look.id == frame).unwrap();
        own.parts.strokes[0].thickness
    };
    assert_eq!(thickness(&mut s), 2.0);
    s.says(rule, &thick(6.0));
    assert_eq!(thickness(&mut s), 2.0);
    s.w.gui.glide(&mut s.w.model, 0.5);
    assert_eq!(thickness(&mut s), 4.0);
    s.w.gui.glide(&mut s.w.model, 0.6);
    assert_eq!(thickness(&mut s), 6.0);
}

#[test]
fn a_query_goes_by_the_conditions_a_file_holds() {
    let mut s = Styled::new();
    let (sheet, screen) = (s.sheet, s.w.screen);
    s.rule(sheet, "Frame@Wide", &[("ZIndex", Variant::Float64(5.0))]);
    let frame = s.w.put(screen, "Frame", &[("Size", px(300, 100))]);
    let query =
        s.w.put(frame, "StyleQuery", &[("Name", Value::string("Wide"))]);
    set_condition(&mut s.w.model, query, "MinAspectRatio", Value::Number(2.0)).unwrap();
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(5));
    set_condition(&mut s.w.model, query, "MaxAspectRatio", Value::Number(2.5)).unwrap();
    assert_eq!(conditions(&s.w.model, query).len(), 2);
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(1));
    set_condition(&mut s.w.model, query, "MaxAspectRatio", Value::Nil).unwrap();
    assert_eq!(s.look(frame, "ZIndex"), Value::Int(5));
}
