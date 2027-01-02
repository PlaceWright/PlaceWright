//! `placewright-cli upload <placewright.toml>`: sends the bundles of a build to Google Play
//! and releases them, to the testers unless it is told to the public. For builds that no
//! person is at: the wizard has a button for the same.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::Project;
use placewright_payments::google_play::upload::{self, Kind, Left, Order, Parcel, Refused, To};
use placewright_payments::hosts::Job;
use placewright_payments::{Asks, Internet};

use crate::{flags, project, CliError};

/// Where the key may be given instead of `--key`: the text of its file, or the file's path.
pub(crate) const KEY: &str = "PLACEWRIGHT_GOOGLE_PLAY_UPLOAD_KEY";

/// The wait before a call that did not get through is made again, which doubles.
pub(crate) const AGAIN: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Given<'a> {
    path: Option<&'a str>,
    key: Option<&'a str>,
    out: Option<PathBuf>,
    runtimes: Option<PathBuf>,
    notes: &'a str,
    public: bool,
    part: Option<u8>,
    anew: bool,
}

fn arguments(args: &[String]) -> Result<Given<'_>, CliError> {
    let mut given = Given::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |what| flags::value(&mut rest, &format!("upload: `{arg}` needs {what}"));
        match arg.as_str() {
            "--key" => given.key = Some(value("a file")?),
            "--out" => given.out = Some(value("a folder")?.into()),
            "--runtimes" => given.runtimes = Some(value("a folder")?.into()),
            "--notes" => given.notes = value("a text")?,
            "--public" => given.public = true,
            "--part" => {
                let part = value("a percentage")?.parse().ok();
                let part = part.filter(|part| (1..100).contains(part));
                let wrong = || CliError::usage("upload: `--part` needs a number from 1 to 99");
                given.part = Some(part.ok_or_else(wrong)?);
            }
            "--anew" => given.anew = true,
            other => flags::path("upload: ", &mut given.path, other)?,
        }
    }
    if given.part.is_some() && !given.public {
        let why = "upload: `--part` is of the public: give `--public` with it";
        return Err(CliError::usage(why));
    }
    Ok(given)
}

/// Reads the key that may upload, from the file named or from the environment. What is wrong
/// with it is said without any of it.
pub(crate) fn key(file: Option<&str>) -> Result<String, CliError> {
    let store = placewright_payments::provider("google-play").and_then(|one| one.store());
    let store = store.expect("Google Play has a store");
    let (text, from) = match (file, std::env::var(KEY)) {
        (Some(file), _) => (read_key(file)?, format!("`{file}`")),
        (None, Ok(given)) if given.trim_start().starts_with('{') => (given, KEY.to_owned()),
        (None, Ok(given)) if !given.is_empty() => {
            // It may be a key that lost its first letter, so it is not repeated.
            let text = std::fs::read(&given).map_err(|_| {
                CliError::failed(format!("{KEY} is no key, and no file that can be read"))
            })?;
            (String::from_utf8_lossy(&text).into_owned(), KEY.to_owned())
        }
        _ => {
            return Err(CliError::failed(format!(
                "give the key that uploads to Google Play: --key <file>, or {KEY} with the file's \
                 path or its text"
            )))
        }
    };
    (store.file.read)(text.trim_start_matches('\u{feff}'))
        .map_err(|why| CliError::failed(format!("{from} will not do as the key: it {why}")))
}

fn read_key(file: &str) -> Result<String, CliError> {
    Ok(String::from_utf8_lossy(&crate::read_file(file)?).into_owned())
}

/// The ids of the apps a project makes, each with the bundle that a build makes of it.
pub(crate) fn apps(project: &Project, out: &Path) -> Vec<(String, PathBuf)> {
    let (alone, client) = project.outputs.for_android();
    let android = &project.android;
    let ids = [
        android.standalone_id.clone().filter(|_| alone),
        android.client_id.clone().filter(|_| client),
    ];
    let all = ids.into_iter().zip(outputs::bundles(project, out));
    all.filter_map(|(id, file)| Some((id?, file))).collect()
}

/// The build number that the next build may have: the project's, or if Google Play has that
/// or a higher one, the one after.
pub(crate) fn free_number(project: &Project, key: &str) -> Result<u32, CliError> {
    free_among(project, key, &Internet::default(), AGAIN)
}

fn free_among(
    project: &Project,
    key: &str,
    asks: &dyn Asks,
    wait: Duration,
) -> Result<u32, CliError> {
    let apps = apps(project, Path::new("")).into_iter();
    let apps: Vec<_> = apps.map(|(id, _)| id).collect();
    let job = Job {
        asks,
        stop: &AtomicBool::new(false),
        say: &|_, _| (),
        wait,
    };
    upload::free_number(key, &apps, project.android.build, &job)
        .map_err(|refused| CliError::failed(refused.fault.why))
}

/// Runs `upload`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let given = arguments(args)?;
    let path = given
        .path
        .ok_or_else(|| CliError::usage("upload: give a placewright.toml"))?;
    let project = project::read_project(Path::new(path))?;
    let key = key(given.key)?;
    let out = given.out.clone().unwrap_or_else(|| project.out_folder());
    let runtimes = match given.runtimes.clone() {
        Some(folder) => Runtimes { folder },
        None => Runtimes::beside_this_program(),
    };
    let parcels = parcels(&project, &out, &runtimes)?;
    let order = Order {
        to: match (given.public, given.part) {
            (false, _) => To::Testers,
            (true, None) => To::Public,
            (true, Some(part)) => To::Some(part),
        },
        notes: given.notes,
        anew: given.anew,
    };
    crate::print(&send(&key, &parcels, &order, &Internet::default(), AGAIN)?)
}

/// What was built for Google Play, each checked to be of the app it goes to.
fn parcels(project: &Project, out: &Path, runtimes: &Runtimes) -> Result<Vec<Parcel>, CliError> {
    let apps = apps(project, out);
    if apps.is_empty() {
        let why = "the project makes nothing for Android: see `standalone-android` and \
                   `client-android` under [outputs]";
        return Err(CliError::failed(why));
    }
    let parcels = apps.into_iter().map(|(id, file)| {
        if !file.is_file() {
            return Err(CliError::failed(format!(
                "there is no `{}`: build the project first",
                file.display()
            )));
        }
        let parcel = outputs::parcel(&file, runtimes).map_err(CliError::failed)?;
        match parcel.app == id {
            true => Ok(parcel),
            false => Err(CliError::failed(format!(
                "`{}` is of `{}`, and the project's app is `{id}`: build it again",
                file.display(),
                parcel.app
            ))),
        }
    });
    parcels.collect()
}

/// Says what is done with an app: a line for each thing, and for each tenth of a long one.
pub(crate) fn teller(app: &str) -> impl Fn(&str, f32) + '_ {
    let last = std::cell::RefCell::new((String::new(), 0));
    move |what: &str, done: f32| {
        let begins = what.split(':').next().unwrap_or(what).to_owned();
        let now = (begins, (done * 10.0) as u32);
        if *last.borrow() != now {
            eprintln!("{app}: {what}");
            *last.borrow_mut() = now;
        }
    }
}

/// Sends each, and says what came of it. One that is refused does not keep the others back.
fn send(
    key: &str,
    parcels: &[Parcel],
    order: &Order<'_>,
    asks: &dyn Asks,
    wait: Duration,
) -> Result<String, CliError> {
    let (mut made, mut refused) = (String::new(), String::new());
    for parcel in parcels {
        let say = teller(&parcel.app);
        let job = Job {
            asks,
            stop: &AtomicBool::new(false),
            say: &say,
            wait,
        };
        match upload::send(key, parcel, order, &job) {
            Ok(released) => {
                let whom = match released.to {
                    To::Testers => "its testers".to_owned(),
                    To::Public => "every player".to_owned(),
                    To::Some(part) => format!("{part} in 100 players"),
                };
                let (app, name) = (&released.app, &released.name);
                let _ = writeln!(made, "{app}: {name} is released to {whom}");
                let left = match released.left {
                    Left::Nothing => None,
                    Left::RollOut => Some(
                        "it is a draft, as the app was never released: roll it out in Play \
                         Console, which takes the first from nobody else",
                    ),
                    Left::SendForReview => Some(
                        "send it for review in Play Console, on Publishing overview: Google wants \
                         that of you this once",
                    ),
                };
                if let Some(left) = left {
                    let _ = writeln!(made, "{app}: {left}");
                }
                if let Some(why) = &released.no_symbols {
                    let _ = writeln!(made, "{app}: without the symbols of a crash: {why}");
                }
            }
            Err(why) => {
                let _ = write!(refused, "\n{}: {}", parcel.app, advice(&why));
            }
        }
    }
    if refused.is_empty() {
        return Ok(made);
    }
    crate::print(&made)?;
    Err(CliError::failed(format!("not released:{refused}")))
}

/// Why it was refused, and the flag that helps where one does.
pub(crate) fn advice(refused: &Refused) -> String {
    let why = &refused.fault.why;
    match refused.kind {
        Kind::Number => format!("{why} `build --free-number` takes one that is free."),
        Kind::InReview => format!("{why} With --anew it is sent now."),
        Kind::Differs => format!("{why} That is --replace."),
        _ => why.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_payments::google_play::stand_in::{key_file_of, marked, Google, ADMIN};
    use placewright_testkeys::RsaKey;

    const APPS: [&str; 2] = ["com.studio.mygame", "com.studio.mygame.online"];

    fn parcel(folder: &Path, app: &str, number: u32) -> Parcel {
        let file = folder.join(format!("{app}-{number}.aab"));
        std::fs::write(&file, marked(app, number, "key", 2_000_000)).unwrap();
        Parcel {
            app: app.to_owned(),
            number,
            version: "1.2".to_owned(),
            file,
            symbols: None,
        }
    }

    #[test]
    fn each_app_is_sent_and_the_public_only_when_told() {
        let folder = std::env::temp_dir().join(format!("placewright-up-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let account = RsaKey::make();
        let google = Google::new(&APPS, &account.public(), |_| String::new());
        for app in APPS {
            google.change_shelf(app, |shelf| {
                shelf.have("production", 3, "1.1 (build 3)");
                shelf.is_public = true;
            });
        }
        let key = key_file_of(ADMIN, &account.pem());
        let public = |app: &str| google.shelf(app).tracks["production"][0].clone();
        let run = |parcels: &[Parcel], to, anew| {
            let notes = "Faster.";
            let order = Order { to, notes, anew };
            send(&key, parcels, &order, &google, Duration::ZERO)
        };
        let all = APPS.map(|app| parcel(&folder, app, 4));
        let said = run(&all, To::Testers, false).unwrap();
        for app in APPS {
            let line = format!("{app}: 1.2 (build 4) is released to its testers");
            assert!(said.contains(&line), "{said}");
            assert_eq!(public(app)["versionCodes"][0], "3");
        }
        let taken = google.bytes_taken();
        let said = run(&all[..1], To::Some(20), false).unwrap();
        assert!(said.contains("20 in 100 players"), "{said}");
        assert_eq!(public(APPS[0])["userFraction"], 0.2);
        assert_eq!(google.bytes_taken(), taken, "it is there already");

        // One that is refused is told of, with its way on, and the other is released.
        google.change_shelf(APPS[0], |shelf| shelf.is_in_review = true);
        let all = APPS.map(|app| parcel(&folder, app, 5));
        let why = run(&all, To::Testers, false).unwrap_err().to_string();
        assert!(why.contains(APPS[0]) && why.contains("--anew"), "{why}");
        assert!(!why.contains(APPS[1]), "{why}");
        assert!(google.shelf(APPS[1]).numbers().contains(&5));
        run(&all[..1], To::Testers, true).unwrap();

        // The next build's number, which the project's own gives way to.
        let text = format!(
            "[game]\nname = \"Test\"\n\n[[places]]\nid = 1\nfile = \"a.rbxlx\"\nstart = true\n\n\
             [outputs]\nstandalone = true\nstandalone-android = true\n\n[android]\n\
             standalone-app-id = \"{}\"\nbuild-number = 2\n",
            APPS[0]
        );
        let project = placewright_packager::project::parse(Path::new("placewright.toml"), &text);
        let free = free_among(&project.unwrap(), &key, &google, Duration::ZERO);
        assert_eq!(free.unwrap(), 6);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn who_gets_it_is_never_guessed() {
        let of = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
            arguments(&args)
                .map(|given| (given.public, given.part))
                .ok()
        };
        assert_eq!(of(&["a.toml"]), Some((false, None)));
        assert_eq!(of(&["a.toml", "--public"]), Some((true, None)));
        assert_eq!(
            of(&["--public", "--part", "5", "a.toml"]),
            Some((true, Some(5)))
        );
        for wrong in [
            &["a.toml", "--part", "5"][..],
            &["a.toml", "--public", "--part", "100"],
            &["a.toml", "--public", "--part"],
            &["a.toml", "--publik"],
        ] {
            assert_eq!(of(wrong), None, "{wrong:?}");
        }
    }
}
