//! The wizard's screens, run with no window: a test clicks through the steps, and
//! each step is drawn to a picture under the build folder, `target/tmp/wizard-steps`,
//! to be looked over.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use placewright_packager::project;
use placewright_wizard::{screens, style, Dialogs, Notice, Step, Wizard};

/// The test's stand-in for the file dialogs: each gives what it was set to.
#[derive(Default)]
struct TestDialogs {
    places: Vec<PathBuf>,
    project: Option<PathBuf>,
    save: Option<PathBuf>,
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
}

type State = (Wizard, TestDialogs);

fn harness(state: State, theme: eframe::egui::Theme) -> Harness<'static, State> {
    Harness::builder()
        .with_size([900.0, 640.0])
        .with_theme(theme)
        .with_context_setup(style::apply)
        .wgpu()
        .build_ui_state(
            |ui, (wizard, dialogs): &mut State| screens::show(ui, wizard, dialogs),
            state,
        )
}

/// Draws the window as it is now to `target/tmp/wizard-steps/<name>.png`. A machine
/// with no graphics adapter draws nothing, and says so.
fn picture(harness: &mut Harness<'_, State>, name: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("wizard-steps");
    std::fs::create_dir_all(&folder).unwrap();
    let image = match harness.render() {
        Ok(image) => image,
        Err(error) => {
            println!("SKIPPED the picture {name}: {error}");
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

/// The button with a label.
fn button<'h>(harness: &'h Harness<'_, State>, label: &'h str) -> egui_kittest::Node<'h> {
    harness.get_by_role_and_label(eframe::egui::accesskit::Role::Button, label)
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

#[test]
fn a_developer_clicks_through_the_steps_and_saves() {
    let folder = common::folder("screens");
    let place = match common::baseplate() {
        Some(path) => path,
        None => common::small_place(&folder, "Baseplate.rbxlx"),
    };
    let arena = common::small_place(&folder, "Arena.rbxlx");
    let saved = folder.join(project::FILE_NAME);
    let dialogs = TestDialogs {
        places: vec![place.clone()],
        save: Some(saved.clone()),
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
    assert_eq!(harness.state().0.step(), Step::Outputs);
    picture(&mut harness, "4-outputs");

    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Game);
    let name = harness.get_by_role(eframe::egui::accesskit::Role::TextInput);
    name.focus();
    name.type_text(" Game");
    harness.run();
    let expected_name = format!("{} Game", place.file_stem().unwrap().to_string_lossy());
    assert_eq!(harness.state().0.project().name, expected_name);
    picture(&mut harness, "5-game");

    button(&harness, "Next").click();
    harness.run();
    assert_eq!(harness.state().0.step(), Step::Build);
    picture(&mut harness, "6-build");

    button(&harness, "Save as...").click();
    harness.run();
    assert_eq!(harness.state().0.saved_path(), Some(saved.as_path()));
    let back = project::read(&saved).unwrap();
    assert_eq!(back.name, expected_name);
    assert_eq!(back.places, harness.state().0.project().places);
    assert!(back.places[0].start);
    assert_eq!(back.to_toml(), std::fs::read_to_string(&saved).unwrap());
    picture(&mut harness, "6-build-saved");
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
