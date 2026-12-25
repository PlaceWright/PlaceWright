//! Where the chat's instances are in the tree, and what players are called.

use placewright_core::{DataModel, InstanceId, Value};

pub const GENERAL: &str = "RBXGeneral";
pub const SYSTEM: &str = "RBXSystem";
pub const TEAM: &str = "RBXTeam";
pub const WHISPER: &str = "RBXWhisper:";

pub fn service(model: &DataModel) -> Option<InstanceId> {
    model.service("TextChatService")
}

/// Whether the place asks for the older chat.
pub fn is_older(model: &DataModel) -> bool {
    service(model).is_some_and(|service| model.read(service).item("ChatVersion", 1) == 0)
}

pub fn is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.is_a(id, class) == Ok(true)
}

/// What is under the service of a class, in order.
fn under(model: &DataModel, class: &str) -> Vec<InstanceId> {
    let all = service(model).and_then(|service| model.descendants(service).ok());
    let mut all = all.unwrap_or_default();
    all.retain(|id| is(model, *id, class));
    all
}

pub fn channels(model: &DataModel) -> Vec<InstanceId> {
    under(model, "TextChannel")
}

pub fn channel(model: &DataModel, name: &str) -> Option<InstanceId> {
    channels(model)
        .into_iter()
        .find(|channel| model.name(*channel).is_ok_and(|own| &*own == name))
}

pub fn commands(model: &DataModel) -> Vec<InstanceId> {
    under(model, "TextChatCommand")
}

/// The service's own child that says how a part of the chat looks.
pub fn config(model: &DataModel, class: &str) -> Option<InstanceId> {
    model
        .find_first_child_of_class(service(model)?, class)
        .ok()?
}

pub fn sources(model: &DataModel, channel: InstanceId) -> Vec<InstanceId> {
    let mut all = model.children(channel).unwrap_or_default();
    all.retain(|id| is(model, *id, "TextSource"));
    all
}

pub fn source(model: &DataModel, channel: InstanceId, user: i64) -> Option<InstanceId> {
    let all = sources(model, channel);
    all.into_iter().find(|id| user_of(model, *id) == user)
}

/// The `UserId` of a `Player` or a `TextSource`.
pub fn user_of(model: &DataModel, id: InstanceId) -> i64 {
    model.read(id).whole("UserId", 0)
}

pub fn players(model: &DataModel) -> Vec<InstanceId> {
    let all = model.service("Players").map(|all| model.children(all));
    let mut all = all.and_then(Result::ok).unwrap_or_default();
    all.retain(|id| is(model, *id, "Player"));
    all
}

pub fn player_with(model: &DataModel, user: i64) -> Option<InstanceId> {
    let all = players(model);
    all.into_iter().find(|id| user_of(model, *id) == user)
}

pub fn local_player(model: &DataModel) -> Option<InstanceId> {
    model
        .read(model.service("Players")?)
        .instance("LocalPlayer")
}

pub fn text(model: &DataModel, id: InstanceId, name: &str) -> String {
    model.read(id).text(name).unwrap_or_default().to_string()
}

/// What others see a player called.
pub fn shown_name(model: &DataModel, player: InstanceId) -> String {
    let shown = text(model, player, "DisplayName");
    if shown.is_empty() {
        model.name(player).unwrap_or_default().to_string()
    } else {
        shown
    }
}

/// The name of the channel of the team a player is on, if it is on one.
pub fn team_channel(model: &DataModel, player: InstanceId) -> Option<String> {
    let team = model.read(player).instance_of("Team", "Team")?;
    Some(channel_of_team(model, team))
}

/// The channel of a team is named for its colour.
pub fn channel_of_team(model: &DataModel, team: InstanceId) -> String {
    let brick = brick(model, team);
    let name = brick.map_or(String::new(), |brick| brick.to_string());
    format!("{TEAM}{name}")
}

fn brick(model: &DataModel, team: InstanceId) -> Option<rbx_types::BrickColor> {
    let Ok(Value::Other(color)) = model.get(team, "TeamColor") else {
        return None;
    };
    match placewright_classdata::other_variant(&color)? {
        rbx_types::Variant::BrickColor(brick) => Some(*brick),
        _ => None,
    }
}

/// The colour a player's name has in the window: its team's, or else one of a few that is
/// always its own.
pub fn name_color(model: &DataModel, player: Option<InstanceId>, user: i64) -> [u8; 3] {
    const COLORS: [[u8; 3]; 8] = [
        [255, 110, 110],
        [90, 170, 255],
        [70, 210, 130],
        [190, 130, 255],
        [255, 165, 70],
        [245, 215, 90],
        [255, 150, 205],
        [90, 215, 215],
    ];
    let team = player.and_then(|player| model.read(player).instance_of("Team", "Team"));
    if let Some(brick) = team.and_then(|team| brick(model, team)) {
        let color = placewright_classdata::brick_color_rgb(brick);
        return color.map(|n| (n * 255.0).round() as u8);
    }
    COLORS[user.rem_euclid(COLORS.len() as i64) as usize]
}

/// A text as rich text shows it letter for letter.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            letter if letter.is_control() => out.push(' '),
            letter => out.push(letter),
        }
    }
    out
}

/// Rich text in a colour.
pub fn tinted(text: &str, [r, g, b]: [u8; 3]) -> String {
    format!("<font color=\"#{r:02X}{g:02X}{b:02X}\">{text}</font>")
}
