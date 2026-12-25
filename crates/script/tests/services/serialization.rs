//! `SerializationService`: the bytes are those Studio's own `SerializeValue` made.

use super::world;

const PRELUDE: &str = r#"
    local S = game:GetService("SerializationService")
    local function hex(b) return (string.gsub(buffer.tostring(b), ".", function(c) return string.format("%02x", string.byte(c)) end)) end
    local function why(name, ...) return select(2, pcall(S[name], S, ...)) end
"#;

/// A value, and Studio's bytes for it.
const SEEN: &[(&str, &str)] = &[
    ("true", "0301"),
    ("1", "06000000000000f03f"),
    ("300", "060000000000c07240"),
    ("'abc'", "0203000000616263"),
    ("buffer.fromstring('xyz')", "280300000078797a"),
    ("{}", "0700000000"),
    ("{1, 2}", "070200000006000000000000f03f060000000000000040"),
    ("{b = 2, a = 1}", "0802000000010000006106000000000000f03f0100000062060000000000000040"),
    ("vector.create(1, 2, 3)", "110000803f0000004000004040"),
    ("Vector2.new(1, 2)", "100000803f00000040"),
    ("Vector2int16.new(1, -2)", "120100feff"),
    ("Vector3int16.new(1, 2, 3)", "13010002000300"),
    ("CFrame.new(1, 2, 3)", "140000803f000000400000404002"),
    (
        "Ray.new(Vector3.new(1, 2, 3), Vector3.new(4, 5, 6))",
        "0b0000803f0000004000004040000080400000a0400000c040",
    ),
    ("Rect.new(1, 2, 3, 4)", "1c0000803f000000400000404000008040"),
    (
        "Region3.new(Vector3.zero, Vector3.one)",
        "1f0000000000000000000000000000803f0000803f0000803f",
    ),
    (
        "Region3int16.new(Vector3int16.new(1, 2, 3), Vector3int16.new(4, 5, 6))",
        "20010002000300040005000600",
    ),
    ("NumberRange.new(1, 2)", "1b0000803f00000040"),
    ("Color3.new(1, 0.5, 0)", "0f0000803f0000003f00000000"),
    ("BrickColor.new('Really red')", "0eec030000"),
    (
        "ColorSequence.new(Color3.new(1, 0, 0), Color3.new(0, 0, 1))",
        "190200000000000000000000000000803f0000000000000000000000000000803f00000000000000000000803f",
    ),
    (
        "ColorSequenceKeypoint.new(0.5, Color3.new(1, 0, 0))",
        "1a000000000000003f0000803f0000000000000000",
    ),
    (
        "NumberSequence.new(0, 1)",
        "1702000000000000000000000000000000000000000000803f0000803f",
    ),
    (
        "NumberSequenceKeypoint.new(0.5, 1, 0.25)",
        "180000803e0000003f0000803f",
    ),
    ("UDim.new(0.5, 3)", "090000003f03000000"),
    ("UDim2.new(0.5, 3, 1, 4)", "0a0000003f030000000000803f04000000"),
    ("Enum.Material.Neon", "15080000004d6174657269616c20010000"),
    ("Axes.new(Enum.Axis.X)", "0d01000000"),
    ("Faces.new(Enum.NormalId.Top)", "0c02000000"),
    (
        "PhysicalProperties.new(0.7, 0.3, 1)",
        "1d013333333f9a99993e0000803f0000803f0000803f0000803f",
    ),
    (
        "SecurityCapabilities.new(Enum.SecurityCapability.Basic)",
        "220000100000000000",
    ),
    (
        "TweenInfo.new(0.5, Enum.EasingStyle.Back, Enum.EasingDirection.Out, 2, true, 3)",
        "240000003f0000404002000000020000000100000001",
    ),
];

#[test]
fn each_kind_of_value_is_the_bytes_studio_makes_and_comes_back() {
    let world = world();
    for (value, seen) in SEEN {
        let source = format!(
            "{PRELUDE}
            local made = S:SerializeValue({value})
            local back = S:DeserializeValue(made)
            print(hex(made), typeof(back) == typeof({value}), hex(S:SerializeValue(back)) == hex(made))"
        );
        assert_eq!(
            world.printed(&source),
            [format!("{seen} true true")],
            "{value}"
        );
    }
}

#[test]
fn the_rest_comes_back_equal() {
    super::check(
        &world(),
        r#"
        local S = game:GetService("SerializationService")
        local function round(value) return S:DeserializeValue(S:SerializeValue(value)) end
        local turned = CFrame.new(1, 2, 3) * CFrame.Angles(1, 2, 3)
        assert(round(turned) == turned)
        local font = Font.fromEnum(Enum.Font.GothamBold)
        assert(round(font) == font)
        local point = Path2DControlPoint.new(UDim2.new(1, 2, 3, 4), UDim2.new(5, 6, 7, 8), UDim2.new())
        assert(round(point) == point)
        assert(round("a\0\255") == "a\0\255")
        -- A list keeps no other key, and a hole in it is nothing.
        local list = round({ 1, nil, 3, a = 4 })
        assert(list[1] == 1 and list[2] == nil and list[3] == 3 and list.a == nil)
        assert(round({ [5] = "five" })["5"] == "five")
        local deep = round({ parts = { { size = Vector3.one }, { on = true } } })
        assert(deep.parts[1].size == Vector3.one and deep.parts[2].on == true)
        -- A whole enum is written as nothing.
        assert(round(Enum.Material) == nil)
        "#,
    );
}

#[test]
fn what_cannot_be_kept_or_read_is_an_error() {
    let world = world();
    let printed = world.printed(&format!(
        r#"{PRELUDE}
        local function to(value) print(why("SerializeValue", value)) end
        to(nil) to(DateTime.now()) to(workspace) to(print) to({{ x = {{ y = workspace }} }})
        local ring = {{}} ring.ring = ring to(ring)
        to({{ [true] = 2 }})
        local deep = {{}} for _ = 1, 99 do deep = {{ deep }} end
        assert(buffer.len(S:SerializeValue(deep)) == 500)
        to({{ deep }})
        to(string.rep("a", 4 * 1024 * 1024 + 1))
        to(table.create(250001, true))
        print(why("SerializeValue", 1, Enum.SerializationFormat.Json))
        print(why("SerializeValue", 1, "Text"))
        local function from(text) print(why("DeserializeValue", buffer.fromstring(text))) end
        from("") from("hello") from("\8\1\0\0\0\1\0") from("\3\1\0") from("\7\255\255\255\255")
        print(why("DeserializeValue", "a"))
        print(why("SerializeInstancesAsync", {{ workspace }}))
        "#
    ));
    let cannot =
        "SerializationService:SerializeValue: value contains a type that cannot be serialized";
    let short = "Unexpected end of file while reading bytes";
    assert_eq!(
        printed,
        [
            "Argument 1 missing or nil",
            cannot,
            cannot,
            cannot,
            cannot,
            "tables cannot be cyclic",
            "Invalid table key type used",
            "SerializationService:SerializeValue: value has tables nested deeper than the maximum of 100",
            "SerializationService:SerializeValue: value has more than the maximum of 4194304 bytes of strings, buffers and keys",
            "SerializationService:SerializeValue: value has more than the maximum of 250000 table entries",
            "SerializationService:SerializeValue: SerializationFormat.Json is not yet implemented",
            "Unable to cast string to SerializationFormat",
            short,
            "Unknown serialization type",
            short,
            "SerializationService:DeserializeValue: buffer has data after the serialized value",
            short,
            "Unable to cast string to buffer",
            "The current thread cannot call 'SerializeInstancesAsync' (lacking capability PluginOrOpenCloud)",
        ]
    );
}
