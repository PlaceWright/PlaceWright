//! The player's language and the game's tables, from one side to the other.

use super::*;

fn said(lines: &[String]) -> &str {
    lines.last().map_or("", |line| line.as_str())
}

#[test]
fn both_sides_know_the_players_language_and_the_tables() {
    let mut pair = Pair::new();
    pair.server.run_source(
        "server",
        r#"
        local service = game:GetService("LocalizationService")
        local words = Instance.new("LocalizationTable")
        words.Name = "Words"
        words:SetEntries({ { Key = "Hi", Source = "Hello", Values = { de = "Hallo" } } })
        words.Parent = service
        game.Players.PlayerAdded:Connect(function(player)
            print(player.LocaleId, service:GetCountryRegionForPlayerAsync(player))
        end)
        "#,
    );
    pair.client.set_locale("de-AT");
    pair.join();
    // Known by the time `PlayerAdded` fires.
    assert_eq!(said(&pair.server_printed()), "de-de AT");
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(3);
    let on_client = |pair: &mut Pair| {
        pair.output.borrow_mut().clear();
        pair.client.runtime.run_source(
            "client",
            r#"
            local service = game:GetService("LocalizationService")
            local player = game.Players.LocalPlayer
            local mine = service:GetTranslatorForPlayerAsync(player)
            print(player.LocaleId, service.SystemLocaleId, service.RobloxLocaleId,
                service:GetCountryRegionForPlayerAsync(player), mine:Translate(game, "Hello"))
            "#,
        );
        pair.frames(1);
        said(&pair.printed()).to_owned()
    };
    assert_eq!(on_client(&mut pair), "de-de de-at de-de AT Hallo");
    // What a server's script changes in a table crosses.
    pair.server.run_source(
        "server",
        r#"game:GetService("LocalizationService").Words:SetEntry("Hi", "de", "Servus")"#,
    );
    pair.frames(3);
    assert_eq!(on_client(&mut pair), "de-de de-at de-de AT Servus");
}

#[test]
fn a_client_that_says_no_locale_is_taken_for_english() {
    for locale in ["", "C.UTF-8", "../../etc"] {
        let mut pair = Pair::new();
        pair.client.set_locale(locale);
        pair.join();
        let model = pair.server.runtime().model().borrow();
        let player = pair.server_player();
        assert_eq!(model.get(player, "LocaleId"), Ok(Value::string("en-us")));
    }
}
