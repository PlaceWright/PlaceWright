//! A place whose scripts use every kind of remote and leave a loose part to the player,
//! for tests that carry them between two programs.

/// What the server says once each thing has worked.
pub const CHECKS: [&str; 7] = [
    "check: loose true",
    "check: event back 7",
    "check: function 42 true",
    "check: ping true",
    "check: time true",
    "check: the player simulates the block",
    "check: all heard",
];

/// What a client fires `Event` with to be kicked, and the words it is kicked with.
pub const KICK_ME: &str = "game:GetService('ReplicatedStorage').Event:FireServer('kick')";
pub const KICKED_WITH: &str = "Enough for today";

/// What the server says as it stops, with nobody left on it.
pub const CLOSED: &str = "check: closed Enum.CloseReason.ServerEmpty";

const SERVER: &str = r#"
local storage = game:GetService("ReplicatedStorage")
local function make(class, name)
    local remote = Instance.new(class)
    remote.Name = name
    remote.Parent = storage
    return remote
end
local loose = make("UnreliableRemoteEvent", "Loose")
local ask = make("RemoteFunction", "Function")
local event = make("RemoteEvent", "Event")
loose.OnServerEvent:Connect(function(player, sent) loose:FireClient(player, sent) end)
ask.OnServerInvoke = function(player, number)
    task.wait()
    return number * 2, workspace.Block
end
event.OnServerEvent:Connect(function(player, what, ...)
    if what == "there" then
        event:FireClient(player, "back", ...)
    elseif what == "kick" then
        player:Kick("Enough for today")
    elseif what == "time" then
        print("check: time", math.abs(workspace:GetServerTimeNow() - ...) < 1)
    elseif what == "done" then
        while workspace.Block:GetNetworkOwner() ~= player do task.wait() end
        print("check: the player simulates the block")
        print("check: all heard")
    else
        print("check:", what, ...)
    end
end)
game:GetService("Players").PlayerRemoving:Connect(function(player, reason)
    print("check: gone", reason)
end)
game:BindToClose(function(reason)
    task.wait(0.2)
    print("check: closed", reason)
end)
"#;

const CLIENT: &str = r#"
local player = game:GetService("Players").LocalPlayer
local storage = game:GetService("ReplicatedStorage")
local event = storage:WaitForChild("Event")
local heard = false
storage.Loose.OnClientEvent:Connect(function(sent) heard = sent == "datagram" end)
-- A datagram may be lost.
while not heard do
    storage.Loose:FireServer("datagram")
    task.wait(0.05)
end
event:FireServer("loose", heard)
event:FireServer("there", 7)
event:FireServer("event", event.OnClientEvent:Wait())
local twice, block = storage.Function:InvokeServer(21)
event:FireServer("function", twice, block == workspace.Block)
-- Within one process it stays 0.
local began = os.clock()
while player:GetNetworkPing() <= 0 and os.clock() - began < 3 do task.wait() end
event:FireServer("ping", player:GetNetworkPing() > 0)
event:FireServer("time", workspace:GetServerTimeNow())
event:FireServer("done")
"#;

/// The place as a file.
pub fn place() -> String {
    scripted(CLIENT, SERVER)
}

/// A place with a floor, a spawn location, a loose block near it, and the source of a
/// script for each player and of one for the server.
pub fn scripted(client: &str, server: &str) -> String {
    let part = |class: &str, name: &str, anchored: bool, at: [f32; 3], size: [f32; 3]| {
        let ([x, y, z], [w, h, d]) = (at, size);
        format!(
            r#"<Item class="{class}" referent="{name}"><Properties>
<string name="Name">{name}</string>
<bool name="Anchored">{anchored}</bool>
<CoordinateFrame name="CFrame"><X>{x}</X><Y>{y}</Y><Z>{z}</Z>
<R00>1</R00><R01>0</R01><R02>0</R02><R10>0</R10><R11>1</R11><R12>0</R12><R20>0</R20><R21>0</R21><R22>1</R22>
</CoordinateFrame>
<Vector3 name="size"><X>{w}</X><Y>{h}</Y><Z>{d}</Z></Vector3>
</Properties></Item>"#
        )
    };
    let script = |class: &str, source: &str| {
        format!(
            r#"<Item class="{class}" referent="{class}"><Properties>
<string name="Name">{class}</string>
<ProtectedString name="Source"><![CDATA[{source}]]></ProtectedString>
</Properties></Item>"#
        )
    };
    let service = |class: &str, inside: &str| {
        format!(
            r#"<Item class="{class}" referent="{class}"><Properties><string name="Name">{class}</string></Properties>{inside}</Item>"#
        )
    };
    let floor = part(
        "Part",
        "Floor",
        true,
        [0.0, -8.0, 0.0],
        [512.0, 16.0, 512.0],
    );
    let spawn = part(
        "SpawnLocation",
        "Spawn",
        true,
        [0.0, 0.5, 0.0],
        [12.0, 1.0, 12.0],
    );
    let block = part("Part", "Block", false, [14.0, 6.0, 0.0], [2.0; 3]);
    let scripts = service("StarterPlayerScripts", &script("LocalScript", client));
    [
        r#"<roblox version="4">"#.to_owned(),
        service("Workspace", &(floor + &spawn + &block)),
        service("Players", ""),
        service("ReplicatedStorage", ""),
        service("ServerScriptService", &script("Script", server)),
        service("StarterPlayer", &scripts),
        "</roblox>\n".to_owned(),
    ]
    .concat()
}
