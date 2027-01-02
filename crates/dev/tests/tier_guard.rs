//! The tier check guard: design rule 6, "no tier checks outside startup".
//!
//! A tier (single player, one machine, many machines, platform) is a wiring of the
//! roles, chosen once at startup. A role is what a piece of code is: a client, a game
//! server, a coordinator. Code may know its role, since every tier has the same roles:
//! a `GameServer` is the server, `Players.LocalPlayer` exists on a client, and
//! `RunService:IsServer()` tells a script which side it runs on. Code may not ask which
//! tier it is in, or which implementation stands behind a role, since that answer
//! differs between tiers and the code must not.
//!
//! This test scans the workspace's own non-test Rust sources and manifests for the
//! ways that question shows up, the [`RULES`], and fails naming the file, the line,
//! the rule and what to do instead. Only the startup wiring, [`STARTUP`], may break
//! them; a rule may allow a few more places, each with its reason.
//!
//! It is a token scan, not a parser. Comments, doc text and string literals with a
//! space in them are prose and are not scanned. A string literal with no space is read
//! as a name, since flags, features, `cfg` values and environment variables are names,
//! and is scanned. Test code is not scanned: `tests/`, and whatever `#[cfg(test)]`
//! leaves out of a build. What it cannot see is listed in `.claude/docs/design/tier-guard.md`, under
//! "The tier check guard".

use std::fs;
use std::path::Path;

/// A place that may break a rule: a file, every file under a folder (a path ending in
/// `/`), or one item of a file, written as its keyword and name (`fn run`).
struct Allow {
    path: &'static str,
    item: Option<&'static str>,
    why: &'static str,
}

/// Startup: the code that may break every rule.
const STARTUP: &[Allow] = &[
    Allow {
        path: "crates/player/src/session/roles.rs",
        item: None,
        why: "the one place that chooses the role implementations",
    },
    Allow {
        path: "crates/player/src/lib.rs",
        item: Some("fn main"),
        why: "startup: reads the command line",
    },
    Allow {
        path: "crates/player/src/startup/options.rs",
        item: Some("struct Options"),
        why: "startup: what the command line asked for",
    },
    Allow {
        path: "crates/player/src/startup/options.rs",
        item: Some("fn parse"),
        why: "startup: turns the command line into options",
    },
    Allow {
        path: "crates/player/src/startup/locale.rs",
        item: Some("fn of_environment"),
        why: "startup: the language the system is set to, handed on as an option",
    },
    Allow {
        path: "crates/player/src/startup/run.rs",
        item: Some("fn run"),
        why: "startup: wires the roles and hands them to the window, which joins through them",
    },
    Allow {
        path: "crates/server/src/commands/place.rs",
        item: None,
        why: "the server executable's `place` command: chooses the listener, the data store \
              and the ticket check one game server is started with",
    },
    Allow {
        path: "crates/server/src/commands/run.rs",
        item: None,
        why: "the server executable's `run` command: chooses the coordinator, the launcher \
              whose servers are child processes, the ticket signer and how the API is served",
    },
    Allow {
        path: "crates/server/src/commands/panel_data.rs",
        item: None,
        why: "chooses the data store and the user records that the admin panel reads, as `run` \
              chooses what its game servers are started with",
    },
    Allow {
        path: "crates/server/src/main.rs",
        item: Some("fn main"),
        why: "startup: reads the server executable's command line and picks the command",
    },
    Allow {
        path: "crates/server/src/commands/start.rs",
        item: None,
        why: "startup: the server executable started with no command picks the command its \
              server.toml names, and says where its coordinator can be reached from",
    },
    Allow {
        path: "crates/cli/src/test/stores.rs",
        item: None,
        why: "startup: the stores in memory that `placewright-cli test` starts a game with",
    },
    Allow {
        path: "crates/browser/src/lib.rs",
        item: Some("fn start"),
        why: "the browser client's startup: chooses what stands behind the client's connection",
    },
];

/// What a token is.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// An identifier in code.
    Ident,
    /// A string literal with no space in it, or a feature of a manifest.
    Name,
}

struct Token<'a> {
    kind: Kind,
    text: &'a str,
    /// The code before the token on its line, with comments and literals blanked.
    before: &'a str,
}

struct Rule {
    id: &'static str,
    finds: fn(&Token) -> bool,
    why: &'static str,
    instead: &'static str,
    /// Places besides startup that may break this rule.
    allow: &'static [Allow],
}

/// The rules. Each is a way code could tell one tier from another.
const RULES: &[Rule] = &[
    Rule {
        id: "concrete-role",
        finds: |token| token.kind == Kind::Ident && is_concrete_role(token.text),
        why: "it names a role implementation. Which implementation stands behind a role is \
              the tier, so code that names one works in one tier only",
        instead: "take the role as its trait (`dyn Coordinator`, `dyn Launcher`, `dyn DataStore`, \
                  `dyn Identity`, `dyn Connector`, `dyn Listener`, `dyn Connection`), handed in \
                  by the wiring in crates/player/src/session/roles.rs or crates/server/src/commands/place.rs",
        allow: &[
            Allow {
                path: "crates/roles/",
                item: None,
                why: "defines the in-process coordinator, launcher, data store and identity",
            },
            Allow {
                path: "crates/transport/",
                item: None,
                why: "defines the loopback network",
            },
            Allow {
                path: "crates/store/",
                item: None,
                why: "defines the SQLite data store and user records",
            },
            Allow {
                path: "crates/admin/src/store/",
                item: None,
                why: "opens the admin panel's own SQLite file, which is no role",
            },
            Allow {
                path: "crates/server/src/commands/panel.rs",
                item: None,
                why: "asks the coordinator of its own process to run the game for the admin \
                      panel, which no role's trait has: every coordinator with a panel is this one",
            },
            Allow {
                path: "crates/server/src/commands/samples.rs",
                item: None,
                why: "looks at the servers and machines of that same coordinator, for the admin \
                      panel's charts",
            },
            Allow {
                path: "crates/server/src/commands/panel_seen.rs",
                item: None,
                why: "reads the servers and machines of that same coordinator, for the admin panel",
            },
            Allow {
                path: "crates/netstore/",
                item: None,
                why: "defines the Postgres data store and user records, and the Redis memory \
                      store and messaging",
            },
            Allow {
                path: "crates/quic/",
                item: None,
                why: "defines the QUIC transport",
            },
            Allow {
                path: "crates/http/",
                item: None,
                why: "defines the client's link to a coordinator over HTTPS",
            },
            Allow {
                path: "crates/identity/",
                item: None,
                why: "defines the identity role for guests and for those who log in",
            },
            Allow {
                path: "crates/login/",
                item: None,
                why: "defines the client's link to an identity role in its own process, for a \
                      game with a login screen",
            },
        ],
    },
    Rule {
        id: "tier-name",
        finds: |token| names_a_tier(token.text),
        why: "it names a tier or a way of deploying (single player, multiplayer, dedicated, \
              one machine, platform, an offline or host mode). Code that can name the tier \
              can branch on it",
        instead: "call a role interface and let startup choose what stands behind it. If the \
                  tiers really differ here, the difference is a method of a role trait",
        allow: &[
            Allow {
                path: "crates/script/src/assets/details.rs",
                item: Some("fn subscription_info"),
                why: "gives `PriceTier`, a field scripts read of a subscription to compare \
                      prices by",
            },
            Allow {
                path: "crates/packager/src/shipping/outputs.rs",
                item: Some("const STANDALONE_FOLDER"),
                why: "names the folder on disk the packager puts the single-player game in, \
                      which no running game reads",
            },
            Allow {
                path: "crates/script/src/instance/instance_methods.rs",
                item: Some("const METHODS"),
                why: "names `RunService:IsRunMode`, a method scripts call, which asks about a \
                      test in an editor",
            },
            Allow {
                path: "crates/script/src/instance/instance_methods.rs",
                item: Some("fn register"),
                why: "answers `RunService:IsRunMode`, which is false in every tier",
            },
        ],
    },
    Rule {
        id: "process-switch",
        finds: |token| {
            token.kind == Kind::Ident
                && PROCESS_SWITCHES.contains(&token.text.to_ascii_lowercase().as_str())
        },
        why: "a bare yes or no about this process being the server, the client, local or \
              online is a tier check in disguise: in single player one process is both sides",
        instead: "ask the object you hold (a `GameServer` is the server; a script runtime knows \
                  its own side, which is how `RunService:IsServer()` answers), and name a \
                  predicate after what it tests, as `is_server_source` and `is_client_script` do",
        allow: &[
            Allow {
                path: "crates/http/src/client.rs",
                item: Some("fn on_this_machine"),
                why: "asks whether a coordinator's address is on this machine, which decides \
                      whether plain HTTP may be spoken to it, not which tier this is",
            },
            Allow {
                path: "crates/admin/src/address.rs",
                item: Some("fn of_this_machine"),
                why: "asks whether an address is this machine's own, which decides whether the \
                      admin panel may speak plain HTTP there and whether a proxy's word is \
                      believed",
            },
            Allow {
                path: "crates/server/src/coordinator/agents.rs",
                item: Some("fn whereabouts"),
                why: "asks whether a proxy on this machine speaks for an agent, which decides \
                      whether its word of where the agent is can be believed",
            },
        ],
    },
    Rule {
        id: "downcast",
        finds: |token| token.kind == Kind::Ident && DOWNCASTS.contains(&token.text),
        why: "downcasting can turn a role trait object back into its implementation, which is \
              asking which tier this is",
        instead: "add what you need to the role's trait. A downcast of something that is not a \
                  role goes in this rule's allow-list, with the reason",
        allow: &[
            Allow {
                path: "crates/core/src/value/mod.rs",
                item: None,
                why: "reads the value of any type kept in an `OtherValue`, not a role",
            },
            Allow {
                path: "crates/editor/src/built_in/build.rs",
                item: Some("fn run"),
                why: "takes up what an editor's tool holds while the pointer is down, not a role",
            },
            Allow {
                path: "crates/editor/src/built_in/select.rs",
                item: Some("fn carry"),
                why: "takes up what an editor's tool holds while the pointer is down, not a role",
            },
            Allow {
                path: "crates/editor/src/built_in/select.rs",
                item: Some("fn draw_box"),
                why: "takes up what an editor's tool holds while the pointer is down, not a role",
            },
            Allow {
                path: "crates/script/src/characters/describe.rs",
                item: Some("fn emote_table"),
                why: "reads the list of emotes a signal carries in a `Value::Other`, not a role",
            },
            Allow {
                path: "crates/web/src/client.rs",
                item: Some("fn from_io"),
                why: "reads the error inside an I/O error, not a role",
            },
            Allow {
                path: "crates/place/src/lib.rs",
                item: None,
                why: "reads the message of a caught panic, not a role",
            },
            Allow {
                path: "crates/core/src/tree/datamodel.rs",
                item: None,
                why: "gives back what a crate keeps with an instance, by its type, not a role",
            },
            Allow {
                path: "crates/script/src/remote/carry.rs",
                item: Some("fn expand"),
                why: "reads the arguments of a remote kept in a `Value::Other`, not a role",
            },
            Allow {
                path: "crates/render/src/device/later.rs",
                item: Some("fn done"),
                why: "reads the message of a caught panic of a pipeline's work, not a role",
            },
            Allow {
                path: "crates/render/src/device/threaded.rs",
                item: Some("fn words_of"),
                why: "reads the message of the drawing thread's caught panic, not a role",
            },
            Allow {
                path: "crates/server/src/game/host.rs",
                item: Some("fn ended"),
                why: "reads the message of a game server thread's panic, not a role",
            },
            Allow {
                path: "crates/http/src/client.rs",
                item: Some("fn send_failed"),
                why: "reads the TLS error inside an I/O error, to say why a server was refused",
            },
            Allow {
                path: "crates/websocket/src/client.rs",
                item: Some("fn refusal"),
                why: "reads the TLS error inside an I/O error, to say why a server was refused",
            },
            Allow {
                path: "crates/quic/src/listener.rs",
                item: Some("fn handshake"),
                why: "reads the protocol name from quinn's handshake data, not a role",
            },
            Allow {
                path: "crates/script/src/playback/animation/curves.rs",
                item: Some("fn kept"),
                why: "gives back the keys last read of a curve, by their type, not a role",
            },
        ],
    },
    Rule {
        id: "env-read",
        finds: |token| {
            token.kind == Kind::Ident
                && ["var", "var_os", "vars", "vars_os"].contains(&token.text)
                && (token.before.trim_end().ends_with("env::") || token.before.contains("env::{"))
        },
        why: "an environment variable is a switch from outside the program that code after \
              startup could read to tell one deployment from another",
        instead: "read it at startup and hand the value in",
        allow: &[
            Allow {
                path: "crates/store/src/lib.rs",
                item: Some("fn save_folder"),
                why: "finds the user's application data folder, the default save folder",
            },
            Allow {
                path: "crates/download/src/cache.rs",
                item: Some("fn of_user"),
                why: "finds the user's cache folder, for the packager's downloads, which no \
                      running game makes",
            },
            Allow {
                path: "crates/native/src/trust.rs",
                item: Some("fn settings_folder"),
                why: "the user's own settings folder, where the editor's preferences and the folders \
                      that are trusted are kept",
            },
            Allow {
                path: "crates/download/src/keys.rs",
                item: Some("fn config_folder"),
                why: "finds the user's configuration folder, for the wizard's API keys and notes, which no \
                      running game reads",
            },
            Allow {
                path: "crates/cli/src/project.rs",
                item: Some("fn give_secrets"),
                why: "takes a payment provider's secret for a build, as the project file may not \
                      hold it; no running game reads it",
            },
            Allow {
                path: "crates/cli/src/assets/upload.rs",
                item: Some("fn keys"),
                why: "takes the developer's API key for an upload of assets, which is given no other \
                      way without a window",
            },
            Allow {
                path: "crates/cli/src/upload.rs",
                item: Some("fn key"),
                why: "takes the developer's key to Google Play for an upload, as the project file \
                      may not hold it; no running game holds the command",
            },
            Allow {
                path: "crates/packager/src/asset_refs/videos.rs",
                item: Some("fn ready"),
                why: "finds the developer's own `ffmpeg` on the PATH, for the packager, which no \
                      running game holds",
            },
            Allow {
                path: "crates/script/build.rs",
                item: None,
                why: "asks Cargo what it builds for and with which flags, on the machine that \
                      builds, which no running game is",
            },
        ],
    },
];

/// The role implementations, and the starts of the names of those to come. The crates
/// that define them are allowed to name them.
const CONCRETE_ROLES: &[&str] = &[
    "InProcessCoordinator",
    "InProcessLauncher",
    "MemoryDataStore",
    "SqliteDataStore",
    "LocalIdentity",
    "GuestIdentity",
    "AccountIdentity",
    "DeskLink",
    "MemoryUserRecords",
    "LoopbackNetwork",
    "LoopbackConnector",
    "LoopbackListener",
    "LoopbackConnection",
];
const CONCRETE_PREFIXES: &[&str] = &[
    "InProcess",
    "Loopback",
    "Sqlite",
    "Quic",
    "Https",
    "WebTransport",
    "Postgres",
    "Redis",
];

/// Runs of words that name a tier or a way of deploying. A name is split into words at
/// underscores, hyphens and changes of case, so `SinglePlayer`, `single_player`,
/// `SINGLE_PLAYER` and `single-player` are all `single player`.
const TIER_WORDS: &[&[&str]] = &[
    &["tier"],
    &["tiers"],
    &["singleplayer"],
    &["single", "player"],
    &["multiplayer"],
    &["multi", "player"],
    &["dedicated"],
    &["listen", "server"],
    &["one", "machine"],
    &["many", "machines"],
    &["multi", "machine"],
    &["is", "platform"],
    &["on", "platform"],
    &["platform", "hosted"],
    &["platform", "mode"],
    &["offline", "mode"],
    &["online", "mode"],
    &["local", "mode"],
    &["host", "mode"],
    &["server", "mode"],
    &["client", "mode"],
    &["network", "mode"],
    &["run", "mode"],
    &["solo", "mode"],
];

/// Bare process-wide switches, compared without case.
const PROCESS_SWITCHES: &[&str] = &[
    "is_server",
    "is_client",
    "is_host",
    "is_hosted",
    "is_local",
    "is_remote",
    "is_offline",
    "is_online",
    "is_standalone",
    "is_networked",
    "is_loopback",
    "is_in_process",
];

const DOWNCASTS: &[&str] = &[
    "downcast",
    "downcast_ref",
    "downcast_mut",
    "downcast_rc",
    "downcast_arc",
    "as_any",
    "as_any_mut",
    "into_any",
    "type_id",
    "TypeId",
];

fn is_concrete_role(name: &str) -> bool {
    CONCRETE_ROLES.contains(&name)
        || CONCRETE_PREFIXES.iter().any(|prefix| {
            name.strip_prefix(prefix)
                .is_some_and(|rest| rest.chars().next().is_none_or(char::is_uppercase))
        })
}

fn names_a_tier(name: &str) -> bool {
    let words = words(name);
    TIER_WORDS.iter().any(|run| {
        words
            .windows(run.len())
            .any(|window| window.iter().zip(run.iter()).all(|(a, b)| a == b))
    })
}

/// The words of a name, lowercase.
fn words(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut word = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            continue;
        }
        if c.is_uppercase() && !word.is_empty() {
            let previous = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if previous.is_lowercase()
                || previous.is_ascii_digit()
                || (previous.is_uppercase() && next_lower)
            {
                words.push(std::mem::take(&mut word));
            }
        }
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

// ---- Reading a Rust source ----

/// A Rust source with its comments and literals blanked to spaces, byte for byte, so
/// positions and lines stay those of the source; and its string literals' contents,
/// each with the position it starts at.
struct Lexed {
    code: String,
    strings: Vec<(usize, String)>,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// From just inside an opening quote: where the content ends and where the literal
/// ends.
fn quoted_end(b: &[u8], mut i: usize) -> (usize, usize) {
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return (i, i + 1),
            _ => i += 1,
        }
    }
    (b.len(), b.len())
}

/// A string literal with a prefix (`b"`, `r"`, `r#"`, `br"`, `c"`, `cr"`) at `i`: where
/// its content starts and ends, and where it ends.
fn prefixed_string(b: &[u8], i: usize) -> Option<(usize, usize, usize)> {
    let mut j = i;
    if b[j] == b'b' || b[j] == b'c' {
        j += 1;
    }
    let raw = b.get(j) == Some(&b'r');
    if raw {
        j += 1;
    }
    if j == i {
        return None;
    }
    if !raw {
        if b.get(j) != Some(&b'"') {
            return None;
        }
        let (content_end, end) = quoted_end(b, j + 1);
        return Some((j + 1, content_end, end));
    }
    let hashes = b[j..].iter().take_while(|&&c| c == b'#').count();
    j += hashes;
    if b.get(j) != Some(&b'"') {
        return None;
    }
    let start = j + 1;
    let mut k = start;
    while k < b.len() {
        if b[k] == b'"'
            && b[k + 1..]
                .iter()
                .take(hashes)
                .filter(|&&c| c == b'#')
                .count()
                == hashes
        {
            return Some((start, k, k + 1 + hashes));
        }
        k += 1;
    }
    Some((start, b.len(), b.len()))
}

/// A character literal at `i`, or `None` for a lifetime: where it ends.
fn char_end(src: &str, i: usize) -> Option<usize> {
    let b = src.as_bytes();
    if b.get(i + 1) == Some(&b'\\') {
        let mut j = i + 3;
        while j < b.len() && b[j] != b'\'' && b[j] != b'\n' {
            j += 1;
        }
        return (b.get(j) == Some(&b'\'')).then_some(j + 1);
    }
    let c = src.get(i + 1..)?.chars().next()?;
    if c == '\'' || c == '\n' {
        return None;
    }
    let k = i + 1 + c.len_utf8();
    (b.get(k) == Some(&b'\'')).then_some(k + 1)
}

fn lex(src: &str) -> Lexed {
    let b = src.as_bytes();
    let n = b.len();
    let mut code = b.to_vec();
    let mut strings = Vec::new();
    let blank = |code: &mut Vec<u8>, from: usize, to: usize| {
        for c in &mut code[from..to.min(n)] {
            if *c != b'\n' {
                *c = b' ';
            }
        }
    };
    let mut i = 0;
    while i < n {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = b[i..].iter().position(|&x| x == b'\n').map_or(n, |p| i + p);
            blank(&mut code, i, end);
            i = end;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            let mut j = i;
            while j < n {
                if b[j] == b'/' && b.get(j + 1) == Some(&b'*') {
                    depth += 1;
                    j += 2;
                } else if b[j] == b'*' && b.get(j + 1) == Some(&b'/') {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            blank(&mut code, i, j);
            i = j.min(n);
        } else if c == b'"' {
            let (content_end, end) = quoted_end(b, i + 1);
            strings.push((i, src[i + 1..content_end].to_owned()));
            blank(&mut code, i, end);
            i = end;
        } else if c == b'\'' {
            match char_end(src, i) {
                Some(end) => {
                    blank(&mut code, i, end);
                    i = end;
                }
                None => i += 1,
            }
        } else if is_ident_start(c) && (i == 0 || !is_ident_byte(b[i - 1])) {
            if let Some((start, content_end, end)) = prefixed_string(b, i) {
                strings.push((i, src[start..content_end].to_owned()));
                blank(&mut code, i, end);
                i = end;
            } else {
                while i < n && is_ident_byte(b[i]) {
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    let code = String::from_utf8(code).expect("blanking keeps the source UTF-8");
    Lexed { code, strings }
}

/// The identifiers of blanked code, each with its position.
fn idents(code: &str) -> Vec<(usize, &str)> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if is_ident_start(b[i]) {
            let start = i;
            while i < b.len() && is_ident_byte(b[i]) {
                i += 1;
            }
            out.push((start, &code[start..i]));
        } else if b[i].is_ascii_digit() {
            while i < b.len() && is_ident_byte(b[i]) {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Just past the `}` that closes the `{` at `open`.
fn close_of(b: &[u8], open: usize) -> usize {
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    b.len()
}

/// Where the item that starts at or after `i` ends: just past its `;` or its body's
/// closing `}`, and whether it had a body.
fn item_end(b: &[u8], mut i: usize) -> (usize, bool) {
    let mut depth = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' if depth == 0 => return (i + 1, false),
            b'{' if depth == 0 => return (close_of(b, i), true),
            _ => {}
        }
        i += 1;
    }
    (b.len(), false)
}

/// Just past the `]` of an attribute that starts at `i`, if one does.
fn attribute_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    if b.get(j) == Some(&b'!') {
        j += 1;
    }
    while b.get(j).is_some_and(u8::is_ascii_whitespace) {
        j += 1;
    }
    if b.get(j) != Some(&b'[') {
        return None;
    }
    let mut depth = 0;
    for (k, &c) in b.iter().enumerate().skip(j) {
        match c {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where each item `keyword name` (as `fn run`) of blanked code starts and ends.
fn item_regions(code: &str, item: &str) -> Vec<(usize, usize)> {
    let mut parts = item.split_whitespace();
    let (keyword, name) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    idents(code)
        .windows(2)
        .filter(|pair| pair[0].1 == keyword && pair[1].1 == name)
        .map(|pair| {
            (
                pair[0].0,
                item_end(code.as_bytes(), pair[1].0 + name.len()).0,
            )
        })
        .collect()
}

/// A Rust source as the rules see it.
struct Parsed {
    lexed: Lexed,
    /// The parts `#[cfg(test)]` leaves out of a build.
    test_regions: Vec<(usize, usize)>,
    /// `#![cfg(test)]`: the whole file is test code.
    all_test: bool,
    /// The modules it declares with `mod name;`, and whether each is test code.
    children: Vec<(String, bool)>,
}

fn parse(src: &str) -> Parsed {
    let lexed = lex(src);
    let code = lexed.code.as_str();
    let b = code.as_bytes();
    let mut test_regions = Vec::new();
    let mut all_test = false;
    let mut i = 0;
    while i < b.len() {
        let Some(end) = (b[i] == b'#').then(|| attribute_end(b, i)).flatten() else {
            i += 1;
            continue;
        };
        let compact: String = code[i..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if compact == "#![cfg(test)]" {
            all_test = true;
        } else if compact == "#[cfg(test)]" {
            let mut j = end;
            loop {
                while b.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
                match (b.get(j) == Some(&b'#'))
                    .then(|| attribute_end(b, j))
                    .flatten()
                {
                    Some(next) => j = next,
                    None => break,
                }
            }
            let (item_end, _) = item_end(b, j);
            test_regions.push((i, item_end));
            i = item_end;
            continue;
        }
        i = end;
    }
    let in_test = |pos: usize| test_regions.iter().any(|&(s, e)| s <= pos && pos < e);
    let mut children = Vec::new();
    for pair in idents(code).windows(2) {
        let after = pair[1].0 + pair[1].1.len();
        let declares = code[after..].trim_start().starts_with(';');
        if pair[0].1 == "mod" && declares {
            children.push((pair[1].1.to_owned(), in_test(pair[0].0)));
        }
    }
    Parsed {
        lexed,
        test_regions,
        all_test,
        children,
    }
}

// ---- Checking ----

struct Finding {
    path: String,
    line: usize,
    text: String,
    rule: &'static Rule,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: `{}` breaks rule `{}`: {}.\n    Instead: {}.",
            self.path, self.line, self.text, self.rule.id, self.rule.why, self.rule.instead
        )
    }
}

fn line_of(text: &str, pos: usize) -> usize {
    text.as_bytes()[..pos]
        .iter()
        .filter(|&&c| c == b'\n')
        .count()
        + 1
}

fn allowed(rule: &Rule, path: &str, code: &str, pos: usize) -> bool {
    STARTUP.iter().chain(rule.allow).any(|allow| {
        let file = match allow.path.strip_suffix('/') {
            Some(folder) => path.starts_with(folder) && path[folder.len()..].starts_with('/'),
            None => path == allow.path,
        };
        file && allow.item.is_none_or(|item| {
            item_regions(code, item)
                .iter()
                .any(|&(s, e)| s <= pos && pos < e)
        })
    })
}

fn check_tokens<'a>(
    path: &str,
    code: &str,
    tokens: impl Iterator<Item = (usize, Token<'a>)>,
    findings: &mut Vec<Finding>,
) {
    for (pos, token) in tokens {
        for rule in RULES {
            if (rule.finds)(&token) && !allowed(rule, path, code, pos) {
                findings.push(Finding {
                    path: path.to_owned(),
                    line: line_of(code, pos),
                    text: token.text.to_owned(),
                    rule,
                });
            }
        }
    }
}

fn check_rust(path: &str, parsed: &Parsed, findings: &mut Vec<Finding>) {
    if parsed.all_test {
        return;
    }
    let code = parsed.lexed.code.as_str();
    let in_test = |pos: usize| {
        parsed
            .test_regions
            .iter()
            .any(|&(s, e)| s <= pos && pos < e)
    };
    let before = |pos: usize| {
        let start = code[..pos].rfind('\n').map_or(0, |p| p + 1);
        &code[start..pos]
    };
    let idents = idents(code).into_iter().map(|(pos, text)| {
        let token = Token {
            kind: Kind::Ident,
            text,
            before: before(pos),
        };
        (pos, token)
    });
    let names = parsed
        .lexed
        .strings
        .iter()
        .filter(|(_, text)| !text.is_empty() && !text.chars().any(char::is_whitespace))
        .map(|(pos, text)| {
            let token = Token {
                kind: Kind::Name,
                text,
                before: before(*pos),
            };
            (*pos, token)
        });
    let tokens = idents.chain(names).filter(|(pos, _)| !in_test(*pos));
    check_tokens(path, code, tokens, findings);
}

/// A manifest: its features' names and every string in it with no space.
fn check_manifest(path: &str, text: &str, findings: &mut Vec<Finding>) {
    let mut section = "";
    let mut offset = 0;
    let mut tokens = Vec::new();
    for line in text.split_inclusive('\n') {
        let body = line.trim();
        if body.starts_with('[') {
            section = body;
        } else if section == "[features]" && !body.starts_with('#') {
            if let Some((key, _)) = body.split_once('=') {
                let key = key.trim().trim_matches('"');
                let pos = offset + line.find(key).unwrap_or(0);
                tokens.push((pos, key));
            }
        }
        let mut rest = line;
        let mut at = offset;
        while let Some(open) = rest.find('"') {
            let Some(close) = rest[open + 1..].find('"') else {
                break;
            };
            let string = &rest[open + 1..open + 1 + close];
            if !string.is_empty() && !string.chars().any(char::is_whitespace) {
                tokens.push((at + open + 1, string));
            }
            at += open + close + 2;
            rest = &rest[open + close + 2..];
        }
        offset += line.len();
    }
    let tokens = tokens.into_iter().map(|(pos, text)| {
        let token = Token {
            kind: Kind::Name,
            text,
            before: "",
        };
        (pos, token)
    });
    check_tokens(path, text, tokens, findings);
}

/// The files a module `name` declared in `parent` may be.
fn child_paths(parent: &str, name: &str) -> [String; 2] {
    let (dir, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    let dir = if matches!(file, "main.rs" | "lib.rs" | "mod.rs") {
        dir.to_owned()
    } else {
        format!("{dir}/{}", file.trim_end_matches(".rs"))
    };
    [format!("{dir}/{name}.rs"), format!("{dir}/{name}/mod.rs")]
}

/// Checks a set of files, each a path from the workspace's root with `/` between its
/// parts and its text. A file only test code reaches is skipped.
fn check_files(files: &[(String, String)]) -> Vec<Finding> {
    let parsed: Vec<(&str, Option<Parsed>)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), path.ends_with(".rs").then(|| parse(text))))
        .collect();
    let mut skipped: Vec<String> = Vec::new();
    loop {
        let before = skipped.len();
        for (path, parsed) in &parsed {
            let Some(parsed) = parsed else { continue };
            let parent_skipped = parsed.all_test || skipped.iter().any(|s| s == path);
            for (name, test) in &parsed.children {
                if *test || parent_skipped {
                    for child in child_paths(path, name) {
                        if !skipped.contains(&child) {
                            skipped.push(child);
                        }
                    }
                }
            }
        }
        if skipped.len() == before {
            break;
        }
    }
    let mut findings = Vec::new();
    for ((path, text), (_, parsed)) in files.iter().zip(&parsed) {
        match parsed {
            Some(_) if skipped.contains(path) => {}
            Some(parsed) => check_rust(path, parsed, &mut findings),
            None => check_manifest(path, text, &mut findings),
        }
    }
    findings.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    findings
}

fn report(findings: &[Finding]) -> String {
    let mut out = format!(
        "{} place(s) outside startup could tell which tier they run in \
         (design rule 6; see core-design.md, \"The tier check guard\"):\n",
        findings.len()
    );
    for finding in findings {
        out.push_str(&format!("{finding}\n"));
    }
    out.push_str(
        "If the code really is startup, or is no tier check at all, add it to an allow-list \
         in crates/dev/tests/tier_guard.rs with the reason.",
    );
    out
}

// ---- The workspace ----

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn add_file(root: &Path, path: &Path, files: &mut Vec<(String, String)>) {
    let relative = path.strip_prefix(root).expect("under the root");
    let name = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {name}: {e}"));
    files.push((name, text));
}

fn add_sources(root: &Path, dir: &Path, files: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.expect("a folder entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            add_sources(root, &path, files);
        } else if path.extension().is_some_and(|e| e == "rs") {
            add_file(root, &path, files);
        }
    }
}

/// The workspace's manifests, build scripts and `src` folders. `tests`, `benches`,
/// and `examples` are left out.
fn workspace_files() -> Vec<(String, String)> {
    let root = root();
    let mut files = Vec::new();
    add_file(root, &root.join("Cargo.toml"), &mut files);
    let mut crates: Vec<_> = fs::read_dir(root.join("crates"))
        .expect("the crates folder")
        .map(|entry| entry.expect("a folder entry").path())
        .filter(|path| path.join("Cargo.toml").is_file())
        .collect();
    crates.sort();
    for krate in crates {
        add_file(root, &krate.join("Cargo.toml"), &mut files);
        if krate.join("build.rs").is_file() {
            add_file(root, &krate.join("build.rs"), &mut files);
        }
        if krate.join("src").is_dir() {
            add_sources(root, &krate.join("src"), &mut files);
        }
    }
    files
}

#[test]
fn no_tier_checks_outside_startup() {
    let files = workspace_files();
    assert!(
        files
            .iter()
            .any(|(path, _)| path == "crates/player/src/session/roles.rs"),
        "the guard found no startup wiring to check against"
    );
    // The game server, the server executable, the client and the browser client are
    // scanned as the player is.
    for path in [
        "crates/server/src/game/server.rs",
        "crates/server/src/game/host.rs",
        "crates/simulation/src/lib.rs",
        "crates/simulation/src/pace.rs",
        "crates/client/src/lib.rs",
        "crates/view/src/world.rs",
        "crates/browser/src/lib.rs",
        "crates/server/src/main.rs",
        "crates/server/src/commands/place.rs",
        "crates/server/src/commands/run.rs",
        "crates/server/src/launcher/child.rs",
        "crates/server/src/coordinator/face.rs",
        "crates/server/src/coordinator/hearing.rs",
        "crates/http/src/client.rs",
    ] {
        assert!(
            files.iter().any(|(file, _)| file == path),
            "the guard does not read `{path}`"
        );
    }
    let findings = check_files(&files);
    assert!(findings.is_empty(), "{}", report(&findings));
}

/// An allowance for a file or item that is gone would quietly allow its next user.
#[test]
fn every_allowance_names_code_that_exists() {
    let files = workspace_files();
    let allows = STARTUP
        .iter()
        .chain(RULES.iter().flat_map(|rule| rule.allow));
    for allow in allows {
        match allow.path.strip_suffix('/') {
            Some(folder) => assert!(
                files
                    .iter()
                    .any(|(path, _)| path.starts_with(&format!("{folder}/"))),
                "allowed folder `{}` ({}) has no files",
                allow.path,
                allow.why
            ),
            None => {
                let (_, text) = files
                    .iter()
                    .find(|(path, _)| path == allow.path)
                    .unwrap_or_else(|| panic!("allowed file `{}` is gone", allow.path));
                if let Some(item) = allow.item {
                    let regions = item_regions(&lex(text).code, item);
                    assert_eq!(
                        regions.len(),
                        1,
                        "allowed item `{item}` in `{}` ({}) must be there exactly once",
                        allow.path,
                        allow.why
                    );
                }
            }
        }
    }
}

// ---- The checker's own tests ----

const PLAIN: &str = "crates/scene/src/lib.rs";

/// The rule and line of each finding in one file.
fn found(path: &str, source: &str) -> Vec<(&'static str, usize)> {
    check_files(&[(path.to_owned(), source.to_owned())])
        .iter()
        .map(|finding| (finding.rule.id, finding.line))
        .collect()
}

#[test]
fn concrete_roles_are_found_outside_their_crates_and_startup() {
    let source = "use placewright_roles::InProcessCoordinator;\n\
                  fn f(n: &placewright_transport::LoopbackNetwork) {}\n\
                  struct S { q: QuicConnector }\n";
    assert_eq!(
        found(PLAIN, source),
        [
            ("concrete-role", 1),
            ("concrete-role", 2),
            ("concrete-role", 3)
        ]
    );
    assert!(found("crates/roles/src/coordinator/mod.rs", source).is_empty());
    assert!(found("crates/player/src/session/roles.rs", source).is_empty());
    // Traits and names that merely start alike are fine.
    assert!(found(
        PLAIN,
        "fn f(c: &dyn Coordinator, d: &dyn DataStore, l: Loopbacks) {}"
    )
    .is_empty());
}

#[test]
fn the_server_executable_is_startup_only_in_its_wiring() {
    let source =
        "fn f() { let d = SqliteDataStore::open_in(p); let n = LoopbackNetwork::new(); }\n";
    assert!(found("crates/server/src/commands/place.rs", source).is_empty());
    assert_eq!(
        found("crates/server/src/game/server.rs", source),
        [("concrete-role", 1), ("concrete-role", 1)]
    );
    assert_eq!(
        found("crates/server/src/game/host.rs", source),
        [("concrete-role", 1), ("concrete-role", 1)]
    );
    // Only `fn main` of its `main.rs` is startup.
    let main = "fn main() { QuicListener::bind(); }\nfn other() { QuicListener::bind(); }\n";
    assert_eq!(
        found("crates/server/src/main.rs", main),
        [("concrete-role", 2)]
    );
}

#[test]
fn startup_items_are_allowed_and_nothing_else_in_their_file() {
    let source = "fn run() {\n    let roles = Roles::single_player();\n}\n\
                  fn frame() {\n    let roles = Roles::single_player();\n}\n";
    assert_eq!(
        found("crates/player/src/startup/run.rs", source),
        [("tier-name", 5)]
    );
}

#[test]
fn tier_names_are_found_in_any_spelling() {
    for name in [
        "SinglePlayer",
        "single_player",
        "is_single_player",
        "SINGLE_PLAYER",
        "Tier",
        "current_tier",
        "multiplayer_enabled",
        "DedicatedServer",
        "OneMachine",
        "is_platform",
        "OfflineMode",
        "host_mode",
    ] {
        let source = format!("fn f() {{ let x = {name}; }}");
        assert_eq!(found(PLAIN, &source), [("tier-name", 1)], "{name}");
    }
    // Roles and Roblox's own names are not tiers.
    let fine = "fn f(s: GameServer, c: Client, p: LocalPlayer) { PlatformStand; Players; \
                is_server_source(); is_client_script(); multiplier; tiered_cache_line; }";
    assert!(found(PLAIN, fine).is_empty(), "{:?}", found(PLAIN, fine));
}

#[test]
fn process_switches_are_found() {
    let source = "fn is_server() -> bool { true }\nconst IS_CLIENT: bool = false;\nis_local();\n";
    assert_eq!(
        found(PLAIN, source),
        [
            ("process-switch", 1),
            ("process-switch", 2),
            ("process-switch", 3)
        ]
    );
}

#[test]
fn downcasts_are_found_unless_allowed() {
    let source = "fn f(c: &dyn Coordinator) { c.as_any().downcast_ref::<X>(); }";
    assert_eq!(found(PLAIN, source), [("downcast", 1), ("downcast", 1)]);
    let panic = "fn f(p: Box<dyn Any>) { p.downcast_ref::<String>(); }";
    assert!(found("crates/place/src/lib.rs", panic).is_empty());
}

#[test]
fn environment_reads_are_found() {
    let source = "fn f() { std::env::var(\"X\"); }\nuse std::env::{args, var_os};\nfn g() { let var = 1; std::env::args(); }\n";
    assert_eq!(found(PLAIN, source), [("env-read", 1), ("env-read", 2)]);
}

#[test]
fn names_in_strings_are_found_and_prose_is_not() {
    let source = "fn f() {\n\
                  if cfg!(feature = \"multiplayer\") {}\n\
                  let flag = \"--single-player\";\n\
                  let var = r#\"PLACEWRIGHT_TIER\"#;\n\
                  let text = \"plays as a single player would\";\n\
                  // A tier is a wiring: single player, one machine, many machines.\n\
                  /* the dedicated /* nested */ server */\n\
                  }\n\
                  /// Works the same in every tier.\n\
                  fn g() {}\n";
    assert_eq!(
        found(PLAIN, source),
        [("tier-name", 2), ("tier-name", 3), ("tier-name", 4)]
    );
}

#[test]
fn literals_do_not_confuse_the_scan() {
    // A quote in a character literal, a lifetime and an escaped quote in a string do
    // not hide the name on line 3 or make one of the string.
    let source = "fn f<'a>(x: &'a str) -> char { let q = '\"'; let e = \"\\\" Tier\"; q }\n\
                  fn g() { let b = b'\\''; }\n\
                  fn h() { SinglePlayer; }\n";
    assert_eq!(found(PLAIN, source), [("tier-name", 3)]);
}

#[test]
fn test_code_is_not_scanned() {
    let source = "#[cfg(test)]\nmod tests {\n    use super::*;\n    fn f() { InProcessCoordinator::new(); }\n}\n\
                  #[cfg(test)]\n#[allow(dead_code)]\nfn helper() -> [u8; 2] { SinglePlayer }\n\
                  fn real() { SinglePlayer }\n";
    assert_eq!(found(PLAIN, source), [("tier-name", 9)]);
    assert!(found(PLAIN, "#![cfg(test)]\nfn f() { SinglePlayer }").is_empty());
}

#[test]
fn files_only_tests_reach_are_skipped() {
    let files = [
        (
            "crates/x/src/main.rs".to_owned(),
            "#[cfg(test)]\nmod tests;\nmod real;\n".to_owned(),
        ),
        (
            "crates/x/src/tests.rs".to_owned(),
            "mod deeper;\nfn f() { Tier }".to_owned(),
        ),
        (
            "crates/x/src/tests/deeper.rs".to_owned(),
            "fn f() { Tier }".to_owned(),
        ),
        (
            "crates/x/src/real.rs".to_owned(),
            "fn f() { Tier }".to_owned(),
        ),
    ];
    let findings = check_files(&files);
    let paths: Vec<&str> = findings.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["crates/x/src/real.rs"]);
}

#[test]
fn manifest_features_are_found() {
    let manifest =
        "[package]\nname = \"placewright-x\"\ndescription = \"For one player or many\"\n\n\
                    [features]\nsingle-player = []\nconformance = []\n\n\
                    [dependencies]\ny = { version = \"1\", features = [\"dedicated\"] }\n";
    assert_eq!(
        found("crates/x/Cargo.toml", manifest),
        [("tier-name", 6), ("tier-name", 10)]
    );
}

#[test]
fn a_finding_says_where_what_and_what_instead() {
    let findings = check_files(&[(PLAIN.to_owned(), "\n\nfn f() { MultiPlayer }".to_owned())]);
    let text = report(&findings);
    assert!(text.contains("crates/scene/src/lib.rs:3: `MultiPlayer` breaks rule `tier-name`"));
    assert!(text.contains("Instead: call a role interface"));
}

#[test]
fn every_rule_is_tested() {
    let tested = [
        "concrete-role",
        "tier-name",
        "process-switch",
        "downcast",
        "env-read",
    ];
    for rule in RULES {
        assert!(
            tested.contains(&rule.id),
            "rule `{}` has no self-test",
            rule.id
        );
    }
}
