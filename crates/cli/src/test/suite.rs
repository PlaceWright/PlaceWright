//! The run of a game's tests: what was planned, how each ended, and the runtimes that it
//! takes. A test that never ends takes its runtime with it, and the rest run in a new one.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_script::{OutputLevel, OutputSink};
use serde_json::{json, Value};

use super::files::{At, Files};
use super::report::Report;
use super::script_timeout;
use super::stores::{in_memory, GameClock};
use super::target::Target;
use crate::headless::Headless;
use crate::CliError;

const HARNESS: &str = include_str!("harness.luau");

/// What the lines the harness tells its events in start with. No text a game writes does.
const MARK: &str = "\u{1}placewright-test\u{1}";

/// How much of what a test prints is kept, in bytes. One that prints for ever would else
/// fill the memory.
const MOST_OUTPUT: usize = 256 * 1024;

/// What the error of a script that ran for too long without yielding says.
const STOPPED: &str = "Script timeout: exhausted";

/// How often the harness yields and is looked at.
const STEP: f64 = 1.0 / 60.0;

/// What is asked for on the command line.
pub(super) struct Wanted {
    pub filters: Vec<String>,
    pub tests: Vec<String>,
    pub tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    pub bail: bool,
    /// How long a test may take, of the game's time.
    pub seconds: f64,
    pub size: [u32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Passed,
    Failed,
    Skipped,
}

impl Status {
    pub(super) fn word(self) -> &'static str {
        match self {
            Status::Passed => "passed",
            Status::Failed => "failed",
            Status::Skipped => "skipped",
        }
    }
}

/// A line that a script wrote.
pub(super) struct Line {
    pub level: OutputLevel,
    pub text: String,
}

/// What was written since something began, up to as much as is kept.
#[derive(Default)]
struct Output {
    lines: Vec<Line>,
    size: usize,
}

impl Output {
    fn keep(&mut self, line: Line) {
        let fits = self.size < MOST_OUTPUT;
        self.size = self.size.saturating_add(line.text.len() + 1);
        if fits {
            self.lines.push(line);
            if self.size >= MOST_OUTPUT {
                self.lines.push(Line {
                    level: OutputLevel::Warn,
                    text: "more was written, and is left out".to_owned(),
                });
            }
        }
    }

    fn take(&mut self) -> Vec<Line> {
        std::mem::take(self).lines
    }
}

/// How a test ended.
pub(super) struct Ended {
    pub status: Status,
    /// Of the game's time, which stands still while a script runs.
    pub ms: f64,
    /// What went wrong, or why it was skipped.
    pub message: Option<String>,
    pub at: Option<At>,
    pub output: Vec<Line>,
}

/// One test, or one row of a test that has rows.
pub(super) struct Test {
    pub class: String,
    /// What the class is called in a report.
    pub class_label: String,
    /// The module's full name in the game.
    pub module: String,
    /// The same, and told apart from others of that name.
    key: String,
    pub method: String,
    pub label: String,
    /// From 0.
    pub row: Option<usize>,
    pub ended: Option<Ended>,
}

impl Test {
    fn is(&self, other: &Test) -> bool {
        self.key == other.key
            && self.class == other.class
            && self.method == other.method
            && self.row == other.row
    }
}

/// A test as it was planned, all its rows together.
pub(super) struct Planned<'a> {
    pub class: &'a str,
    pub module: &'a str,
    pub method: &'a str,
    pub label: &'a str,
    pub tags: Vec<&'a str>,
    pub rows: Vec<&'a str>,
    pub skip: Option<&'a str>,
}

/// What went wrong that is no test's.
pub(super) enum Problem {
    /// The module's tests are missing.
    NotLoaded {
        module: String,
        message: String,
        at: Option<At>,
        output: Vec<Line>,
    },
    /// A hook that runs after a test, or after the last of its class, did not end.
    Stuck {
        /// The module, as [`Test`] has it.
        key: String,
        /// The test that ended last before it.
        after: String,
        message: String,
        at: Option<At>,
        output: Vec<Line>,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct Count {
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub problems: usize,
}

impl Count {
    pub(super) fn words(self) -> String {
        let mut words = format!(
            "{} passed, {} failed, {} skipped",
            self.passed, self.failed, self.skipped
        );
        match self.problems {
            0 => {}
            1 => words.push_str(", and 1 problem beside them"),
            many => words.push_str(&format!(", and {many} problems beside them")),
        }
        words
    }
}

/// What came out of the runtime in a step, in order.
enum Came {
    Event(Value),
    Line(Line),
}

#[derive(Default)]
struct Inbox {
    came: RefCell<Vec<Came>>,
    /// Bytes of lines since it was last emptied.
    size: Cell<usize>,
}

impl Inbox {
    fn sink(self: &Rc<Self>) -> impl OutputSink + 'static {
        let inbox = Rc::clone(self);
        move |level: OutputLevel, text: &str| {
            let event = text.strip_prefix(MARK).and_then(|text| {
                let event = serde_json::from_str(text).ok()?;
                Some(Came::Event(event))
            });
            let came = event.or_else(|| {
                let before = inbox.size.get();
                inbox.size.set(before.saturating_add(text.len()));
                (before < MOST_OUTPUT).then(|| {
                    Came::Line(Line {
                        level,
                        text: text.to_owned(),
                    })
                })
            });
            inbox.came.borrow_mut().extend(came);
        }
    }

    fn take(&self) -> Vec<Came> {
        self.size.set(0);
        self.came.take()
    }
}

/// How far a runtime has come.
enum Stage {
    Starting,
    Loading {
        module: String,
        key: String,
    },
    /// Modules are loaded, or are about to be, and no plan is made.
    Planning,
    /// No test of the class runs: it is before its first, or after this one.
    Between(Option<usize>),
    Testing(usize),
}

/// Why a runtime is done with.
enum Over {
    /// All that it was to run has been.
    Done,
    /// Something did not end, or Lunit itself failed: the rest needs another.
    Again,
    /// A plan is made, and no more is wanted.
    Listed,
    /// A test failed, and none is to run after that.
    Bailed,
}

pub(super) struct Suite<'a> {
    target: &'a Target,
    wanted: &'a Wanted,
    /// The files of the game's modules, once it has been opened.
    pub files: Files,
    /// In the order they run in.
    pub tests: Vec<Test>,
    pub problems: Vec<Problem>,
    /// Modules that are not to be loaded again.
    without: BTreeSet<String>,
    /// Whether a runtime has been made.
    opened: bool,
    planned: bool,
}

fn word<'v>(value: &'v Value, field: &str) -> &'v str {
    value[field].as_str().unwrap_or_default()
}

fn list<'v>(value: &'v Value, field: &str) -> impl Iterator<Item = &'v Value> {
    value[field].as_array().into_iter().flatten()
}

fn words<'v>(value: &'v Value, field: &str) -> Vec<&'v str> {
    list(value, field).filter_map(Value::as_str).collect()
}

/// Whether a line is the error of a script that was stopped for running too long.
fn is_stop(line: &Line) -> bool {
    line.level == OutputLevel::Error && line.text.contains(STOPPED)
}

/// The test an event is of, by its number from 1 in the plan of its runtime.
fn named(event: &Value, here: &[usize]) -> Option<usize> {
    let number = usize::try_from(event["at"].as_u64()?).ok()?;
    here.get(number.checked_sub(1)?).copied()
}

/// A text as Luau source, whatever it holds.
fn quoted(text: &str) -> String {
    let bytes = text.bytes().map(|byte| format!("\\{byte:03}"));
    format!("\"{}\"", bytes.collect::<String>())
}

impl<'a> Suite<'a> {
    pub(super) fn new(target: &'a Target, wanted: &'a Wanted) -> Suite<'a> {
        Suite {
            target,
            wanted,
            files: Files::default(),
            tests: Vec::new(),
            problems: Vec::new(),
            without: BTreeSet::new(),
            opened: false,
            planned: false,
        }
    }

    pub(super) fn count(&self) -> Count {
        let mut count = Count {
            problems: self.problems.len(),
            ..Count::default()
        };
        for ended in self.tests.iter().filter_map(|test| test.ended.as_ref()) {
            match ended.status {
                Status::Passed => count.passed += 1,
                Status::Failed => count.failed += 1,
                Status::Skipped => count.skipped += 1,
            }
        }
        count
    }

    /// Runs what is wanted, or with `list` only says what that is.
    pub(super) fn run(&mut self, list: bool, report: &mut dyn Report) -> Result<(), CliError> {
        loop {
            match self.run_once(list, report)? {
                Over::Listed => return Ok(()),
                Over::Done | Over::Bailed => break,
                Over::Again if self.wanted.bail && self.count().failed > 0 => break,
                Over::Again if self.planned && self.left().next().is_none() => break,
                Over::Again => {}
            }
        }
        report.done(self);
        Ok(())
    }

    fn left(&self) -> impl Iterator<Item = &Test> {
        self.tests.iter().filter(|test| test.ended.is_none())
    }

    /// What a new runtime is asked to do.
    fn asked(&self) -> Value {
        let mut asked = json!({
            "root": self.target.root,
            "without": self.without,
            "bail": self.wanted.bail,
        });
        if self.planned {
            let only: BTreeSet<&str> = self.left().map(|test| test.key.as_str()).collect();
            let tests: BTreeSet<String> = self
                .left()
                .map(|test| format!("{}.{}", test.class, test.method))
                .collect();
            asked["only"] = json!(only);
            asked["tests"] = json!(tests);
        } else {
            asked["filters"] = json!(self.wanted.filters);
            asked["tags"] = json!(self.wanted.tags);
            asked["excludeTags"] = json!(self.wanted.exclude_tags);
            if !self.wanted.tests.is_empty() {
                asked["tests"] = json!(self.wanted.tests);
            }
        }
        asked
    }

    /// The game with its scripts started, its player in it and the harness about to begin.
    fn game(&mut self, inbox: &Rc<Inbox>) -> Result<(Headless, GameClock), CliError> {
        let opened = self.target.open(!self.opened)?;
        if !self.opened {
            self.files = Files::of(&opened, &self.target.root);
            self.opened = true;
        }
        let game = Headless::new(opened.model, &self.target.alone, inbox.sink())?;
        let runtime = &game.runtime;
        runtime.set_script_timeout(script_timeout(self.wanted.seconds));
        let clock = GameClock::default();
        runtime.set_stores(in_memory(&clock));
        let player = game.start()?;
        let runtime = &game.runtime;
        runtime.set_viewport_size(self.wanted.size.map(|side| side as f32));
        runtime.start_client_scripts(player);
        let source = format!(
            "local ASKED, MARK = {}, {}\n{HARNESS}",
            quoted(&self.asked().to_string()),
            quoted(MARK)
        );
        runtime.run_file("placewright-test", &source, "Script");
        Ok((game, clock))
    }

    fn run_once(&mut self, list: bool, report: &mut dyn Report) -> Result<Over, CliError> {
        let inbox = Rc::new(Inbox::default());
        let again = self.opened;
        let (mut game, clock) = self.game(&inbox)?;
        // How many tests had ended when the class that runs began.
        let mut before = self.finished();
        let mut stage = Stage::Starting;
        // The test each of this runtime's is, by its place in this runtime's plan.
        let mut here: Vec<usize> = Vec::new();
        // The module whose class runs, by its key.
        let mut class = String::new();
        let mut output = Output::default();
        // Whether a script was stopped for running too long since the last event.
        let mut stopped = false;
        let mut since = game.runtime.time();
        loop {
            for came in inbox.take() {
                let event = match came {
                    Came::Line(line) => {
                        stopped |= is_stop(&line);
                        match stage {
                            Stage::Loading { .. } | Stage::Testing(_) => output.keep(line),
                            // It may be what a hook that does not end is told by.
                            Stage::Between(_) if is_stop(&line) => output.keep(line),
                            // The game said the same in the runtime before.
                            Stage::Starting if again => {}
                            _ => report.outside(&line),
                        }
                        continue;
                    }
                    Came::Event(event) => event,
                };
                since = game.runtime.time();
                stopped = false;
                if matches!(stage, Stage::Between(_)) {
                    output.take().iter().for_each(|line| report.outside(line));
                }
                match word(&event, "event") {
                    "loading" => {
                        stage = Stage::Loading {
                            module: word(&event, "module").to_owned(),
                            key: word(&event, "key").to_owned(),
                        };
                    }
                    "loaded" => {
                        let output = output.take();
                        let was = std::mem::replace(&mut stage, Stage::Planning);
                        let Stage::Loading { module, key } = was else {
                            continue;
                        };
                        if let Some(wrong) = event["wrong"].as_str() {
                            self.not_loaded(module, key, wrong, output, report);
                        } else {
                            output.iter().for_each(|line| report.outside(line));
                        }
                    }
                    "plan" => {
                        here = self.plan(&event, report)?;
                        if list {
                            return Ok(Over::Listed);
                        }
                    }
                    "class" => {
                        class = word(&event, "key").to_owned();
                        before = self.finished();
                        stage = Stage::Between(None);
                    }
                    "start" => {
                        let Some(test) = named(&event, &here) else {
                            continue;
                        };
                        if let Some(known) = self.tests.get(test).filter(|it| it.ended.is_none()) {
                            report.started(known);
                        }
                        stage = Stage::Testing(test);
                    }
                    "end" => {
                        let Some(test) = named(&event, &here) else {
                            continue;
                        };
                        let status = match word(&event, "status") {
                            "passed" => Status::Passed,
                            "skipped" => Status::Skipped,
                            _ => Status::Failed,
                        };
                        let ms = event["ms"].as_f64().unwrap_or_default();
                        let output = output.take();
                        self.end(test, status, ms, event["message"].as_str(), output, report);
                        stage = Stage::Between(Some(test));
                    }
                    "done" => {
                        if self.wanted.bail && self.count().failed > 0 {
                            return Ok(Over::Bailed);
                        }
                        // Lunit ran all it has. What it left out is not taken for passed.
                        self.fail_rest(None, "Lunit did not run it", report);
                        return Ok(Over::Done);
                    }
                    "broke" => {
                        let why = word(&event, "message").to_owned();
                        let fresh = self.finished() > before;
                        return self.broke(stage, &class, &why, fresh, output.take(), report);
                    }
                    _ => {}
                }
            }
            if game.runtime.time() - since > self.wanted.seconds + STEP {
                let fresh = self.finished() > before;
                let seconds = self.wanted.seconds;
                let why = match game.runtime.last_stop().filter(|_| stopped) {
                    Some(stop) => {
                        // Each thread that waited for the one that was stopped says so too.
                        output.lines.retain(|line| !is_stop(line));
                        stop
                    }
                    None => format!("It did not end in {seconds} s of the game's time"),
                };
                return self.broke(stage, &class, &why, fresh, output.take(), report);
            }
            clock.set(game.runtime.time());
            game.runtime.render_step(STEP);
            game.step();
        }
    }

    fn finished(&self) -> usize {
        self.tests.len() - self.left().count()
    }

    /// Takes the plan, or with one made before, finds its tests in that.
    fn plan(&mut self, event: &Value, report: &mut dyn Report) -> Result<Vec<usize>, CliError> {
        let mut tests = Vec::new();
        for class in list(event, "classes") {
            let key = word(class, "key");
            let module = word(class, "module");
            for test in list(class, "tests") {
                let rows = words(test, "rows");
                let one = |label: &str, row| Test {
                    class: word(class, "class").to_owned(),
                    class_label: word(class, "label").to_owned(),
                    module: module.to_owned(),
                    key: key.to_owned(),
                    method: word(test, "method").to_owned(),
                    label: label.to_owned(),
                    row,
                    ended: None,
                };
                if rows.is_empty() {
                    tests.push(one(word(test, "label"), None));
                }
                let rows = rows.iter().enumerate();
                tests.extend(rows.map(|(row, label)| one(label, Some(row))));
                if !self.planned {
                    report.planned(
                        &self.files,
                        &Planned {
                            class: word(class, "class"),
                            module,
                            method: word(test, "method"),
                            label: word(test, "label"),
                            tags: words(test, "tags"),
                            rows: words(test, "rows"),
                            skip: test["skip"].as_str(),
                        },
                    );
                }
            }
        }
        if self.planned {
            // Another class of the same name may have tests here that were not in the first
            // plan. They keep their number, and what becomes of them is not told.
            let place = |test: &Test| self.tests.iter().position(|known| known.is(test));
            let places = tests.iter().map(|test| place(test).unwrap_or(usize::MAX));
            return Ok(places.collect());
        }
        for asked in &self.wanted.tests {
            let is = |test: &Test| format!("{}.{}", test.class, test.method) == *asked;
            let narrowed = !self.wanted.filters.is_empty()
                || !self.wanted.tags.is_empty()
                || !self.wanted.exclude_tags.is_empty();
            if !narrowed && self.problems.is_empty() && !tests.iter().any(is) {
                return Err(CliError::Untested(format!("there is no test `{asked}`")));
            }
        }
        self.planned = true;
        self.tests = tests;
        Ok((0..self.tests.len()).collect())
    }

    fn end(
        &mut self,
        test: usize,
        status: Status,
        ms: f64,
        message: Option<&str>,
        output: Vec<Line>,
        report: &mut dyn Report,
    ) {
        let Some(known) = self.tests.get_mut(test) else {
            return;
        };
        // It ran again only because a row after it did not.
        if known.ended.is_some() {
            return;
        }
        let (message, at) = match message {
            Some(message) if status == Status::Failed => {
                let (message, at) = self.files.read(message);
                (Some(message), at)
            }
            message => (message.map(str::to_owned), None),
        };
        known.ended = Some(Ended {
            status,
            ms,
            message: message.filter(|message| !message.is_empty()),
            at,
            output,
        });
        report.ended(&self.files, &self.tests[test]);
    }

    /// Fails what has not run, of one module or of all.
    fn fail_rest(&mut self, key: Option<&str>, why: &str, report: &mut dyn Report) {
        for test in 0..self.tests.len() {
            if key.is_none_or(|key| self.tests[test].key == key) {
                self.end(test, Status::Failed, 0.0, Some(why), Vec::new(), report);
            }
        }
    }

    fn not_loaded(
        &mut self,
        module: String,
        key: String,
        wrong: &str,
        mut output: Vec<Line>,
        report: &mut dyn Report,
    ) {
        // What the module itself raised was written out, and who asked for it is only told
        // that it failed.
        let (mut message, mut at) = self.files.read(wrong);
        let raised = output.iter().position(|line| {
            line.level == OutputLevel::Error && self.files.read(&line.text).1.is_some()
        });
        if let (None, Some(raised)) = (&at, raised) {
            (message, at) = self.files.read(&output.remove(raised).text);
        }
        self.without.insert(key);
        self.problems.push(Problem::NotLoaded {
            module,
            message,
            at,
            output,
        });
        report.problem(&self.files, &self.problems[self.problems.len() - 1]);
    }

    /// A runtime came to no end, or its Lunit failed. Says whose fault it is, so that the
    /// next runtime has less to do. `fresh` is whether a test
    /// of the class that ran ended in this one.
    fn broke(
        &mut self,
        stage: Stage,
        class: &str,
        why: &str,
        fresh: bool,
        output: Vec<Line>,
        report: &mut dyn Report,
    ) -> Result<Over, CliError> {
        match stage {
            Stage::Starting | Stage::Planning => Err(CliError::Untested(why.to_owned())),
            Stage::Loading { module, key } => {
                self.not_loaded(module, key, why, output, report);
                Ok(Over::Again)
            }
            Stage::Testing(test) if self.tests.get(test).is_some_and(|t| t.ended.is_none()) => {
                let ms = self.wanted.seconds * 1000.0;
                self.end(test, Status::Failed, ms, Some(why), output, report);
                let (key, method) = (
                    self.tests[test].key.clone(),
                    self.tests[test].method.clone(),
                );
                for row in 0..self.tests.len() {
                    if self.tests[row].key == key && self.tests[row].method == method {
                        let why = "Not run, as a row of the test before it did not end";
                        self.end(row, Status::Skipped, 0.0, Some(why), Vec::new(), report);
                    }
                }
                Ok(Over::Again)
            }
            Stage::Testing(_) | Stage::Between(_) => {
                let after = match stage {
                    Stage::Testing(test) | Stage::Between(Some(test)) => self.tests.get(test),
                    _ => None,
                };
                let after = after.map_or_else(
                    || class.to_owned(),
                    |test| format!("{}.{}", test.class, test.label),
                );
                // Where none of the class's ended since it began, it is what runs before them,
                // and would be so each time. After a second time no more of it is tried.
                let stuck =
                    |known: &Problem| matches!(known, Problem::Stuck { key, .. } if key == class);
                if !fresh || self.problems.iter().any(stuck) {
                    let why = format!("Not run, as a hook of the class did not end: {why}");
                    self.fail_rest(Some(class), &why, report);
                    return Ok(Over::Again);
                }
                let (message, at) = self.files.read(why);
                self.problems.push(Problem::Stuck {
                    key: class.to_owned(),
                    after,
                    message,
                    at,
                    output,
                });
                report.problem(&self.files, &self.problems[self.problems.len() - 1]);
                Ok(Over::Again)
            }
        }
    }
}
