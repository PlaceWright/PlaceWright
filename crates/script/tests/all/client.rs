//! Client scripts: which scripts run for the local player, and when they start.
//! Also `Workspace:Raycast`, which the default camera script stands on.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::world::{Filter, PartHit, PartWorld};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_script::{OutputLevel, Runtime};

struct World {
    model: Rc<RefCell<DataModel>>,
    runtime: Runtime,
    output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
    player: InstanceId,
}

impl World {
    /// A tree with a `Player` that has its three containers, as a joined player has.
    fn new(immediate: bool) -> World {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        if immediate {
            let behavior = Value::enum_item("SignalBehavior", 1);
            model.set(workspace, "SignalBehavior", behavior).unwrap();
        }
        let players = model.create_service("Players").unwrap();
        let player = model.create_unchecked("Player").unwrap();
        for class in ["PlayerScripts", "PlayerGui", "Backpack"] {
            let container = model.create_unchecked(class).unwrap();
            model.set_parent(container, Some(player)).unwrap();
        }
        model.set_parent(player, Some(players)).unwrap();
        let local = Value::Instance(Some(player));
        model.set_unchecked(players, "LocalPlayer", local).unwrap();
        model.take_pending();

        let crate::support::World {
            model,
            runtime,
            output,
        } = crate::support::World::on(model);
        World {
            model,
            runtime,
            output,
            player,
        }
    }

    fn container(&self, class: &str) -> InstanceId {
        let model = self.model.borrow();
        model
            .find_first_child_of_class(self.player, class)
            .unwrap()
            .unwrap()
    }

    fn service(&self, class: &str) -> InstanceId {
        self.model.borrow_mut().create_service(class).unwrap()
    }

    /// A script of `class` named `name` that prints its name, not yet in the tree.
    fn script(&self, class: &str, name: &str) -> InstanceId {
        let mut model = self.model.borrow_mut();
        let script = model.create_unchecked(class).unwrap();
        model.set(script, "Name", Value::string(name)).unwrap();
        let source = Value::string("print(script.Name)");
        model.set_unchecked(script, "Source", source).unwrap();
        script
    }

    fn add(&self, class: &str, name: &str, parent: InstanceId) -> InstanceId {
        let script = self.script(class, name);
        self.model
            .borrow_mut()
            .set_parent(script, Some(parent))
            .unwrap();
        script
    }

    /// A model under `Workspace` holding a `LocalScript` of the given name.
    fn character(&self, script: &str) -> InstanceId {
        let workspace = self.service("Workspace");
        let character = {
            let mut model = self.model.borrow_mut();
            model.create("Model").unwrap()
        };
        self.add("LocalScript", script, character);
        self.model
            .borrow_mut()
            .set_parent(character, Some(workspace))
            .unwrap();
        character
    }

    fn printed(&self) -> Vec<String> {
        let output = self.output.borrow();
        for (level, text) in output.iter() {
            assert_ne!(*level, OutputLevel::Error, "{text}");
        }
        output.iter().map(|(_, text)| text.clone()).collect()
    }
}

#[test]
fn client_scripts_run_in_the_local_players_containers_and_nowhere_else() {
    let world = World::new(false);
    let character = world.character("InCharacter");
    let set = Value::Instance(Some(character));
    world
        .model
        .borrow_mut()
        .set(world.player, "Character", set)
        .unwrap();
    world.add("LocalScript", "InFirst", world.service("ReplicatedFirst"));
    world.add("LocalScript", "InScripts", world.container("PlayerScripts"));
    world.add("LocalScript", "InGui", world.container("PlayerGui"));
    world.add("LocalScript", "InBackpack", world.container("Backpack"));
    // Not places a client script runs.
    world.add("LocalScript", "InWorkspace", world.service("Workspace"));
    world.add(
        "LocalScript",
        "InStorage",
        world.service("ReplicatedStorage"),
    );
    world.add("LocalScript", "InPlayer", world.player);
    let starter = world.service("StarterPlayer");
    world.add("LocalScript", "InStarter", starter);
    // A server script in a client container is not a client script.
    world.add(
        "Script",
        "ServerInScripts",
        world.container("PlayerScripts"),
    );
    // One for the client is, and a disabled script is not started.
    let for_client = world.add("Script", "ClientScript", world.container("PlayerScripts"));
    let off = world.add("LocalScript", "Disabled", world.container("PlayerScripts"));
    {
        let mut model = world.model.borrow_mut();
        let client = Value::enum_item("RunContext", 2);
        model.set(for_client, "RunContext", client).unwrap();
        model.set(off, "Disabled", Value::Bool(true)).unwrap();
    }

    // The server's start runs none of them.
    assert_eq!(world.runtime.start_scripts(), 0);
    assert_eq!(world.printed(), Vec::<String>::new());

    assert_eq!(world.runtime.start_client_scripts(world.player), 6);
    assert_eq!(
        world.printed(),
        [
            "InFirst",
            "InScripts",
            "ClientScript",
            "InGui",
            "InBackpack",
            "InCharacter"
        ]
    );
    // Naming the player again starts nothing twice.
    assert_eq!(world.runtime.start_client_scripts(world.player), 0);
    assert_eq!(world.printed().len(), 6);
}

#[test]
fn a_runtime_with_no_local_player_runs_no_client_script() {
    let world = World::new(false);
    world.add("LocalScript", "InScripts", world.container("PlayerScripts"));
    world.runtime.start_scripts();
    for _ in 0..3 {
        world.runtime.step(1.0 / 60.0);
    }
    assert_eq!(world.printed(), Vec::<String>::new());
}

#[test]
fn a_client_script_that_arrives_later_starts_once() {
    for immediate in [false, true] {
        let world = World::new(immediate);
        assert_eq!(world.runtime.start_client_scripts(world.player), 0);

        // Parented by the host: it starts when the arrival is delivered.
        let folder = world.model.borrow_mut().create("Folder").unwrap();
        world.add("LocalScript", "Late", folder);
        let scripts = world.container("PlayerScripts");
        world
            .model
            .borrow_mut()
            .set_parent(folder, Some(scripts))
            .unwrap();
        world.runtime.step(1.0 / 60.0);
        assert_eq!(world.printed(), ["Late"]);

        // Made by a script.
        world.runtime.run_source(
            "test",
            r#"
            local made = Instance.new("LocalScript")
            made.Name = "Made"
            made.Parent = game:GetService("Players").LocalPlayer.PlayerGui
            made.Parent = nil
            made.Parent = game:GetService("Players").LocalPlayer.Backpack
            "#,
        );
        world.runtime.step(1.0 / 60.0);
        // It has no source, so it prints nothing, and it raised nothing.
        assert_eq!(world.printed(), ["Late"]);
    }
}

#[test]
fn the_scripts_of_each_new_character_start() {
    for immediate in [false, true] {
        let world = World::new(immediate);
        world.runtime.start_client_scripts(world.player);

        // The character is in the tree before the player names it, as a server
        // that builds it under `Workspace` first leaves it.
        let first = world.character("First");
        world.runtime.step(1.0 / 60.0);
        assert_eq!(world.printed(), Vec::<String>::new());
        let set = Value::Instance(Some(first));
        world
            .model
            .borrow_mut()
            .set(world.player, "Character", set)
            .unwrap();
        world.runtime.step(1.0 / 60.0);
        assert_eq!(world.printed(), ["First"]);

        // A script copied into the character afterwards starts too.
        world.add("LocalScript", "Copied", first);
        world.runtime.step(1.0 / 60.0);
        assert_eq!(world.printed(), ["First", "Copied"]);

        // The next character, named before it is in the tree.
        let second = {
            let mut model = world.model.borrow_mut();
            model.destroy(first).unwrap();
            model.create("Model").unwrap()
        };
        world.add("LocalScript", "Second", second);
        {
            let mut model = world.model.borrow_mut();
            let set = Value::Instance(Some(second));
            model.set(world.player, "Character", set).unwrap();
            let workspace = model.service("Workspace");
            model.set_parent(second, workspace).unwrap();
        }
        world.runtime.step(1.0 / 60.0);
        assert_eq!(world.printed(), ["First", "Copied", "Second"]);
    }
}

#[test]
fn a_client_script_knows_itself_and_reports_under_its_full_name() {
    let world = World::new(false);
    let script = world.add("LocalScript", "Broken", world.container("PlayerScripts"));
    let source = Value::string("assert(script:IsA('LocalScript'))\nerror('oops')");
    world
        .model
        .borrow_mut()
        .set_unchecked(script, "Source", source)
        .unwrap();
    world.runtime.start_client_scripts(world.player);
    let output = world.output.borrow();
    assert_eq!(output.len(), 1);
    assert_eq!(output[0].0, OutputLevel::Error);
    assert!(
        output[0]
            .1
            .starts_with("Players.Player.PlayerScripts.Broken:2: oops"),
        "{}",
        output[0].1
    );
}

/// A world with parts along the way of one ray.
struct Row([(InstanceId, f32); 2]);

impl PartWorld for Row {
    fn cast(
        &self,
        _: &DataModel,
        origin: [f32; 3],
        direction: [f32; 3],
        filter: &Filter,
    ) -> Option<PartHit> {
        assert_eq!(origin, [0.0, 5.0, 0.0]);
        assert_eq!(direction, [0.0, 0.0, -100.0]);
        let hit = self.0.into_iter().find(|(part, _)| !(filter.skip)(*part));
        hit.map(|(part, distance)| PartHit {
            part,
            material: None,
            distance,
            point: [0.0, 5.0, -distance],
            normal: [0.0, 0.0, 1.0],
        })
    }
}

#[test]
fn a_ray_is_cast_by_the_host_and_filtered_by_the_params() {
    let world = World::new(false);
    let workspace = world.service("Workspace");
    let (wall, post) = {
        let mut model = world.model.borrow_mut();
        let folder = model.create("Folder").unwrap();
        model.set_parent(folder, Some(workspace)).unwrap();
        let wall = model.create("Part").unwrap();
        model.set(wall, "Name", Value::string("Wall")).unwrap();
        model.set_parent(wall, Some(folder)).unwrap();
        let post = model.create("Part").unwrap();
        model.set(post, "Name", Value::string("Post")).unwrap();
        model.set_parent(post, Some(workspace)).unwrap();
        (wall, post)
    };
    world.runtime.run_source(
        "test",
        r#"print(workspace:Raycast(Vector3.new(0, 5, 0), Vector3.new(0, 0, -100)))"#,
    );
    assert_eq!(world.printed(), ["nil"], "with no host ray cast");
    world.output.borrow_mut().clear();

    // A world with the wall 10 studs along the ray and the post 20 along it.
    world
        .runtime
        .set_world(Rc::new(Row([(wall, 10.0), (post, 20.0)])));
    world.runtime.run_source(
        "test",
        r#"
        local origin, direction = Vector3.new(0, 5, 0), Vector3.new(0, 0, -100)
        local hit = workspace:Raycast(origin, direction)
        print(hit.Instance.Name, hit.Position, hit.Normal, hit.Distance, hit.Material)

        local params = RaycastParams.new()
        print(params.FilterType, #params.FilterDescendantsInstances)
        params.FilterDescendantsInstances = { workspace.Folder }
        print(workspace:Raycast(origin, direction, params).Instance.Name)
        params.FilterDescendantsInstances = { workspace.Folder, workspace.Post }
        print(workspace:Raycast(origin, direction, params))

        params.FilterType = Enum.RaycastFilterType.Include
        params.FilterDescendantsInstances = { workspace.Post }
        print(workspace:Raycast(origin, direction, params).Instance.Name)

        print(pcall(function() return workspace:Raycast(origin) end))
        print(pcall(function() return workspace:Raycast(origin, 5) end))
        print(pcall(function() return game:Raycast(origin, direction) end))
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "Wall 0, 5, -10 0, 0, 1 10 Enum.Material.Plastic",
            "Enum.RaycastFilterType.Exclude 0",
            "Post",
            "nil",
            "Post",
            "false test:17: Argument 2 missing or nil",
            "false test:18: Unable to cast double to Vector3",
            "false test:19: Raycast is not a valid member of DataModel \"Game\"",
        ]
    );
}
