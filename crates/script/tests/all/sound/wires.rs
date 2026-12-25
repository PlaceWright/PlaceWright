use super::World;

/// Makes `wire(from, to, pin)` and `new(class)`.
pub(super) const TOOLS: &str = r#"
    local function new(class)
        local made = Instance.new(class)
        made.Parent = workspace
        return made
    end
    local function wire(from, to, pin, out)
        local made = Instance.new("Wire")
        made.SourceInstance = from
        made.TargetInstance = to
        if pin then made.TargetName = pin end
        if out then made.SourceName = out end
        made.Parent = workspace
        return made
    end
"#;

#[test]
fn a_wire_is_connected_when_both_its_ends_are_right() {
    let world = World::new();
    let printed = world.printed(&format!(
        r#"{TOOLS}
        local player, fader = new("AudioPlayer"), new("AudioFader")
        local w = wire(player, fader)
        print(w.SourceName, w.TargetName, w.Connected)
        w.TargetName = "Sidechain" print(w.Connected)
        w.TargetName = "Input" print(w.Connected)
        fader.Parent = nil print(w.Connected)
        fader.Parent = workspace print(w.Connected)
        w.TargetInstance = player print(w.Connected)
        w.TargetInstance = workspace print(w.Connected)
        "#
    ));
    assert_eq!(
        printed,
        [
            "Output Input true",
            "false",
            "true",
            "false",
            "true",
            "false",
            "false"
        ]
    );
}

#[test]
fn a_ring_is_never_closed() {
    let world = World::new();
    let printed = world.printed(&format!(
        r#"{TOOLS}
        local a, b = new("AudioFader"), new("AudioFader")
        local first, back = wire(a, b), wire(b, a)
        print(first.Connected, back.Connected)
        first:Destroy()
        print(back.Connected)
        "#
    ));
    assert_eq!(printed, ["true false", "true"]);
}

#[test]
fn pins_and_the_wires_on_them_are_listed() {
    let world = World::new();
    let printed = world.printed(&format!(
        r#"{TOOLS}
        local function pins(class)
            local made = new(class)
            print(class, "<", table.concat(made:GetInputPins(), " "), ">", table.concat(made:GetOutputPins(), " "))
        end
        pins("AudioPlayer") pins("AudioEmitter") pins("AudioCompressor") pins("AudioChannelMixer")
        local player, fader = new("AudioPlayer"), new("AudioFader")
        local w = wire(player, fader)
        print(#player:GetConnectedWires("Output"), fader:GetConnectedWires("Input")[1] == w)
        print(#player:GetConnectedWires("Nothing"), #fader:GetConnectedWires("Output"))
        "#
    ));
    let squeezed: Vec<String> = printed
        .iter()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        squeezed,
        [
            "AudioPlayer < > Output",
            "AudioEmitter < Input >",
            "AudioCompressor < Input Sidechain > Output",
            "AudioChannelMixer < BackLeft BackRight Center Input Left Right Sub \
             SurroundLeft SurroundRight TopBackLeft TopBackRight TopLeft TopRight > Output",
            "1 true",
            "0 0",
        ]
    );
}

#[test]
fn both_ends_are_told() {
    let world = World::new();
    let printed = world.printed(&format!(
        r#"{TOOLS}
        local player, fader = new("AudioPlayer"), new("AudioFader")
        for _, one in {{player, fader}} do
            one.WiringChanged:Connect(function(connected, pin, w, other)
                print(one.ClassName, connected, pin, w.ClassName, other.ClassName)
            end)
        end
        wire(player, fader)
        "#
    ));
    assert_eq!(
        printed,
        [
            "AudioPlayer true Output Wire AudioFader",
            "AudioFader true Input Wire AudioPlayer"
        ]
    );
}
