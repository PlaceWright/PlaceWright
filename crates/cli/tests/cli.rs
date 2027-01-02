//! Runs the built command.

use std::path::Path;
use std::process::{Command, Output};

use placewright_testkit::places::{self, BASEPLATE};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_placewright-cli"))
        .args(args)
        .output()
        .expect("the command should start")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// Writes a file for a test and returns its path.
fn temp_file(name: &str, content: &[u8]) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

const SMALL_PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties>
      <string name="Name">Workspace</string>
      <float name="Gravity">50</float>
    </Properties>
    <Item class="Part" referent="RBX1">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <Vector3 name="size"><X>8</X><Y>1</Y><Z>8</Z></Vector3>
        <Color3uint8 name="Color3uint8">4278190335</Color3uint8>
      </Properties>
    </Item>
  </Item>
  <Item class="Folder" referent="RBX2">
    <Properties><string name="Name">Stray</string></Properties>
  </Item>
  <Item class="Lighting" referent="RBX3">
    <Properties><string name="Name">Lighting</string></Properties>
  </Item>
</roblox>
"#;

#[test]
fn no_command() {
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("no command given"));
    assert!(stderr(&output).contains("usage: placewright"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn unknown_command() {
    let output = run(&["frobnicate", "x.rbxl"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unknown command `frobnicate`"));
    assert!(stderr(&output).contains("usage: placewright"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn help() {
    let output = run(&["help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout(&output).contains("tree <place> [--properties]"));
}

#[test]
fn tree_needs_a_place() {
    let output = run(&["tree"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("no place given"));
    let output = run(&["tree", "--properties"]);
    assert_eq!(output.status.code(), Some(2));
    let output = run(&["tree", "a.rbxl", "b.rbxl"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unexpected argument `b.rbxl`"));
    let output = run(&["tree", "a.rbxl", "--colour"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("unknown option `--colour`"));
}

#[test]
fn a_missing_file() {
    let output = run(&["tree", "no/such/place.rbxl"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("no/such/place.rbxl: the place file cannot be read"));
    assert!(stdout(&output).is_empty());
}

#[test]
fn a_file_that_is_not_a_place() {
    let path = temp_file("not-a-place.rbxl", b"hello");
    let output = run(&["tree", &path]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("not a place file"),
        "{}",
        stderr(&output)
    );
    assert!(stdout(&output).is_empty());

    let path = temp_file("cut-short.rbxl", b"<roblox!\x89\xff\x0d\x0a\x1a\x0a\0\0");
    let output = run(&["tree", &path]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("malformed binary place file"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn the_tree_of_a_small_place() {
    let path = temp_file("small-tree.rbxlx", SMALL_PLACE.as_bytes());
    let output = run(&["tree", &path]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "[Workspace] Workspace\n  [Part] Floor\n[Lighting] Lighting\n"
    );
    assert!(stderr(&output).contains("left out 1 instance(s): [Folder] Stray (not a service)"));
}

#[test]
fn the_tree_of_a_small_place_with_properties() {
    let path = temp_file("small-properties.rbxlx", SMALL_PLACE.as_bytes());
    let expected = "\
[Workspace] Workspace
  Gravity = 50
  [Part] Floor
    Anchored = true
    Color = rgb(0, 0, 255)
    Size = (8, 1, 8)
[Lighting] Lighting
";
    // The flag may come before or after the place.
    for args in [
        ["tree", &path, "--properties"],
        ["tree", "--properties", &path],
    ] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stdout(&output), expected);
    }
}

/// The Baseplate fixture.
/// A folder for a test that is not there yet.
fn no_folder(name: &str) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&path);
    path.to_str().unwrap().to_owned()
}

#[test]
fn a_place_is_imported_into_a_folder_that_is_empty() {
    let mut text = SMALL_PLACE.to_owned();
    let part = r#"<Item class="Part" referent="P"><Properties/></Item>"#;
    let at = text.find("  </Item>\n  <Item class=\"Folder\"").unwrap();
    text.insert_str(at, &part.repeat(201));
    let place = temp_file("import.rbxlx", text.as_bytes());
    let folder = no_folder("imported");
    let listed = run(&["import", &place, &folder, "--list"]);
    assert!(listed.status.success(), "{}", stderr(&listed));
    assert_eq!(stdout(&listed).lines().count(), 203);
    assert!(!Path::new(&folder).exists());
    let imported = run(&["import", &place, &folder]);
    assert_eq!(stdout(&imported), format!("wrote 203 files in {folder}\n"));
    let said = stderr(&imported);
    assert!(said.contains("Stray is left out"), "{said}");
    assert!(
        said.contains("202 parts") && said.contains("--group-loose-parts"),
        "{said}"
    );
    let again = run(&["import", &place, &folder]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("not empty"));
    let over = run(&["import", &place, &folder, "--over", "--group-loose-parts"]);
    assert!(over.status.success());
    assert!(stderr(&over).contains("part of the project still"));
    assert_eq!(run(&["import", &place]).status.code(), Some(2));
}

/// A game of a place that is a folder and one that is a file.
#[test]
fn a_place_that_is_a_folder_is_exported() {
    let folder = no_folder("exported");
    let place = temp_file("export.rbxlx", SMALL_PLACE.as_bytes());
    let imported = run(&["import", &place, &format!("{folder}/lobby")]);
    assert!(imported.status.success(), "{}", stderr(&imported));
    std::fs::copy(&place, format!("{folder}/arena.rbxlx")).unwrap();
    let game = format!("{folder}/placewright.toml");
    std::fs::write(
        &game,
        "[game]\nname = \"Two\"\nid = 7\n\n\
         [[places]]\nid = 11\nfile = \"arena.rbxlx\"\n\n\
         [[places]]\nid = 12\nfile = \"lobby/default.project.json\"\nstart = true\n",
    )
    .unwrap();
    let project = format!("{folder}/lobby/default.project.json");
    let tree = |file: &str| {
        let printed = run(&["tree", file, "--properties"]);
        assert!(printed.status.success(), "{}", stderr(&printed));
        stdout(&printed)
    };
    let (binary, xml) = (format!("{folder}/a.rbxl"), format!("{folder}/a.rbxlx"));
    let (named, other) = (format!("{folder}/b.rbxl"), format!("{folder}/c.RBXL"));
    for args in [
        vec!["export", &game, &binary],
        vec!["export", &project, &xml],
        vec!["export", &game, "--place", "12", &named],
        // Over what is there.
        vec!["export", &game, &named],
        vec!["export", &format!("{folder}/lobby"), &other],
    ] {
        let exported = run(&args);
        assert!(exported.status.success(), "{}", stderr(&exported));
        assert!(stdout(&exported).ends_with(&format!("to {}\n", args.last().unwrap())));
    }
    assert!(std::fs::read(&binary).unwrap().starts_with(b"<roblox!"));
    assert!(std::fs::read(&xml).unwrap().starts_with(b"<roblox "));
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        std::fs::read(&named).unwrap()
    );
    assert_eq!(
        std::fs::read(&binary).unwrap(),
        std::fs::read(&other).unwrap()
    );
    assert_eq!(tree(&binary), tree(&xml));
    assert!(tree(&xml).contains("[Workspace] Workspace"));

    let refused = |args: &[&str], code, why: &str| {
        let output = run(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}");
        assert!(stderr(&output).contains(why), "{}", stderr(&output));
    };
    refused(
        &["export", &game, "--place", "11", &named],
        1,
        "place file already",
    );
    refused(
        &["export", &game, "--place", "9", &named],
        1,
        "Its places are 11, 12",
    );
    refused(
        &["export", &project, "--place", "12", &named],
        2,
        "--place is for",
    );
    refused(
        &["export", &project, &format!("{folder}/a.txt")],
        1,
        "End it in .rbxl",
    );
    refused(&["export", &project], 2, "give a project file");
}

#[test]
fn the_tree_of_the_baseplate() {
    let path = places::path(BASEPLATE);
    let path = path.to_str().unwrap();
    let output = run(&["tree", path]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    assert_eq!(text.lines().count(), 84);
    assert!(text.starts_with("[Workspace] Workspace\n  [Camera] Camera\n  [Part] Baseplate\n"));
    // The same file prints the same text every time.
    assert_eq!(stdout(&run(&["tree", path])), text);

    let with = stdout(&run(&["tree", path, "--properties"]));
    assert_eq!(with, stdout(&run(&["tree", path, "--properties"])));
    assert!(with.contains("\n    Size = (100, 16, 100)\n"));
    // A view is not listed; the property that holds its value is.
    assert!(with.contains("\n      TextureContent = Content(\"rbxassetid://6372755229\")\n"));
    assert!(!with.contains("\n      Texture = "));
    assert!(with.contains("\n  CurrentCamera = -> Workspace.Camera\n"));
    assert!(with.contains("\n  RespawnTime = 3\n"));
}

/// Runs a script of `tests/fixtures` on the Baseplate for that many steps, and checks
/// what it prints.
fn runs_on_the_baseplate(script: &str, steps: &str, expected: &str) {
    let place = places::path(BASEPLATE);
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(script);
    let output = run(&[
        "run",
        place.to_str().unwrap(),
        "--script",
        script.to_str().unwrap(),
        "--steps",
        steps,
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output).replace("\r\n", "\n"), expected);
}

/// The M3 exit test: load the Baseplate, run a script that reads and changes a
/// property and waits on the scheduler.
#[test]
fn run_exit_test_on_the_baseplate() {
    let expected = "\
size 100, 16, 100
gravity 196.1999969482422
anchored before true
set returned
changed to 0.5
waited about half a second: true
marker Workspace.Marker true
lighting 3 11
spawn at 0, 0.5, 0 clock 14.5
no host access true true true
done at step time 30
";
    runs_on_the_baseplate("exit_test.luau", "60", expected);
}

/// The check of M4 slice 5 on the real place: a character a script puts together lands
/// on the spawn location, walks off it at walk speed and jumps to jump height.
#[test]
fn a_character_walks_and_jumps_on_the_baseplate() {
    let expected = "\
state None to Freefall
state Freefall to Landed
state Landed to Running
standing at 4 on Plastic
walking 1, 0, 0 at 15.1 3
facing 1 0
state Running to Jumping
state Jumping to Freefall
state Freefall to Landed
state Landed to Running
jumped 7.2 and stands at 3
state Running
";
    runs_on_the_baseplate("character.luau", "240", expected);
}

/// The check of M4 slice 9 on the real place, criterion 4: the player spawns on the
/// spawn location, walks off the edge, dies below the kill height and is back on the
/// spawn location after the place's respawn time.
#[test]
fn falling_off_the_baseplate_respawns_the_player() {
    let expected = "\
player Player of 1 respawn time 3
spawned Player at 0, 4.2, 0 in Workspace
standing at 0, 4.2, 0 Running health 100
over the edge true Freefall
died with health 0 root part nil
respawned after 3 new true old parent nil
kill height -500
standing at 0, 4.2, 0 Running health 100
characters added 1 is current true
";
    runs_on_the_baseplate("respawn.luau", "480", expected);
}

/// A part welded to a limb of the player's character follows the limb.
#[test]
fn what_is_welded_to_a_limb_goes_with_it() {
    let expected = "the hand moved true\nthe lamp is held true\nthe ring is held true\n";
    runs_on_the_baseplate("welded.luau", "120", expected);
}

/// A project folder is taken wherever a place file is, with the assets of the game it is of.
#[test]
fn a_place_that_is_a_folder_is_printed_run_and_checked() {
    let game = Path::new(env!("CARGO_TARGET_TMPDIR")).join("two-places");
    let _ = std::fs::remove_dir_all(&game);
    placewright_testkit::places::copy_of_project("two-places", &game);
    let arena = game.join("places/arena");
    let arena = arena.to_str().unwrap();

    let printed = run(&["tree", arena]);
    assert!(printed.status.success(), "{}", stderr(&printed));
    let tree = stdout(&printed);
    assert!(
        tree.contains("[Workspace] Workspace\n  [Part] Floor\n"),
        "{tree}"
    );
    assert!(tree.contains("    [ModuleScript] Travel\n"), "{tree}");

    // The model is in the game's assets folder, two folders above the place.
    std::fs::create_dir_all(game.join("assets")).unwrap();
    std::fs::write(
        game.join("assets/77.rbxmx"),
        r#"<roblox version="4"><Item class="Folder" referent="A"><Properties>
            <string name="Name">Ours</string></Properties></Item></roblox>"#,
    )
    .unwrap();
    let main = game.join("places/arena/server/Main.server.luau");
    std::fs::write(
        &main,
        "local model = game:GetService('InsertService'):LoadAsset(77)\n\
         print(model:GetChildren()[1].Name, #workspace:GetChildren())",
    )
    .unwrap();
    let file = game.join("places/arena/default.project.json");
    let ran = run(&["run", file.to_str().unwrap()]);
    assert!(ran.status.success(), "{}", stderr(&ran));
    assert!(stdout(&ran).starts_with("Ours "), "{}", stdout(&ran));

    // `check` has the reader's warnings, and where Rojo's id for a place is another.
    let text = std::fs::read_to_string(&file).unwrap();
    let text = text.replace("\"placeId\": 102,", "\"placeId\": 7,\n  \"nmae\": \"x\",");
    std::fs::write(&file, text).unwrap();
    let checked = run(&["check", game.join("placewright.toml").to_str().unwrap()]);
    assert!(checked.status.success(), "{}", stderr(&checked));
    let said = stdout(&checked);
    assert!(
        said.contains("default.project.json:3: its `placeId` is 7"),
        "{said}"
    );
    assert!(
        said.contains("default.project.json:4: the field \"nmae\""),
        "{said}"
    );
    assert!(!said.contains("`placeId` is 101"), "{said}");
}

/// A script sets a view of a stored property and hears every linked property change.
#[test]
fn a_script_sets_linked_properties() {
    let place = temp_file("run_linked.rbxlx", SMALL_PLACE.as_bytes());
    let script = temp_file(
        "run_linked.luau",
        br#"
local floor = workspace.Floor
floor.Changed:Connect(function(name) print("floor", name) end)
floor.Position = Vector3.new(1, 2, 3)
task.wait()
print("cframe", floor.CFrame.Position, "position", floor.Position)
floor.Position = Vector3.new(1, 2, 3)
task.wait()

local lighting = game:GetService("Lighting")
lighting.Changed:Connect(function(name) print("lighting", name) end)
lighting.ClockTime = 6.5
task.wait()
print("time", lighting.TimeOfDay, lighting.ClockTime)
lighting.TimeOfDay = "18:15:30"
task.wait()
print("time", lighting.TimeOfDay, math.floor(lighting.ClockTime * 1000 + 0.5))
"#,
    );
    let output = run(&["run", &place, "--script", &script, "--steps", "10"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let expected = "\
floor CFrame
floor Position
floor Orientation
floor Rotation
cframe 1, 2, 3 position 1, 2, 3
lighting TimeOfDay
lighting ClockTime
time 06:30:00 6.5
lighting TimeOfDay
lighting ClockTime
time 18:15:30 18258
";
    assert_eq!(stdout(&output).replace("\r\n", "\n"), expected);
}

/// An explosion goes off, as it does in the player and on a server: it says what it
/// hit and throws what is loose.
#[test]
fn an_explosion_goes_off() {
    let place = temp_file("run_explosion.rbxlx", SMALL_PLACE.as_bytes());
    let script = temp_file(
        "run_explosion.luau",
        br#"
local crate = Instance.new("Part")
crate.Name = "Crate"
crate.Size = Vector3.new(2, 2, 2)
crate.Position = Vector3.new(0, 20, 0)
crate.Parent = workspace

local blast = Instance.new("Explosion")
blast.Position = Vector3.new(0, 17, 0)
blast.BlastRadius = 5
blast.Hit:Connect(function(part) print("hit", part.Name) end)
blast.Parent = workspace
task.wait(0.1)
print("rises", crate.AssemblyLinearVelocity.Y > 10)
"#,
    );
    let output = run(&["run", &place, "--script", &script, "--steps", "20"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let expected = "hit Crate\nrises true\n";
    assert_eq!(stdout(&output).replace("\r\n", "\n"), expected);
}

#[test]
fn run_fails_when_a_script_errors() {
    let place = temp_file("run_error.rbxlx", SMALL_PLACE.as_bytes());
    let script = temp_file("run_error.luau", b"print('before')\nerror('boom')\n");
    let output = run(&["run", &place, "--script", &script, "--steps", "1"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output).replace("\r\n", "\n"), "before\n");
    assert!(stderr(&output).contains("boom"), "{}", stderr(&output));
}

/// A script that never yields is stopped at the timeout, and the command fails.
#[test]
fn a_script_that_never_yields_is_stopped() {
    let place = temp_file("run_timeout.rbxlx", SMALL_PLACE.as_bytes());
    let script = temp_file(
        "run_timeout.luau",
        b"print('before')\nwhile true do end\nprint('never')\n",
    );
    let output = run(&["run", &place, "--script", &script, "--timeout", "0.2"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output).replace("\r\n", "\n"), "before\n");
    assert!(
        stderr(&output).contains("error: Script timeout: exhausted allowed execution time"),
        "{}",
        stderr(&output)
    );

    let output = run(&["run", &place, "--timeout", "soon"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("`--timeout` needs a number of seconds, not `soon`"));
}

/// M8 slice 1: `check` lists what the Baseplate holds through a project file, and
/// refuses a bad project file in words that name the line and what to do.
#[test]
fn check_lists_the_baseplate_and_refuses_a_bad_project() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-project");
    std::fs::create_dir_all(&dir).unwrap();
    let bad = dir.join("bad.toml");
    std::fs::write(&bad, "[game]\nname = \"G\"\n\n[[places]]\nid = \"one\"\n").unwrap();
    let output = run(&["check", bad.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains(
            "bad.toml:5: places.id must be a whole number from 1 to 9007199254740991, written \
             without quotes, as id = 1"
        ),
        "{}",
        stderr(&output)
    );

    let place = places::baseplate_file(std::env::var_os(places::BASEPLATE_VARIABLE));
    let project = dir.join("placewright.toml");
    let file = place.to_str().unwrap().replace('\\', "/");
    std::fs::write(
        &project,
        format!("[game]\nname = \"Baseplate\"\n\n[[places]]\nid = 1\nfile = \"{file}\"\n"),
    )
    .unwrap();
    let output = run(&["check", project.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    for line in [
        "the game `Baseplate`, id 0\n",
        "place 1: ",
        "(XML): 84 instances in 55 services\n",
        "  Workspace: Camera (Camera), Baseplate (Part), Terrain (Terrain), SpawnLocation (SpawnLocation)\n",
        "  Lighting: Sky (Sky), SunRays (SunRaysEffect), Atmosphere (Atmosphere), Bloom (BloomEffect), DepthOfField (DepthOfFieldEffect)\n",
        "scripts: none\n",
        "  rbxassetid://6372755229 -> placewright://textures/grid (used by Workspace.Baseplate.Texture.TextureContent)\n",
        "unresolved: none\n",
    ] {
        assert!(text.contains(line), "`{line}` missing from:\n{text}");
    }
    assert!(!text.contains("not carried"), "{text}");
}

/// `check` prints the newer project fields: the icon, the version, where players'
/// and the server's saves go, and how the hosted game is laid out over machines.
#[test]
fn check_prints_the_game_and_hosting_fields() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-hosting");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("Small.rbxlx"),
        "<roblox version=\"4\"><Item class=\"Workspace\" referent=\"W\">\
         <Properties><string name=\"Name\">Workspace</string></Properties></Item></roblox>\n",
    )
    .unwrap();
    std::fs::write(dir.join("icon.png"), b"not read by check").unwrap();
    let project = dir.join("placewright.toml");
    std::fs::write(
        &project,
        "[game]\nname = \"Small\"\nicon = \"icon.png\"\nversion = \"1.2.3\"\n\
         saves = \"data\"\nplayer-saves = \"./saves\"\n\n\
         [[places]]\nid = 1\nfile = \"Small.rbxlx\"\n\n\
         [outputs]\nclient = true\nserver = true\nhosting = \"agents\"\n\
         coordinator = \"https://play.example.com:50000\"\n\
         coordinator-for-hosts = \"https://10.0.0.2:50000\"\n\n\
         [assets]\nextra-ids = [901]\nskipped-ids = [902]\n\n\
         [options]\nhide-core-menu = true\nplayer-list = false\n\n\
         [login]\nemail = true\n",
    )
    .unwrap();
    let output = run(&["check", project.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    for line in [
        "icon: icon.png\n",
        "asset ids added by hand: 901\n",
        "possible asset ids left out: 902\n",
        "  rbxassetid://901 (asset of a kind not told; added by hand): MISSING: the project has \
         no file for it\n",
        "version: 1.2.3\n",
        "player saves: beside the game's exe, in `saves`\n",
        "server saves: data in the server's folder\n",
        "core menu: hidden\n",
        "starts: fullscreen\n",
        "a phone in fullscreen: held in landscape\n",
        "chat: yes\n",
        "player list: no\n",
        "login: guest, email\n",
        "players join at: https://play.example.com:50000\n",
        "hosting: many machines (`placewright-server coordinator` on one, `agent` on each host \
         machine), the hosts joining at https://10.0.0.2:50000\n",
    ] {
        assert!(text.contains(line), "`{line}` missing from:\n{text}");
    }
    assert!(!text.contains("note:"), "{text}");
}

/// `check` lists each asset with its file, what the file's own type is and what it cannot
/// be used for, and what a model file names in its turn.
#[test]
fn check_says_what_each_assets_file_is() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-assets");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/rbxthumb")).unwrap();
    let label = |name: &str, image: &str| {
        format!(
            "<Item class=\"ImageLabel\" referent=\"{name}\"><Properties>\
             <string name=\"Name\">{name}</string>\
             <Content name=\"Image\"><url>{image}</url></Content></Properties></Item>"
        )
    };
    let place = [
        label("Decal", "rbxassetid://41"),
        label("Pass", "rbxthumb://type=GamePass&amp;id=5"),
        label("Badge", "rbxthumb://type=BadgeIcon&amp;id=6"),
        label("Film", "rbxassetid://43"),
    ];
    let place = format!(
        "<roblox version=\"4\"><Item class=\"StarterGui\" referent=\"W\"><Properties>\
         <string name=\"Name\">StarterGui</string></Properties>{}</Item></roblox>",
        place.concat()
    );
    std::fs::write(dir.join("Small.rbxlx"), place).unwrap();
    let decal = "<roblox version=\"4\"><Item class=\"Decal\" referent=\"A\"><Properties>\
        <string name=\"Name\">Star</string>\
        <Content name=\"Texture\"><url>rbxassetid://42</url></Content>\
        </Properties></Item></roblox>";
    std::fs::write(dir.join("assets/41.rbxmx"), decal).unwrap();
    std::fs::write(dir.join("assets/42.bmp"), placewright_testkit::files::bmp()).unwrap();
    std::fs::write(dir.join("assets/43.mp4"), b"\0\0\0\x18ftypmp42").unwrap();
    let picture = placewright_testkit::files::tga();
    std::fs::write(dir.join("assets/rbxthumb/GamePass-5.tga"), picture).unwrap();
    let project = dir.join("placewright.toml");
    std::fs::write(
        &project,
        "[game]\nname = \"Small\"\n\n[[places]]\nid = 1\nfile = \"Small.rbxlx\"\n",
    )
    .unwrap();
    let output = run(&["check", project.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    for line in [
        "  rbxassetid://41 (image; used by StarterGui.Decal.ImageContent): 41.rbxmx (model file)\n",
        "  rbxassetid://42 (image; used by the model rbxassetid://41: Star.TextureContent): \
         42.bmp (BMP image)\n",
        "43.mp4 (video) NOT USED: it is used as image, and the file is a video\n",
        "  rbxthumb://type=GamePass&id=5 (image; used by StarterGui.Pass.ImageContent): \
         GamePass-5.tga (TGA image)\n",
        "MISSING: it names no asset id. Give a file for it, rbxthumb/BadgeIcon-6, in the assets \
         folder\n",
    ] {
        assert!(text.contains(line), "`{line}` missing from:\n{text}");
    }
}

/// The mesh a part collides as comes from the assets folder beside the place.
#[test]
fn a_mesh_beside_the_place_is_what_its_part_collides_as() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("run_mesh");
    std::fs::create_dir_all(folder.join("assets")).unwrap();
    let trough = placewright_testkit::meshes::trough();
    std::fs::write(folder.join("assets/1.mesh"), trough).unwrap();
    let place = SMALL_PLACE.replace(
        "    </Item>\n  </Item>\n  <Item class=\"Folder\"",
        r#"    </Item>
    <Item class="MeshPart" referent="RBX9">
      <Properties>
        <string name="Name">Trough</string>
        <bool name="Anchored">true</bool>
        <token name="CollisionFidelity">0</token>
        <Content name="MeshId"><url>rbxassetid://1</url></Content>
        <Vector3 name="size"><X>8</X><Y>8</Y><Z>8</Z></Vector3>
      </Properties>
    </Item>
  </Item>
  <Item class="Folder""#,
    );
    assert!(place.contains("Trough"));
    let place = temp_file("run_mesh/Place.rbxlx", place.as_bytes());
    let script = temp_file(
        "run_mesh/cast.luau",
        br#"
        task.wait(0.2)
        local down = workspace:Raycast(Vector3.new(0, 20, 0), Vector3.new(0, -50, 0))
        -- In at the open top and down to the floor that stands in it. A box is hit at 4.
        print(down.Instance, down.Position.Y)
        "#,
    );
    let output = run(&["run", &place, "--script", &script, "--steps", "30"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "Floor 0.5\n");
}

/// `check` and `build` both say when Steam would refuse the address players join at.
#[test]
fn an_address_steam_refuses_is_warned_of() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("steam-refuses");
    let runtimes = dir.join("runtimes");
    std::fs::create_dir_all(&runtimes).unwrap();
    std::fs::write(dir.join("small.rbxlx"), SMALL_PLACE).unwrap();
    let project = dir.join("placewright.toml");
    let path = project.to_str().unwrap();
    let warning = "warning: Steam Login will not work in a browser at";
    for (address, warned) in [("http://127.0.0.1", true), ("http://127.0.0.1:8080", false)] {
        let text = format!(
            "[game]\nname = \"Small\"\n\n[[places]]\nid = 1\nfile = \"small.rbxlx\"\n\n\
             [outputs]\nstandalone = false\nserver = true\nbrowser = true\n\
             coordinator = \"{address}\"\n\n[login]\nsteam = true\n"
        );
        std::fs::write(&project, text).unwrap();
        let checked = run(&["check", path]);
        assert_eq!(checked.status.code(), Some(0), "{}", stderr(&checked));
        assert_eq!(stdout(&checked).contains(warning), warned, "{address}");
        let built = run(&["build", path, "--runtimes", runtimes.to_str().unwrap()]);
        let said = stderr(&built);
        assert_eq!(built.status.code(), Some(0), "{said}");
        assert_eq!(said.contains(warning), warned, "{said}");
    }
}

/// A build that leaves something that cannot be bought says so last, as an error is said,
/// and not in its report alone.
#[test]
fn build_warns_at_its_end_of_what_cannot_be_bought() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("build-purchases");
    let runtimes = dir.join("runtimes");
    std::fs::create_dir_all(&runtimes).unwrap();
    let script = "game:GetService('MarketplaceService'):PromptProductPurchase(who, 71)";
    let item = format!(
        "  <Item class=\"Script\" referent=\"RBX9\"><Properties><string name=\"Name\">Main\
         </string><ProtectedString name=\"Source\"><![CDATA[{script}]]></ProtectedString>\
         </Properties></Item>\n    <Item class=\"Part\""
    );
    let place = SMALL_PLACE.replacen("    <Item class=\"Part\"", &item, 1);
    std::fs::write(dir.join("shop.rbxlx"), place).unwrap();
    let project = dir.join("placewright.toml");
    let build = |more: &str| {
        let text = format!(
            "[game]\nname = \"Shop\"\n\n[[places]]\nid = 1\nfile = \"shop.rbxlx\"\n\n\
             [purchases]\n{more}\n[[purchases.products]]\nid = 71\nrobux = 300\n"
        );
        std::fs::write(&project, text).unwrap();
        run(&[
            "build",
            project.to_str().unwrap(),
            "--runtimes",
            runtimes.to_str().unwrap(),
        ])
    };
    let output = build("");
    let said = stderr(&output);
    assert_eq!(output.status.code(), Some(0), "{said}");
    let warning = "placewright: warning: the game is built, but not all it sells can be bought:";
    let (_, end) = said.split_once(warning).expect(&said);
    assert!(end.contains("its relay is not deployed"), "{end}");
    assert_eq!(
        end.trim().lines().count(),
        1,
        "it is the last thing said: {end}"
    );

    let output = build("standalone = false\n");
    let said = stderr(&output);
    assert_eq!(output.status.code(), Some(0), "{said}");
    assert!(!said.contains("warning"), "{said}");
}

/// `check` says what a game for Android is made with, and where its key is.
#[test]
fn check_says_what_android_is_given() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("check-android");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Small.rbxlx"), SMALL_PLACE).unwrap();
    let project = dir.join("placewright.toml");
    let text = "[game]\nname = \"Small\"\n\n[[places]]\nfile = \"Small.rbxlx\"\n\n\
                [outputs]\nstandalone-linux = false\nstandalone-android = true\n\n\
                [android]\nstandalone-app-id = \"com.studio.small\"\nbuild-number = 12\n";
    std::fs::write(&project, text).unwrap();
    let output = run(&["check", project.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    for line in [
        "outputs: single player for Windows and Android\n",
        "Android app id, single player: com.studio.small\n",
        "Android build number: 12\n",
        "android-key (not made yet: the first build for Android makes it)\n",
    ] {
        assert!(text.contains(line), "`{line}` missing from:\n{text}");
    }
    assert!(!text.contains("app id, client"), "{text}");
    assert!(!text.contains("Google"), "{text}");

    // With Google Login, what Google Cloud is to be told.
    let plain = std::fs::read_to_string(&project).unwrap();
    for (more, line) in [
        ("", "Google Login is not offered on Android yet: "),
        (
            "google-web-client = \"web.example\"\n",
            "make a client of the type Android for com.studio.small with your key's SHA-1, ",
        ),
    ] {
        let login = "\n[login]\ngoogle = true\ngoogle-client = \"id.example\"\n";
        std::fs::write(&project, format!("{plain}{login}{more}")).unwrap();
        let output = run(&["check", project.to_str().unwrap()]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.contains(line), "`{line}` missing from:\n{text}");
    }
}

/// Nothing is asked of Google here: what stops it before that is said, and nothing of a key.
#[test]
fn upload_says_what_it_lacks() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-upload");
    std::fs::create_dir_all(&folder).unwrap();
    let project = folder.join("placewright.toml");
    std::fs::write(folder.join("a.rbxlx"), SMALL_PLACE).unwrap();
    let text =
        "[game]\nname = \"Test\"\n\n[[places]]\nid = 1\nfile = \"a.rbxlx\"\nstart = true\n\n\
                [outputs]\nstandalone = true\nstandalone-android = true\n\n[android]\n\
                standalone-app-id = \"com.studio.mygame\"\n";
    std::fs::write(&project, text).unwrap();
    let project = project.to_str().unwrap();
    let upload = |args: &[&str], key: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_placewright-cli"));
        command.env_remove("PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY");
        if let Some(key) = key {
            command.env("PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY", key);
        }
        let output = command.args(args).output().unwrap();
        assert!(!output.status.success());
        stderr(&output)
    };
    let why = upload(&["upload", project], None);
    assert!(why.contains("give the key that uploads"), "{why}");
    for odd in ["{\"private_key\": \"hidden\"}", "hidden"] {
        let why = upload(&["upload", project], Some(odd));
        assert!(!why.contains("hidden"), "{why}");
    }
    let key = placewright_testkeys::RsaKey::make().pem();
    let key = placewright_payments::google_play::stand_in::key_file(&key);
    let why = upload(&["upload", project], Some(&key));
    assert!(why.contains("build the project first"), "{why}");
    let file = folder.join("key.json");
    std::fs::write(&file, &key).unwrap();
    let why = upload(&["upload", project, "--key", file.to_str().unwrap()], None);
    assert!(why.contains("build the project first"), "{why}");
    let why = upload(&["upload", project, "--part", "10"], Some(&key));
    assert!(why.contains("give `--public` with it"), "{why}");
}

/// Nothing is asked of PayPal here: what stops it before that is said.
#[test]
fn cancelling_subscriptions_says_what_it_lacks() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-subscriptions");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.rbxlx"), SMALL_PLACE).unwrap();
    let project = folder.join("placewright.toml");
    let of = |purchases: &str| {
        let text = format!(
            "[game]\nname = \"Test\"\n\n[[places]]\nid = 1\nfile = \"a.rbxlx\"\nstart = true\n\n\
             [outputs]\nstandalone = true\n\n{purchases}"
        );
        std::fs::write(&project, text).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_placewright-cli"))
            .env_remove("PLACEWRIGHT_PAYPAL_SECRET")
            .args(["cancel-subscriptions", project.to_str().unwrap(), "--yes"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        stderr(&output)
    };
    let why = of("[purchases.paypal]\nclient-id = \"made-up\"\n");
    assert!(why.contains("PLACEWRIGHT_PAYPAL_SECRET"), "{why}");
    let why = of("[purchases]\nprovider = \"google-play\"\n");
    assert!(why.contains("put back the provider"), "{why}");
}

/// A folder whose world is in a place file is exported with it.
#[test]
fn a_folder_that_takes_its_world_from_a_place_file_is_exported_with_it() {
    let folder = no_folder("exported-over");
    let code = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects/code-only");
    let code = code.canonicalize().unwrap();
    let code = code
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let tree = |file: &str| {
        let printed = run(&["tree", file, "--properties"]);
        assert!(printed.status.success(), "{}", stderr(&printed));
        stdout(&printed)
    };
    let whole = tree(&code);
    assert!(whole.contains("[Part] Baseplate") && whole.contains("[Folder] Code"));
    std::fs::create_dir_all(&folder).unwrap();
    for (from, to) in [
        ("placewright.toml", "a.rbxl"),
        ("default.project.json", "b.rbxlx"),
    ] {
        let to = format!("{folder}/{to}");
        let exported = run(&["export", &format!("{code}/{from}"), &to]);
        assert!(exported.status.success(), "{}", stderr(&exported));
        assert_eq!(tree(&to), whole);
    }

    // Two places of one folder, named as a folder, each with its own world.
    std::fs::write(format!("{folder}/Other.rbxlx"), SMALL_PLACE).unwrap();
    let game = format!("{folder}/placewright.toml");
    let text = format!(
        "[game]\nname = \"Two\"\nid = 7\n\n\
         [[places]]\nid = 11\nfile = \"{code}\"\nworld = \"b.rbxlx\"\nstart = true\n\n\
         [[places]]\nid = 12\nfile = \"{code}\"\nworld = \"Other.rbxlx\"\n"
    );
    std::fs::write(&game, text).unwrap();
    let other = format!("{folder}/c.rbxl");
    let exported = run(&["export", &game, "--place", "12", &other]);
    assert!(exported.status.success(), "{}", stderr(&exported));
    let other = tree(&other);
    assert!(other.contains("[Folder] Code") && !other.contains("[SpawnLocation]"));

    let refused = run(&["export", &game, &format!("{folder}/b.rbxlx")]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(stderr(&refused).contains("takes its world from"));
    assert_eq!(tree(&format!("{folder}/b.rbxlx")), whole);
}

#[test]
fn a_source_map_is_written_where_it_is_asked_for_and_left_alone_while_it_is_the_same() {
    let game = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/projects/two-places"
    );
    let printed = run(&["sourcemap", game]);
    assert!(printed.status.success(), "{}", stderr(&printed));
    let map: serde_json::Value = serde_json::from_slice(&printed.stdout).unwrap();
    assert_eq!(map["className"], "DataModel");

    let folder = no_folder("source-map");
    std::fs::create_dir_all(&folder).unwrap();
    let file = format!("{folder}/sourcemap.json");
    let write = |more: &[&str]| {
        let args = [
            "sourcemap",
            game,
            "--output",
            &file,
            "--include-non-scripts",
        ];
        let written = run(&[&args[..], more].concat());
        assert!(written.status.success(), "{}", stderr(&written));
        (
            std::fs::read_to_string(&file).unwrap(),
            std::fs::metadata(&file).unwrap().modified().unwrap(),
        )
    };
    let first = write(&[]);
    // Its paths are from where it is.
    assert!(
        first.0.contains("fixtures/projects/two-places/"),
        "{}",
        first.0
    );
    assert!(first.0.contains("\"../"), "{}", first.0);
    assert_eq!(write(&[]), first);
    let refused = run(&[
        "sourcemap",
        &format!("{game}/placewright.toml"),
        "--place",
        "x",
    ]);
    assert_eq!(refused.status.code(), Some(2));
}

/// `assets` lists the files named by their paths, with those used nowhere apart, and gives
/// one another name in what names it.
#[test]
fn assets_are_listed_and_renamed() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("assets-command");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/images")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let write = |name: &str, bytes: &[u8]| std::fs::write(dir.join(name), bytes).unwrap();
    write("assets/images/door.bmp", &placewright_testkit::files::bmp());
    write("assets/images/old.bmp", &placewright_testkit::files::bmp());
    write("assets/notes.txt", b"mine");
    write("src/Main.luau", b"return 'asset://images/door.bmp'\n");
    write(
        "default.project.json",
        br#"{"name": "G", "tree": {"$className": "DataModel",
            "ReplicatedStorage": {"Code": {"$path": "src"}}}}"#,
    );
    write(
        "placewright.toml",
        b"[game]\nname = \"G\"\n[[places]]\nid = 1\nfile = \"default.project.json\"\n",
    );
    let project = dir.join("placewright.toml");
    let project = project.to_str().unwrap();
    let output = run(&["assets", project]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = stdout(&output);
    let (used, unused) = text.split_once("used nowhere: 2\n").expect(&text);
    assert!(used.contains("asset://images/door.bmp (asset of a kind not told; used by script "));
    assert!(unused.contains("asset://images/old.bmp") && unused.contains("notes.txt"));

    let output = run(&["assets", "rename", project, "images/door.bmp", "gate.bmp"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("changed 1 name in "));
    let source = std::fs::read_to_string(dir.join("src/Main.luau")).unwrap();
    assert_eq!(source, "return 'asset://gate.bmp'\n");
    assert!(dir.join("assets/gate.bmp").is_file());
    let output = run(&["assets", "rename", project, "gone.bmp", "a.bmp"]);
    assert_eq!(output.status.code(), Some(1));
}

/// A program that ends at once, in the place of a player.
fn ends_at_once() -> std::path::PathBuf {
    if cfg!(windows) {
        placewright_testkit::process::small_program(std::env::var_os("SystemRoot"))
    } else {
        "/bin/true".into()
    }
}

#[test]
fn dev_says_where_a_place_is_wrong_and_starts_it_once_it_is_right() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let game = placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "dev", "wrong");
    let project = game.join("default.project.json");
    std::fs::write(&project, "{\n  \"tree\": {\n    nothing\n  }\n}\n").unwrap();
    let mut dev = Command::new(env!("CARGO_BIN_EXE_placewright-cli"))
        .args(["dev", project.to_str().unwrap(), "--player"])
        .arg(ends_at_once())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = BufReader::new(dev.stderr.take().unwrap()).lines();
    let mut waits_for = |words: &str| {
        let found = said.by_ref().any(|line| line.unwrap().contains(words));
        assert!(found, "it ended and did not say: {words}");
    };
    waits_for("default.project.json:3: ");
    waits_for("The game starts once that is put right");
    std::fs::write(&project, r#"{ "tree": { "$className": "DataModel" } }"#).unwrap();
    if cfg!(windows) {
        // What is run there takes no arguments, so it fails, and the files are watched still.
        waits_for("the game ended for what is said above. It starts again when");
        dev.kill().unwrap();
        dev.wait().unwrap();
    } else {
        assert!(dev.wait().unwrap().success());
    }
}

#[test]
fn dev_runs_no_program_of_a_folder_that_is_not_trusted() {
    let game = placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "dev", "trust");
    let package = game.join("node_modules/roblox-ts");
    std::fs::create_dir_all(&package).unwrap();
    for (file, text) in [
        (
            "default.project.json",
            r#"{ "tree": { "$className": "DataModel" } }"#,
        ),
        (
            "package.json",
            r#"{ "devDependencies": { "roblox-ts": "1" } }"#,
        ),
        ("tsconfig.json", "{}"),
        (
            "node_modules/roblox-ts/package.json",
            r#"{ "bin": { "rbxtsc": "run.js" } }"#,
        ),
        (
            "node_modules/roblox-ts/run.js",
            "require('fs').writeFileSync('ran', process.argv.slice(2).join(' '))",
        ),
    ] {
        std::fs::write(game.join(file), text).unwrap();
    }
    let settings = game.join("settings");
    let dev = |more: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_placewright-cli"))
            .arg("dev")
            .arg(&game)
            .arg("--player")
            .arg(ends_at_once())
            .args(more)
            .env("APPDATA", &settings)
            .env("XDG_CONFIG_HOME", &settings)
            .env("HOME", &settings)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    // Nobody is there to ask.
    let output = dev(&[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Give --trust if you do"));
    assert!(!game.join("ran").exists());
    // This compiler ends at once, if there is a Node to run it with.
    let output = dev(&["--trust"]);
    assert_eq!(output.status.code(), Some(1));
    if stderr(&output).contains("Install it from") {
        return;
    }
    let words = "the roblox-ts compiler ended before it had compiled the game";
    assert!(stderr(&output).contains(words), "{}", stderr(&output));
    let ran = std::fs::read_to_string(game.join("ran")).unwrap();
    assert!(
        ran.starts_with("-w --rojo ") && ran.ends_with("default.project.json"),
        "{ran}"
    );
    // It is asked for once.
    let output = dev(&[]);
    assert!(stderr(&output).contains(words), "{}", stderr(&output));
}

/// What `dev` tells the player names one of two places that are made of the same folder.
#[test]
fn dev_plays_each_of_two_places_of_one_folder_with_its_own_world() {
    let folder = no_folder("one-folder-two-worlds");
    std::fs::create_dir_all(format!("{folder}/code")).unwrap();
    let project = "{ \"name\": \"Code\", \"tree\": { \"$className\": \"DataModel\" } }";
    std::fs::write(format!("{folder}/code/default.project.json"), project).unwrap();
    for world in ["one", "two"] {
        std::fs::write(format!("{folder}/{world}.rbxlx"), SMALL_PLACE).unwrap();
    }
    let game = format!("{folder}/placewright.toml");
    std::fs::write(
        &game,
        "[game]\nname = \"Two\"\nid = 7\n\n\
         [[places]]\nid = 11\nfile = \"code\"\nworld = \"one.rbxlx\"\nstart = true\n\n\
         [[places]]\nid = 12\nfile = \"code\"\nworld = \"two.rbxlx\"\n",
    )
    .unwrap();
    // This program is no player, and says what it was told.
    let player = env!("CARGO_BIN_EXE_placewright-cli");
    let told = |more: &[&str]| {
        let all = [&["dev", &game, "--player", player], more].concat();
        stderr(&run(&all))
    };
    assert!(told(&["--place", "12"]).contains(&game), "{}", told(&[]));
    let unknown = told(&["--place", "13"]);
    assert!(unknown.contains("no place 13"), "{unknown}");
    // That takes the player with the inspector.
    let refused = told(&["--clients", "2"]);
    assert!(refused.contains("need placewright-dev-player"), "{refused}");
}
