//! The place in `fixtures/places/15-viewports`, joined, run and used with the mouse:
//! what its scripts, its drag detectors and its style sheet come to on the client.

use placewright_script::MouseButton;
use placewright_view::WorldView;

use super::*;

/// How far under the window's top a point of the interface's is.
const INSET: f32 = 58.0;

struct Board {
    pair: Pair,
    pointer: [f32; 2],
}

impl Board {
    fn open() -> Board {
        let place = places::load("15-viewports/Viewports.rbxlx");
        let mut pair = Pair::over(place, |connection| Box::new(connection));
        pair.join();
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
    let look = |board: &Board| {
        let runtime = &board.pair.client.runtime;
        let model = runtime.model().borrow();
        let go = find(&model, "Players.Ada.PlayerGui.Board.Styled.Go").unwrap();
        runtime.gui().styled(&model, go, "BackgroundColor3")
    };
    let plain = look(&board);
    let over = board.middle("Styled.Go");
    board.point(over);
    assert_ne!(look(&board), plain);
    board.point([4.0, 700.0]);
    assert_eq!(look(&board), plain);
}
