//! Finding players, and what is held by a handle.

use placewright_core::{players, Value};

use crate::tree_support::{model, named};

#[test]
fn players_are_found_by_their_service_and_their_character() {
    let dm = model();
    assert_eq!(players::all(&dm.borrow()), []);
    assert_eq!(players::local_player(&dm.borrow()), None);

    let service = dm.borrow_mut().create_service("Players").unwrap();
    let [one, two] = ["One", "Two"].map(|name| named(&dm, "Player", name));
    let other = named(&dm, "Folder", "Not a player");
    let body = named(&dm, "Folder", "Body");
    let mut dm = dm.borrow_mut();
    for id in [one, other, two] {
        dm.set_parent(id, Some(service)).unwrap();
    }
    assert_eq!(players::all(&dm), [one, two]);
    assert_eq!(players::local_player(&dm), None);
    assert_eq!(players::player_of(&dm, body), None);

    let set = |dm: &mut placewright_core::DataModel, id, property, to| {
        dm.set(id, property, Value::Instance(Some(to))).unwrap();
    };
    set(&mut dm, service, "LocalPlayer", one);
    set(&mut dm, two, "Character", body);
    assert_eq!(players::local_player(&dm), Some(one));
    assert_eq!(players::player_of(&dm, body), Some(two));
}

#[test]
fn a_handle_is_a_part_of_that_name() {
    let dm = model();
    let [tool, folder, part] = [("Folder", "Tool"), ("Folder", "Handle"), ("Part", "Grip")]
        .map(|(class, name)| named(&dm, class, name));
    let mut dm = dm.borrow_mut();
    dm.set_parent(part, Some(tool)).unwrap();
    assert_eq!(players::handle_of(&dm, tool), None);
    dm.set(part, "Name", Value::string("Handle")).unwrap();
    assert_eq!(players::handle_of(&dm, tool), Some(part));
    // Only the first of that name counts.
    dm.set_parent(part, None).unwrap();
    dm.set_parent(folder, Some(tool)).unwrap();
    dm.set_parent(part, Some(tool)).unwrap();
    assert_eq!(players::handle_of(&dm, tool), None);
}
