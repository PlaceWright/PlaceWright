//! `placewright-cli store-page <placewright.toml>`: makes what a game's page in Google Play
//! needs, and with `--send` puts the page there. The wizard has a stage for the same.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use placewright_packager::outputs::Runtimes;
use placewright_packager::store_page::{self, policy, Uses};
use placewright_packager::{inspect_entry, Project};
use placewright_payments::google_play::upload::page::{self, How};
use placewright_payments::google_play::upload::Left;
use placewright_payments::hosts::Job;
use placewright_payments::{Asks, Internet};

use crate::{flags, project, upload, CliError};

#[derive(Default)]
struct Given<'a> {
    path: Option<&'a str>,
    runtimes: Option<PathBuf>,
    key: Option<&'a str>,
    sends: bool,
    how: How,
}

fn arguments(args: &[String]) -> Result<Given<'_>, CliError> {
    let mut given = Given::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let needs = |what| format!("store-page: `{arg}` needs {what}");
        match arg.as_str() {
            "--runtimes" => {
                given.runtimes = Some(flags::value(&mut rest, &needs("a folder"))?.into());
            }
            "--key" => given.key = Some(flags::value(&mut rest, &needs("a file"))?),
            "--send" => given.sends = true,
            "--replace" => given.how.replaces = true,
            "--anew" => given.how.anew = true,
            other => flags::path("store-page: ", &mut given.path, other)?,
        }
    }
    if !given.sends && (given.key.is_some() || given.how.replaces || given.how.anew) {
        let why = "store-page: `--key`, `--replace` and `--anew` are of sending: give `--send` \
                   with them";
        return Err(CliError::usage(why));
    }
    Ok(given)
}

/// Runs `store-page`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let given = arguments(args)?;
    let path = given
        .path
        .ok_or_else(|| CliError::usage("store-page: give a placewright.toml"))?;
    let project = project::read_project(Path::new(path))?;
    let key = given.sends.then(|| upload::key(given.key)).transpose()?;
    let runtimes = match given.runtimes {
        Some(folder) => Runtimes { folder },
        None => Runtimes::beside_this_program(),
    };
    crate::print(&make(&project, &runtimes)?)?;
    match key {
        Some(key) => {
            let asks = Internet::default();
            crate::print(&send(&key, &project, given.how, &asks, upload::AGAIN)?)
        }
        None => Ok(()),
    }
}

/// Makes what is not there, and says what is still to be given.
fn make(project: &Project, runtimes: &Runtimes) -> Result<String, CliError> {
    let folder = project.store_folder();
    let reports: Result<Vec<_>, _> = project
        .places
        .iter()
        .map(|place| inspect_entry(project, place).map(|(_, report)| report))
        .collect();
    let uses = Uses::of(project, &reports.map_err(CliError::failed)?);
    let mut said = String::new();
    match policy::stands(&folder, &uses) {
        policy::Stands::None | policy::Stands::Old => {
            let path = policy::write(&folder, &uses, policy::today()).map_err(CliError::failed)?;
            let _ = writeln!(
                said,
                "privacy policy: made, in {}. It is a template and no legal advice: read it, and \
                 change what is not so",
                path.display()
            );
        }
        policy::Stands::Current => {}
        policy::Stands::Own => {
            let _ = writeln!(said, "privacy policy: your own, which is left as it is");
        }
    }
    let wrongs = store_page::make_pictures(project, runtimes, &AtomicBool::new(false), &|what| {
        eprintln!("{what}");
    });
    for wrong in wrongs {
        let _ = writeln!(said, "not made: {wrong}");
    }
    for wrong in store_page::wrongs(project) {
        let _ = writeln!(said, "still missing: {wrong}");
    }
    if project.store_page.privacy_policy.is_none() {
        let _ = writeln!(
            said,
            "still missing: the address of the privacy policy, in [store-page] as privacy-policy"
        );
    }
    if uses.asks && uses.sends.is_none() {
        let hosts: Vec<_> = uses.hosts.iter().map(String::as_str).collect();
        let _ = writeln!(
            said,
            "still missing: what the scripts send to {}, in [store-page] as sends, for the \
             privacy policy",
            match hosts.is_empty() {
                true => "other services".to_owned(),
                false => hosts.join(", "),
            }
        );
    }
    let _ = writeln!(said, "the page's files are in {}", folder.display());
    Ok(said)
}

/// Sends the page to each of the project's apps.
fn send(
    key: &str,
    project: &Project,
    how: How,
    asks: &dyn Asks,
    wait: Duration,
) -> Result<String, CliError> {
    let apps = upload::apps(project, Path::new(""));
    if apps.is_empty() {
        return Err(CliError::failed(
            "the project makes nothing for Android: see `standalone-android` and \
             `client-android` under [outputs]",
        ));
    }
    let wrongs = store_page::wrongs(project);
    if !wrongs.is_empty() {
        return Err(CliError::failed(format!("not sent: {}", wrongs.join(" "))));
    }
    let folder = project.store_folder();
    let (mut made, mut refused) = (String::new(), String::new());
    for (app, _) in apps {
        let say = upload::teller(&app);
        let job = Job {
            asks,
            stop: &AtomicBool::new(false),
            say: &say,
            wait,
        };
        let filled = store_page::page(project, &app);
        let known = store_page::sent(&folder, &app);
        match page::put(key, &app, &filled, &known, how, &job) {
            Ok(sent) => {
                let words: Vec<_> = sent.changed.iter().map(|field| field.words()).collect();
                let _ = match words.is_empty() {
                    true => writeln!(made, "{app}: Google Play has all of the page already"),
                    false => writeln!(
                        made,
                        "{app}: sent in {}: {}",
                        sent.language,
                        words.join(", ")
                    ),
                };
                if sent.left == Left::SendForReview {
                    let _ = writeln!(
                        made,
                        "{app}: send it for review in Play Console, on Publishing overview"
                    );
                }
                store_page::keep_sent(&folder, &app, &sent.known).map_err(CliError::failed)?;
            }
            Err(why) => {
                let _ = write!(refused, "\n{app}: {}", upload::advice(&why));
            }
        }
    }
    if refused.is_empty() {
        return Ok(made);
    }
    crate::print(&made)?;
    Err(CliError::failed(format!("not sent:{refused}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_pack::image::encode_png;
    use placewright_packager::store_page::pictures::{self, Kind};
    use placewright_payments::google_play::stand_in::{key_file_of, Google, ADMIN};
    use placewright_testkit::keys::RsaKey;

    const APP: &str = "com.studio.mygame";

    #[test]
    fn a_page_is_sent_once_nothing_is_missing() {
        let folder = std::env::temp_dir().join(format!("placewright-page-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let account = RsaKey::make();
        let google = Google::new(&[APP], &account.public(), |_| String::new());
        let key = key_file_of(ADMIN, &account.pem());
        let text = format!(
            "[game]\nname = \"Test\"\n\n[[places]]\nid = 1\nfile = \"a.rbxlx\"\nstart = true\n\n\
             [outputs]\nstandalone = true\nstandalone-android = true\n\n[android]\n\
             standalone-app-id = \"{APP}\"\n\n[store-page]\nshort = \"Race.\"\n\
             description = \"Race and win.\"\ncontact = \"help@example.com\"\n"
        );
        let file = folder.join("placewright.toml");
        let project = placewright_packager::project::parse(&file, &text).unwrap();
        let run = |how| send(&key, &project, how, &google, Duration::ZERO);
        let why = run(How::default()).unwrap_err().to_string();
        assert!(
            why.contains("no icon") && why.contains("screenshots"),
            "{why}"
        );

        let store = project.store_folder();
        pictures::make_icon(&store, None, "Test").unwrap();
        let colour = pictures::Behind::Colour([9, 99, 200]);
        pictures::make_banner(&store, "Test", &colour).unwrap();
        let shot = folder.join("shot.png");
        std::fs::write(&shot, encode_png(640, 360, &[200; 640 * 360 * 4]).unwrap()).unwrap();
        for _ in 0..2 {
            pictures::add_screenshot(&store, &shot).unwrap();
        }
        assert!(pictures::find(&store, Kind::Icon).is_some());
        // Play Console has another text by now.
        google.change_shelf(APP, |shelf| {
            shelf
                .contact
                .insert("contactEmail".to_owned(), "me@example.com".to_owned());
        });
        let why = run(How::default()).unwrap_err().to_string();
        assert!(
            why.contains("contact address") && why.contains("--replace"),
            "{why}"
        );
        let replaces = How {
            replaces: true,
            ..How::default()
        };
        let said = run(replaces).unwrap();
        assert!(said.contains("sent in en-GB: name, short"), "{said}");
        assert_eq!(google.shelf(APP).images["en-GB/phoneScreenshots"].len(), 2);
        let said = run(How::default()).unwrap();
        assert!(said.contains("already"), "{said}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_is_of_sending_needs_it() {
        let of = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
            arguments(&args).is_ok()
        };
        assert!(of(&["a.toml"]) && of(&["a.toml", "--send", "--replace", "--key", "k.json"]));
        for wrong in [
            &["a.toml", "--replace"][..],
            &["a.toml", "--key", "k"],
            &["a", "b"],
        ] {
            assert!(!of(wrong), "{wrong:?}");
        }
    }
}
