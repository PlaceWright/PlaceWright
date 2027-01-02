//! The results as the XML that build servers read, in the form JUnit's own tools began and
//! the servers agree on: a `testsuite` for each class, and a `testcase` for each test.

use std::fmt::Write as _;

use super::files::{shown, Files};
use super::report::stuck;
use super::suite::{Line, Problem, Status, Suite, Test};

/// A text as XML takes it in an attribute or between tags. XML has no way to write most
/// control characters, so they are left out.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A file as a build server looks for it: from the folder it runs in, with `/`.
fn file(files: &Files, script: &str) -> String {
    let source = files.source(script);
    let file = source.as_deref().or_else(|| files.file(script));
    file.map_or_else(String::new, |file| {
        format!(" file=\"{}\"", escaped(&shown(file).replace('\\', "/")))
    })
}

fn output(out: &mut String, lines: &[Line]) {
    if lines.is_empty() {
        return;
    }
    let text: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    let text = escaped(&text.join("\n"));
    let _ = writeln!(out, "      <system-out>{text}</system-out>");
}

fn case(out: &mut String, files: &Files, test: &Test) {
    // One that `--bail` kept from running has no result to give.
    let Some(ended) = &test.ended else {
        return;
    };
    let _ = writeln!(
        out,
        "    <testcase classname=\"{}\" name=\"{}\" time=\"{:.3}\"{}>",
        escaped(&test.class),
        escaped(&test.label),
        ended.ms / 1000.0,
        file(files, &test.module)
    );
    let message = ended.message.as_deref().unwrap_or_default();
    match ended.status {
        Status::Passed => {}
        Status::Skipped => {
            let _ = writeln!(out, "      <skipped message=\"{}\"/>", escaped(message));
        }
        Status::Failed => {
            let at = ended.at.as_ref().map(|at| files.place(at));
            let at = at.map_or_else(String::new, |at| format!("\nat {at}"));
            let (first, all) = (
                escaped(message.lines().next().unwrap_or_default()),
                escaped(&format!("{message}{at}")),
            );
            let _ = writeln!(out, "      <failure message=\"{first}\">{all}</failure>");
        }
    }
    output(out, &ended.output);
    out.push_str("    </testcase>\n");
}

fn problem(out: &mut String, files: &Files, problem: &Problem) {
    let (name, place, message, at, lines) = match problem {
        Problem::NotLoaded {
            module,
            message,
            at,
            output,
        } => (
            format!("{module} loads"),
            file(files, module),
            message,
            at,
            output,
        ),
        Problem::Stuck {
            after,
            message,
            at,
            output,
            ..
        } => (stuck(after), String::new(), message, at, output),
    };
    let name = escaped(&name);
    let at = at.as_ref().map(|at| format!("\nat {}", files.place(at)));
    let (first, all) = (
        escaped(message.lines().next().unwrap_or_default()),
        escaped(&format!("{message}{}", at.unwrap_or_default())),
    );
    let _ = writeln!(
        out,
        "    <testcase classname=\"tests\" name=\"{name}\" time=\"0\"{place}>"
    );
    let _ = writeln!(out, "      <error message=\"{first}\">{all}</error>");
    output(out, lines);
    out.push_str("    </testcase>\n");
}

/// The whole file.
pub(super) fn text(suite: &Suite<'_>) -> String {
    let count = suite.count();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    // Writing to a String cannot fail.
    let _ = writeln!(
        out,
        "<testsuites tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\">",
        count.passed + count.failed + count.skipped + count.problems,
        count.failed,
        count.problems,
        count.skipped
    );
    // The tests of a class are beside each other in the order they ran.
    let of_class = |a: &Test, b: &Test| a.class == b.class && a.module == b.module;
    for class in suite.tests.chunk_by(of_class) {
        let ended = || class.iter().filter_map(|test| test.ended.as_ref());
        let of = |status| ended().filter(|ended| ended.status == status).count();
        if ended().next().is_none() {
            continue;
        }
        let _ = writeln!(
            out,
            "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"0\" skipped=\"{}\" \
             time=\"{:.3}\">",
            escaped(&class[0].class),
            ended().count(),
            of(Status::Failed),
            of(Status::Skipped),
            ended().map(|ended| ended.ms).sum::<f64>() / 1000.0
        );
        for test in class {
            case(&mut out, &suite.files, test);
        }
        out.push_str("  </testsuite>\n");
    }
    if !suite.problems.is_empty() {
        let count = suite.problems.len();
        let _ = writeln!(
            out,
            "  <testsuite name=\"Problems\" tests=\"{count}\" failures=\"0\" errors=\"{count}\" \
             skipped=\"0\" time=\"0\">"
        );
        for one in &suite.problems {
            problem(&mut out, &suite.files, one);
        }
        out.push_str("  </testsuite>\n");
    }
    out.push_str("</testsuites>\n");
    out
}
