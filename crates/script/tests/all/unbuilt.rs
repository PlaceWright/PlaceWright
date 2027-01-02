//! What a script is told when it uses a member Roblox has and this engine does not, one
//! Roblox keeps from games, or a name that is nobody's.
//!
//! No test names a member that is not built: each looks one up in the table of the script
//! API, so none breaks when one is built.

use std::collections::BTreeMap;

use placewright_classdata::api::{api, withheld, ApiClass};
use placewright_core::{InstanceId, Value};
use placewright_script::OutputLevel;

use crate::support::World;

const KINDS: [&str; 4] = ["method", "property", "event", "callback"];

/// The members of a class itself that a game's script may use, with the kind of each.
fn usable(class: &ApiClass) -> Vec<(&'static str, &'static str)> {
    let may = |needs: Option<u64>| withheld(needs).is_none();
    let methods = class.methods.iter().chain(&class.waiting);
    let mut all = Vec::new();
    all.extend(methods.filter(|m| may(m.call)).map(|m| ("method", m.name)));
    let properties = class.properties.iter().filter(|p| may(p.read));
    all.extend(properties.map(|p| ("property", p.name)));
    let events = class.events.iter().filter(|e| may(e.listen));
    all.extend(events.map(|e| ("event", e.name)));
    let callbacks = class.callbacks.iter().filter(|c| may(c.set));
    all.extend(callbacks.map(|c| ("callback", c.name)));
    all
}

/// An instance of a class, where scripts find it as `shared.it`.
fn place(world: &World, class: &str) -> InstanceId {
    let mut model = world.model.borrow_mut();
    let root = model.root();
    let id = if class == "DataModel" {
        root
    } else if let Some(service) = model.service(class) {
        service
    } else {
        model.create_unchecked(class).unwrap()
    };
    let holder = model.service("ServerScriptService").unwrap();
    let to = model.find_first_child(holder, "It").unwrap();
    let to = to.unwrap_or_else(|| {
        let to = model.create("ObjectValue").unwrap();
        model.set(to, "Name", Value::string("It")).unwrap();
        model.set_parent(to, Some(holder)).unwrap();
        to
    });
    model
        .set(to, "Value", Value::Instance(Some(id)))
        .expect("it is set");
    drop(model);
    world.run("shared.it = game:GetService('ServerScriptService').It.Value");
    id
}

/// What of `names` a read does not find on an instance of the class, of what Roblox has.
fn missing(world: &World, class: &str, names: &[&str]) -> Vec<String> {
    place(world, class);
    world.clear();
    let names: Vec<String> = names.iter().map(|name| format!("{name:?}")).collect();
    world.run(&format!(
        "for _, name in {{ {} }} do
            local ok, why = pcall(function() return shared.it[name] end)
            if not ok and string.find(why, 'PlaceWright has not built', 1, true) then
                print(name)
            end
        end",
        names.join(", ")
    ));
    world.of(OutputLevel::Print)
}

/// A member of each kind that is not built, if there is one: the kind, the class and the
/// name. The class is one a script could hold.
fn examples(world: &World) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut found: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for class in api()
        .classes()
        .filter(|c| withheld(Some(c.needs)).is_none())
    {
        let members: Vec<_> = usable(class)
            .into_iter()
            .filter(|(kind, _)| !found.contains_key(kind))
            .collect();
        let names: Vec<&str> = members.iter().map(|(_, name)| *name).collect();
        if names.is_empty() {
            continue;
        }
        let missing = missing(world, class.name, &names);
        for (kind, name) in members {
            if missing.iter().any(|missing| missing == name) {
                found.entry(kind).or_insert((class.name, name));
            }
        }
    }
    let found = found.into_iter();
    found
        .map(|(kind, (class, name))| (kind, class, name))
        .collect()
}

#[test]
fn a_member_that_is_not_built_says_so() {
    let found = examples(&World::real());
    assert!(!found.is_empty(), "is everything built?");
    for (kind, class, name) in found {
        assert!(KINDS.contains(&kind));
        // A runtime that has told of nothing yet.
        let world = World::real();
        place(&world, class);
        world.clear();
        world.run(&format!(
            "local function use() return shared.it.{name} end
            for _ = 1, 3 do
                print(pcall(use))
            end"
        ));
        let article = if kind == "event" { "an" } else { "a" };
        let error = format!(
            "false test:1: {name} is {article} {kind} of {class} that PlaceWright has not built"
        );
        assert_eq!(world.of(OutputLevel::Print), [&*error, &*error, &*error]);
        assert_eq!(
            world.of(OutputLevel::Warn),
            [format!(
                "PlaceWright has not built {class}.{name} ({kind}), first used by test, line 1"
            )]
        );
    }
}

/// The small class data has parts without most of their properties.
const MISSING: &str = "CanCollide";

#[test]
fn a_property_is_told_of_by_a_read_and_a_write_and_by_the_class_that_has_it() {
    let world = World::new();
    world.run(&format!(
        "local part = Instance.new('Part')
        print(pcall(function() part.{MISSING} = true end))
        print(pcall(function() return part.{MISSING} end))
        print(pcall(function() part:GetPropertyChangedSignal('{MISSING}') end))"
    ));
    let why = |line| {
        format!(
            "false test:{line}: {MISSING} is a property of BasePart that PlaceWright has not built"
        )
    };
    assert_eq!(world.of(OutputLevel::Print), [why(2), why(3), why(4)]);
    assert_eq!(
        world.of(OutputLevel::Warn),
        [format!(
            "PlaceWright has not built BasePart.{MISSING} (property), first used by test, line 2"
        )]
    );
}

#[test]
fn each_side_tells_of_it_once_and_no_listener_hears() {
    for world in [World::new(), World::new()] {
        world.run(&format!(
            "local part = Instance.new('Part')
            for _ = 1, 100 do
                pcall(function() return part.{MISSING} end)
            end"
        ));
        assert_eq!(world.of(OutputLevel::Warn).len(), 1);
    }

    let world = World::played();
    let (_, class, name) = examples(&World::real())[0];
    place(&world, class);
    world.clear();
    world.run(&format!(
        "local log = game:GetService('LogService')
        log.MessageOut:Connect(function(text) print('heard', text) end)
        pcall(function() return shared.it.{name} end)
        print(#log:GetLogHistory())"
    ));
    world.steps(2);
    assert_eq!(world.of(OutputLevel::Warn).len(), 1);
    assert!(world
        .of(OutputLevel::Print)
        .iter()
        .all(|line| !line.contains("has not built")));
}

#[test]
fn a_child_of_the_name_is_found_first() {
    let world = World::new();
    world.run(&format!(
        "local part = Instance.new('Part')
        local child = Instance.new('Folder')
        child.Name = '{MISSING}'
        child.Parent = part
        print(part.{MISSING} == child)"
    ));
    assert_eq!(world.of(OutputLevel::Print), ["true"]);
    assert_eq!(world.of(OutputLevel::Warn), [""; 0]);
}

#[test]
fn a_name_that_is_nobodys_is_as_it_was() {
    let world = World::real();
    world.run(
        "local part = Instance.new('Part')
        local function try(f) print(select(2, pcall(f))) end
        try(function() return part.Nope end)
        try(function() part.Nope = 1 end)
        -- A method is nothing to write to, built or not, and nor is an event.
        try(function() part.GetMass = 1 end)
        try(function() part.Touched = 1 end)
        -- Only files have it.
        try(function() return part.NetworkIsSleeping end)
        try(function() part:GetPropertyChangedSignal('Nope') end)",
    );
    assert_eq!(
        world.of(OutputLevel::Print),
        [
            "test:3: Nope is not a valid member of Part \"Part\"",
            "test:4: Nope is not a valid member of Part \"Part\"",
            "test:6: GetMass is not a valid member of Part \"Part\"",
            "test:7: Touched is not a valid member of Part \"Part\"",
            "test:9: NetworkIsSleeping is not a valid member of Part \"Part\"",
            "test:10: Nope is not a valid property name.",
        ]
    );
    assert_eq!(world.of(OutputLevel::Warn), [""; 0]);
}

/// As Studio was seen to word each, in a game's own script.
#[test]
fn what_roblox_keeps_from_games_is_refused_and_not_told_of() {
    let world = World::real();
    world.run(
        "local part = Instance.new('Part')
        local function try(f, ...) print(select(2, pcall(f, ...))) end
        -- Reading a method is no error; calling it is.
        local cost = part.GetPhysicsCost
        print(type(cost), cost == part.GetPhysicsCost)
        try(function() return part:GetPhysicsCost() end)
        try(game.GetJobsInfo, game)
        try(function() return game.ScreenshotReady end)
        try(function() return game:GetService('GuiService').SendCoreUiNotification end)
        try(function() game:GetService('GuiService').SendCoreUiNotification = print end)
        -- One that is built and only ever set.
        try(function() return game.OnClose end)",
    );
    assert_eq!(
        world.of(OutputLevel::Print),
        [
            "function true",
            "test:6: The current thread cannot call 'GetPhysicsCost' (lacking capability RobloxScript)",
            "The current thread cannot call 'GetJobsInfo' (lacking capability Plugin)",
            "test:8: The current thread cannot connect 'ScreenshotReady' (lacking capability RobloxScript)",
            "test:9: SendCoreUiNotification is a callback member of GuiService; you can only set the callback value, get is not available",
            "test:10: The current thread cannot assign 'SendCoreUiNotification' (lacking capability RobloxScript)",
            "test:12: OnClose is a callback member of DataModel; you can only set the callback value, get is not available",
        ]
    );
    assert_eq!(world.of(OutputLevel::Warn), [""; 0]);
}

/// The small class data lacks most classes.
#[test]
fn a_class_that_is_not_there_says_so() {
    let world = World::new();
    world.run(
        "print(pcall(function() return Instance.new('Sparkles') end))
        print(pcall(function() return Instance.new('Nope') end))
        print(pcall(function() return game:GetService('Lighting') end))
        print(pcall(function() return game:GetService('Nope') end))
        print(pcall(function() return Instance.new('PluginAction') end))",
    );
    assert_eq!(
        world.of(OutputLevel::Print),
        [
            "false test:1: Sparkles is a class that PlaceWright has not built",
            "false test:2: Unable to create an Instance of type \"Nope\"",
            "false test:3: Lighting is a service that PlaceWright has not built",
            "false test:4: 'Nope' is not a valid Service name",
            "false test:5: The current thread cannot create 'PluginAction' (lacking capability Plugin)",
        ]
    );
    assert_eq!(
        world.of(OutputLevel::Warn),
        [
            "PlaceWright has not built Sparkles (class), first used by test, line 1",
            "PlaceWright has not built Lighting (service), first used by test, line 3",
        ]
    );
}

/// Counts what is missing, by class, for whoever chooses what to build next:
/// `cargo test -p placewright-script --test all count_what_is_missing -- --ignored --nocapture`.
#[test]
#[ignore = "a count to read, and no check"]
fn count_what_is_missing() {
    let world = World::played();
    let mut by_class = Vec::new();
    let mut total = 0;
    let open = |class: &&ApiClass| withheld(Some(class.needs)).is_none();
    for class in api().classes().filter(open) {
        let names: Vec<&str> = usable(class).iter().map(|(_, name)| *name).collect();
        let mut gone = missing(&world, class.name, &names);
        // `Object` has what no bare object of ours has and every instance does.
        if let Some(below) = class.subclasses.iter().find(|name| **name == "Instance") {
            gone = missing(&world, below, &names);
        }
        total += names.len();
        if !gone.is_empty() {
            by_class.push((gone.len(), names.len(), class.name, gone));
        }
    }
    by_class.sort_by_key(|(count, _, name, _)| (std::cmp::Reverse(*count), *name));
    let gone: usize = by_class.iter().map(|(count, ..)| count).sum();
    println!("{gone} of {total} missing, in {} classes", by_class.len());
    for (count, of, class, names) in &by_class {
        println!("{count:4} of {of:3}  {class}: {}", names.join(" "));
    }
}
