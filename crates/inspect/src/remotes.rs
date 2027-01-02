//! The remotes that pass a server, kept for a while as words.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use placewright_core::remote::{Argument, Carried, RemoteLeaf, RemoteMessage, RemoteTarget};
use placewright_core::{DataModel, InstanceId};
use placewright_script::{Passing, Runtime};

use crate::look::{number, shortened, Look};
use crate::say::{Passed, PassedKind};

/// How many are kept, and how much of what each carried, in characters.
const MOST: usize = 1000;
const LONGEST: usize = 200;

/// How many values are told of in a table.
const MOST_INSIDE: usize = 20;

#[derive(Default)]
struct Kept {
    last: u64,
    all: VecDeque<Call>,
}

struct Call {
    passed: Passed,
    /// The player at the other end, and the number of the call an answer names.
    player: Option<InstanceId>,
    call: Option<u32>,
}

/// Those of one server, from when it is made until it is dropped.
pub struct Remotes {
    kept: Rc<RefCell<Kept>>,
}

impl Remotes {
    pub fn watch(runtime: &Runtime) -> Remotes {
        let kept: Rc<RefCell<Kept>> = Rc::default();
        let (into, model) = (Rc::downgrade(&kept), Rc::downgrade(runtime.model()));
        let began = runtime.time();
        let since = std::time::Instant::now();
        runtime.watch_remotes(Some(Box::new(move |way, message| {
            let time = began + since.elapsed().as_secs_f64();
            hear(&into, &model, time, way, message);
        })));
        Remotes { kept }
    }

    /// Those after this one.
    pub fn after(&self, number: u64) -> Vec<Passed> {
        let kept = self.kept.borrow();
        let all = kept.all.iter().map(|call| &call.passed);
        all.filter(|passed| passed.number > number)
            .cloned()
            .collect()
    }
}

fn hear(
    into: &Weak<RefCell<Kept>>,
    model: &Weak<RefCell<DataModel>>,
    time: f64,
    way: Passing,
    message: &RemoteMessage,
) {
    let (Some(kept), Some(model)) = (into.upgrade(), model.upgrade()) else {
        return;
    };
    // What cannot be read now is not told of: the game is not to know of this.
    let (Ok(mut kept), Ok(model)) = (kept.try_borrow_mut(), model.try_borrow()) else {
        return;
    };
    let look = Look {
        model: &model,
        net: &|_| None,
        named: &|_| None,
    };
    let (to_server, player) = match way {
        Passing::From(player) => (true, player),
        Passing::To(RemoteTarget::Player(player)) => (false, Some(player)),
        Passing::To(_) => (false, None),
    };
    let (remote, kind, call, args) = match message {
        RemoteMessage::Event {
            remote,
            reliable,
            args,
        } => {
            let kind = match reliable {
                true => PassedKind::Fired,
                false => PassedKind::FiredUnreliably,
            };
            (Some(*remote), kind, None, told(&look, args))
        }
        RemoteMessage::Invoke { remote, call, args } => {
            let args = told(&look, args);
            (Some(*remote), PassedKind::Invoked, Some(*call), args)
        }
        RemoteMessage::Return { call, result } => match result {
            Ok(args) => (None, PassedKind::Returned, Some(*call), told(&look, args)),
            Err(why) => {
                let why = shortened(why.clone(), LONGEST);
                (None, PassedKind::Failed, Some(*call), why)
            }
        },
    };
    // An answer names the call alone, which went the other way.
    let asked = || {
        let mut all = kept.all.iter().rev();
        let asked = all.find(|it| {
            it.passed.kind == PassedKind::Invoked
                && it.passed.to_server != to_server
                && it.call == call
                && it.player == player
        })?;
        Some((asked.passed.remote.clone(), asked.passed.own))
    };
    let (remote, own) = match remote {
        Some(remote) => (look.path(remote).join("."), Some(number(remote))),
        None => asked().unwrap_or_default(),
    };
    let passed = Passed {
        number: kept.last + 1,
        at: (time * 100.0) as u64,
        to_server,
        player: player.and_then(|it| model.name(it).ok().map(|name| name.to_string())),
        remote,
        own,
        kind,
        args,
    };
    kept.last += 1;
    if kept.all.len() == MOST {
        kept.all.pop_front();
    }
    kept.all.push_back(Call {
        passed,
        player,
        call,
    });
}

fn told(look: &Look, args: &[Argument]) -> String {
    let mut text = String::new();
    list(look, &mut args.iter().map(|arg| (None, arg)), &mut text);
    shortened(text, LONGEST)
}

fn list<'a>(
    look: &Look,
    all: &mut dyn Iterator<Item = (Option<&'a [u8]>, &'a Argument)>,
    text: &mut String,
) {
    for (n, (key, arg)) in all.enumerate() {
        if n > 0 {
            text.push_str(", ");
        }
        // What is cut off later need not be put in words first.
        if n == MOST_INSIDE || text.len() > LONGEST * 4 {
            text.push('…');
            return;
        }
        if let Some(key) = key {
            text.push_str(&String::from_utf8_lossy(key));
            text.push_str(" = ");
        }
        match arg {
            Carried::Nil => text.push_str("nil"),
            Carried::Leaf(RemoteLeaf::Value(placewright_core::Value::String(words))) => {
                let words: String = words.chars().take(LONGEST).collect();
                text.push_str(&format!("{words:?}"));
            }
            Carried::Leaf(RemoteLeaf::Value(value)) => text.push_str(&look.words(value)),
            Carried::Leaf(RemoteLeaf::Buffer(bytes)) => {
                text.push_str(&format!("a buffer of {} bytes", bytes.len()));
            }
            Carried::Leaf(RemoteLeaf::Enum(name)) => {
                text.push_str("Enum");
                if let Some(name) = name {
                    text.push('.');
                    text.push_str(name);
                }
            }
            Carried::Array(inside) => {
                text.push('{');
                list(look, &mut inside.iter().map(|arg| (None, arg)), text);
                text.push('}');
            }
            Carried::Map(inside) => {
                text.push('{');
                let mut inside = inside.iter().map(|(key, arg)| (Some(&**key), arg));
                list(look, &mut inside, text);
                text.push('}');
            }
        }
    }
}
