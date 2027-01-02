//! What scripts print, and the errors nobody caught, on their way to the host.

use std::rc::Rc;

use mlua::{Function, Lua, Value as LuaValue, Variadic};

use crate::runtime::call::{error_message, fail, guard};
use crate::runtime::watchdog::TIMEOUT_MESSAGE;
use crate::runtime::{Shared, GLUE_NAME};

/// Which kind of output a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputLevel {
    /// From `print`.
    Print,
    /// From `warn`, and warnings of the runtime itself.
    Warn,
    /// An uncaught error of a script or a listener, with its traceback.
    Error,
}

/// Where script output goes. Any `Fn(OutputLevel, &str)` is one.
pub trait OutputSink {
    /// Takes one message. It may span several lines.
    fn output(&self, level: OutputLevel, text: &str);
}

impl<F: Fn(OutputLevel, &str)> OutputSink for F {
    fn output(&self, level: OutputLevel, text: &str) {
        self(level, text)
    }
}

/// Script output for a program with a terminal: `print` goes to standard output,
/// warnings and errors to standard error. `failed` is called for each error.
pub fn terminal_output(failed: impl Fn() + 'static) -> impl Fn(OutputLevel, &str) + 'static {
    move |level: OutputLevel, text: &str| match level {
        OutputLevel::Print => println!("{text}"),
        OutputLevel::Warn => eprintln!("warning: {text}"),
        OutputLevel::Error => {
            failed();
            eprintln!("error: {text}");
        }
    }
}

impl Shared {
    /// Reports an uncaught error with its traceback.
    pub(crate) fn report(&self, error: &mlua::Error) {
        let mut message = error_message(error);
        let timed_out = message == TIMEOUT_MESSAGE;
        if timed_out {
            if let Some(trace) = self.watchdog.trace.take() {
                message = trace;
            }
        }
        let text = clean_traceback(&message);
        self.emit(OutputLevel::Error, &text);
        if !timed_out {
            let (message, trace) = text
                .split_once("\nstack traceback:\n")
                .unwrap_or((&text, ""));
            self.tell_error(message, &trace.replace("\n\t", "\n").replace('\t', ""));
        }
    }
}

/// Drops the glue's own lines and host frames from an error's traceback.
pub(super) fn clean_traceback(text: &str) -> String {
    let Some((message, trace)) = text.split_once("\nstack traceback:\n") else {
        return text.to_owned();
    };
    let mut out = String::from(message);
    let mut first = true;
    for line in trace.lines() {
        let frame = line.trim_start();
        if frame.starts_with(GLUE_NAME) || frame.starts_with("[C]") || frame.is_empty() {
            continue;
        }
        if first {
            out.push_str("\nstack traceback:");
            first = false;
        }
        out.push_str("\n\t");
        out.push_str(frame);
    }
    out
}

pub(super) fn output_function(
    lua: &Lua,
    shared: &Rc<Shared>,
    name: &'static str,
    level: OutputLevel,
) -> mlua::Result<Function> {
    let shared = shared.clone();
    guard(lua, name, move |_, args| {
        // `tostring` may run a script's `__tostring`, which may print.
        let Some(_nested) = shared.enter() else {
            return fail(format!("{name} is nested too deeply"));
        };
        let mut line = String::new();
        for (index, value) in args.all().iter().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            let text: Variadic<LuaValue> = shared.tostring.call(value)?;
            match text.first() {
                Some(LuaValue::String(text)) => line.push_str(&text.to_string_lossy()),
                _ => line.push_str(value.type_name()),
            }
        }
        shared.emit(level, &line);
        Ok(())
    })
}
