//! Which commands a message is for, and the commands a place has by default.

use placewright_core::{DataModel, InstanceId};

use crate::tree::{commands, is, text};

/// The default commands: the name, the two aliases without their stroke, and what each
/// does, as the help says it.
pub const DEFAULT: [(&str, &str, &str, &str); 9] = [
    ("RBXClearCommand", "clear", "cls", "clears the chat"),
    ("RBXConsoleCommand", "console", "", "opens the console"),
    ("RBXEmoteCommand", "emote", "e", "plays an emote"),
    ("RBXHelpCommand", "help", "?", "lists the commands"),
    ("RBXMuteCommand", "mute", "m", "hides what a player says"),
    ("RBXTeamCommand", "team", "t", "speaks to your team only"),
    (
        "RBXUnmuteCommand",
        "unmute",
        "um",
        "shows a muted player again",
    ),
    (
        "RBXVersionCommand",
        "version",
        "v",
        "tells the chat's version",
    ),
    (
        "RBXWhisperCommand",
        "whisper",
        "w",
        "speaks to one player only",
    ),
];

/// A command a message is for, and the alias of it that matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Matched {
    pub command: InstanceId,
    pub alias: String,
    pub delivers: bool,
}

/// Whether a message is for a command of an alias. `mode` is the number of the
/// `TextChatCommandMatchMode` item.
fn matches(message: &str, alias: &str, mode: u32) -> bool {
    let (message, alias) = (message.to_lowercase(), alias.to_lowercase());
    if alias.is_empty() || (mode != 0 && alias.len() < 2) {
        return false;
    }
    match mode {
        1 => message == alias,
        2 => message.match_indices(&*alias).any(|(at, _)| {
            let before = message[..at].chars().next_back();
            let after = message[at + alias.len()..].chars().next();
            before.is_none_or(char::is_whitespace)
                && after.is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation())
        }),
        _ => message
            .strip_prefix(&*alias)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' ')),
    }
}

/// Whether a command is for a channel: one in a channel is for that alone.
pub fn is_for(model: &DataModel, command: InstanceId, channel: InstanceId) -> bool {
    let mut at = model.parent(command).ok().flatten();
    while let Some(holder) = at {
        if is(model, holder, "TextChannel") {
            return holder == channel;
        }
        at = model.parent(holder).ok().flatten();
    }
    true
}

/// The commands a message in a channel is for. If any keeps the message to itself, only
/// those that do.
pub fn matching(model: &DataModel, channel: InstanceId, message: &str) -> Vec<Matched> {
    let mut found: Vec<Matched> = Vec::new();
    for command in commands(model) {
        let read = model.read(command);
        if !read.flag("Enabled", true) || !is_for(model, command, channel) {
            continue;
        }
        let mode = read.item("MatchMode", 0);
        let aliases = ["PrimaryAlias", "SecondaryAlias"].map(|name| text(model, command, name));
        let alias = aliases
            .into_iter()
            .find(|alias| matches(message, alias, mode));
        if let Some(alias) = alias {
            found.push(Matched {
                command,
                alias,
                delivers: read.flag("DeliverMessage", false),
            });
        }
    }
    if found.iter().any(|one| !one.delivers) {
        found.retain(|one| !one.delivers);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn a_message_is_for_a_command_by_its_way_of_matching() {
        for (message, alias, mode, is) in [
            ("/wave", "/wave", 0, true),
            ("/WAVE hi", "/wave", 0, true),
            ("/waves", "/wave", 0, false),
            ("Hi /wave", "/wave", 0, false),
            ("?", "?", 0, true),
            ("wave", "wave", 1, true),
            ("wave hi", "wave", 1, false),
            ("?", "?", 1, false),
            ("Hello wave!", "wave", 2, true),
            ("waves", "wave", 2, false),
            ("microwave", "wave", 2, false),
            ("anything", "", 0, false),
        ] {
            assert_eq!(matches(message, alias, mode), is, "{message} {alias}");
        }
    }
}
