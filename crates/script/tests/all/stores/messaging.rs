//! Messages between servers.

use super::Backing;

#[test]
fn messages_reach_subscribers_until_they_disconnect() {
    let backing = Backing::new();
    let (one, two) = (backing.game(), backing.game());
    two.check(
        r#"
        shared.heard = {}
        shared.connection = messaging:SubscribeAsync("news", function(message)
            table.insert(shared.heard, `{message.Data.text} {message.Sent}`)
        end)
        assert(typeof(shared.connection) == "RBXScriptConnection" and shared.connection.Connected)
        "#,
    );
    one.check(r#"messaging:PublishAsync("news", {text = "hello"})"#);
    two.seconds(0.1);
    two.check(
        r#"
        assert(#shared.heard == 1 and shared.heard[1] == "hello 1700000000.5", shared.heard[1])
        shared.connection:Disconnect()
        assert(not shared.connection.Connected)
        "#,
    );
    one.check(r#"messaging:PublishAsync("news", {text = "late"})"#);
    two.seconds(0.1);
    two.check("assert(#shared.heard == 1)");
}

#[test]
fn messaging_refuses_what_breaks_its_limits() {
    let game = Backing::new().game();
    game.check(
        r#"
        fails("1 to 80 characters", function() messaging:PublishAsync(string.rep("t", 81), 1) end)
        fails("1024 bytes", function() messaging:PublishAsync("t", string.rep("a", 1100)) end)
        fails("Can't send function in a message.", function() messaging:PublishAsync("t", print) end)
        fails("Unable to cast double to Function", function() messaging:SubscribeAsync("t", 1) end)
        for n = 1, 20 do
            task.spawn(function() messaging:SubscribeAsync("t" .. n, print) end)
        end
        fails("This server may hold 20 subscriptions.", function()
            messaging:SubscribeAsync("one more", print)
        end)
        fails("This server may send 600 messages a minute.", function()
            for n = 1, 598 do
                task.spawn(function() messaging:PublishAsync("nobody", n) end)
            end
            messaging:PublishAsync("nobody", 0)
        end)
        "#,
    );
}

#[test]
fn a_server_hears_so_many_messages_of_a_topic() {
    let backing = Backing::new();
    let (one, two) = (backing.game(), backing.game());
    two.check(
        r#"
        shared.count = 0
        messaging:SubscribeAsync("flood", function() shared.count += 1 end)
        "#,
    );
    one.check(
        r#"
        for n = 1, 300 do
            task.spawn(function() messaging:PublishAsync("flood", n) end)
        end
        "#,
    );
    two.seconds(0.1);
    two.check("assert(shared.count == 120, shared.count)");
}
