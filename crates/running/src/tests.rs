//! Both ends, with a tree each and no game.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use placewright_core::{DataModel, InstanceId, Value};

use crate::{Line, Listens, Origin, Telling, Watching};

/// A game's tree and the editor's of it.
struct Both {
    game: DataModel,
    telling: Telling,
    seen: DataModel,
    watching: Watching,
    /// Those the place had.
    workspace: InstanceId,
    door: InstanceId,
}

fn tree() -> DataModel {
    DataModel::new(Rc::new(placewright_classdata::class_db()))
}

fn put(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set(id, "Name", name.into()).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

impl Both {
    fn new() -> Both {
        let mut game = tree();
        let workspace = game.create_service("Workspace").unwrap();
        game.create_service("ServerStorage").unwrap();
        let door = put(&mut game, "Part", "Door", workspace);
        let (near, far) = Line::pair();
        let telling = Telling::new(near, &game, HashMap::from([(workspace, 1), (door, 2)]));
        let seen = tree();
        let watching = Watching::new(far, &seen);
        let mut both = Both {
            game,
            telling,
            seen,
            watching,
            workspace,
            door,
        };
        both.turn();
        assert!(both.watching.is_ready());
        both
    }

    fn game_turns(&mut self) {
        std::thread::sleep(Duration::from_millis(101));
        self.telling.turn(&mut self.game, |model, id| {
            let name = model.name(id).unwrap();
            name.starts_with("Made").then(|| ("Maker".to_owned(), 7))
        });
    }

    /// Each does what it has to, and hears the other out.
    fn turn(&mut self) -> Vec<String> {
        self.game_turns();
        let mut refused = self.editor_turns();
        self.game_turns();
        refused.extend(self.editor_turns());
        refused
    }

    fn editor_turns(&mut self) -> Vec<String> {
        self.watching.turn(&mut self.seen, || true).refused
    }

    fn find(&self, name: &str) -> InstanceId {
        find(&self.seen, name).unwrap_or_else(|| panic!("no {name}"))
    }
}

fn find(model: &DataModel, name: &str) -> Option<InstanceId> {
    let mut all = model.descendants(model.root()).unwrap().into_iter();
    all.find(|id| *model.name(*id).unwrap() == *name)
}

fn transparency(model: &DataModel, id: InstanceId) -> Value {
    model.get(id, "Transparency").unwrap()
}

#[test]
fn the_editor_has_the_games_whole_tree_and_all_that_changes_in_it() {
    let mut both = Both::new();
    let door = both.find("Door");
    assert!(find(&both.seen, "ServerStorage").is_some());
    assert_eq!(both.watching.origin(door), Some(&Origin::Place(2)));
    let (workspace, game_door) = (both.workspace, both.door);
    both.game
        .set(game_door, "Transparency", Value::Number(0.25))
        .unwrap();
    both.game.set(game_door, "Name", "Gate".into()).unwrap();
    let made = put(&mut both.game, "Model", "Made by a script", workspace);
    put(&mut both.game, "Part", "Leg", workspace);
    both.turn();
    assert_eq!(transparency(&both.seen, door), Value::Number(0.25));
    assert_eq!(both.find("Gate"), door);
    let seen = both.find("Made by a script");
    let maker = Origin::Script("Maker".to_owned(), 7);
    assert_eq!(both.watching.origin(seen), Some(&maker));
    // The engine's own is nobody's.
    assert_eq!(both.watching.origin(both.find("Leg")), None);
    both.game.destroy(made).unwrap();
    both.game.set_parent(game_door, None).unwrap();
    both.turn();
    assert!(find(&both.seen, "Made by a script").is_none());
    assert!(find(&both.seen, "Gate").is_none());
    // None of that was anything a person did.
    assert_eq!(both.watching.by_hand(door).count(), 0);
}

#[test]
fn what_a_person_changes_is_done_in_the_game_and_told_as_theirs() {
    let mut both = Both::new();
    let door = both.find("Door");
    let set = |both: &mut Both, to: f64| {
        let model = &mut both.seen;
        model.set(door, "Transparency", Value::Number(to)).unwrap();
    };
    set(&mut both, 0.5);
    both.turn();
    assert_eq!(transparency(&both.game, both.door), Value::Number(0.5));
    let by_hand: Vec<_> = both.watching.by_hand(door).collect();
    assert_eq!(by_hand, [(&"Transparency".into(), &Value::Number(0.5))]);
    // What the game says of the time before is not taken for news: the person is ahead.
    set(&mut both, 0.6);
    both.editor_turns();
    both.game_turns();
    set(&mut both, 0.7);
    both.editor_turns();
    assert_eq!(transparency(&both.seen, door), Value::Number(0.7));
    both.turn();
    assert_eq!(transparency(&both.game, both.door), Value::Number(0.7));
    assert_eq!(transparency(&both.seen, door), Value::Number(0.7));
    // One put back to what is usual is so in the game as well.
    both.seen.reset(door, "Transparency").unwrap();
    both.turn();
    assert_eq!(transparency(&both.game, both.door), Value::Number(0.0));
}

#[test]
fn what_a_person_makes_moves_and_deletes_is_the_same_one_on_both_sides() {
    let mut both = Both::new();
    let workspace = find(&both.seen, "Workspace").unwrap();
    let house = both.seen.create("Model").unwrap();
    both.seen.set(house, "Name", "House".into()).unwrap();
    let wall = put(&mut both.seen, "Part", "Wall", house);
    both.seen.set(house, "PrimaryPart", wall.into()).unwrap();
    both.seen.set_parent(house, Some(workspace)).unwrap();
    both.editor_turns();
    // Changed again before the game has a name for it.
    both.seen
        .set(wall, "Transparency", Value::Number(0.5))
        .unwrap();
    both.turn();
    both.turn();
    let count = both.seen.instance_count();
    let (theirs, game_wall) = (
        find(&both.game, "House").unwrap(),
        find(&both.game, "Wall").unwrap(),
    );
    assert_eq!(transparency(&both.game, game_wall), Value::Number(0.5));
    let primary = both.game.get(theirs, "PrimaryPart").unwrap();
    assert_eq!(primary, game_wall.into());
    assert_eq!(both.watching.origin(wall), Some(&Origin::Hand));
    let children = both.seen.children(workspace).unwrap();
    assert_eq!(children.iter().filter(|id| **id == house).count(), 1);
    assert_eq!(children.len(), 2);
    // Deleted, and put back: it is the one it was.
    both.seen.set_parent(house, None).unwrap();
    both.turn();
    assert!(find(&both.game, "House").is_none());
    both.seen.set_parent(house, Some(workspace)).unwrap();
    both.turn();
    both.turn();
    assert_eq!(find(&both.game, "House"), Some(theirs));
    assert_eq!(both.seen.children(house).unwrap(), [wall]);
    assert_eq!(both.seen.instance_count(), count);
    // One that the game did away with meanwhile is gone here, and a change to it is refused.
    let (door, game_door) = (both.find("Door"), both.door);
    both.game.destroy(game_door).unwrap();
    both.seen
        .set(door, "Transparency", Value::Number(1.0))
        .unwrap();
    both.editor_turns();
    let refused = both.turn();
    assert_eq!(refused, ["what was changed is no longer in the game"]);
    assert!(find(&both.seen, "Door").is_none());
}

#[test]
fn a_game_that_does_not_know_the_secret_is_not_heard() {
    let folder = placewright_testkit::process::folder(std::env::temp_dir(), "running", "secret");
    let (right, wrong) = (folder.join("right"), folder.join("wrong"));
    let listens = Listens::open(&right).unwrap();
    let text = std::fs::read_to_string(&right).unwrap();
    let mut said: serde_json::Value = serde_json::from_str(&text).unwrap();
    said["secret"] = "0".repeat(64).into();
    std::fs::write(&wrong, said.to_string()).unwrap();
    let bad = Line::connect(&wrong).unwrap();
    let good = Line::connect(&right).unwrap();
    let wait = |is: &mut dyn FnMut() -> bool| {
        let began = std::time::Instant::now();
        while !is() {
            assert!(began.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let mut line = None;
    wait(&mut || {
        line = listens.take();
        line.is_some()
    });
    let line = line.unwrap();
    line.send(b"here".to_vec());
    wait(&mut || good.hear() == Ok(Some(b"here".to_vec())));
    wait(&mut || bad.hear() == Err(()));
    assert!(listens.take().is_none());
    // And each end is told once the other is gone.
    drop(line);
    wait(&mut || good.hear() == Err(()));
    std::fs::remove_dir_all(folder).unwrap();
}
