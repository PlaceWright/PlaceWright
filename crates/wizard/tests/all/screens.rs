//! The wizard's screens, run with no window: a test clicks through the steps from
//! picking a place to a finished build, and each step is drawn to a picture under
//! the build folder, `target/tmp/wizard-steps`, to be looked over. No real dialog
//! opens and no file manager is started: both are the test's stand-ins.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_pack::image::{encode_png_with, Effort};
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::{icon, project, Hosting};
use placewright_testkit::{places, process};
use placewright_wizard::{screens, style, Dialogs, Notice, Step, Wizard};

/// The test's stand-in for the file dialogs and the file manager: each dialog gives
/// what it was set to, and each folder opened is noted.
#[derive(Default)]
pub struct TestDialogs {
    places: Vec<PathBuf>,
    world: Option<PathBuf>,
    project: Option<PathBuf>,
    save: Option<PathBuf>,
    icon: Option<PathBuf>,
    pub picture: Option<PathBuf>,
    asset: Option<PathBuf>,
    runtimes: Option<PathBuf>,
    out: Option<PathBuf>,
    opened: Vec<PathBuf>,
    pub key_folder: Option<PathBuf>,
    pub key_file: Option<PathBuf>,
    pub pages: Vec<String>,
}

impl Dialogs for TestDialogs {
    fn pick_places(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.places)
    }
    fn pick_world(&mut self) -> Option<PathBuf> {
        self.world.take()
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
    fn pick_picture(&mut self, _what: &str) -> Option<PathBuf> {
        self.picture.take()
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
    fn pick_key_folder(&mut self) -> Option<PathBuf> {
        self.key_folder.take()
    }
    fn pick_key_file(&mut self, _what: &str, _ending: &str) -> Option<PathBuf> {
        self.key_file.take()
    }
    fn open_folder(&mut self, folder: &Path) {
        self.opened.push(folder.to_owned());
    }
    fn open_page(&mut self, address: &str) {
        self.pages.push(address.to_owned());
    }
}

pub type State = (Wizard, TestDialogs);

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

pub fn harness(state: State, theme: eframe::egui::Theme) -> Harness<'static, State> {
    let mut builder = Harness::builder()
        .with_size([1000.0, 660.0])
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
/// Draws until the places and the assets folder being read are read, which is on threads
/// of their own, and checks that the window says so meanwhile.
pub fn read_places(harness: &mut Harness<'_, State>) {
    harness.run();
    let started = std::time::Instant::now();
    let busy = |wizard: &Wizard| {
        let places = wizard.reading_places().map(|_| "Reading the places");
        let assets = wizard.reading_assets().map(|_| "Reading the assets folder");
        places.or(assets)
    };
    while let Some(title) = busy(&harness.state().0) {
        assert!(harness.query_by_label(title).is_some());
        assert!(
            started.elapsed().as_secs() < 300,
            "the places were not read"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.run();
    }
    harness.run();
}

pub fn picture(harness: &mut Harness<'_, State>, name: &str) {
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
    let (width, height) = (image.width(), image.height());
    let png = encode_png_with(width, height, image.as_raw(), Effort::Quick).unwrap();
    std::fs::write(folder.join(format!("{name}.png")), png).unwrap();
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
pub fn button<'h>(harness: &'h Harness<'_, State>, label: &'h str) -> egui_kittest::Node<'h> {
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

/// The check box of a system in the Outputs step: of the single-player game, the
/// server or the client, which are drawn in that order.
fn system<'h>(harness: &'h Harness<'_, State>, of: &str, label: &'h str) -> egui_kittest::Node<'h> {
    let nth = ["single", "server", "client"]
        .iter()
        .position(|group| *group == of)
        .unwrap();
    let role = eframe::egui::accesskit::Role::CheckBox;
    let mut boxes = harness.get_all_by_role_and_label(role, label);
    boxes.nth(nth).unwrap()
}

/// The check box, radio button or text field with a label.
pub fn labelled<'h>(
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
    // The game's icon, larger than an icon is kept, and the runtimes, with a small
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
    let mut wizard = Wizard::new();
    wizard.work_off_this_thread();
    wizard.set_effort(Effort::Quick);
    let mut harness = harness((wizard, dialogs), eframe::egui::Theme::Dark);
    harness.run();
    picture(&mut harness, "1-project");

    button(&harness, "New project").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Places);
    picture(&mut harness, "2-places-empty");

    button(&harness, "Add places...").click();
    read_places(&mut harness);
    assert_eq!(harness.state().0.project().places.len(), 1);

    // A second place, dropped on the window, then made the start place and back.
    harness
        .input_mut()
        .dropped_files
        .push(Arc::new(Dropped(arena.clone())));
    read_places(&mut harness);
    assert_eq!(harness.state().0.project().places.len(), 2);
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
    read_places(&mut harness);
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
    // The single-player game is made for both platforms until one is cleared; with
    // neither it is not made, and the file says only that.
    assert_eq!(harness.state().0.standalone_platforms(), (true, true));
    system(&harness, "single", "Linux").click();
    harness.run();
    let outputs = harness.state().0.project().outputs;
    assert!(outputs.standalone && outputs.standalone_windows && !outputs.standalone_linux);
    labelled(&harness, Role::RadioButton, "Attached to its exe").click();
    harness.run();
    assert!(harness.state().0.project().outputs.attach);
    system(&harness, "single", "Windows").click();
    harness.run();
    let outputs = harness.state().0.project().outputs;
    assert!(!outputs.standalone && !outputs.attach);
    assert!(outputs.standalone_windows && outputs.standalone_linux);
    assert!(harness.state().0.problem(Step::Outputs).is_some());
    system(&harness, "single", "Windows").click();
    harness.run();
    system(&harness, "single", "Linux").click();
    harness.run();
    assert_eq!(harness.state().0.standalone_platforms(), (true, true));
    // The hosted game's client and server, each for the systems ticked.
    system(&harness, "client", "Linux").click();
    harness.run();
    let outputs = harness.state().0.project().outputs;
    assert!(outputs.client && outputs.client_linux && !outputs.client_windows);
    system(&harness, "client", "Windows").click();
    harness.run();
    assert!(harness.state().0.problem(Step::Outputs).is_some());
    assert!(
        !harness.state().0.can_next(),
        "the client needs where players join"
    );
    system(&harness, "server", "Windows").click();
    harness.run();
    let outputs = harness.state().0.project().outputs;
    assert!(outputs.server && outputs.server_windows && !outputs.server_linux);
    system(&harness, "server", "Linux").click();
    harness.run();
    assert_eq!(harness.state().0.server_platforms(), (true, true));
    labelled(&harness, Role::CheckBox, "Browser").click();
    harness.run();
    let address = labelled(&harness, Role::TextInput, "Where players join");
    address.focus();
    address.type_text("https://play.example.com:50000");
    harness.run();
    // Many machines asks where the hosts join the coordinator, if not where players
    // do; the choice is then put back to one machine, the address for hosts kept.
    assert!(harness.query_by_label("Where hosts join").is_none());
    labelled(&harness, Role::RadioButton, "Many machines").click();
    harness.run();
    assert_eq!(harness.state().0.project().hosting, Hosting::Agents);
    let hosts = labelled(&harness, Role::TextInput, "Where hosts join");
    hosts.focus();
    hosts.type_text("https://10.0.0.2:50000");
    harness.run();
    assert_eq!(
        harness.state().0.project().coordinator_for_hosts.as_deref(),
        Some("https://10.0.0.2:50000")
    );
    // Locked Down is off until it is ticked, and its hover text says what it costs.
    assert!(!harness.state().0.project().locked_down);
    labelled(&harness, Role::CheckBox, "Locked Down").click();
    harness.run();
    assert!(harness.state().0.project().locked_down);
    assert!(harness
        .query_by_label_contains("does not cover players in a browser")
        .is_some());
    labelled(&harness, Role::CheckBox, "Locked Down").hover();
    harness.run_steps(30);
    assert!(harness
        .query_by_label_contains("Leave it off if unsure")
        .is_some());
    assert_eq!(harness.state().0.problem(Step::Outputs), None);
    picture(&mut harness, "5-outputs-many-machines");
    // Every choice and both addresses fit the window: the wheel moves nothing.
    assert_eq!(scrolled(&mut harness, "Outputs"), 0.0);
    labelled(&harness, Role::CheckBox, "Locked Down").click();
    labelled(&harness, Role::RadioButton, "One machine").click();
    harness.run();
    assert!(!harness.state().0.project().locked_down);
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
    // A phone is held in landscape until that is turned off too.
    assert!(chosen.landscape);
    labelled(&harness, Role::CheckBox, "Landscape on phones").click();
    harness.run();
    assert!(!harness.state().0.project().options.landscape);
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
    // Guest Key is chosen, and cannot be cleared while it is the only one.
    let logins = |harness: &Harness<'_, State>| harness.state().0.project().logins.clone();
    assert_eq!(logins(&harness).words(), ["guest"]);
    labelled(&harness, Role::CheckBox, "Guest Key").click();
    harness.run();
    assert_eq!(logins(&harness).words(), ["guest"]);
    for (way, now) in [
        ("Steam Login", &["guest", "steam"][..]),
        ("Email/Password", &["guest", "steam", "email"]),
        ("Guest Key", &["steam", "email"]),
        ("Google Login", &["steam", "google", "email"]),
    ] {
        labelled(&harness, Role::CheckBox, way).click();
        harness.run();
        assert_eq!(logins(&harness).words(), now);
    }
    // Google is chosen with an id, asked for in the same card.
    let why = harness.state().0.problem(Step::Game).unwrap();
    assert!(why.contains("needs the game's OAuth client id"), "{why}");
    let id = labelled(&harness, Role::TextInput, "Google client id");
    id.focus();
    id.type_text("1.apps.googleusercontent.com");
    harness.run();
    let client = logins(&harness).google_client;
    assert_eq!(client.as_deref(), Some("1.apps.googleusercontent.com"));
    assert_eq!(harness.state().0.problem(Step::Game), None);
    labelled(&harness, Role::TextInput, "Google web client id");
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
    // Google's settings make the step longer than the window.
    labelled(&harness, Role::RadioButton, "Beside the exe").scroll_to_me();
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
    let change = |harness: &Harness<'_, State>, nth: usize| {
        let mut buttons = harness.get_all_by(is_button("Change..."));
        buttons.nth(nth).unwrap().click();
    };
    change(&harness, 0);
    harness.run();
    assert_eq!(harness.state().0.runtimes(), runtimes.as_path());
    change(&harness, 1);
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
    assert!(report.skipped.is_empty(), "{:?}", report.lines);
    assert!(harness.state().0.build_log()[0].starts_with("[1/"));
    for (path, what) in &report.made {
        let short = path.strip_prefix(&report.out).unwrap_or(path);
        harness.get_by_label(&short.display().to_string());
        assert!(harness.query_all_by_label(what).next().is_some(), "{what}");
    }
    picture(&mut harness, "7-build-done");
    assert_eq!(scrolled(&mut harness, "Build"), 0.0);
    // The log is folded shut until it is asked for, then shows the newest lines, and the
    // page fits the window with it.
    let newest = harness.state().0.build_log().last().unwrap().clone();
    assert!(harness.query_by_label(&newest).is_none());
    harness.get_by_label(LOG_FOLD).click();
    harness.run_steps(30);
    assert!(harness.query_by_label(&newest).is_some());
    picture(&mut harness, "7-build-done-log");
    assert_eq!(scrolled(&mut harness, "Build"), 0.0);
    // The report is kept beside the outputs.
    let kept = out.join(placewright_wizard::build::REPORT_FILE);
    let text = std::fs::read_to_string(&kept).unwrap();
    for line in &report.lines {
        assert!(text.contains(line), "{line} is not in {text}");
    }
    std::fs::remove_file(&kept).unwrap();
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
    let id = placewright_wizard::build::BUILD_ID;
    let built = placewright_packager::build_with(&back, id, Effort::Quick, &mut |_| {}).unwrap();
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
    let name = &placewright_packager::project::file_name(&expected_name);
    for file in [
        format!("single-player/windows/{name}.exe"),
        format!("single-player/windows/{name}.pwpack"),
        format!("{name}-single-player-windows.zip"),
        format!("single-player/linux/{name}-linux"),
        format!("{name}-single-player-linux.zip"),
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
        let exe = &ours[&format!("single-player/windows/{name}.exe")];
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
            (expected_name.as_str(), "1.2")
        );
    }
    let config = String::from_utf8(ours["server/server.toml"].clone()).unwrap();
    assert!(config.contains("save = \"saved games\""), "{config}");
}

/// The words that open the build's log.
const LOG_FOLD: &str = "Show every line of the build";

/// A wizard at its Build step, in a folder of the test's own.
fn at_build(folder: &Path) -> Wizard {
    let mut wizard = Wizard::new();
    wizard.set_runtimes(&common::runtimes(folder, false));
    wizard.start_new();
    wizard
        .add_place(&common::small_place(folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.set_out_folder(&folder.join("build"));
    wizard.go(Step::Build);
    assert_eq!(wizard.step(), Step::Build);
    wizard
}

/// Draws until the build is as `there` says.
fn wait_until(harness: &mut Harness<'_, State>, there: impl Fn(&Wizard) -> bool) {
    let started = std::time::Instant::now();
    while !there(&harness.state().0) {
        assert!(started.elapsed().as_secs() < 60, "the build is not there");
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.run();
    }
    harness.run_steps(3);
}

/// How small the game is made is one box on the Build step, with a box for each kind of
/// content folded shut under it. The one for all sets each; one set apart makes it Custom.
/// The mark beside a box says what the level it shows does, and what it costs a build.
#[test]
fn the_build_step_takes_a_compression_for_all_and_for_each_kind() {
    use eframe::egui::accesskit::Role;
    use placewright_packager::{Compress, Compression};

    let folder = common::folder("screens-compression");
    let wizard = at_build(&folder);
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Dark);
    harness.run();
    let level = |harness: &Harness<'_, State>| harness.state().0.project().compression;
    // Picks `choice` from the box that says `shows`.
    let pick = |harness: &mut Harness<'_, State>, shows: &str, choice: &str| {
        labelled(harness, Role::ComboBox, shows).click();
        harness.run_steps(4);
        harness.get_by_label(choice).click();
        harness.run_steps(6);
    };
    assert_eq!(level(&harness), Compress::all(Compression::Minimal));
    labelled(&harness, Role::ComboBox, "Compression: Minimal");
    for kind in ["Images", "Sound", "Meshes"] {
        assert!(harness
            .query_by_label_contains(&format!("{kind}: "))
            .is_none());
    }
    // The one box sets every kind.
    pick(&mut harness, "Compression: Minimal", "High");
    assert_eq!(level(&harness), Compress::all(Compression::High));
    assert!(harness.state().0.changed());
    let text = harness.state().0.project().to_toml();
    assert!(text.contains("compression = \"high\""), "{text}");

    harness.get_by_label("Compression").click();
    harness.run_steps(30);
    // The page still fits the window with it open.
    assert_eq!(
        scrolled(&mut harness, "Build"),
        0.0,
        "taller than the window"
    );
    for kind in ["Images", "Sound", "Meshes"] {
        labelled(&harness, Role::ComboBox, &format!("{kind}: High"));
    }
    // A kind set apart makes the one for all Custom, and each has a line in the file.
    pick(&mut harness, "Sound: High", "None");
    let custom = Compress {
        sound: Compression::None,
        ..Compress::all(Compression::High)
    };
    assert_eq!(level(&harness), custom);
    labelled(&harness, Role::ComboBox, "Compression: Custom");
    let text = harness.state().0.project().to_toml();
    assert!(text.contains("sound-compression = \"none\""), "{text}");
    assert!(text.contains("image-compression = \"high\""), "{text}");
    picture(&mut harness, "7-build-compression");
    // Set back, they are at one level again; and the one for all sets them all.
    pick(&mut harness, "Sound: None", "High");
    labelled(&harness, Role::ComboBox, "Compression: High");
    pick(&mut harness, "Meshes: High", "Medium");
    pick(&mut harness, "Compression: Custom", "None");
    assert_eq!(level(&harness), Compress::all(Compression::None));
    for kind in ["Images", "Sound", "Meshes"] {
        labelled(&harness, Role::ComboBox, &format!("{kind}: None"));
    }
    // Each box's mark says what the level it shows does, and what it adds to a build.
    pick(&mut harness, "Images: None", "High");
    harness.get_by_label("Images").hover();
    harness.run_steps(30);
    harness.get_by_label_contains("softer up close");
    harness.get_by_label_contains("Added build time:");
}

/// Each state of the Build step fits the window: while cargo builds the runtimes, in the
/// packs, part of it skipped with assets missing, and failed.
#[test]
fn the_build_step_shows_how_far_it_is_and_how_it_ended() {
    use placewright_wizard::build::{Report, Said, Stage};

    let folder = common::folder("screens-build-states");
    let out = folder.join("build");
    let wizard = at_build(&folder);
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Light);
    harness.run();
    harness.get_by_label("Ready to build");
    picture(&mut harness, "7-build-light");
    let fits = |harness: &mut Harness<'_, State>| {
        assert_eq!(scrolled(harness, "Build"), 0.0, "taller than the window");
    };
    fits(&mut harness);

    // A build that says what the test tells it to.
    let (tell, told) = std::sync::mpsc::channel::<Said>();
    let made = Report {
        out: out.clone(),
        build: "dev-game-0123456789ab".to_owned(),
        lines: (0..30)
            .map(|n| format!("unresolved: rbxassetid://{n} (image; Workspace.Wall{n}): MISSING"))
            .chain([
                "assets: 12 of the project's own in the pack".to_owned(),
                format!("made {}: the client", out.join("client").display()),
                "skipped the server: there is no runtime".to_owned(),
            ])
            .collect(),
        made: vec![(out.join("client"), "the client, build dev".to_owned())],
        skipped: vec!["the server: there is no placewright-server runtime".to_owned()],
        missing: 30,
    };
    harness.state_mut().0.run_as_build(move |say| {
        for said in told {
            say(said);
        }
        Ok(made)
    });
    for n in 1..=400 {
        let line = format!("Compiling a-crate-{n} v1.0.0");
        tell.send(Said::Line(format!("runtimes: {line}"))).unwrap();
        tell.send(Said::At(Stage::Runtimes, line)).unwrap();
    }
    wait_until(&mut harness, |wizard| wizard.build_log().len() == 400);
    harness.get_by_label("Building the runtimes");
    harness.get_by_label("Compiling a-crate-400 v1.0.0");
    // The current step alone: the log is folded shut.
    assert!(harness.query_by_label_contains("runtimes: ").is_none());
    picture(&mut harness, "7-build-runtimes");
    fits(&mut harness);
    harness.get_by_label(LOG_FOLD).click();
    harness.run_steps(30);
    harness.get_by_label("runtimes: Compiling a-crate-400 v1.0.0");
    assert!(harness
        .query_by_label("runtimes: Compiling a-crate-1 v1.0.0")
        .is_none());
    // It follows the newest line.
    tell.send(Said::Line("[3/7] the next".to_owned())).unwrap();
    let doing = "making the images ready: 40 of 80".to_owned();
    tell.send(Said::At(Stage::Game(0.5), doing.clone()))
        .unwrap();
    wait_until(&mut harness, |wizard| {
        wizard.build_track().unwrap().doing() == doing
    });
    harness.get_by_label("[3/7] the next");
    harness.get_by_label("Packing the game");
    harness.get_by_label("Making the images ready: 40 of 80");
    picture(&mut harness, "7-build-game-log");
    fits(&mut harness);
    harness.get_by_label(LOG_FOLD).click();
    harness.run_steps(30);
    picture(&mut harness, "7-build-game");

    drop(tell);
    wait_until(&mut harness, |wizard| !wizard.is_building());
    harness.get_by_label_contains("but not all of it");
    harness.get_by_label("the server: there is no placewright-server runtime");
    picture(&mut harness, "7-build-skipped");
    fits(&mut harness);

    harness.state_mut().0.run_as_build(|say| {
        say(Said::Line("[1/7] the engine's own images".to_owned()));
        Err("the script Workspace.Door.Open does not compile: line 4".to_owned())
    });
    wait_until(&mut harness, |wizard| !wizard.is_building());
    harness.get_by_label("The build failed");
    harness.get_by_label_contains("Workspace.Door.Open does not compile");
    assert!(harness.query_by(is_button("Open output folder")).is_none());
    picture(&mut harness, "7-build-failed");
    fits(&mut harness);
}

/// Turns the mouse wheel over the page, and says how far the page's title went up.
fn scrolled(harness: &mut Harness<'_, State>, page: &str) -> f32 {
    use eframe::egui;

    let title = |harness: &Harness<'_, State>| {
        let nodes = harness.get_all_by_role_and_label(egui::accesskit::Role::Label, page);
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
    // The last mark of the Options card, and the card's edge past it, are in the window.
    let marks = harness.get_all_by(is_button("Help"));
    let right = marks.map(|mark| mark.rect().right()).fold(0.0, f32::max);
    assert!(right + 15.0 <= 1000.0 - 16.0, "a card is cut off: {right}");
    assert_eq!(
        scrolled(&mut harness, "Game"),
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
    harness.set_size(eframe::egui::vec2(720.0, 480.0));
    harness.run_steps(20);
    picture(&mut harness, "6-game-smallest");
    assert!(scrolled(&mut harness, "Game") > 0.0);
}

/// The warning is by the address and by the ways to log in, and goes with either.
#[test]
fn an_address_steam_refuses_is_warned_of_on_both_steps_it_is_chosen_on() {
    use eframe::egui::accesskit::Role;

    let folder = common::folder("screens-steam-refuses");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard
        .add_place(&common::small_place(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.go(Step::Outputs);
    wizard.set_server(true);
    wizard.set_browser(true);
    wizard.set_coordinator("http://127.0.0.1");
    let mut harness = harness((wizard, TestDialogs::default()), eframe::egui::Theme::Dark);
    let warned = |harness: &mut Harness<'_, State>, step: Step| {
        harness.state_mut().0.go(step);
        harness.run();
        assert_eq!(harness.state().0.step(), step);
        let words = "Steam refuses to send a player back";
        harness.query_by_label_contains(words).is_some()
    };
    for step in [Step::Outputs, Step::Game] {
        assert!(!warned(&mut harness, step), "guests alone log in");
    }
    labelled(&harness, Role::CheckBox, "Steam Login").click();
    harness.run();
    assert!(warned(&mut harness, Step::Game));
    picture(&mut harness, "6-game-steam-refuses");
    assert!(warned(&mut harness, Step::Outputs));
    picture(&mut harness, "5-outputs-steam-refuses");
    // It is a warning: the build goes on.
    assert_eq!(harness.state().0.problem(Step::Outputs), None);
    let wizard = &mut harness.state_mut().0;
    wizard.set_coordinator("http://127.0.0.1:8080");
    for step in [Step::Outputs, Step::Game] {
        assert!(!warned(&mut harness, step));
    }
}

#[test]
fn the_admin_panel_is_turned_off_and_given_a_port_where_there_is_a_server() {
    use eframe::egui::{accesskit::Role, Key, Modifiers, Theme};

    let folder = common::folder("admin-panel");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard
        .add_place(&common::small_place(&folder, "Lobby.rbxlx"))
        .unwrap();
    wizard.set_client_platforms(true, true);
    wizard.set_coordinator("https://play.example.com:50000");
    wizard.go(Step::Outputs);
    assert_eq!(wizard.step(), Step::Outputs);
    let mut harness = harness((wizard, TestDialogs::default()), Theme::Dark);
    harness.run();
    // A client alone has no server to have a panel.
    assert!(harness.query_by_label("Admin panel").is_none());
    system(&harness, "server", "Linux").click();
    harness.run();
    assert!(harness.state().0.project().admin_panel, "on to begin with");
    assert!(harness
        .query_by_label_contains("It opens once you set a password on the server")
        .is_some());
    picture(&mut harness, "5-outputs-admin-on");

    let type_port = |harness: &mut Harness<'_, State>, text: &str| {
        labelled(harness, Role::TextInput, "Port").focus();
        harness.run();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::A);
        harness.key_press(Key::Backspace);
        harness.run();
        labelled(harness, Role::TextInput, "Port").type_text(text);
        harness.run();
    };
    for (port, why) in [
        ("70000", project::ADMIN_PORT_RANGE),
        ("0", project::ADMIN_PORT_RANGE),
        ("50000", project::ADMIN_PORT_TAKEN),
    ] {
        type_port(&mut harness, port);
        let why = why.replacen("outputs", "Outputs", 1);
        let problem = harness.state().0.problem(Step::Outputs);
        assert!(problem.as_deref().is_some_and(|p| p.starts_with(&why)));
        assert!(harness.query_by_label(&problem.unwrap()).is_some());
        assert!(!harness.state().0.can_next());
    }
    picture(&mut harness, "5-outputs-admin-wrong-port");
    // With many machines, every choice and a refusal still fit the window.
    labelled(&harness, Role::RadioButton, "Many machines").click();
    harness.run();
    assert_eq!(scrolled(&mut harness, "Outputs"), 0.0);
    picture(&mut harness, "5-outputs-admin-many-machines");
    labelled(&harness, Role::RadioButton, "One machine").click();
    harness.run();

    // Turned off, its port is not asked for, and a wrong one left there stops nothing.
    type_port(&mut harness, "70000");
    labelled(&harness, Role::CheckBox, "Admin panel").click();
    harness.run();
    assert!(harness.query_by_label("Port").is_none());
    assert_eq!(harness.state().0.problem(Step::Outputs), None);
    assert!(harness
        .state()
        .0
        .project()
        .to_toml()
        .contains("admin-panel = false"));
    picture(&mut harness, "5-outputs-admin-off");
    labelled(&harness, Role::CheckBox, "Admin panel").click();
    harness.run();
    type_port(&mut harness, "9000");
    assert!(harness.state().0.can_next());
    let saved = folder.join(project::FILE_NAME);
    harness.state_mut().0.save_as(&saved).unwrap();
    let back = project::read(&saved).unwrap();
    assert_eq!((back.admin_panel, back.admin_port), (true, Some(9000)));
    // Emptied, it is the default again.
    type_port(&mut harness, "");
    assert_eq!(harness.state().0.project().admin_port, None);
    assert!(harness.state().0.can_next());
}

#[test]
fn a_developer_gives_a_project_folder_its_world() {
    let folder = common::folder("world-screen");
    places::copy_of_project("code-only", &folder);
    std::fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&folder).unwrap();
    let baseplate = places::BASEPLATE;
    let world = places::path(baseplate);
    let dialogs = TestDialogs {
        world: Some(world),
        ..TestDialogs::default()
    };
    let mut harness = harness((wizard, dialogs), eframe::egui::Theme::Dark);
    read_places(&mut harness);
    harness.get_by_label("World from the project itself");
    button(&harness, "Choose a place file...").click();
    harness.run();
    read_places(&mut harness);
    picture(&mut harness, "2-places-world");
    assert!(harness.state().0.project().places[0].world.is_some());
    button(&harness, "Take out").click();
    harness.run();
    read_places(&mut harness);
    assert!(harness.state().0.project().places[0].world.is_none());
    harness.get_by_label("World from the project itself");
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
