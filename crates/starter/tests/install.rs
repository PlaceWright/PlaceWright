//! Which default scripts go into a place, and how starter scripts and settings reach
//! a player and each of its characters.

mod support;

use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_starter::defaults::{
    self, Wanted, ANIMATE, CAMERA, CONTROL, HEALTH, NAMES, NOTIFICATIONS, PLAYER_LIST,
    PLAYER_MODULE, SELECTION, SOUNDS, SPEED, TOOLS,
};
use placewright_starter::starter;
use support::{add_script, place, starter_container, World};

fn names(model: &DataModel, parent: InstanceId) -> Vec<String> {
    let children = model.children(parent).unwrap();
    children
        .into_iter()
        .map(|child| model.name(child).unwrap().to_string())
        .collect()
}

#[test]
fn a_place_with_no_scripts_of_its_own_gets_them_all() {
    let mut model = place();
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            "PlayerModule",
            "DefaultControl",
            "DefaultCamera",
            "DefaultAnimate",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    let character_scripts = starter_container(&model, "StarterCharacterScripts");
    assert_eq!(
        names(&model, player_scripts),
        [
            "PlayerModule",
            "DefaultControl",
            "DefaultCamera",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );
    assert_eq!(names(&model, character_scripts), ["DefaultAnimate"]);
    for child in model.children(player_scripts).unwrap() {
        let is_module = &*model.name(child).unwrap() == "PlayerModule";
        let class = if is_module {
            "ModuleScript"
        } else {
            "LocalScript"
        };
        assert_eq!(&*model.class_name(child).unwrap(), class);
    }

    // A second time adds nothing.
    let again = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(again.scripts, Vec::<&str>::new());
    assert_eq!(names(&model, player_scripts).len(), 11);
}

#[test]
fn a_place_with_no_starter_player_gets_the_containers_too() {
    let mut model = DataModel::new(std::rc::Rc::new(placewright_classdata::class_db()));
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(installed.scripts.len(), 12);
    let character_scripts = starter_container(&model, "StarterCharacterScripts");
    assert_eq!(names(&model, character_scripts), ["DefaultAnimate"]);
}

#[test]
fn a_places_own_scripts_replace_the_defaults() {
    // Its own player module replaces the control and the camera together.
    let mut model = place();
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    add_script(
        &mut model,
        "ModuleScript",
        "PlayerModule",
        "return {}",
        player_scripts,
    );
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            "DefaultAnimate",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );

    // Its own animation script replaces ours.
    let mut model = place();
    let character_scripts = starter_container(&model, "StarterCharacterScripts");
    add_script(&mut model, "LocalScript", "Animate", "", character_scripts);
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            "PlayerModule",
            "DefaultControl",
            "DefaultCamera",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );
    assert_eq!(names(&model, character_scripts), ["Animate"]);

    // Its own character sounds script replaces ours.
    let mut model = place();
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    let name = defaults::PLACE_CHARACTER_SOUNDS;
    add_script(&mut model, "LocalScript", name, "", player_scripts);
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            PLAYER_MODULE.name,
            CONTROL.name,
            CAMERA.name,
            ANIMATE.name,
            TOOLS.name,
            SPEED.name,
            NAMES.name,
            PLAYER_LIST.name,
            SELECTION.name,
            NOTIFICATIONS.name,
            HEALTH.name
        ]
    );

    // One of our own names replaces that script alone.
    let mut model = place();
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    add_script(&mut model, "LocalScript", CAMERA.name, "", player_scripts);
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            PLAYER_MODULE.name,
            CONTROL.name,
            ANIMATE.name,
            SOUNDS.name,
            TOOLS.name,
            SPEED.name,
            NAMES.name,
            PLAYER_LIST.name,
            SELECTION.name,
            NOTIFICATIONS.name,
            HEALTH.name,
        ]
    );

    // A place that asks for no player module gets no control and no camera.
    let mut model = place();
    let starter_player = model.service("StarterPlayer").unwrap();
    model
        .set(
            starter_player,
            "CreateDefaultPlayerModule",
            Value::Bool(false),
        )
        .unwrap();
    let installed = defaults::install(&mut model, Wanted::ALL).unwrap();
    assert_eq!(
        installed.scripts,
        [
            "DefaultAnimate",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );
}

#[test]
fn the_host_chooses_which_defaults_it_wants() {
    let mut model = place();
    let wanted = Wanted {
        control: false,
        camera: false,
        animate: true,
        sounds: false,
        tools: false,
        speed: false,
        names: false,
        player_list: false,
        selection: false,
        notifications: false,
        health: false,
    };
    let installed = defaults::install(&mut model, wanted).unwrap();
    assert_eq!(installed.scripts, ["DefaultAnimate"]);
}

#[test]
fn a_player_takes_the_settings_and_scripts_of_the_starter_containers() {
    let mut model = place();
    let starter_player = model.service("StarterPlayer").unwrap();
    let player_scripts = starter_container(&model, "StarterPlayerScripts");
    let folder = model.create("Folder").unwrap();
    model.set_parent(folder, Some(player_scripts)).unwrap();
    add_script(&mut model, "LocalScript", "Inner", "", folder);
    add_script(&mut model, "LocalScript", "Outer", "", player_scripts);
    let lock_first_person = Value::enum_item("CameraMode", 1);
    model
        .set(starter_player, "CameraMode", lock_first_person.clone())
        .unwrap();
    model
        .set(starter_player, "EnableMouseLockOption", Value::Bool(false))
        .unwrap();

    let player = model.create_unchecked("Player").unwrap();
    starter::copy_player_settings(&mut model, player).unwrap();
    assert_eq!(model.get(player, "CameraMode"), Ok(lock_first_person));
    assert_eq!(
        model.get(player, "CameraMaxZoomDistance"),
        Ok(Value::Number(128.0))
    );
    assert_eq!(
        model.get(player, "CameraMinZoomDistance"),
        Ok(Value::Number(0.5))
    );
    assert_eq!(
        model.get(player, "DevEnableMouseLock"),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        model.get(player, "DevComputerMovementMode"),
        Ok(Value::enum_item("DevComputerMovementMode", 0))
    );

    assert_eq!(starter::copy_player_scripts(&mut model, player), Ok(2));
    let scripts = model
        .find_first_child_of_class(player, "PlayerScripts")
        .unwrap()
        .unwrap();
    assert_eq!(names(&model, scripts), ["Folder", "Outer"]);
    let copy = model.find_first_child(scripts, "Folder").unwrap().unwrap();
    assert_ne!(copy, folder);
    assert_eq!(names(&model, copy), ["Inner"]);
    // The originals stay where they were, and a second copy adds nothing.
    assert_eq!(names(&model, player_scripts), ["Folder", "Outer"]);
    assert_eq!(starter::copy_player_scripts(&mut model, player), Ok(0));
}

#[test]
fn every_character_of_an_attached_player_gets_the_character_scripts() {
    let model = std::rc::Rc::new(std::cell::RefCell::new(place()));
    let (player, first) = {
        let mut model = model.borrow_mut();
        let character_scripts = starter_container(&model, "StarterCharacterScripts");
        add_script(&mut model, "LocalScript", "Health", "", character_scripts);
        let player = model.create_unchecked("Player").unwrap();
        let first = model.create("Model").unwrap();
        let set = Value::Instance(Some(first));
        model.set(player, "Character", set).unwrap();
        model.take_pending();
        (player, first)
    };
    starter::attach(&model, player).unwrap();
    assert_eq!(names(&model.borrow(), first), ["Health"]);

    // A character announced by the server's signal.
    let second = {
        let mut model = model.borrow_mut();
        let second = model.create("Model").unwrap();
        let set = Value::Instance(Some(second));
        model.set_quietly(player, "Character", set.clone()).unwrap();
        model
            .fire(player, &Signal::named("CharacterAdded"), &[set])
            .unwrap();
        second
    };
    placewright_core::flush(&model).unwrap();
    assert_eq!(names(&model.borrow(), second), ["Health"]);

    // A character a script names by setting the property, and both at once.
    let third = {
        let mut model = model.borrow_mut();
        let third = model.create("Model").unwrap();
        let set = Value::Instance(Some(third));
        model.set(player, "Character", set.clone()).unwrap();
        model
            .fire(player, &Signal::named("CharacterAdded"), &[set])
            .unwrap();
        third
    };
    placewright_core::flush(&model).unwrap();
    assert_eq!(names(&model.borrow(), third), ["Health"]);
}

#[test]
fn a_joined_player_runs_the_defaults_and_a_respawned_character_animates() {
    let world = World::new();
    let scripts = world.child(world.player, "PlayerScripts").unwrap();
    assert_eq!(
        names(&world.model.borrow(), scripts),
        [
            "PlayerModule",
            "DefaultControl",
            "DefaultCamera",
            "DefaultSounds",
            "DefaultTools",
            "DefaultSpeed",
            "DefaultNames",
            "DefaultPlayerList",
            "DefaultSelection",
            "DefaultNotifications",
            "DefaultHealth"
        ]
    );
    let first = world.character();
    assert!(world.child(first, "DefaultAnimate").is_some());
    world.frames(30);
    assert_eq!(world.playing(), ["idle"]);
    let died = |character| {
        let root = world.child(character, "HumanoidRootPart")?;
        world.child(root, "Died")
    };
    assert!(died(first).is_some());

    world.eval(r#"game:GetService("Players").LocalPlayer:LoadCharacter()"#);
    world.frames(30);
    let second = world.character();
    assert_ne!(first, second);
    assert!(world.child(second, "DefaultAnimate").is_some());
    assert_eq!(world.playing(), ["idle"]);
    assert!(died(second).is_some());
    let subject = world.eval("print(workspace.CurrentCamera.CameraSubject:GetFullName())");
    assert_eq!(subject, ["Workspace.Player.Humanoid"]);
    let distance = world.camera_distance();
    assert!((distance - 12.5).abs() < 0.1, "{distance}");
}
