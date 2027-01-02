//! The place in `fixtures/places/15-viewports`, joined, run and used with the mouse:
//! what its scripts, its drag detectors and its style sheet come to on the client.

use placewright_core::video::{name_of, Pictures};
use placewright_script::MouseButton;
use placewright_view::WorldView;

use super::videos::videos_with;
use placewright_gui::INSET;

use super::*;

struct Board {
    pair: Pair,
    pointer: [f32; 2],
}

impl Board {
    fn open() -> Board {
        let place = places::load("15-viewports/Viewports.rbxlx");
        let mut pair = Pair::on(place);
        pair.join();
        let clip = places::path("15-viewports/assets/900150000000004.webm");
        let clip = std::fs::read(clip).unwrap();
        let videos = videos_with("rbxassetid://900150000000004", &clip);
        pair.client.set_videos(videos);
        pair.client.runtime.set_viewport_size([1600.0, 900.0]);
        pair.client.start_scripts(Wanted::ALL).unwrap();
        pair.frames(4);
        let pointer = [0.0; 2];
        Board { pair, pointer }
    }

    fn get(&self, path: &str, property: &str) -> Value {
        let model = self.pair.client.runtime.model().borrow();
        let id = find(&model, &format!("Players.Ada.PlayerGui.Board.{path}"));
        let id = id.unwrap_or_else(|| panic!("there is no {path}"));
        model.get(id, property).unwrap()
    }

    /// The colour an object has with what the style sheet says.
    fn colour(&self, path: &str) -> Value {
        let runtime = &self.pair.client.runtime;
        let model = runtime.model().borrow();
        let id = find(&model, &format!("Players.Ada.PlayerGui.Board.{path}")).unwrap();
        let colour = runtime.gui().styled(&model, id, "BackgroundColor3");
        colour.unwrap()
    }

    fn middle(&self, path: &str) -> [f32; 2] {
        let two = |property| match self.get(path, property) {
            Value::Vector2(pair) => pair,
            other => panic!("{path}.{property} is {other:?}"),
        };
        let (at, size) = (two("AbsolutePosition"), two("AbsoluteSize"));
        [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0]
    }

    fn point(&mut self, at: [f32; 2]) {
        let position = [at[0], at[1] + INSET];
        let delta = [0, 1].map(|axis| position[axis] - self.pointer[axis]);
        self.pointer = position;
        let event = InputEvent::MouseMove { position, delta };
        self.pair.client.runtime.push_input(event);
        self.pair.frames(2);
    }

    fn button(&mut self, down: bool) {
        let event = if down {
            InputEvent::MouseButtonDown(MouseButton::Left)
        } else {
            InputEvent::MouseButtonUp(MouseButton::Left)
        };
        self.pair.client.runtime.push_input(event);
        self.pair.frames(2);
    }

    /// Drags an object by its middle, and tells how far the middle came.
    fn drag(&mut self, path: &str, by: [f32; 2]) -> [f32; 2] {
        let from = self.middle(path);
        self.point(from);
        self.button(true);
        self.point([from[0] + by[0] / 2.0, from[1] + by[1] / 2.0]);
        self.point([from[0] + by[0], from[1] + by[1]]);
        self.button(false);
        let to = self.middle(path);
        [to[0] - from[0], to[1] - from[1]]
    }
}

#[test]
fn handles_are_dragged_as_their_detectors_say() {
    let mut board = Board::open();
    let near = |moved: [f32; 2], want: [f32; 2]| {
        let off = [0, 1].map(|axis| (moved[axis] - want[axis]).abs());
        assert!(off[0] < 1.0 && off[1] < 1.0, "{moved:?}, not {want:?}");
    };
    near(
        board.drag("DragPlane.Area.Handle", [30.0, 20.0]),
        [30.0, 20.0],
    );
    // The area is 170 by 130 and the handle 44 by 30: it stops at the corner.
    near(
        board.drag("DragPlane.Area.Handle", [300.0, 200.0]),
        [33.0, 30.0],
    );
    near(
        board.drag("DragLine.Area.Handle", [40.0, 25.0]),
        [40.0, 0.0],
    );
    let handle = "DragTurn.Area.Handle";
    let middle = board.middle(handle);
    board.point([middle[0] + 15.0, middle[1]]);
    board.button(true);
    board.point([middle[0] + 12.0, middle[1] + 12.0]);
    board.point([middle[0], middle[1] + 15.0]);
    board.button(false);
    match board.get(handle, "Rotation") {
        Value::Number(turned) => assert!((turned - 90.0).abs() < 1.0, "{turned}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(board.pair.printed(), [""; 0]);
}

#[test]
fn a_detector_gives_the_pointer_its_own_image() {
    let mut board = Board::open();
    let icon = |board: &Board| WorldView::icon(&board.pair.client);
    let handle = "DragPlane.Area.Handle";
    {
        let mut model = board.pair.client.runtime.model().borrow_mut();
        let path = format!("Players.Ada.PlayerGui.Board.{handle}.UIDragDetector");
        let detector = find(&model, &path).unwrap();
        for (name, image) in [("CursorIcon", "over"), ("ActivatedCursorIcon", "held")] {
            model.set(detector, name, Value::string(image)).unwrap();
        }
    }
    board.pair.frames(1);
    assert_eq!(icon(&board), "");
    let middle = board.middle(handle);
    board.point(middle);
    assert_eq!(icon(&board), "over");
    board.button(true);
    assert_eq!(icon(&board), "held");
    board.button(false);
    assert_eq!(icon(&board), "over");
    board.point([4.0, 700.0]);
    assert_eq!(icon(&board), "");
}

#[test]
fn a_script_turns_a_camera_and_a_button_hides_the_board() {
    let mut board = Board::open();
    let before = board.get("Moving.View.ViewCamera", "CFrame");
    board.pair.frames(20);
    assert_ne!(board.get("Moving.View.ViewCamera", "CFrame"), before);
    let switch = board.middle("Hide.Switch");
    board.point(switch);
    for shown in [false, true] {
        board.button(true);
        board.button(false);
        assert_eq!(board.get("Plain", "Visible"), Value::Bool(shown));
        assert_eq!(board.get("Hide", "Visible"), Value::Bool(true));
    }
}

#[test]
fn a_style_sheet_dresses_a_button_and_answers_the_pointer() {
    let mut board = Board::open();
    let plain = board.colour("Styled.Go");
    let over = board.middle("Styled.Go");
    board.point(over);
    assert_ne!(board.colour("Styled.Go"), plain);
    board.point([4.0, 760.0]);
    assert_eq!(board.colour("Styled.Go"), plain);
}

#[test]
fn a_button_is_another_colour_while_a_query_finds_it_wide() {
    let mut board = Board::open();
    let button = "Queried.Fits";
    let narrow = board.colour(button);
    let middle = board.middle(button);
    board.point(middle);
    for wide in [true, false] {
        board.button(true);
        board.button(false);
        assert_eq!(board.colour(button) != narrow, wide);
        assert_eq!(
            board.get("Queried.Fits.Wide", "IsActive"),
            Value::Bool(wide)
        );
    }
    assert_eq!(board.pair.printed(), [""; 0]);
}

#[test]
fn a_transition_takes_half_a_second_to_another_colour() {
    let mut board = Board::open();
    let green = |board: &Board| match board.colour("Eased.Slow") {
        Value::Color3([_, green, _]) => green,
        other => panic!("{other:?}"),
    };
    let plain = green(&board);
    let middle = board.middle("Eased.Slow");
    board.point(middle);
    board.pair.frames(10);
    let between = green(&board);
    board.pair.frames(30);
    let over = green(&board);
    assert!(
        plain < between && between < over,
        "{plain} {between} {over}"
    );
    board.pair.frames(10);
    assert_eq!(green(&board), over);
}

#[test]
fn a_path_keeps_the_points_of_its_file() {
    let board = Board::open();
    let points = board.get("Path.Box.Curve", "PropertiesSerialize");
    let points = placewright_classdata::kept::read_points(match &points {
        Value::Bytes(points) => points,
        other => panic!("{other:?}"),
    });
    let across: Vec<f32> = points.unwrap().iter().map(|[at, ..]| at.x.scale).collect();
    assert_eq!(across, [0.1, 0.5, 0.9]);
}

#[test]
fn a_video_plays_on_the_board_and_in_the_world_while_that_is_hidden() {
    let mut board = Board::open();
    let far = |board: &Board, property: &str| {
        let model = board.pair.client.runtime.model().borrow();
        let far = find(&model, "Workspace.Television.SurfaceGui.Far").unwrap();
        model.get(far, property).unwrap()
    };
    let time = |value: Value| match value {
        Value::Number(time) => time,
        other => panic!("{other:?}"),
    };
    let clip = "Video.Clip";
    board.pair.frames(60);
    assert_eq!(
        board.get(clip, "Resolution"),
        Value::Vector2([320.0, 180.0])
    );
    let played = time(board.get(clip, "TimePosition"));
    assert!(played > 0.5, "{played}");
    assert_eq!(time(far(&board, "TimePosition")), 0.0);
    assert_eq!(far(&board, "IsLoaded"), Value::Bool(true));

    let middle = board.middle(clip);
    board.point(middle);
    for plays in [false, true] {
        board.button(true);
        board.button(false);
        assert_eq!(board.get(clip, "Playing"), Value::Bool(plays));
    }
    let switch = board.middle("Hide.Switch");
    board.point(switch);
    board.button(true);
    board.button(false);
    board.pair.frames(30);
    assert_eq!(board.get(clip, "Playing"), Value::Bool(false));
    assert!(time(far(&board, "TimePosition")) > 0.4);
    assert_eq!(board.pair.printed(), [""; 0]);
}

#[test]
fn a_video_player_shows_on_what_it_is_wired_to() {
    let mut board = Board::open();
    board.pair.frames(20);
    // What each display shows: its player, and the number of its picture.
    let shown = |board: &Board, path: &str| {
        let model = board.pair.client.runtime.model().borrow();
        let id = find(&model, &format!("Players.Ada.PlayerGui.Board.{path}")).unwrap();
        let pictures = Pictures::of(&model);
        let (name, _) = pictures.on(id)?;
        let all = pictures.all();
        let (player, picture) = all.iter().find(|(player, _)| name_of(*player) == name)?;
        let player = model.name(*player).unwrap();
        Some((player, picture.serial))
    };
    let click = |board: &mut Board, cell: &str| {
        let middle = board.middle(&format!("{cell}.Switch"));
        board.point(middle);
        board.button(true);
        board.button(false);
    };
    let first = shown(&board, "Wired.Whole");
    assert_eq!(&*first.as_ref().unwrap().0, "Tape");
    assert_eq!(first, shown(&board, "Wired.Round"));
    click(&mut board, "Wired");
    board.pair.frames(20);
    let later = shown(&board, "Wired.Whole");
    assert_eq!(later, shown(&board, "Wired.Round"));
    assert_ne!(later, first);

    for name in [Some("Quick"), Some("Slow"), None, Some("Quick")] {
        let on = shown(&board, "Switched.Shown").map(|(player, _)| player);
        assert_eq!(on.as_deref(), name);
        click(&mut board, "Switched");
        board.pair.frames(3);
    }

    assert_eq!(shown(&board, "Ended.Shown"), None);
    click(&mut board, "Ended");
    board.pair.frames(200);
    assert!(shown(&board, "Ended.Shown").is_some());
    assert_eq!(
        board.get("Ended.Caption", "Text"),
        Value::string("Ended at 3.0 s")
    );
    assert_eq!(board.pair.printed(), [""; 0]);
}
