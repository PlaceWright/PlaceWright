//! Animation graphs: what each kind of node gives, and reading one from the tree.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::curve::{FloatKey, Interpolation};
use placewright_rig::graph::{read_graph, write_pins, Graph, GraphPlay, PINS_PROPERTY};
use placewright_rig::{Animator, Clip, NumberChannel, TrackEvent};

const ADD: u32 = 1;
const OVER: u32 = 2;
const BLEND_1D: u32 = 3;
const BLEND_2D: u32 = 4;
const CLIP: u32 = 5;
const OUTPUT: u32 = 6;
const MASK: u32 = 7;
const PRIORITY: u32 = 8;
const RANDOM: u32 = 9;
const SELECT: u32 = 10;
const SEQUENCE: u32 = 11;
const SPEED: u32 = 12;
const SUBTRACT: u32 = 13;
const ONE_SHOT: u32 = 14;
const COMPOSITE: u32 = 15;
const STATES: u32 = 16;

type Attributes = Vec<(String, Value)>;

/// A graph being put together in a tree, as the editor would save it.
struct Build {
    model: DataModel,
    graph: InstanceId,
    attributes: RefCell<HashMap<InstanceId, Attributes>>,
}

fn n(number: f64) -> Value {
    Value::Number(number)
}

fn s(text: &str) -> Value {
    Value::string(text)
}

impl Build {
    fn new() -> Build {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let graph = model.create("AnimationGraphDefinition").unwrap();
        Build {
            model,
            graph,
            attributes: RefCell::default(),
        }
    }

    fn set(&self, id: InstanceId, name: &str, value: Value) {
        let mut all = self.attributes.borrow_mut();
        all.entry(id).or_default().push((name.to_owned(), value));
    }

    fn child(&mut self, parent: InstanceId, class: &str, name: &str) -> InstanceId {
        let id = self.model.create(class).unwrap();
        self.model.set(id, "Name", s(name)).unwrap();
        self.model.set_parent(id, Some(parent)).unwrap();
        id
    }

    fn node(&mut self, kind: u32, properties: &[(&str, Value)]) -> InstanceId {
        let id = self.child(self.graph, "AnimationNodeDefinition", "Node");
        let kind = Value::enum_item("AnimationNodeType", kind);
        self.model.set(id, "NodeType", kind).unwrap();
        for (name, value) in properties {
            self.set(id, name, value.clone());
        }
        id
    }

    fn clip(&mut self, id: &str, properties: &[(&str, Value)]) -> InstanceId {
        let node = self.node(CLIP, properties);
        self.set(node, "AnimationId", s(id));
        node
    }

    fn wire(
        &mut self,
        node: InstanceId,
        name: &str,
        to: InstanceId,
        with: &[(&str, Value)],
    ) -> InstanceId {
        let wire = self.child(node, "ObjectValue", name);
        let to = Value::Instance(Some(to));
        self.model.set(wire, "Value", to).unwrap();
        for (name, value) in with {
            self.set(wire, name, value.clone());
        }
        wire
    }

    fn read(&self) -> Result<Graph, String> {
        read_graph(&self.model, self.graph, &|_, id| {
            let all = self.attributes.borrow();
            all.get(&id).cloned().unwrap_or_default()
        })
    }

    /// Makes `from` the node the output shows, and plays the graph.
    fn play(&mut self, from: InstanceId) -> GraphPlay {
        let output = self.node(OUTPUT, &[]);
        self.wire(output, "Pose", from, &[]);
        let graph = self.read().unwrap();
        let clips: Vec<(usize, Rc<str>)> = graph.animations().collect();
        let mut play = GraphPlay::new(Rc::new(graph), 7);
        for (node, id) in clips {
            play.set_clip(node, Rc::new(clip(&id)));
        }
        play.restart();
        play
    }
}

/// `1`: a second long, the head from 0 to 1 stud along X. `2`: two seconds, the head 0
/// to 2 along Y. `still-N`: a second with the head N studs along X. `arm`: the arm.
/// `jaw-N`: a second with a face's jaw N of the way down, and the head at 1.
fn clip(id: &str) -> Clip {
    let frames = match id {
        "1" => "length 1\nat 0\nHead pos 0 0 0\nat 1\nHead pos 1 0 0\n".to_owned(),
        "2" => "length 2\nat 0\nHead pos 0 0 0\nat 2\nHead pos 0 2 0\n".to_owned(),
        "arm" => "length 1\nat 0\nHead pos 5 0 0\nArm pos 5 0 0\n".to_owned(),
        jaw if jaw.starts_with("jaw-") => "length 1\nat 0\nHead pos 1 0 0\n".to_owned(),
        other => {
            let at = other.strip_prefix("still-").unwrap();
            format!("length 1\nat 0\nHead pos {at} 0 0\n")
        }
    };
    let mut clip = Clip::parse(&format!("placewright-animation 1\n{frames}")).unwrap();
    if let Some(open) = id.strip_prefix("jaw-") {
        let key = FloatKey::new(0.0, open.parse().unwrap(), Interpolation::Linear);
        clip.set_number("JawDrop", NumberChannel::Curve(vec![key]));
    }
    for (time, name) in [(0.0, "start"), (0.5, "half")] {
        clip.markers.push(placewright_rig::Marker {
            time,
            name: format!("{id} {name}"),
            value: Some(String::new()),
        });
    }
    clip
}

fn head(play: &GraphPlay) -> [f64; 3] {
    play.pose().get("Head").map_or([f64::NAN; 3], |(_, pose)| {
        pose.translation.map(|n| (n * 1e4).round() / 1e4)
    })
}

/// Goes on by some seconds, in steps of a twentieth, and returns the markers passed.
fn go(play: &mut GraphPlay, seconds: f64) -> Vec<String> {
    let mut heard = Vec::new();
    for _ in 0..(seconds * 20.0).round() as usize {
        for marker in play.advance(0.05) {
            heard.push(play.marker(marker).unwrap().name.clone());
        }
    }
    heard
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.03
}

#[test]
fn a_clip_loops_holds_resets_turns_back_and_is_trimmed() {
    let mode = |mode| Value::enum_item("AnimationNodePlayMode", mode);
    let after = |properties: &[(&str, Value)], seconds: f64| {
        let mut build = Build::new();
        let clip = build.clip("1", properties);
        let mut play = build.play(clip);
        let heard = go(&mut play, seconds);
        (head(&play)[0], heard.len())
    };
    // The marker at 0.5 once each time round, and the one at the start each time too.
    let (x, heard) = after(&[], 1.25);
    assert!(near(x, 0.25) && heard == 3, "{x} {heard}");
    let (x, heard) = after(&[("PlayMode", mode(1))], 1.75);
    assert!(near(x, 0.25) && heard == 3, "{x} {heard}");
    assert_eq!(after(&[("PlayMode", mode(2))], 1.5), (1.0, 2));
    assert_eq!(after(&[("PlayMode", mode(3))], 1.5), (0.0, 2));
    let (x, _) = after(&[("Reverse", Value::Bool(true))], 0.25);
    assert!(near(x, 0.75), "{x}");
    let (x, _) = after(&[("Speed", n(2.0))], 0.25);
    assert!(near(x, 0.5), "{x}");
    let trim = [
        ("Trim", Value::Bool(true)),
        ("TrimStart", n(0.4)),
        ("TrimEnd", n(0.6)),
    ];
    let (x, heard) = after(&trim, 0.3);
    assert!((0.4..=0.6).contains(&x) && heard == 2, "{x} {heard}");
}

#[test]
fn a_line_blends_the_two_nearest_and_keeps_them_in_step() {
    let mut build = Build::new();
    build.set(build.graph, "Speed", n(0.0));
    let (a, b) = (build.clip("1", &[]), build.clip("2", &[]));
    let blend = build.node(BLEND_1D, &[]);
    build.wire(blend, "Walk", a, &[("Position", n(0.0))]);
    build.wire(blend, "Run", b, &[("Position", n(10.0))]);
    // A property tied to a parameter.
    let holder = build.child(build.graph, "Folder", "Speed");
    build.wire(blend, "Position", holder, &[]);
    let mut play = build.play(blend);
    assert!(play.set_parameter("Speed", n(5.0)));
    assert!(!play.set_parameter("Sped", n(5.0)));
    // Halfway, both take a second and a half: at half of that each is at its middle.
    go(&mut play, 0.75);
    let [x, y, _] = head(&play);
    assert!(near(x, 0.25) && near(y, 0.5), "{x} {y}");
    // Past the end it goes on the same way.
    let mut build = Build::new();
    let (a, b) = (build.clip("still-1", &[]), build.clip("still-2", &[]));
    let blend = build.node(BLEND_1D, &[("Position", n(3.0))]);
    build.wire(blend, "A", a, &[("Position", n(0.0))]);
    build.wire(blend, "B", b, &[("Position", n(1.0))]);
    let play = build.play(blend);
    assert_eq!(head(&play)[0], 4.0);
}

#[test]
fn only_the_input_that_counts_most_is_heard_in_a_blend() {
    let mut build = Build::new();
    let (a, b) = (build.clip("1", &[]), build.clip("2", &[]));
    let blend = build.node(BLEND_1D, &[("Position", n(0.8))]);
    build.wire(blend, "A", a, &[("Position", n(0.0))]);
    build.wire(blend, "B", b, &[("Position", n(1.0))]);
    let mut play = build.play(blend);
    assert_eq!(go(&mut play, 1.0), ["2 start", "2 half"]);
}

#[test]
fn a_plane_blends_by_place_and_by_direction() {
    let at = |mode: u32, x: f64, y: f64| {
        let mut build = Build::new();
        let mode = Value::enum_item("AnimationNodeBlend2DInputMode", mode);
        let blend = build.node(BLEND_2D, &[("InputMode", mode), ("X", n(x)), ("Y", n(y))]);
        let half = std::f64::consts::FRAC_PI_2;
        for (index, place) in [[0.0, 0.0], [0.0, 1.0], [half, 1.0]].iter().enumerate() {
            let clip = build.clip(&format!("still-{}", index * 10), &[]);
            let with = [("X", n(place[0])), ("Y", n(place[1]))];
            build.wire(blend, &format!("Input{index}"), clip, &with);
        }
        head(&build.play(blend))[0]
    };
    let half = std::f64::consts::FRAC_PI_2;
    for mode in [0, 1] {
        assert_eq!(at(mode, 0.0, 0.0), 0.0);
        assert_eq!(at(mode, 0.0, 1.0), 10.0);
        assert_eq!(at(mode, half, 1.0), 20.0);
        let between = at(mode, half / 2.0, 1.0);
        assert!((10.0..20.0).contains(&between), "{between}");
    }
}

#[test]
fn poses_are_laid_over_added_taken_away_and_masked() {
    let value = |kind: u32, names: [&str; 2], weight: f64| {
        let mut build = Build::new();
        let (a, b) = (build.clip("still-1", &[]), build.clip("still-4", &[]));
        let node = build.node(kind, &[("Weight", n(weight))]);
        build.wire(node, names[0], a, &[]);
        build.wire(node, names[1], b, &[]);
        head(&build.play(node))[0]
    };
    assert_eq!(value(OVER, ["Base", "Over"], 1.0), 4.0);
    assert_eq!(value(OVER, ["Base", "Over"], 0.5), 2.5);
    assert_eq!(value(OVER, ["Base", "Over"], 2.0), 7.0);
    assert_eq!(value(ADD, ["Base", "Additive"], 0.5), 3.0);
    assert_eq!(value(SUBTRACT, ["A", "B"], 0.5), -1.0);

    for (invert, x, arm) in [(false, 1.0, 1.0), (true, 5.0, 0.0)] {
        let mut build = Build::new();
        let (base, top) = (build.clip("still-1", &[]), build.clip("arm", &[]));
        let mask = build.node(MASK, &[("Invert", Value::Bool(invert))]);
        build.wire(mask, "Pose", top, &[]);
        let weights = build.child(mask, "ObjectValue", "Mask");
        build.set(weights, "Arm", n(1.0));
        let over = build.node(OVER, &[]);
        build.wire(over, "Base", base, &[]);
        build.wire(over, "Over", mask, &[]);
        let play = build.play(over);
        assert_eq!(head(&play)[0], x);
        let there = play.pose().get("Arm").map_or(0.0, |(whole, _)| *whole);
        assert_eq!(there, arm);
    }
}

#[test]
fn a_face_is_blended_and_masked_with_its_head() {
    let jaw = |build: &mut Build, from: InstanceId| -> Vec<(String, f64, f64)> {
        let play = build.play(from);
        assert!(play.joints().all(|(joint, ..)| &**joint == "Head"));
        let numbers = play.numbers();
        numbers
            .map(|(name, whole, n)| (name.to_owned(), whole, (n * 1e3).round() / 1e3))
            .collect()
    };
    let mut build = Build::new();
    let (shut, open) = (build.clip("jaw-0.2", &[]), build.clip("jaw-0.8", &[]));
    let line = build.node(BLEND_1D, &[("Position", n(0.5))]);
    build.wire(line, "A", shut, &[("Position", n(0.0))]);
    build.wire(line, "B", open, &[("Position", n(1.0))]);
    let given = jaw(&mut build, line);
    assert_eq!(given, [("JawDrop".to_owned(), 1.0, 0.5)]);

    // By its own name, by its head's, and for neither.
    for (named, whole) in [("JawDrop", Some(0.5)), ("Head", Some(0.5)), ("Arm", None)] {
        let mut build = Build::new();
        let clip = build.clip("jaw-0.8", &[]);
        let mask = build.node(MASK, &[]);
        build.wire(mask, "Pose", clip, &[]);
        let weights = build.child(mask, "ObjectValue", "Mask");
        build.set(weights, named, n(0.5));
        let given = jaw(&mut build, mask);
        let expected = whole.map(|whole| ("JawDrop".to_owned(), whole, 0.8));
        assert_eq!(given, Vec::from_iter(expected), "{named}");
    }

    // A track of the graph gives the face its numbers.
    let mut build = Build::new();
    let clip = build.clip("jaw-0.8", &[]);
    let play = build.play(clip);
    let mut animator = Animator::new();
    let track = animator.load(Rc::new(Clip::empty("graph")));
    animator.track_mut(track).unwrap().set_graph(play);
    animator.play(track, 0.0, 1.0, 1.0);
    animator.advance(0.1);
    assert_eq!(animator.pose().len(), 1);
    assert!(near(animator.numbers()["JawDrop"], 0.8));
}

#[test]
fn layers_are_laid_on_in_the_order_of_their_pins() {
    let mut build = Build::new();
    let clips = [1, 4, 2].map(|at| build.clip(&format!("still-{at}"), &[]));
    let node = build.node(COMPOSITE, &[]);
    let add = Value::enum_item("AnimationNodeBlendMode", 1);
    build.wire(node, "Added", clips[2], &[("BlendMode", add)]);
    build.wire(node, "Laid", clips[1], &[("Weight", n(5.0))]);
    build.wire(node, "Base", clips[0], &[]);
    let pins = ["Base", "Laid", "Added"].map(str::to_owned);
    let bytes = Value::Bytes(write_pins(&pins).into());
    build
        .model
        .set_unchecked(node, PINS_PROPERTY, bytes)
        .unwrap();
    // A weight is held to 1, so the first layer hides the base; the next adds to it.
    assert_eq!(head(&build.play(node))[0], 6.0);
}

#[test]
fn a_selection_blends_to_the_input_it_names() {
    let mut build = Build::new();
    build.set(build.graph, "Which", s("A"));
    let (a, b) = (build.clip("still-0", &[]), build.clip("still-10", &[]));
    let select = build.node(SELECT, &[("DefaultTransitionDuration", n(0.2))]);
    let holder = build.child(build.graph, "Folder", "Which");
    build.wire(select, "Selection", holder, &[]);
    build.wire(select, "A", a, &[]);
    build.wire(select, "B", b, &[("TransitionOverrideDuration", n(0.4))]);
    let mut play = build.play(select);
    assert_eq!(head(&play)[0], 0.0);
    play.set_parameter("Which", s("B"));
    go(&mut play, 0.2);
    assert_eq!(head(&play)[0], 5.0);
    // Turned back halfway, it starts from where it had got to.
    play.set_parameter("Which", s("A"));
    go(&mut play, 0.1);
    assert_eq!(head(&play)[0], 2.5);
    go(&mut play, 0.2);
    assert_eq!(head(&play)[0], 0.0);
}

#[test]
fn the_first_input_whose_trigger_holds_plays_unless_the_one_there_may_not_be_stopped() {
    let mut build = Build::new();
    for name in ["Hit", "Run"] {
        build.set(build.graph, name, Value::Bool(name == "Run"));
    }
    let once = Value::enum_item("AnimationNodePlayMode", 2);
    let hit = build.clip("still-10", &[]);
    let run = build.clip("still-0", &[("PlayMode", once)]);
    let node = build.node(PRIORITY, &[("DefaultTransitionDuration", n(0.0))]);
    let finished = Value::enum_item("AnimationNodeInterruptible", 1);
    for (name, clip, with) in [
        ("Hit", hit, vec![]),
        (
            "Run",
            run,
            vec![("TransitionOverrideInterruptible", finished)],
        ),
    ] {
        let wire = build.wire(node, name, clip, &with);
        let holder = build.child(build.graph, "Folder", name);
        build.wire(wire, "Trigger", holder, &[]);
    }
    let mut play = build.play(node);
    play.set_parameter("Hit", Value::Bool(true));
    go(&mut play, 0.5);
    assert_eq!(head(&play)[0], 0.0);
    go(&mut play, 0.7);
    assert_eq!(head(&play)[0], 10.0);
    play.set_parameter("Hit", Value::Bool(false));
    go(&mut play, 0.1);
    assert_eq!(head(&play)[0], 0.0);
}

#[test]
fn a_sequence_plays_each_input_in_turn_and_holds_the_last() {
    let mut build = Build::new();
    let (a, b) = (build.clip("still-1", &[]), build.clip("still-2", &[]));
    let with = [("DefaultTransitionDuration", n(0.0)), ("LoopCount", n(1.0))];
    let node = build.node(SEQUENCE, &with);
    build.wire(node, "A", a, &[]);
    build.wire(node, "B", b, &[]);
    let mut play = build.play(node);
    assert_eq!(play.length(), 2.0);
    let mut seen = Vec::new();
    for _ in 0..8 {
        seen.push(head(&play)[0]);
        go(&mut play, 0.45);
    }
    assert_eq!(seen, [1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0]);
}

#[test]
fn a_blend_before_the_end_overlaps_the_end() {
    let mut build = Build::new();
    let once = Value::enum_item("AnimationNodePlayMode", 2);
    let a = build.clip("still-0", &[("PlayMode", once)]);
    let b = build.clip("still-10", &[]);
    let before = Value::enum_item("AnimationNodeTransitionWhen", 1);
    let with = [
        ("DefaultTransitionDuration", n(0.4)),
        ("DefaultTransitionWhen", before),
    ];
    let node = build.node(SEQUENCE, &with);
    build.wire(node, "A", a, &[]);
    build.wire(node, "B", b, &[]);
    let mut play = build.play(node);
    go(&mut play, 0.55);
    assert_eq!(head(&play)[0], 0.0);
    go(&mut play, 0.25);
    assert!((3.0..8.0).contains(&head(&play)[0]), "{:?}", head(&play));
    go(&mut play, 0.25);
    assert_eq!(head(&play)[0], 10.0);
}

#[test]
fn a_seed_settles_a_random_order_and_weights_steer_it() {
    let order = |seed: f64, heavy: f64| {
        let mut build = Build::new();
        let with = [("DefaultTransitionDuration", n(0.0)), ("Seed", n(seed))];
        let node = build.node(RANDOM, &with);
        for at in 0..4 {
            let clip = build.clip(&format!("still-{at}"), &[]);
            let weight = if at == 2 { heavy } else { 1.0 };
            build.wire(node, &format!("I{at}"), clip, &[("Weight", n(weight))]);
        }
        let mut play = build.play(node);
        let mut seen = Vec::new();
        for _ in 0..20 {
            seen.push(head(&play)[0]);
            go(&mut play, 1.05);
        }
        seen
    };
    assert_eq!(order(3.0, 1.0), order(3.0, 1.0));
    assert_ne!(order(3.0, 1.0), order(4.0, 1.0));
    assert!(order(3.0, 1e9).iter().all(|at| *at == 2.0));
    assert!(order(3.0, 0.0).iter().all(|at| *at != 2.0));
}

#[test]
fn a_shot_plays_once_each_time_its_trigger_is_pulled() {
    let mut build = Build::new();
    build.set(build.graph, "Fire", Value::Bool(false));
    let (base, shot) = (build.clip("still-0", &[]), build.clip("still-10", &[]));
    let with = [
        ("TransitionInDuration", n(0.2)),
        ("TransitionOutDuration", n(0.2)),
    ];
    let node = build.node(ONE_SHOT, &with);
    build.wire(node, "Base", base, &[]);
    build.wire(node, "OneShot", shot, &[]);
    let holder = build.child(build.graph, "Folder", "Fire");
    build.wire(node, "Trigger", holder, &[]);
    let mut play = build.play(node);
    assert_eq!(go(&mut play, 0.4), ["still-0 start"]);
    play.set_parameter("Fire", Value::Bool(true));
    go(&mut play, 0.1);
    assert_eq!(head(&play)[0], 5.0);
    go(&mut play, 0.6);
    assert_eq!(head(&play)[0], 10.0);
    // The trigger is still held, and does not fire it again.
    go(&mut play, 1.0);
    assert_eq!(head(&play)[0], 0.0);
}

#[test]
fn states_follow_their_transitions_by_priority_and_by_ends() {
    let mut build = Build::new();
    build.set(build.graph, "Grounded", Value::Bool(true));
    let once = Value::enum_item("AnimationNodePlayMode", 2);
    let run = build.clip("still-0", &[]);
    let fall = build.clip("still-10", &[]);
    let land = build.clip("still-20", &[("PlayMode", once)]);
    let node = build.node(STATES, &[]);
    for (name, clip) in [("Run", run), ("Fall", fall), ("Land", land)] {
        build.wire(node, name, clip, &[]);
    }
    build.wire(node, "EntryState", run, &[]);
    let way = |build: &mut Build, from: Option<InstanceId>, to, with: &[(&str, Value)]| {
        let way = build.child(node, "Configuration", "Transition");
        if let Some(from) = from {
            build.wire(way, "From", from, &[]);
        }
        build.wire(way, "To", to, &[]);
        build.set(way, "Duration", n(0.0));
        for (name, value) in with {
            build.set(way, name, value.clone());
        }
    };
    let wait = |on: u32| ("WaitFor", Value::enum_item("AnimationNodeWaitFor", on));
    let told = ("Expression", s("not Grounded"));
    way(
        &mut build,
        None,
        fall,
        &[wait(1), told.clone(), ("Priority", n(5.0))],
    );
    way(&mut build, Some(run), land, &[wait(1), told]);
    let ground = ("Expression", s("Grounded"));
    way(&mut build, Some(fall), land, &[wait(1), ground]);
    way(&mut build, Some(land), run, &[wait(0)]);
    let mut play = build.play(node);
    assert_eq!(play.graph().expressions, ["not Grounded", "not Grounded"]);
    let ground = |play: &mut GraphPlay, on: bool| {
        play.set_parameter("Grounded", Value::Bool(on));
        for index in 0..2 {
            play.set_expression(index, Value::Bool(!on));
        }
        go(play, 0.1);
        head(play)[0]
    };
    assert_eq!(ground(&mut play, true), 0.0);
    assert_eq!(ground(&mut play, false), 10.0);
    assert_eq!(ground(&mut play, true), 20.0);
    go(&mut play, 1.1);
    assert_eq!(head(&play)[0], 0.0);
}

#[test]
fn a_speed_node_changes_how_fast_all_under_it_goes() {
    let mut build = Build::new();
    let clip = build.clip("1", &[]);
    let node = build.node(SPEED, &[("Speed", n(0.5))]);
    build.wire(node, "Pose", clip, &[]);
    let mut play = build.play(node);
    assert_eq!(play.length(), 2.0);
    go(&mut play, 1.0);
    assert!(near(head(&play)[0], 0.5));
}

#[test]
fn what_no_graph_may_be_is_refused() {
    let mut build = Build::new();
    assert!(build.read().unwrap_err().contains("GraphOutput"));
    let output = build.node(OUTPUT, &[]);
    let speeds: Vec<InstanceId> = (0..17).map(|_| build.node(SPEED, &[])).collect();
    build.wire(output, "Pose", speeds[0], &[]);
    for pair in speeds[..16].windows(2) {
        build.wire(pair[0], "Pose", pair[1], &[]);
    }
    assert!(build.read().is_ok());
    build.wire(speeds[15], "Pose", speeds[16], &[]);
    assert!(build.read().unwrap_err().contains("16 deep"));
    let mut round = Build::new();
    let output = round.node(OUTPUT, &[]);
    let speed = round.node(SPEED, &[]);
    round.wire(output, "Pose", speed, &[]);
    round.wire(speed, "Pose", speed, &[]);
    assert!(round.read().unwrap_err().contains("itself"));
    for _ in 0..255 {
        round.node(CLIP, &[]);
    }
    assert!(round.read().unwrap_err().contains("256"));
}

#[test]
fn a_track_plays_a_graph_until_it_is_stopped() {
    let mut build = Build::new();
    let clip = build.clip("1", &[]);
    let graph = build.play(clip);
    let mut animator = Animator::new();
    let id = animator.load(Rc::new(Clip::empty("graph")));
    animator.track_mut(id).unwrap().set_graph(graph);
    animator.play(id, 0.0, 1.0, 1.0);
    let mut names = Vec::new();
    for _ in 0..30 {
        for (_, event) in animator.advance(0.05) {
            let TrackEvent::Reached(number) = event else {
                panic!("{event:?}");
            };
            let track = animator.track(id).unwrap();
            names.push(track.marker(number).unwrap().name.clone());
        }
    }
    assert_eq!(names, ["1 start", "1 half", "1 start", "1 half"]);
    assert!(animator.track(id).unwrap().playing);
    assert!(near(animator.pose()["Head"].translation[0], 0.5));
    assert!(animator.stop(id, 0.0));
    assert!(animator.pose().is_empty());
}
