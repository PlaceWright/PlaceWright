//! The highlights of the place in `fixtures/places/07-highlight`, joined and run: what
//! its script changes on the client, and what a server's script changes from afar.

use placewright_render::{Highlight, MOST_HIGHLIGHTS};
use placewright_scene::blocks_and_highlights;

use super::*;

fn fixture() -> DataModel {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/places/07-highlight/Highlight.rbxlx"
    );
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load(&bytes, &classes).unwrap()
}

fn open(server_script: Option<&str>) -> Pair {
    let mut place = fixture();
    if let Some(source) = server_script {
        let script = place.create("Script").unwrap();
        let source = Value::string(source);
        place.set_unchecked(script, "Source", source).unwrap();
        let folder = place.service("ServerScriptService").unwrap();
        place.set_parent(script, Some(folder)).unwrap();
    }
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.runtime.set_viewport_size([1600.0, 900.0]);
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    pair
}

impl Pair {
    fn highlights(&self) -> Vec<Highlight> {
        blocks_and_highlights(&self.client.runtime.model().borrow()).1
    }

    fn property(&self, path: &str, property: &str) -> Value {
        let model = self.client.runtime.model().borrow();
        let id = find(&model, path).unwrap_or_else(|| panic!("no {path}"));
        model.get(id, property).unwrap()
    }
}

const ROW: &str = "Workspace.Stations.RunTime";

#[test]
fn a_script_changes_them_as_the_place_runs() {
    let mut pair = open(None);
    let toggled = format!("{ROW}.Toggle.Box.Highlight");
    let faded = format!("{ROW}.Fades.Rig.Highlight");
    let mover = format!("{ROW}.Moves.Mover");
    let star = format!("{ROW}.Makes.Star.Highlight");
    let (mut on, mut fades, mut stops, mut made) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for _ in 0..7 {
        on.push(pair.property(&toggled, "Enabled") == Value::Bool(true));
        fades.push(format!("{:?}", pair.property(&faded, "FillTransparency")));
        stops.push(format!("{:?}", pair.property(&mover, "Adornee")));
        made.push(find(&pair.client.runtime.model().borrow(), &star).is_some());
        pair.frames(30);
    }
    for seen in [&on, &made] {
        assert!(seen.contains(&true) && seen.contains(&false), "{seen:?}");
    }
    fades.dedup();
    assert!(fades.len() > 4, "{fades:?}");
    stops.dedup();
    assert!(stops.len() >= 3, "{stops:?}");
    assert_eq!(pair.printed(), [""; 0]);
}

#[test]
fn more_than_the_limit_are_made_and_the_last_stay_plain() {
    let mut pair = open(None);
    let before = pair.highlights().len();
    let press = |pair: &mut Pair| {
        let input = &mut pair.client.runtime;
        input.push_input(InputEvent::KeyDown(Key::L));
        input.push_input(InputEvent::KeyUp(Key::L));
        pair.frames(2);
    };
    press(&mut pair);
    let after = pair.highlights().len();
    // Those of the place that are off or mark nothing take their places too.
    assert!(after > 200 && after < MOST_HIGHLIGHTS, "{after}");
    press(&mut pair);
    assert!(pair.highlights().len().abs_diff(before) <= 2);
    assert_eq!(pair.printed(), [""; 0]);
}

#[test]
fn what_a_servers_script_changes_reaches_the_client() {
    let mut pair = open(Some(
        r#"
        local station = workspace.Stations.Adornees
        local part = station.OnPart
        local one = part:FindFirstChildWhichIsA("Highlight", true)
        one.Name = "Changed"
        one.FillColor = Color3.new(0, 0, 1)
        one.FillTransparency = 0.25
        one.OutlineColor = Color3.new(0, 1, 0)
        one.OutlineTransparency = 0.75
        one.DepthMode = Enum.HighlightDepthMode.Occluded
        one.Adornee = station.OnModel.Pad
        one.Parent = workspace
        local new = Instance.new("Highlight")
        new.Name = "New"
        new.Adornee = part.Pad
        new.Enabled = false
        new.Parent = workspace
        "#,
    ));
    pair.frames(10);
    let get = |property: &str| pair.property("Workspace.Changed", property);
    assert_eq!(get("FillColor"), Value::Color3([0.0, 0.0, 1.0]));
    assert_eq!(get("FillTransparency"), Value::Number(0.25));
    assert_eq!(get("OutlineColor"), Value::Color3([0.0, 1.0, 0.0]));
    assert_eq!(get("OutlineTransparency"), Value::Number(0.75));
    let changed = pair
        .highlights()
        .into_iter()
        .find(|h| h.fill_transparency == 0.25 && h.outline_transparency == 0.75)
        .unwrap();
    assert!(!changed.on_top);
    assert_eq!(changed.blocks.len(), 1);
    let model = pair.client.runtime.model().borrow();
    let pad = find(&model, "Workspace.Stations.Adornees.OnPart.Pad");
    let new = find(&model, "Workspace.New").unwrap();
    assert_eq!(model.get(new, "Adornee").unwrap(), Value::Instance(pad));
    assert_eq!(model.get(new, "Enabled").unwrap(), Value::Bool(false));
}
