//! The wizard's Assets step, with no window and no network: a fake downloader, a cache
//! in the test's own folder and a key kept in memory. Every id and key is made up.

use crate::common;

use placewright_download::{Event, Failure, NamedKey};
use placewright_packager::assets::Status;
use placewright_wizard::assets::Fetch;
use placewright_wizard::keys::{File, KeyStore};
use placewright_wizard::{Notice, Step, Wizard};

use common::{wait_for_assets, Fake};

const KEY: &str = "made-up-secret-key";

#[test]
fn assets_are_listed_downloaded_and_retried() {
    let folder = common::folder("assets-state");
    let fake = Fake::new(&[801]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.next();
    assert_eq!(wizard.step(), Step::Assets);
    let counts = wizard.assets().counts();
    assert_eq!((counts.all, counts.missing), (3, 3));
    assert!(wizard.can_next(), "a missing asset stops nothing");

    // Not saved yet, there is no folder to put a file in.
    assert!(wizard.download_assets(false).is_err());
    assert!(wizard
        .attach_asset(801, &folder.join("Lobby.rbxlx"))
        .is_err());
    let path = folder.join("placewright.toml");
    wizard.save_as(&path).unwrap();

    // With no key nothing is asked for, and each asset says it needs one.
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    let state = |wizard: &Wizard, id| {
        let list = wizard.assets().list();
        let asset = list.iter().find(|asset| asset.id() == Some(id)).unwrap();
        wizard.assets().fetch_of(asset).cloned()
    };
    assert_eq!(state(&wizard, 801), Some(Fetch::Failed(Failure::NeedsKey)));
    assert_eq!(fake.given(), 0);

    let type_key = |wizard: &mut Wizard, name: &str, key: &str| {
        let typed = wizard.typed_key();
        (typed.name, typed.key) = (name.into(), key.into());
        wizard.keep_key()
    };
    assert!(type_key(&mut wizard, &"n".repeat(61), KEY).is_err());
    assert!(type_key(&mut wizard, "Mine", "two words").is_err());
    type_key(&mut wizard, "Group", "another").unwrap();
    type_key(&mut wizard, "Mine", "old").unwrap();
    type_key(&mut wizard, "Mine", &format!(" {KEY}\n")).unwrap();
    assert!(wizard.typed_key().key.is_empty());
    let names = |wizard: &Wizard| -> Vec<String> {
        let keys = wizard.assets().keys();
        keys.iter().map(|key| key.name.clone()).collect()
    };
    assert_eq!(names(&wizard), ["Group", "Mine"]);
    assert_eq!(wizard.assets().keys()[1].key.expose(), KEY);
    wizard.remove_key("Group").unwrap();
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    assert_eq!(state(&wizard, 801), Some(Fetch::Downloaded));
    assert_eq!(state(&wizard, 802), Some(Fetch::Failed(Failure::NotFound)));
    assert!(folder.join("assets/801.png").is_file());
    assert_eq!(wizard.assets().counts().used, 1);

    // One refused for good is asked for again by a retry alone, and nothing else is.
    assert_eq!(wizard.assets().wanted(false), [] as [u64; 0]);
    assert_eq!(wizard.assets().wanted(true), [802, 803]);
    fake.take_asked();
    fake.give(802);
    wizard.download_assets(true).unwrap();
    wait_for_assets(&mut wizard);
    assert_eq!(fake.take_asked(), [802, 803]);
    assert_eq!(wizard.assets().counts().downloaded, 2);

    // Asked for again, for a bad copy.
    wizard.download_again(801).unwrap();
    wait_for_assets(&mut wizard);
    assert_eq!(fake.take_asked(), [801]);

    // The key is in nothing the wizard wrote: not the project, its files or the cache.
    for (name, bytes) in common::files(&folder) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains(KEY), "{name} holds the key");
    }

    // A second project: its files come from the cache, with no request.
    let other = common::folder("assets-state-other");
    wizard.start_new();
    assert_eq!(names(&wizard), ["Mine"], "a key is for every project");
    wizard
        .add_place(&common::place_with_assets(&other, "Arena.rbxlx"))
        .unwrap();
    wizard.save_as(&other.join("placewright.toml")).unwrap();
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    let counts = wizard.assets().counts();
    assert_eq!((counts.cached, counts.downloaded), (2, 0));
    assert_eq!(fake.take_asked(), [803]);
    wizard.clear_cache().unwrap();
    assert_eq!(wizard.assets().cache().unwrap().size(), (0, 0));
    assert!(other.join("assets/801.png").is_file());
    wizard.remove_key("Mine").unwrap();
    assert!(wizard.assets().keys().is_empty());
}

#[test]
fn files_are_attached_dropped_and_looked_for() {
    let folder = common::folder("assets-files");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    wizard.next();
    let picture = folder.join("picture.png");
    std::fs::write(&picture, common::png()).unwrap();
    wizard.attach_asset(801, &picture).unwrap();
    assert!(folder.join("assets/801.png").is_file());

    // Dropped on this step, a file named for an id is that asset's.
    let named = folder.join("802.ogg");
    std::fs::write(&named, "OggS").unwrap();
    wizard.dropped(std::slice::from_ref(&named));
    assert!(matches!(wizard.notice, Some(Notice::Done(_))));
    assert_eq!(wizard.project().places.len(), 1);

    // Put in the folder by hand, seen when it is looked at again.
    std::fs::write(folder.join("assets/803.mesh"), "version 2.00").unwrap();
    wizard.look_at_assets().unwrap();
    let counts = wizard.assets().counts();
    assert_eq!((counts.used, counts.not_used, counts.missing), (1, 2, 0));

    // Two files for one asset stop the step until one goes.
    std::fs::write(folder.join("assets/801.jpg"), "\u{ff}").unwrap();
    wizard.look_at_assets().unwrap();
    assert!(
        wizard.assets().list()[0].status == Status::Clash(vec!["801.jpg".into(), "801.png".into()])
    );
    assert!(wizard.problem(Step::Assets).unwrap().contains("Keep one"));
    assert!(!wizard.can_reach(Step::Build));

    // Opened again, the folder is the whole record.
    std::fs::remove_file(folder.join("assets/801.jpg")).unwrap();
    let mut again = Wizard::new();
    again.open(&folder.join("placewright.toml")).unwrap();
    assert_eq!(again.assets().counts(), counts);
}

/// What every store does: keeps keys by name, in order, replaces one and removes one.
fn check_store(store: &dyn KeyStore) -> Result<(), String> {
    let key = |name: &str, key: &str| NamedKey::new(name, key).unwrap();
    store.remove("Mine")?;
    assert_eq!(store.load()?, []);
    store.save(&key("Mine", "first"))?;
    store.save(&key("Group Made Up", "second"))?;
    // As long as a key gets.
    let long = "k".repeat(1500);
    store.save(&key("Mine", &long))?;
    assert_eq!(
        store.load()?,
        [key("Mine", &long), key("Group Made Up", "second")]
    );
    store.remove("Mine")?;
    assert_eq!(store.load()?, [key("Group Made Up", "second")]);
    store.remove("Group Made Up")?;
    assert_eq!(store.load()?, []);
    Ok(())
}

#[test]
fn keys_kept_in_a_file_are_for_its_user_alone() {
    let folder = common::folder("assets-key-file");
    let path = folder.join("config/api-keys");
    let store = File::at(path.clone());
    check_store(&store).unwrap();
    assert!(!path.exists());
    store.save(&NamedKey::new("Mine", KEY).unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(path.exists());
}

/// The system's own store, under a name of the test's own; the check takes away all it
/// puts there.
#[cfg(windows)]
#[test]
fn keys_are_kept_in_the_systems_store() {
    let store = placewright_wizard::keys::System::new("PlaceWright test, safe to delete");
    let checked = std::panic::catch_unwind(|| check_store(&store));
    for name in ["Mine", "Group Made Up"] {
        store.remove(name).unwrap();
    }
    checked.unwrap().unwrap();
}

#[test]
fn assets_no_key_may_have_are_counted_by_owner() {
    let folder = common::folder("assets-owners");
    let mut services = Fake::new(&[]).services(&folder.join("cache"));
    services.downloader = std::sync::Arc::new(common::Theirs);
    services
        .keys
        .save(&NamedKey::new("Mine", KEY).unwrap())
        .unwrap();
    let mut wizard = Wizard::new();
    wizard.set_services(services);
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    let owners = wizard.assets().owners_without_a_key();
    assert_eq!(owners.len(), 1);
    assert_eq!(
        (owners[0].0.to_string().as_str(), owners[0].1),
        ("group Made Up Games (42)", 2)
    );
}

#[test]
fn nothing_printed_holds_the_key() {
    let key = NamedKey::new("Mine", KEY).unwrap();
    let event = Event::Failed(1, Failure::KeyRefused);
    let printed = format!("{key:?} {event:?} {}", Failure::KeyRefused);
    assert!(!printed.contains(KEY));
}

#[test]
fn ids_are_added_by_hand_and_possible_ones_left_out() {
    let folder = common::folder("assets-ids");
    let fake = Fake::new(&[]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard
        .add_place(&common::place_with_made_ids(&folder, "Lobby.rbxlx"))
        .unwrap();
    let path = folder.join("placewright.toml");
    wizard.save_as(&path).unwrap();
    let made: Vec<_> = wizard
        .assets()
        .made()
        .iter()
        .map(|m| m.to_string())
        .collect();
    assert_eq!(made, ["Workspace.Main:6: the id comes from a data store"]);
    assert_eq!(
        wizard.assets().refused_ids(),
        ["Workspace.Main:1: 0 is never an asset id"]
    );
    let all = [811, 812, 813, 814, 7000001, 7000002];
    assert_eq!(wizard.assets().wanted(false), all);

    // Left out, a possible one is not asked for; one that is sure stays.
    wizard.take_possible(7000001, false).unwrap();
    wizard.take_possible(811, false).unwrap();
    assert!(wizard.changed());
    assert_eq!(wizard.assets().wanted(false), [811, 812, 813, 814, 7000002]);
    assert_eq!(wizard.assets().counts().skipped, 1);
    wizard.take_possible(811, true).unwrap();

    // What is typed is added; what is not an id says why, and the text stays.
    assert!(wizard.add_ids().is_err(), "nothing is typed");
    *wizard.typed_ids() = "821, rbxassetid://822\n0 1e20 sword".to_owned();
    let why = wizard.add_ids().unwrap_err();
    assert_eq!(
        why,
        "Added 2 asset ids. Not added: 0 is never an asset id; 1e20 is out of range: an asset \
         id has at most 15 digits; sword is not a number."
    );
    assert_eq!(wizard.notice, Some(Notice::Refused(why)));
    *wizard.typed_ids() = "822 823-824".to_owned();
    wizard.add_ids().unwrap();
    assert_eq!(
        wizard.notice,
        Some(Notice::Done("Added 2 asset ids.".into()))
    );
    assert_eq!(wizard.typed_ids(), "");
    wizard.remove_id(823).unwrap();
    assert_eq!(wizard.project().extra_ids, [821, 822, 824]);

    // They are asked for with the rest, and the project remembers all of it.
    wizard.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[assets]\nextra-ids = [821, 822, 824]\nskipped-ids = [7000001]\n"),
        "{text}"
    );
    let mut again = Wizard::new();
    again.open(&path).unwrap();
    assert_eq!(
        again.assets().wanted(false),
        [811, 812, 813, 814, 821, 822, 824, 7000002]
    );
}

/// A union's file goes into the game as a mesh made of it, not as itself: it is there,
/// and is not counted as missing.
#[test]
fn a_union_with_its_file_is_ready() {
    let folder = common::folder("assets-union");
    let place = common::place_with_assets(&folder, "Lobby.rbxlx");
    let text = std::fs::read_to_string(&place).unwrap();
    let union = text
        .replace(r#"class="Decal""#, r#"class="UnionOperation""#)
        .replace(
            r#"name="Texture"><url>rbxassetid://801"#,
            r#"name="AssetId"><url>rbxassetid://801"#,
        );
    std::fs::write(&place, union).unwrap();
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&place).unwrap();
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    let parts = placewright_testkit::unions::asset();
    std::fs::write(folder.join("assets/801.rbxm"), parts).unwrap();
    wizard.look_at_assets().unwrap();
    assert_eq!(wizard.assets().list()[0].kinds_text(), "union");
    let counts = wizard.assets().counts();
    assert_eq!((counts.used, counts.not_used, counts.missing), (1, 0, 2));
}

/// The parts of a union can be unions whose own parts are in other assets: one download
/// brings them all, however deep, and one that cannot be had ends it.
#[test]
fn a_download_goes_on_to_what_its_files_are_made_of() {
    let folder = common::folder("assets-nested");
    let made_of = |id: u64| {
        format!(
            r#"<roblox version="4"><Item class="UnionOperation" referent="U"><Properties>
            <Content name="AssetId"><url>rbxassetid://{id}</url></Content>
            </Properties></Item></roblox>"#
        )
    };
    let fake = Fake::new(&[801, 802, 803]);
    fake.give_as(801, made_of(901).into_bytes());
    fake.give_as(901, made_of(902).into_bytes());
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    wizard.next();
    let typed = wizard.typed_key();
    (typed.name, typed.key) = ("Mine".into(), KEY.into());
    wizard.keep_key().unwrap();
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    assert_eq!(fake.take_asked(), [801, 802, 803, 901, 902]);
    assert!(folder.join("assets/901.rbxm").is_file());
    let list = wizard.assets().list();
    let nested = list.iter().find(|asset| asset.id() == Some(901)).unwrap();
    assert_eq!(
        nested.uses_text(),
        "used by the model rbxassetid://801: UnionOperation.Content"
    );
    assert!(matches!(wizard.notice, Some(Notice::Refused(_))));
}

/// What a file that came names is fetched after it: a decal's image, a font family's font.
#[test]
fn what_a_downloaded_file_names_is_downloaded_too() {
    let folder = common::folder("assets-chain");
    let fake = Fake::new(&[901]);
    let decal = |id: u64| {
        format!(
            "<roblox version=\"4\"><Item class=\"Decal\" referent=\"A\"><Properties>\
             <Content name=\"Texture\"><url>rbxassetid://{id}</url></Content>\
             </Properties></Item></roblox>"
        )
    };
    fake.give_as(801, decal(900).into_bytes());
    fake.give_as(900, decal(901).into_bytes());
    let mut wizard = Wizard::new();
    let services = fake.services(&folder.join("cache"));
    let key = NamedKey::new("Mine", KEY).unwrap();
    services.keys.save(&key).unwrap();
    wizard.set_services(services);
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    wizard.download_assets(false).unwrap();
    wait_for_assets(&mut wizard);
    assert_eq!(fake.take_asked(), [801, 802, 803, 900, 901]);
    let counts = wizard.assets().counts();
    assert_eq!((counts.used, counts.missing), (3, 2));
}

#[test]
fn a_file_is_attached_to_a_reference_with_no_id() {
    let folder = common::folder("assets-named");
    let place = common::place_with_assets(&folder, "Lobby.rbxlx");
    let text = std::fs::read_to_string(&place).unwrap();
    let star = "rbxasset://textures/Star.png";
    std::fs::write(&place, text.replace("rbxassetid://801", star)).unwrap();
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&place).unwrap();
    let picture = folder.join("picture.png");
    std::fs::write(&picture, common::png()).unwrap();
    assert!(wizard.attach_named(star, &picture).is_err(), "not saved");
    wizard.save_as(&folder.join("placewright.toml")).unwrap();
    assert_eq!(wizard.assets().counts().missing, 3);
    wizard.attach_named(star, &picture).unwrap();
    assert!(folder.join("assets/rbxasset/textures/Star.png").is_file());
    let counts = wizard.assets().counts();
    assert_eq!((counts.used, counts.missing), (1, 2));
    // Another in its place is seen, whatever its type.
    std::fs::write(&picture, "nothing known").unwrap();
    wizard.attach_named(star, &picture).unwrap();
    assert_eq!(wizard.assets().counts().not_used, 1);
    assert!(wizard.attach_named("rbxhttp://a", &picture).is_err());
}
