//! A game whose developer left the chat or the list of players out: none of it is there,
//! no script brings it back, and what is left of the top bar closes up.

use placewright_pack::GameOptions;

use super::*;

const DT: f64 = 1.0 / 60.0;
const LIST: &str = "Players.Ada.PlayerGui.DefaultPlayerList";
const LIST_BUTTON: &str = "Players.Ada.PlayerGui.DefaultPlayerListButton.Button";
const CHAT_BUTTON: &str = "CoreGui.ChatButton.Button";

/// Asks for all that a developer may leave out, in every way a script has.
const ASKS: &str = r#"
local StarterGui = game:GetService("StarterGui")
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, false)
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, true)
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.Chat, true)
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.PlayerList, true)
StarterGui:SetCore("ChatActive", true)
StarterGui:SetCore("TopbarEnabled", true)
print("chat", StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.Chat), StarterGui:GetCore("ChatActive"))
print("list", StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.PlayerList))
print("health", StarterGui:GetCoreGuiEnabled(Enum.CoreGuiType.Health))
"#;

/// A joined player in a game with or without each, `taken` pixels of whose top bar are the
/// host's own button's.
fn play(chat: bool, player_list: bool, taken: f32) -> Pair {
    let door = Door {
        player_list,
        ..door()
    };
    let mut pair = Pair::behind(door, place(), |connection| Box::new(connection));
    pair.client.set_options(&GameOptions {
        chat,
        player_list,
        ..GameOptions::default()
    });
    pair.client.runtime.take_of_bar(taken);
    pair.client.runtime.set_viewport_size([1280.0, 720.0]);
    pair.join();
    // A page runs a frame before it starts the player's scripts.
    pair.client.frame(1, DT).unwrap();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    whole_frames(&mut pair, 20);
    pair
}

fn whole_frames(pair: &mut Pair, count: usize) {
    for _ in 0..count {
        pair.server.pump_steps(1);
        pair.client.frame(1, DT).unwrap();
    }
}

fn press(pair: &mut Pair, key: Key) {
    pair.client.runtime.push_input(InputEvent::KeyDown(key));
    pair.client.runtime.push_input(InputEvent::KeyUp(key));
    whole_frames(pair, 8);
}

fn is_there(pair: &Pair, path: &str) -> bool {
    find(&pair.client.runtime.model().borrow(), path).is_some()
}

/// How far from the left a button of the top bar is.
fn left_of(pair: &Pair, path: &str) -> f32 {
    let model = pair.client.runtime.model().borrow();
    let button = find(&model, path).unwrap_or_else(|| panic!("no {path}"));
    model.read(button).pair("AbsolutePosition").unwrap()[0]
}

fn asked(pair: &mut Pair) -> Vec<String> {
    pair.output.borrow_mut().clear();
    pair.client.runtime.run_source("asks", ASKS);
    whole_frames(pair, 8);
    pair.printed()
}

fn taken(pair: &Pair) -> f32 {
    pair.client.runtime.gui().taken_of_bar
}

#[test]
fn a_game_has_both_unless_its_developer_says_otherwise() {
    let mut pair = play(true, true, 64.0);
    assert_eq!(
        asked(&mut pair),
        ["chat true true", "list true", "health true"]
    );
    assert_eq!(left_of(&pair, CHAT_BUTTON), 64.0);
    assert_eq!(left_of(&pair, LIST_BUTTON), 116.0);
    assert_eq!(taken(&pair), 116.0);
    assert!(is_there(&pair, LIST));
    press(&mut pair, Key::Slash);
    assert!(pair.client.runtime.is_typing());
}

#[test]
fn a_game_without_a_chat_shows_nothing_of_it() {
    let mut pair = play(false, true, 64.0);
    assert_eq!(
        asked(&mut pair),
        ["chat false false", "list true", "health true"]
    );
    press(&mut pair, Key::Slash);
    assert!(!pair.client.runtime.is_typing());
    // What scripts say goes to scripts, and to no window and no bubble.
    pair.output.borrow_mut().clear();
    pair.client.runtime.run_source(
        "says",
        r#"local Chat = game:GetService("TextChatService")
        Chat.MessageReceived:Connect(function(message) print("heard", message.Text) end)
        Chat.BubbleDisplayed:Connect(function() print("a bubble") end)
        Chat.OnBubbleAdded = function() print("a bubble added") end
        Chat.OnChatWindowAdded = function() print("a line added") end
        local character = game.Players.LocalPlayer.Character
        Chat:DisplayBubble(character, "over me")
        local sent = Chat.TextChannels.RBXGeneral:SendAsync("hello")
        print("sent", sent.Status.Name)"#,
    );
    whole_frames(&mut pair, 10);
    let mut printed = pair.printed();
    printed.sort();
    assert_eq!(printed, ["heard hello", "sent Success"]);
    {
        let model = pair.client.runtime.model().borrow();
        let core = model.service("CoreGui").unwrap();
        let names: Vec<_> = model.children(core).unwrap();
        let names: Vec<_> = names.iter().map(|id| model.name(*id).unwrap()).collect();
        assert!(names.is_empty(), "{names:?}");
    }
    // The list's button is where the chat's would be.
    assert_eq!(taken(&pair), 64.0);
    assert_eq!(left_of(&pair, LIST_BUTTON), 64.0);
}

#[test]
fn a_game_without_a_player_list_has_no_script_for_it_on_either_side() {
    let mut pair = play(true, false, 64.0);
    assert_eq!(
        asked(&mut pair),
        ["chat true true", "list false", "health true"]
    );
    press(&mut pair, Key::Tab);
    for path in [
        LIST,
        "Players.Ada.PlayerGui.DefaultPlayerListButton",
        "Players.Ada.PlayerScripts.DefaultPlayerList",
        "StarterPlayer.StarterPlayerScripts.DefaultPlayerList",
    ] {
        assert!(!is_there(&pair, path), "{path}");
        let model = pair.server.runtime().model().borrow();
        assert!(find(&model, path).is_none(), "{path} on the server");
    }
    assert!(is_there(&pair, "Players.Ada.PlayerScripts.DefaultHealth"));
    assert_eq!(left_of(&pair, CHAT_BUTTON), 64.0);
    assert_eq!(taken(&pair), 116.0);
}

#[test]
fn what_is_left_in_the_top_bar_begins_at_its_edge_without_the_core_menu() {
    let pair = play(true, true, 0.0);
    assert_eq!(left_of(&pair, CHAT_BUTTON), 12.0);
    assert_eq!(left_of(&pair, LIST_BUTTON), 64.0);
    let pair = play(false, true, 0.0);
    assert_eq!(left_of(&pair, LIST_BUTTON), 12.0);
    let mut pair = play(false, false, 0.0);
    assert_eq!(
        asked(&mut pair),
        ["chat false false", "list false", "health true"]
    );
    assert_eq!(taken(&pair), 0.0);
}
