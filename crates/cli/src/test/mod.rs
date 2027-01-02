//! `placewright-cli test`: runs the Lunit tests of a roblox-ts game or package, and says how
//! each ended.
//!
//! The design is in `.claude/docs/design/tests-and-stories.md`.

mod files;
mod junit;
mod report;
mod stores;
mod suite;
mod target;

use std::path::PathBuf;

use placewright_assets::disk;
use placewright_script::DEFAULT_SCRIPT_TIMEOUT;

use crate::{flags, CliError};
use report::{Json, Report, Text};
use suite::{Suite, Wanted};
pub(crate) use target::Target;

/// How many seconds of the game's time a test may take when `--test-timeout` is not given.
const TEST_TIMEOUT: f64 = 30.0;

/// The screen the game is given when `--size` is not, which is the player's first window.
const SIZE: [u32; 2] = [1280, 720];

/// The largest screen, each way.
const LARGEST: u32 = 8192;

struct Given<'a> {
    path: Option<&'a str>,
    place: Option<u64>,
    wanted: Wanted,
    list: bool,
    json: bool,
    junit: Option<PathBuf>,
}

fn arguments(args: &[String]) -> Result<Given<'_>, CliError> {
    let mut given = Given {
        path: None,
        place: None,
        wanted: Wanted {
            filters: Vec::new(),
            tests: Vec::new(),
            tags: Vec::new(),
            exclude_tags: Vec::new(),
            bail: false,
            seconds: TEST_TIMEOUT,
            size: SIZE,
        },
        list: false,
        json: false,
        junit: None,
    };
    let wanted = &mut given.wanted;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let wrong = |what: &str| CliError::usage(format!("test: `{arg}` needs {what}"));
        let mut value = |what: &str| rest.next().ok_or_else(|| wrong(what));
        match arg.as_str() {
            "--place" => {
                let needs = "the id of a place";
                given.place = Some(value(needs)?.parse().map_err(|_| wrong(needs))?);
            }
            "--filter" => wanted.filters.push(value("a text")?.clone()),
            "--test" => wanted.tests.push(value("a test, as Class.method")?.clone()),
            "--tag" => wanted.tags.push(value("a tag")?.clone()),
            "--exclude-tag" => wanted.exclude_tags.push(value("a tag")?.clone()),
            "--bail" => wanted.bail = true,
            "--list" => given.list = true,
            "--json" => given.json = true,
            "--junit" => given.junit = Some(value("a file")?.into()),
            "--test-timeout" => {
                let needs = "a number of seconds above 0";
                let seconds = value(needs)?.parse().ok();
                wanted.seconds = seconds
                    .filter(|seconds: &f64| seconds.is_finite() && *seconds > 0.0)
                    .ok_or_else(|| wrong(needs))?;
            }
            "--size" => {
                let needs = "a size, such as 1280x720";
                let pixels = |text: &str| {
                    let pixels = text.parse::<u32>().ok()?;
                    (1..=LARGEST).contains(&pixels).then_some(pixels)
                };
                let size = value(needs)?.split_once('x');
                wanted.size = size
                    .and_then(|(wide, high)| Some([pixels(wide)?, pixels(high)?]))
                    .ok_or_else(|| wrong(needs))?;
            }
            other => flags::path("test: ", &mut given.path, other)?,
        }
    }
    Ok(given)
}

/// Runs `test` with the arguments after it.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let given = arguments(args)?;
    // What keeps the tests from being run is no test that failed.
    let untested = |error: CliError| match error {
        CliError::Failed(why) => CliError::Untested(why),
        other => other,
    };
    let target = Target::find("test", given.path, given.place).map_err(untested)?;
    let mut report: Box<dyn Report> = if given.json {
        Box::new(Json)
    } else {
        Box::new(Text::new(given.list))
    };
    let mut suite = Suite::new(&target, &given.wanted);
    suite.run(given.list, report.as_mut()).map_err(untested)?;
    if let Some(file) = &given.junit {
        disk::write(file, junit::text(&suite).as_bytes()).map_err(CliError::Untested)?;
    }
    let count = suite.count();
    let bad = count.failed + count.problems;
    if bad > 0 {
        return Err(CliError::failed("not all of the tests passed"));
    }
    if suite.tests.is_empty() {
        return Err(CliError::Untested(
            "there is no such test. Lunit's tests are in modules named *.test or *.spec".to_owned(),
        ));
    }
    Ok(())
}

/// How many seconds a script may run without yielding: no more than anywhere else, and no
/// more than a test may take.
fn script_timeout(seconds: f64) -> f64 {
    seconds.min(DEFAULT_SCRIPT_TIMEOUT)
}
