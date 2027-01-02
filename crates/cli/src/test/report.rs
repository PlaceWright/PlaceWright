//! How a run of tests is told as it goes: for a person, or a line of JSON for each thing.

use std::fmt::Write as _;

use placewright_script::OutputLevel;
use serde_json::{json, Value};

use super::files::{At, Files};
use super::suite::{Line, Planned, Problem, Status, Suite, Test};

pub(super) trait Report {
    /// A script wrote a line and no test was running.
    fn outside(&mut self, line: &Line);
    fn planned(&mut self, files: &Files, planned: &Planned<'_>);
    fn started(&mut self, test: &Test);
    fn ended(&mut self, files: &Files, test: &Test);
    fn problem(&mut self, files: &Files, problem: &Problem);
    fn done(&mut self, suite: &Suite<'_>);
}

/// A reader that went away is no reason to stop: the exit code is still to come.
fn say(text: &str) {
    let _ = crate::print(text);
}

fn to_standard_error(line: &Line) {
    match line.level {
        OutputLevel::Print => eprintln!("{}", line.text),
        OutputLevel::Warn => eprintln!("warning: {}", line.text),
        OutputLevel::Error => eprintln!("error: {}", line.text),
    }
}

/// For a person.
pub(super) struct Text {
    /// Whether the plan is what was asked for.
    pub list: bool,
    /// The class whose name is the last that was written.
    class: Option<(String, String)>,
}

impl Text {
    pub(super) fn new(list: bool) -> Text {
        Text { list, class: None }
    }
}

/// A text with each of its lines this far in.
fn indented(out: &mut String, by: &str, text: &str) {
    for line in text.lines() {
        // Writing to a String cannot fail.
        let _ = writeln!(out, "{by}{line}");
    }
}

fn of_output(out: &mut String, by: &str, lines: &[Line]) {
    for line in lines {
        let mark = match line.level {
            OutputLevel::Print => "",
            OutputLevel::Warn => "warning: ",
            OutputLevel::Error => "error: ",
        };
        indented(out, by, &format!("{mark}{}", line.text));
    }
}

impl Report for Text {
    fn outside(&mut self, line: &Line) {
        match line.level {
            OutputLevel::Print => say(&format!("{}\n", line.text)),
            _ => to_standard_error(line),
        }
    }

    fn planned(&mut self, _: &Files, planned: &Planned<'_>) {
        if !self.list {
            return;
        }
        let mut text = format!("{}.{}", planned.class, planned.method);
        if planned.rows.len() > 1 {
            let _ = write!(text, ", {} rows", planned.rows.len());
        }
        if !planned.tags.is_empty() {
            let _ = write!(text, " [{}]", planned.tags.join(", "));
        }
        if let Some(why) = planned.skip {
            let _ = write!(text, " (skipped: {why})");
        }
        say(&format!("{text}\n"));
    }

    fn started(&mut self, _: &Test) {}

    fn ended(&mut self, files: &Files, test: &Test) {
        let Some(ended) = &test.ended else {
            return;
        };
        let mut text = String::new();
        let class = (test.module.clone(), test.class.clone());
        if self.class.as_ref() != Some(&class) {
            let _ = writeln!(text, "\n{}  {}", test.class_label, files.best(&test.module));
            self.class = Some(class);
        }
        let mark = match ended.status {
            Status::Passed => "✓",
            Status::Failed => "✗",
            Status::Skipped => "↓",
        };
        let _ = write!(text, "  {mark} {}", test.label);
        if ended.status == Status::Skipped {
            text.push_str(" skipped");
            if let Some(why) = &ended.message {
                let _ = write!(text, ": {why}");
            }
            text.push('\n');
        } else {
            let _ = writeln!(text, " ({:.0} ms)", ended.ms);
            if let Some(why) = &ended.message {
                indented(&mut text, "      ", why);
            }
            if let Some(at) = &ended.at {
                let _ = writeln!(text, "      at {}", files.place(at));
            }
        }
        of_output(&mut text, "    | ", &ended.output);
        say(&text);
    }

    fn problem(&mut self, files: &Files, problem: &Problem) {
        let (what, message, at, output) = match problem {
            Problem::NotLoaded {
                module,
                message,
                at,
                output,
            } => {
                let what = format!(
                    "{} did not load, so its tests are missing",
                    files.best(module)
                );
                (what, message, at, output)
            }
            Problem::Stuck {
                after,
                message,
                at,
                output,
                ..
            } => (stuck(after), message, at, output),
        };
        let mut text = format!("\n✗ {what}\n");
        indented(&mut text, "      ", message);
        if let Some(at) = at {
            let _ = writeln!(text, "      at {}", files.place(at));
        }
        of_output(&mut text, "    | ", output);
        say(&text);
    }

    fn done(&mut self, suite: &Suite<'_>) {
        let mut text = String::new();
        let failed = suite.tests.iter().filter(|test| {
            let ended = test.ended.as_ref();
            ended.is_some_and(|ended| ended.status == Status::Failed)
        });
        for (index, test) in failed.enumerate() {
            if index == 0 {
                text.push_str("\nFailed:\n");
            }
            let at = test.ended.as_ref().and_then(|ended| ended.at.as_ref());
            let place = at.map_or_else(
                || suite.files.best(&test.module),
                |at| suite.files.place(at),
            );
            let _ = writeln!(text, "  {}.{}  {place}", test.class, test.label);
        }
        let _ = writeln!(text, "\n{}", suite.count().words());
        say(&text);
    }
}

pub(super) fn stuck(after: &str) -> String {
    format!("A hook that runs after `{after}` did not end")
}

/// For a program: an object a line on standard output, and all else on standard error.
pub(super) struct Json;

fn tell(event: &Value) {
    say(&format!("{event}\n"));
}

fn lines(output: &[Line]) -> Value {
    let line = |line: &Line| {
        let level = match line.level {
            OutputLevel::Print => "print",
            OutputLevel::Warn => "warn",
            OutputLevel::Error => "error",
        };
        json!({ "level": level, "text": line.text })
    };
    output.iter().map(line).collect()
}

fn place(files: &Files, at: Option<&At>) -> Value {
    at.map_or(Value::Null, |at| {
        json!({
            "script": at.script,
            "line": at.line,
            "file": files.file(&at.script),
            "source": files.source(&at.script),
        })
    })
}

impl Report for Json {
    fn outside(&mut self, line: &Line) {
        to_standard_error(line);
    }

    fn planned(&mut self, files: &Files, planned: &Planned<'_>) {
        tell(&json!({
            "event": "plan",
            "class": planned.class,
            "method": planned.method,
            "label": planned.label,
            "tags": planned.tags,
            "rows": planned.rows,
            "skip": planned.skip,
            "module": planned.module,
            "file": files.file(planned.module),
            "source": files.source(planned.module),
        }));
    }

    fn started(&mut self, test: &Test) {
        tell(&json!({
            "event": "start",
            "class": test.class,
            "method": test.method,
            "label": test.label,
            "row": test.row,
            "module": test.module,
        }));
    }

    fn ended(&mut self, files: &Files, test: &Test) {
        let Some(ended) = &test.ended else {
            return;
        };
        tell(&json!({
            "event": "result",
            "class": test.class,
            "method": test.method,
            "label": test.label,
            "row": test.row,
            "module": test.module,
            "file": files.file(&test.module),
            "source": files.source(&test.module),
            "status": ended.status.word(),
            "ms": ended.ms,
            "message": ended.message,
            "at": place(files, ended.at.as_ref()),
            "output": lines(&ended.output),
        }));
    }

    fn problem(&mut self, files: &Files, problem: &Problem) {
        tell(&match problem {
            Problem::NotLoaded {
                module,
                message,
                at,
                output,
            } => json!({
                "event": "load-failed",
                "module": module,
                "file": files.file(module),
                "source": files.source(module),
                "message": message,
                "at": place(files, at.as_ref()),
                "output": lines(output),
            }),
            Problem::Stuck {
                after,
                message,
                at,
                output,
                ..
            } => json!({
                "event": "stuck",
                "after": after,
                "message": message,
                "at": place(files, at.as_ref()),
                "output": lines(output),
            }),
        });
    }

    fn done(&mut self, suite: &Suite<'_>) {
        let count = suite.count();
        tell(&json!({
            "event": "done",
            "passed": count.passed,
            "failed": count.failed,
            "skipped": count.skipped,
            "problems": count.problems,
        }));
    }
}
