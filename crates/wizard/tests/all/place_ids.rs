//! The ids of the places in the wizard, with no window: filled in from what the scripts
//! say, typed over, checked and written to the project file.

use crate::common;

use std::path::Path;

use placewright_packager::place_ids::Confidence;
use placewright_packager::project;
use placewright_wizard::{Step, Wizard};

const ONE: u64 = 7_000_000_000_001;
const TWO: u64 = 7_000_000_000_002;

fn teleport(id: u64) -> String {
    format!("game:GetService(\"TeleportService\"):Teleport({id}, player)")
}

/// A game of two places that teleport to each other.
fn two(folder: &Path) -> Wizard {
    let mut wizard = Wizard::new();
    wizard.start_new();
    let places = [("One.rbxlx", TWO), ("Two.rbxlx", ONE)];
    for (name, to) in places {
        let path = common::place_with_script(folder, name, &teleport(to));
        wizard.add_place(&path).unwrap();
    }
    wizard
}

fn ids(wizard: &Wizard) -> Vec<u64> {
    let places = &wizard.project().places;
    places.iter().map(|place| place.id).collect()
}

#[test]
fn ids_are_filled_in_from_the_scripts_and_written_to_the_project() {
    let folder = common::folder("ids-filled");
    let mut wizard = two(&folder);
    assert_eq!(ids(&wizard), [ONE, TWO]);
    let first = wizard.place_id(0).unwrap();
    assert!(!first.typed);
    assert_eq!(first.text, ONE.to_string());
    assert_eq!(first.guess, Some((ONE, Confidence::Likely)));
    assert!(first.why.starts_with("The other place teleports to it"));
    assert_eq!(first.problem, None);
    assert!(wizard.can_next());

    let path = folder.join(project::FILE_NAME);
    wizard.save_as(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(&format!("id = {ONE}\n")), "{text}");
    let mut again = Wizard::new();
    again.open(&path).unwrap();
    assert!(!again.changed());
    assert_eq!(ids(&again), [ONE, TWO]);
    assert!(
        again.place_id(0).unwrap().typed,
        "what a file gives is the developer's"
    );
}

#[test]
fn a_typed_id_is_kept_checked_and_can_be_taken_back() {
    let folder = common::folder("ids-typed");
    let mut wizard = two(&folder);
    // Each letter typed is taken as it comes.
    for text in ["7", "70", "705"] {
        wizard.type_place_id(1, text);
    }
    assert_eq!(ids(&wizard), [ONE, 705]);
    let second = wizard.place_id(1).unwrap();
    assert!(second.typed);
    assert_eq!(second.guess, Some((TWO, Confidence::Likely)));
    let lost: Vec<u64> = wizard
        .ids_of_no_place()
        .iter()
        .map(|left| left.id)
        .collect();
    assert_eq!(lost, [TWO], "the other place now teleports nowhere");

    for (text, problem) in [
        ("", "This place has no id"),
        ("5a", "A place's id is a whole number from 1"),
        ("0", "A place's id is a whole number from 1"),
    ] {
        wizard.type_place_id(1, text);
        let second = wizard.place_id(1).unwrap();
        assert_eq!(second.text, text);
        assert!(second.problem.unwrap().starts_with(problem), "{text:?}");
        assert!(!wizard.can_next() && wizard.check().is_err());
        assert!(wizard
            .problem(Step::Places)
            .unwrap()
            .starts_with("Two.rbxlx: "));
    }

    wizard.type_place_id(0, "9");
    wizard.type_place_id(1, "9");
    for index in [0, 1] {
        let problem = wizard.place_id(index).unwrap().problem.unwrap();
        assert!(problem.starts_with("Another place has the id 9"));
    }
    assert!(!wizard.can_next());
    wizard.use_guessed_id(1);
    wizard.use_guessed_id(0);
    assert_eq!(ids(&wizard), [ONE, TWO]);
    assert!(wizard.can_next());
}

#[test]
fn an_id_that_cannot_be_told_is_asked_for() {
    let folder = common::folder("ids-asked");
    let mut wizard = Wizard::new();
    wizard.start_new();
    let made = "local T = game:GetService(\"TeleportService\")\n\
                T:Teleport(store:GetAsync(\"next\"), player)";
    let path = common::place_with_script(&folder, "One.rbxlx", made);
    wizard.add_place(&path).unwrap();
    // Alone, it needs none and nothing is asked.
    assert!(!wizard.needs_place_ids() && wizard.can_next());
    assert_eq!(ids(&wizard), [1]);

    let other = common::small_place(&folder, "Two.rbxlx");
    wizard.add_place(&other).unwrap();
    assert!(!wizard.can_next());
    assert_eq!(wizard.place_id(0).unwrap().text, "");
    assert_eq!(
        wizard.untold_teleports(),
        ["One: Workspace.Main:2: Teleport: the id comes from a data store"]
    );
    wizard.type_place_id(0, "11");
    wizard.type_place_id(1, "12");
    assert!(wizard.can_next());
    wizard.remove_place(1);
    assert!(wizard.can_next());
}

#[test]
fn a_project_whose_places_have_no_ids_is_opened_with_them_filled_in() {
    let folder = common::folder("ids-missing");
    two(&folder);
    let path = folder.join(project::FILE_NAME);
    let text =
        "[game]\nname = \"G\"\n\n[[places]]\nfile = \"One.rbxlx\"   # the hub\nstart = true\n\
                \n[[places]]\nfile = \"Two.rbxlx\"\n";
    std::fs::write(&path, text).unwrap();
    let mut wizard = Wizard::new();
    wizard.open(&path).unwrap();
    assert!(wizard.changed(), "there are ids to save");
    assert_eq!(ids(&wizard), [ONE, TWO]);
    wizard.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("# the hub"), "{text}");
    let back = project::read(&path).unwrap();
    assert_eq!((back.places[0].id, back.places[1].id), (ONE, TWO));
}
