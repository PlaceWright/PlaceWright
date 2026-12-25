//! The outputs step and the build, with no window: every combination of outputs the
//! wizard offers builds, on the build's own thread, with every output made.

use crate::common;

use std::path::Path;
use std::time::Instant;

use placewright_pack::image::Effort;
use placewright_packager::Hosting;
use placewright_wizard::{Notice, Standalone, Step, Wizard};

/// The outputs step's choices: the single-player game, the client, the server, the
/// browser client (offered only with the server), and, with the client or the
/// server, one machine or many.
type Choice = (Standalone, bool, bool, bool, Hosting);

fn offered() -> Vec<Choice> {
    let mut all = Vec::new();
    for single in [Standalone::Off, Standalone::Beside, Standalone::Attached] {
        for client in [false, true] {
            for (server, browser) in [(false, false), (true, false), (true, true)] {
                let hostings: &[Hosting] = if client || server {
                    &[Hosting::Run, Hosting::Agents]
                } else {
                    &[Hosting::Run]
                };
                for &hosting in hostings {
                    all.push((single, client, server, browser, hosting));
                }
            }
        }
    }
    all
}

fn wizard_for(folder: &Path, runtimes: &Path, choice: Choice) -> Wizard {
    let (single, client, server, browser, hosting) = choice;
    let mut wizard = Wizard::new();
    wizard.set_effort(Effort::Quick);
    wizard.start_new();
    wizard
        .add_place(&common::small_place(folder, "Game.rbxlx"))
        .unwrap();
    wizard.set_standalone(single);
    wizard.set_client(client);
    wizard.set_server(server);
    wizard.set_browser(browser);
    wizard.set_hosting(hosting);
    wizard.set_coordinator("https://play.example.com:50000");
    wizard.set_runtimes(runtimes);
    wizard
}

#[test]
fn every_combination_of_outputs_offered_builds() {
    let root = common::folder("combinations");
    let runtimes = common::runtimes(&root, false);
    let started = Instant::now();
    let mut builds = Vec::new();
    for (n, choice) in offered().into_iter().enumerate() {
        let folder = root.join(format!("{n}"));
        std::fs::create_dir_all(&folder).unwrap();
        let mut wizard = wizard_for(&folder, &runtimes, choice);
        let (single, client, server, _, _) = choice;
        if single == Standalone::Off && !client && !server {
            // Nothing to build: the step says so, in the packager's words.
            let problem = wizard.problem(Step::Outputs).unwrap();
            assert!(
                problem.contains("asks for nothing to be built"),
                "{problem}"
            );
            continue;
        }
        assert_eq!(wizard.problem(Step::Outputs), None, "{choice:?}");
        wizard
            .save_as(&folder.join(placewright_packager::project::FILE_NAME))
            .unwrap();
        wizard.start_build().unwrap();
        builds.push((choice, folder, wizard));
    }
    assert_eq!(builds.len(), 32);
    for (choice, folder, wizard) in &mut builds {
        common::wait_for_build(wizard);
        let report = match wizard.build_report() {
            Some(Ok(report)) => report.clone(),
            other => panic!("{choice:?}: {other:?}"),
        };
        assert_eq!(report.skipped, 0, "{choice:?}: {:?}", report.lines);
        assert_eq!(report.out, folder.join("build"));
        let (single, client, server, browser, hosting) = *choice;
        let one = server && hosting == Hosting::Run;
        let many = server && hosting == Hosting::Agents;
        let out = &report.out;
        let has = |file: &str| out.join(file).is_file();
        assert_eq!(
            has("single-player/Game.exe"),
            single != Standalone::Off,
            "{choice:?}"
        );
        assert_eq!(has("single-player/Game-linux"), single != Standalone::Off);
        assert_eq!(
            has("single-player/Game.pwpack"),
            single == Standalone::Beside
        );
        assert_eq!(has("Game.zip"), single == Standalone::Beside);
        assert_eq!(has("client/join.toml"), client);
        assert_eq!(has("client/Game-linux"), client);
        assert_eq!(has("Game client.zip"), client);
        assert_eq!(has("server/server.toml"), one);
        assert_eq!(has("server/placewright-server-linux"), one);
        assert_eq!(has("server/README.txt"), one);
        assert_eq!(has("server/web/index.html"), browser && one);
        assert_eq!(has("Game server.zip"), one);
        for folder in ["coordinator", "host"] {
            assert_eq!(has(&format!("server/{folder}/server.toml")), many);
            assert_eq!(
                has(&format!("server/{folder}/placewright-server-linux")),
                many
            );
            assert_eq!(has(&format!("server/{folder}/README.txt")), many);
            assert_eq!(has(&format!("Game {folder}.zip")), many);
        }
        assert_eq!(has("server/coordinator/web/index.html"), browser && many);
        assert!(!has("server/host/game-key/game-key.pem"));
        assert!(wizard
            .build_log()
            .iter()
            .any(|line| line.starts_with("[1/")));
    }
    println!("32 builds in {:.1} s", started.elapsed().as_secs_f64());
}

#[test]
fn a_choice_the_packager_cannot_build_is_not_offered() {
    let folder = common::folder("not-offered");
    let one = Hosting::Run;
    let mut wizard = wizard_for(
        &folder,
        &folder,
        (Standalone::Beside, true, false, false, one),
    );
    // The browser client is only with the server, and goes with it.
    wizard.set_browser(true);
    assert!(!wizard.project().outputs.browser);
    wizard.set_server(true);
    wizard.set_browser(true);
    wizard.set_server(false);
    assert!(!wizard.project().outputs.browser);
    // The client needs where players join, and the address must be one.
    wizard.set_coordinator("");
    assert!(wizard
        .problem(Step::Outputs)
        .unwrap()
        .contains("client output needs the address players join at"));
    wizard.set_coordinator("play.example.com");
    assert!(wizard
        .problem(Step::Outputs)
        .unwrap()
        .contains("must be the address players join at"));
    assert!(!wizard.can_reach(Step::Game));
    wizard.set_coordinator("http://127.0.0.1:50000");
    assert_eq!(wizard.problem(Step::Outputs), None);
    // A server for many machines needs where players join too, which its hosts join
    // unless they are given an address of their own, which must be one.
    wizard.set_client(false);
    wizard.set_server(true);
    wizard.set_hosting(Hosting::Agents);
    wizard.set_coordinator("");
    assert!(wizard
        .problem(Step::Outputs)
        .unwrap()
        .contains("server for many machines needs the address players join at"));
    wizard.set_coordinator("https://play.example.com:50000");
    wizard.set_coordinator_for_hosts("10.0.0.2");
    assert!(wizard
        .problem(Step::Outputs)
        .unwrap()
        .contains("coordinator-for-hosts must be the address host machines join"));
    wizard.set_coordinator_for_hosts("https://10.0.0.2:50000");
    assert_eq!(wizard.problem(Step::Outputs), None);
}

#[test]
fn a_build_needs_the_project_saved_and_says_why_it_fails() {
    let folder = common::folder("build-refused");
    let mut wizard = wizard_for(
        &folder,
        &folder,
        (Standalone::Beside, false, false, false, Hosting::Run),
    );
    assert!(wizard
        .start_build()
        .unwrap_err()
        .contains("save the project"));
    wizard
        .save_as(&folder.join(placewright_packager::project::FILE_NAME))
        .unwrap();
    // Runtimes of another build: refused with the packager's words.
    let other = folder.join("other-runtimes");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("build"), "another-build\n").unwrap();
    wizard.set_runtimes(&other);
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    match wizard.build_report() {
        Some(Err(why)) => assert!(why.contains("are build another-build"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// With no runtime every output is skipped, which must not read as a build that worked.
#[test]
fn a_build_that_makes_nothing_says_so() {
    let folder = common::folder("build-nothing");
    let empty = folder.join("no-runtimes");
    let mut wizard = wizard_for(
        &folder,
        &empty,
        (Standalone::Beside, false, false, false, Hosting::Run),
    );
    wizard
        .save_as(&folder.join(placewright_packager::project::FILE_NAME))
        .unwrap();
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    let report = wizard.build_report().unwrap().as_ref().unwrap();
    assert_eq!((report.made, report.skipped), (0, 1));
    match &wizard.notice {
        Some(Notice::Refused(why)) => assert!(why.contains("Nothing was built"), "{why}"),
        _ => panic!("a build of nothing was not refused"),
    }
}

#[test]
fn an_icon_and_the_server_saves_are_kept_in_the_project() {
    let folder = common::folder("icon-saves");
    let mut wizard = wizard_for(
        &folder,
        &folder,
        (Standalone::Beside, false, true, false, Hosting::Run),
    );
    let bad = folder.join("wide.png");
    std::fs::write(
        &bad,
        placewright_pack::image::encode_png(32, 16, &[0; 32 * 16 * 4]).unwrap(),
    )
    .unwrap();
    let why = wizard.set_icon(Some(&bad)).unwrap_err();
    assert!(why.contains("is 32 by 16 pixels"), "{why}");
    assert_eq!(wizard.project().icon, None);
    let good = folder.join("icon.png");
    std::fs::write(
        &good,
        placewright_pack::image::encode_png(64, 64, &[90; 64 * 64 * 4]).unwrap(),
    )
    .unwrap();
    wizard.set_icon(Some(&good)).unwrap();
    wizard.set_saves("saved games");
    let file = folder.join(placewright_packager::project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    let back = placewright_packager::project::read(&file).unwrap();
    assert_eq!(back.icon.as_deref(), Some(Path::new("icon.png")));
    assert_eq!(back.saves.as_deref(), Some("saved games"));
    // Opened again, the icon is checked again.
    std::fs::write(&good, b"no longer a picture").unwrap();
    let mut again = Wizard::new();
    again.open(&file).unwrap();
    assert!(again.problem(Step::Game).unwrap().contains("is not a PNG"));
}

#[test]
fn where_players_keep_saves_and_the_version_are_checked_and_kept() {
    use placewright_packager::project::Saves;

    let folder = common::folder("player-saves");
    let mut wizard = wizard_for(
        &folder,
        &folder,
        (Standalone::Beside, false, false, false, Hosting::Run),
    );
    assert_eq!(wizard.problem(Step::Game), None);
    // A folder that cannot be one stops the step in the packager's words.
    wizard.set_player_saves(Some(Saves::Beside("a:b".into())));
    let why = wizard.problem(Step::Game).unwrap();
    assert!(why.contains("player-saves must be a folder"), "{why}");
    wizard.set_player_saves(Some(Saves::Beside("saves".into())));
    wizard.set_version("1.2.x");
    let why = wizard.problem(Step::Game).unwrap();
    assert!(why.contains("version must be one to four"), "{why}");
    wizard.set_version("1.2.3");
    assert_eq!(wizard.problem(Step::Game), None);
    let file = folder.join(placewright_packager::project::FILE_NAME);
    wizard.save_as(&file).unwrap();
    let back = placewright_packager::project::read(&file).unwrap();
    assert_eq!(back.player_saves, Some(Saves::Beside("saves".into())));
    assert_eq!(back.version.as_deref(), Some("1.2.3"));
    // Back to the default: the field goes.
    wizard.set_player_saves(None);
    wizard.set_version("");
    wizard.save_as(&file).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        !text.contains("player-saves") && !text.contains("version"),
        "{text}"
    );
}
