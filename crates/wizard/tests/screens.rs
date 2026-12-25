//! The wizard's screens, run with no window: a test clicks through the steps from
//! picking a place to a finished build, and each step is drawn to a picture under
//! the build folder, `target/tmp/wizard-steps`, to be looked over. No real dialog
//! opens and no file manager is started: both are the test's stand-ins.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::{icon, project, Hosting};
use placewright_testkit::{places, process};
use placewright_wizard::{screens, style, Dialogs, Notice, Step, Wizard};

/// The test's stand-in for the file dialogs and the file manager: each dialog gives
/// what it was set to, and each folder opened is noted.
#[derive(Default)]
struct TestDialogs {
    places: Vec<PathBuf>,
    project: Option<PathBuf>,
    save: Option<PathBuf>,
    icon: Option<PathBuf>,
    asset: Option<PathBuf>,
    runtimes: Option<PathBuf>,
    out: Option<PathBuf>,
    opened: Vec<PathBuf>,
}

impl Dialogs for TestDialogs {
    fn pick_places(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.places)
    }
    fn pick_project(&mut self) -> Option<PathBuf> {
        self.project.take()
    }
    fn save_project(&mut self) -> Option<PathBuf> {
        self.save.clone()
    }
    fn pick_icon(&mut self) -> Option<PathBuf> {
        self.icon.clone()
    }
    fn pick_asset(&mut self, _asset: &str) -> Option<PathBuf> {
        self.asset.take()
    }
    fn pick_runtimes(&mut self) -> Option<PathBuf> {
        self.runtimes.clone()
    }
    fn pick_out(&mut self) -> Option<PathBuf> {
        self.out.clone()
    }
    fn open_folder(&mut self, folder: &Path) {
        self.opened.push(folder.to_owned());
    }
}

type State = (Wizard, TestDialogs);

/// Whether this machine has a graphics adapter to draw the pictures with. The test
/// renderer panics when it is made without one, so that is tried once, apart.
fn can_draw() -> bool {
    static CAN_DRAW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN_DRAW.get_or_init(|| {
        std::panic::catch_unwind(|| {
            let _ = Harness::builder().wgpu().build_ui(|_ui| {});
        })
        .is_ok()
    })
}

fn harness(state: State, theme: eframe::egui::Theme) -> Harness<'static, State> {
    let mut builder = Harness::builder()
        .with_size([900.0, 640.0])
        .with_theme(theme)
        .with_context_setup(style::apply);
    if can_draw() {
        builder = builder.wgpu();
    }
    builder.build_ui_state(
        |ui, (wizard, dialogs): &mut State| screens::show(ui, wizard, dialogs),
        state,
    )
}

/// Draws the window as it is now to `target/tmp/wizard-steps/<name>.png`. A machine
/// with no graphics adapter draws nothing, and says so.
fn picture(harness: &mut Harness<'_, State>, name: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wizard-steps");
    std::fs::create_dir_all(&folder).unwrap();
    if !can_draw() {
        process::no_graphics(std::env::var_os(process::REQUIRE_VARIABLE), name);
        return;
    }
    let image = match harness.render() {
        Ok(image) => image,
        Err(error) => {
            process::no_graphics(
                std::env::var_os(process::REQUIRE_VARIABLE),
                &format!("{name}: {error}"),
            );
            return;
        }
    };
    let file = std::fs::File::create(folder.join(format!("{name}.png"))).unwrap();
    let mut encoder = png::Encoder::new(file, image.width(), image.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(image.as_raw()).unwrap();
}

/// Whether a node is the button with these words, which may have a picture before or
/// after them.
fn is_button<'l>(
    label: &'l str,
) -> impl Fn(&egui_kittest::kittest::AccessKitNode<'_>) -> bool + 'l {
    move |node| {
        let words = node.label().unwrap_or_default();
        node.role() == eframe::egui::accesskit::Role::Button
            && words.trim_matches(|letter: char| !letter.is_ascii() || letter == ' ') == label
    }
}

/// The button with a label.
fn button<'h>(harness: &'h Harness<'_, State>, label: &'h str) -> egui_kittest::Node<'h> {
    harness.get_by(is_button(label))
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl eframe::egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}

/// The check box, radio button or text field with a label.
fn labelled<'h>(
    harness: &'h Harness<'_, State>,
    role: eframe::egui::accesskit::Role,
    label: &'h str,
) -> egui_kittest::Node<'h> {
    harness.get_by_role_and_label(role, label)
}

#[test]
fn a_developer_picks_a_place_answers_the_questions_and_builds() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens");
    let place = places::baseplate_file(std::env::var_os(places::BASEPLATE_VARIABLE));
    let arena = common::small_place(&folder, "Arena.rbxlx");
    let saved = folder.join(project::FILE_NAME);
    // The game's icon, larger than an icon is kept, and the runtimes, with this test
    // program as the player on Windows so the icon can be put on a real exe.
    let icon_file = folder.join("icon.png");
    let rgba: Vec<u8> = (0..512u32 * 512)
        .flat_map(|i| [(i % 256) as u8, 90, 220, 255])
        .collect();
    std::fs::write(
        &icon_file,
        placewright_pack::image::encode_png(512, 512, &rgba).unwrap(),
    )
    .unwrap();
    let with_icon = cfg!(windows);
    let runtimes = common::runtimes(&folder, true);
    let out = folder.join("outputs");
    let dialogs = TestDialogs {
        places: vec![place.clone()],
        save: Some(saved.clone()),
        icon: Some(icon_file.clone()),
        runtimes: Some(runtimes.clone()),
        out: Some(out.clone()),
        ..TestDialogs::default()
    };
    let mut harness = harness((Wizard::new(), dialogs), eframe::egui::Theme::Dark);
    harness.run();
    picture(&mut harness, "1-project");

    button(&harness, "New project").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Places);
    picture(&mut harness, "2-places-empty");

    button(&harness, "Add place files...").click();
    harness.run();
    assert_eq!(harness.state().0.project().places.len(), 1);

    // A second place, dropped on the window, then made the start place and back.
    harness
        .input_mut()
        .dropped_files
        .push(Arc::new(Dropped(arena.clone())));
    harness.run();
    assert_eq!(harness.state().0.project().places.len(), 2);
    picture(&mut harness, "debug");
    // What is said of the place added may stand over it, as the path is long.
    let second = harness.get_all_by_label("Start place").nth(1).unwrap();
    second.scroll_to_me();
    harness.run();
    let radios = harness.get_all_by_label("Start place").collect::<Vec<_>>();
    assert_eq!(radios.len(), 2);
    radios[1].click();
    harness.run();
    assert!(harness.state().0.project().places[1].start);
    harness
        .get_all_by_label("Start place")
        .next()
        .unwrap()
        .click();
    harness.run();
    assert!(harness.state().0.project().places[0].start);
    picture(&mut harness, "3-places");

    // A file that is not a place, dropped: refused with the packager's message.
    let junk = folder.join("notes.rbxl");
    std::fs::write(&junk, "not a place").unwrap();
    harness
        .input_mut()
        .dropped_files
        .push(Arc::new(Dropped(junk.clone())));
    harness.run();
    let expected = placewright_packager::inspect(&junk).unwrap_err();
    assert_eq!(
        harness.state().0.notice,
        Some(Notice::Refused(expected.clone()))
    );
    harness.get_by_label(&expected);
    picture(&mut harness, "3-places-refused");

    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Assets);
    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Outputs);
    picture(&mut harness, "5-outputs");

    // Every output: the single-player game beside its pack, the client, the server
    // and the browser client, hosted on one machine after many machines is tried.
    labelled(
        &harness,
        Role::CheckBox,
        "Client for players, for each platform the runtimes hold: Windows and Linux",
    )
    .click();
    harness.run();
    assert!(harness.state().0.problem(Step::Outputs).is_some());
    assert!(
        !harness.state().0.can_next(),
        "the client needs where players join"
    );
    labelled(
        &harness,
        Role::CheckBox,
        "Server, for each platform the runtimes hold: Windows and Linux",
    )
    .click();
    harness.run();
    labelled(
        &harness,
        Role::CheckBox,
        "Browser client, served by the server",
    )
    .click();
    harness.run();
    let address = labelled(&harness, Role::TextInput, "Where players join");
    address.focus();
    address.type_text("https://play.example.com:50000");
    harness.run();
    // Many machines asks where the hosts join the coordinator, if not where players
    // do; the choice is then put back to one machine, the address for hosts kept.
    assert!(harness
        .query_by_label("Where host machines join the coordinator")
        .is_none());
    let choice = "Many machines: a coordinator on one, and the game's servers on each host machine";
    labelled(&harness, Role::RadioButton, choice).scroll_to_me();
    harness.run();
    labelled(&harness, Role::RadioButton, choice).click();
    harness.run();
    assert_eq!(harness.state().0.project().hosting, Hosting::Agents);
    let hosts = labelled(
        &harness,
        Role::TextInput,
        "Where host machines join the coordinator",
    );
    hosts.focus();
    hosts.type_text("https://10.0.0.2:50000");
    harness.run();
    assert_eq!(
        harness.state().0.project().coordinator_for_hosts.as_deref(),
        Some("https://10.0.0.2:50000")
    );
    assert_eq!(harness.state().0.problem(Step::Outputs), None);
    picture(&mut harness, "5-outputs-many-machines");
    let choice = "One machine: the server program runs the game's coordinator and its servers";
    labelled(&harness, Role::RadioButton, choice).scroll_to_me();
    harness.run();
    labelled(&harness, Role::RadioButton, choice).click();
    harness.run();
    assert_eq!(harness.state().0.project().hosting, Hosting::Run);
    let outputs = harness.state().0.project().outputs;
    assert!(outputs.standalone && outputs.client && outputs.server && outputs.browser);
    assert!(!outputs.attach);
    assert_eq!(harness.state().0.problem(Step::Outputs), None);
    picture(&mut harness, "5-outputs-chosen");

    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Game);
    // The menu is shown and the game fullscreen until the developer says otherwise.
    let shown = harness.state().0.project().options;
    assert!(!shown.hide_core_menu && shown.fullscreen);
    picture(&mut harness, "6-game");
    labelled(&harness, Role::CheckBox, "Hide Core Menu").click();
    harness.run();
    labelled(&harness, Role::CheckBox, "Fullscreen default").click();
    harness.run();
    let chosen = harness.state().0.project().options;
    assert!(chosen.hide_core_menu && !chosen.fullscreen);
    // The game has a chat and a list of players until each is turned off.
    assert!(chosen.chat && chosen.player_list);
    labelled(&harness, Role::CheckBox, "Chat").click();
    harness.run();
    let chosen = harness.state().0.project().options;
    assert!(!chosen.chat && chosen.player_list);
    labelled(&harness, Role::CheckBox, "Player list").click();
    harness.run();
    let chosen = harness.state().0.project().options;
    assert!(!chosen.chat && !chosen.player_list);
    assert!(harness.state().0.project().avatar.choose);
    labelled(&harness, Role::CheckBox, "Players choose their look").click();
    harness.run();
    assert!(!harness.state().0.project().avatar.choose);
    let name = labelled(&harness, Role::TextInput, "Name");
    name.focus();
    name.type_text(" Game");
    harness.run();
    let expected_name = format!("{} Game", place.file_stem().unwrap().to_string_lossy());
    assert_eq!(harness.state().0.project().name, expected_name);
    if with_icon {
        button(&harness, "Choose icon...").click();
        harness.run();
        assert_eq!(
            harness.state().0.project().icon.as_deref(),
            Some(icon_file.as_path())
        );
    }
    let saves = labelled(&harness, Role::TextInput, "Server saves folder");
    saves.focus();
    saves.type_text("saved games");
    harness.run();
    let version = labelled(&harness, Role::TextInput, "Version");
    version.focus();
    version.type_text("1.2");
    harness.run();
    labelled(&harness, Role::RadioButton, "Beside the exe").click();
    harness.run();
    assert_eq!(
        harness.state().0.project().player_saves,
        Some(placewright_packager::project::Saves::Beside("saves".into()))
    );
    let player_saves = labelled(&harness, Role::TextInput, "Player saves folder");
    player_saves.focus();
    player_saves.type_text("/mine");
    harness.run();
    picture(&mut harness, "6-game-chosen");

    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Build);
    button(&harness, "Change runtimes...").click();
    harness.run();
    assert_eq!(harness.state().0.runtimes(), runtimes.as_path());
    button(&harness, "Change output folder...").click();
    harness.run();
    assert_eq!(harness.state().0.out_folder(), out);
    picture(&mut harness, "7-build");

    // Build saves the project first, asking where, then builds off the window's
    // thread, the log filling as it goes.
    button(&harness, "Build").click();
    harness.run();
    assert_eq!(harness.state().0.saved_path(), Some(saved.as_path()));
    let started = std::time::Instant::now();
    while harness.state().0.is_building() {
        assert!(started.elapsed().as_secs() < 300, "the build did not end");
        std::thread::sleep(std::time::Duration::from_millis(20));
        harness.run();
    }
    harness.run();
    let report = match harness.state().0.build_report() {
        Some(Ok(report)) => report.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(report.skipped, 0, "{:?}", report.lines);
    assert!(harness.state().0.build_log()[0].starts_with("[1/"));
    for line in &report.lines {
        harness.get_by_label(line);
    }
    picture(&mut harness, "7-build-done");
    // The report is longer than the window: the button is scrolled to, then clicked.
    button(&harness, "Open output folder").scroll_to_me();
    harness.run();
    picture(&mut harness, "7-build-report");
    button(&harness, "Open output folder").click();
    harness.run();
    assert_eq!(harness.state().1.opened, std::slice::from_ref(&out));

    // The file saved reads back the same.
    let back = project::read(&saved).unwrap();
    assert_eq!(back.name, expected_name);
    assert_eq!(back.places, harness.state().0.project().places);
    assert!(back.places[0].start);
    assert_eq!(back.outputs, outputs);
    assert_eq!(back.saves.as_deref(), Some("saved games"));
    assert_eq!(
        back.player_saves,
        Some(placewright_packager::project::Saves::Beside(
            "saves/mine".into()
        ))
    );
    assert_eq!(back.version.as_deref(), Some("1.2"));
    assert_eq!(back.options, chosen);
    assert_eq!(back.to_toml(), std::fs::read_to_string(&saved).unwrap());

    // The same outputs the command makes from that file: its three calls, into a
    // folder of their own.
    let by_command = folder.join("by-command");
    let runtimes = Runtimes { folder: runtimes };
    runtimes.check(placewright_wizard::build::BUILD_ID).unwrap();
    let built =
        placewright_packager::build(&back, placewright_wizard::build::BUILD_ID, &mut |_| {})
            .unwrap();
    let written = outputs::write(&back, &built, &runtimes, &by_command).unwrap();
    assert!(written.skipped.is_empty());
    let (ours, theirs) = (common::files(&out), common::files(&by_command));
    assert_eq!(
        ours.keys().collect::<Vec<_>>(),
        theirs.keys().collect::<Vec<_>>()
    );
    for (file, bytes) in &ours {
        assert!(theirs[file] == *bytes, "{file} differs from the command's");
    }
    assert_eq!(report.build, built.game.index.build);
    let name = &expected_name;
    for file in [
        format!("single-player/{name}.exe"),
        format!("single-player/{name}.pwpack"),
        format!("{name}.zip"),
        format!("single-player/{name}-linux"),
        format!("client/{name}.exe"),
        format!("client/{name}-linux"),
        "client/join.toml".to_owned(),
        "server/server.toml".to_owned(),
        "server/web/index.html".to_owned(),
    ] {
        assert!(ours.contains_key(&file), "{file} is missing");
    }
    // The exe is named for the game and carries its icon, made 256 pixels.
    if with_icon {
        let exe = &ours[&format!("single-player/{name}.exe")];
        let carried = icon::exe_icon(exe).unwrap().expect("the exe has an icon");
        assert_eq!(Some(&carried), built.icon.as_ref());
        assert_eq!(
            placewright_pack::image::decode_png(&carried).unwrap().width,
            256
        );
        let shown = placewright_packager::version::exe_version(exe)
            .unwrap()
            .expect("the exe has version information");
        assert_eq!(
            (shown.description.as_str(), shown.version.as_str()),
            (name.as_str(), "1.2")
        );
    }
    let config = String::from_utf8(ours["server/server.toml"].clone()).unwrap();
    assert!(config.contains("save = \"saved games\""), "{config}");
}

/// Turns the mouse wheel over the page, and says how far the page's title went up.
fn scrolled(harness: &mut Harness<'_, State>) -> f32 {
    use eframe::egui;

    let title = |harness: &Harness<'_, State>| {
        let nodes = harness.get_all_by_role_and_label(egui::accesskit::Role::Label, "Game");
        nodes.map(|node| node.rect().top()).next().unwrap()
    };
    let before = title(harness);
    let events = &mut harness.input_mut().events;
    events.push(egui::Event::PointerMoved(egui::pos2(300.0, 100.0)));
    events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::default(),
    });
    // The wheel's turn is spread over several frames.
    harness.run_steps(20);
    before - title(harness)
}

#[test]
fn the_game_step_fits_the_window_with_no_scrolling() {
    let folder = common::folder("screens-game-fits");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard
        .add_place(&common::small_place(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.set_player_saves(Some(placewright_packager::project::Saves::Data(
        "My Studio/Lobby".into(),
    )));
    wizard.go(Step::Outputs);
    wizard.next();
    assert_eq!(wizard.step(), Step::Game);
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Light);
    harness.run();
    picture(&mut harness, "6-game-light");
    assert_eq!(
        scrolled(&mut harness),
        0.0,
        "the step is taller than the window"
    );
    // What a setting means is told while the pointer is over its name.
    harness.get_by_label("Version").hover();
    harness.run_steps(20);
    harness.get_by_label_contains("One to four numbers separated by dots");
    picture(&mut harness, "6-game-hover");
    // A setting's question mark tells the same while the pointer is over it, and a
    // click on it tells it at once, in the same tooltip.
    let told = |harness: &Harness<'_, State>| {
        let words = harness.query_by_label_contains("The files built are named for it.");
        words.map(|words| words.rect())
    };
    let mark = |harness: &Harness<'_, State>| {
        let marks = harness.get_all_by(is_button("Help"));
        marks.map(|mark| mark.rect().center()).next().unwrap()
    };
    let at = mark(&harness);
    harness.hover_at(at);
    harness.run_steps(60);
    let by_pointer = told(&harness).expect("no tooltip while the pointer is over the mark");
    harness.hover_at(eframe::egui::pos2(600.0, 500.0));
    harness.run_steps(60);
    assert_eq!(told(&harness), None);
    harness.hover_at(at);
    harness
        .get_all_by(is_button("Help"))
        .next()
        .unwrap()
        .click();
    harness.run_steps(2);
    assert_eq!(told(&harness), Some(by_pointer));
    picture(&mut harness, "6-game-help");
    // At the smallest the window goes the page does scroll, so the wheel is felt.
    harness.set_size(eframe::egui::vec2(640.0, 480.0));
    harness.run_steps(20);
    picture(&mut harness, "6-game-smallest");
    assert!(scrolled(&mut harness) > 0.0);
}

#[test]
fn the_light_look_is_drawn_too() {
    let folder = common::folder("screens-light");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard
        .add_place(&common::small_place(&folder, "Lobby.rbxlx"))
        .unwrap();
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Light);
    harness.run();
    picture(&mut harness, "3-places-light");
    harness.get_by_label("Lobby.rbxlx");
}

#[test]
fn a_developer_sees_the_guessed_ids_and_types_over_one() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens-place-ids");
    let mut wizard = Wizard::new();
    wizard.start_new();
    let to = |id: &str| {
        format!(
            "local T = game:GetService(\"TeleportService\")\nT:Teleport({id}, player)\n\
             T:Teleport(store:GetAsync(\"last\"), player)"
        )
    };
    let lobby = common::place_with_script(&folder, "Lobby.rbxlx", &to("7000000000002"));
    wizard.add_place(&lobby).unwrap();
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Dark);
    harness.run();
    // A game of one place is asked for no id.
    assert!(harness.query_by_label("Place id").is_none());

    let arena = common::place_with_script(&folder, "Arena.rbxlx", &to("7000000000001"));
    harness.state_mut().0.add_place(&arena).unwrap();
    harness.run();
    harness.get_by_label_contains("Your scripts say 7000000000001, most likely.");
    let fields = || Role::TextInput;
    assert_eq!(
        harness
            .get_all_by_role_and_label(fields(), "Place id")
            .count(),
        2
    );
    picture(&mut harness, "3-places-ids");
    harness
        .get_by_label("Lobby: Workspace.Main:3: Teleport: the id comes from a data store")
        .scroll_to_me();
    harness.run();
    picture(&mut harness, "3-places-ids-untold");

    // A digit more in the second.
    let field = harness
        .get_all_by_role_and_label(fields(), "Place id")
        .nth(1)
        .unwrap();
    field.scroll_to_me();
    harness.run();
    let field = harness
        .get_all_by_role_and_label(fields(), "Place id")
        .nth(1)
        .unwrap();
    field.focus();
    field.type_text("5");
    harness.run();
    assert_eq!(harness.state().0.project().places[1].id, 70_000_000_000_025);
    button(&harness, "Use 7000000000002").click();
    harness.run();
    assert_eq!(harness.state().0.project().places[1].id, 7_000_000_000_002);
    assert!(harness.state().0.can_next());
}

#[test]
fn a_developer_downloads_the_assets_and_gives_the_rest() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens-assets");
    let fake = common::Fake::new(&[801]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    let sound = folder.join("ding.ogg");
    std::fs::write(&sound, "OggS").unwrap();
    let dialogs = TestDialogs {
        save: Some(folder.join(project::FILE_NAME)),
        asset: Some(sound),
        ..TestDialogs::default()
    };
    let mut harness = harness((wizard, dialogs), eframe::egui::Theme::Dark);
    harness.run();
    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Assets);
    harness.get_by_label("Missing: 3");
    picture(&mut harness, "4-assets");

    // The first key needs no name.
    let key = harness.get_by_role_and_label(Role::PasswordInput, "API key");
    key.focus();
    key.type_text("made-up-secret-key-that-is-not-one-1234");
    harness.run();
    picture(&mut harness, "4-assets-key");
    button(&harness, "Add the key").click();
    harness.run();
    assert_eq!(harness.state().0.assets().keys().len(), 1);
    harness.get_by_label("...1234");

    // Downloading saves the project first, asking where, then runs off the window's
    // thread.
    button(&harness, "Download 3 assets").click();
    harness.step();
    let started = std::time::Instant::now();
    while harness.state().0.assets().is_fetching() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.step();
    }
    harness.run();
    assert!(folder.join("assets/801.png").is_file());
    button(&harness, "Retry 2 assets");
    picture(&mut harness, "4-assets-downloaded");

    // The page is longer than the window: the row is scrolled to, then clicked.
    harness
        .get_all_by(is_button("Attach a file..."))
        .next()
        .unwrap()
        .scroll_to_me();
    harness.run();
    picture(&mut harness, "4-assets-rows");
    harness
        .get_all_by(is_button("Attach a file..."))
        .next()
        .unwrap()
        .click();
    harness.run();
    assert!(folder.join("assets/802.ogg").is_file());
    harness.get_by_label("With a file: 2");
    harness.get_by_label("Missing: 1").scroll_to_me();
    harness.run();
    picture(&mut harness, "4-assets-attached");
}

#[test]
fn a_key_typed_and_not_added_is_kept_and_used_by_download() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens-typed-key");
    let fake = common::Fake::new(&[801]);
    let mut wizard = Wizard::new();
    wizard.set_services(fake.services(&folder.join("cache")));
    wizard.start_new();
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    let dialogs = TestDialogs {
        save: Some(folder.join(project::FILE_NAME)),
        ..TestDialogs::default()
    };
    let mut harness = harness((wizard, dialogs), eframe::egui::Theme::Dark);
    harness.run();
    button(&harness, "Next").click();
    harness.run();

    // Only the key is typed: no name, and Add the key is not pressed.
    let key = harness.get_by_role_and_label(Role::PasswordInput, "API key");
    key.focus();
    key.type_text("made-up-secret-key-that-is-not-one-1234");
    harness.run();
    button(&harness, "Download 3 assets").click();
    harness.step();
    let started = std::time::Instant::now();
    while harness.state().0.assets().is_fetching() {
        assert!(started.elapsed().as_secs() < 60, "it did not end");
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.step();
    }
    harness.run();
    let keys = harness.state().0.assets().keys();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].name, "My account");
    assert!(folder.join("assets/801.png").is_file());
}

#[test]
fn a_developer_adds_ids_and_unticks_one_that_is_none() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens-ids");
    let mut wizard = Wizard::new();
    wizard.set_services(common::Fake::new(&[]).services(&folder.join("cache")));
    wizard
        .add_place(&common::place_with_made_ids(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.go(Step::Assets);
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Dark);
    harness.run();
    harness.get_by_label("Workspace.Main:6: the id comes from a data store");
    let field = harness.get_by_role_and_label(Role::MultilineTextInput, "Asset ids");
    field.focus();
    field.type_text("821, rbxassetid://822, 0");
    harness.run();
    button(&harness, "Add the ids").scroll_to_me();
    harness.run();
    button(&harness, "Add the ids").click();
    harness.run();
    assert_eq!(harness.state().0.project().extra_ids, [821, 822]);
    harness.get_by_label("Added 2 asset ids. Not added: 0 is never an asset id.");
    harness.get_by_label("Added by hand: 2").scroll_to_me();
    harness.run();
    picture(&mut harness, "4-assets-ids");
    harness
        .get_all_by(is_button("Remove"))
        .next()
        .unwrap()
        .click();
    harness.run();
    assert_eq!(harness.state().0.project().extra_ids, [822]);

    harness.get_by_label("Missing: 5").scroll_to_me();
    harness.run();
    picture(&mut harness, "4-assets-ids-found");
    harness.get_by_label("Possible: 2").scroll_to_me();
    harness.run();
    let possible = "rbxassetid://7000001";
    labelled(&harness, Role::CheckBox, possible).scroll_to_me();
    harness.run();
    labelled(&harness, Role::CheckBox, possible).click();
    harness.run();
    assert_eq!(harness.state().0.project().skipped_ids, [7000001]);
    harness.get_by_label("Not an asset, so it is not downloaded.");
    picture(&mut harness, "4-assets-possible");
    labelled(&harness, Role::CheckBox, possible).click();
    harness.run();
    assert!(harness.state().0.project().skipped_ids.is_empty());
}

#[test]
fn assets_of_an_owner_no_key_reaches_are_named() {
    use placewright_download::NamedKey;

    let folder = common::folder("screens-owners");
    let mut services = common::Fake::new(&[]).services(&folder.join("cache"));
    services.downloader = std::sync::Arc::new(common::Theirs);
    let key = NamedKey::new("My account", "made-up-secret-key-that-is-not-one-1234").unwrap();
    services.keys.save(&key).unwrap();
    let mut wizard = Wizard::new();
    wizard.set_services(services);
    wizard
        .add_place(&common::place_with_assets(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.save_as(&folder.join(project::FILE_NAME)).unwrap();
    wizard.go(Step::Assets);
    wizard.download_assets(false).unwrap();
    common::wait_for_assets(&mut wizard);
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Dark);
    harness.run();
    harness.get_by_label_contains("2 missing assets belong to group Made Up Games (42)");
    button(&harness, "Add another key").click();
    harness.run();
    let name = labelled(&harness, eframe::egui::accesskit::Role::TextInput, "Name");
    name.focus();
    name.type_text("The group's helper");
    harness.run();
    assert_eq!(harness.state_mut().0.typed_key().name, "The group's helper");
    picture(&mut harness, "4-assets-owners");
}
