//! The values an interface's scripts use: sequences, ranges, rectangles, fonts, tween
//! infos and brick colours, and the arithmetic and methods of the small ones.

mod support;

use support::World;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    assert_eq!(World::real().printed(source), expected);
}

#[test]
fn each_type_has_its_name_and_text() {
    prints(
        "for _, v in {
            NumberRange.new(1, 2),
            Rect.new(1, 2, 3, 4),
            NumberSequenceKeypoint.new(0, 1, 0.5),
            NumberSequence.new(0, 1),
            ColorSequenceKeypoint.new(0, Color3.new(1, 0, 0.5)),
            ColorSequence.new(Color3.new(1, 0, 0), Color3.new(0, 1, 0)),
            Font.fromEnum(Enum.Font.GothamBold),
            TweenInfo.new(),
            BrickColor.new('Bright red'),
        } do print(typeof(v) .. ': ' .. tostring(v)) end",
        &[
            "NumberRange: 1 2",
            "Rect: 1, 2, 3, 4",
            "NumberSequenceKeypoint: 0 1 0.5 ",
            "NumberSequence: 0 0 0 1 1 0 ",
            "ColorSequenceKeypoint: 0 1 0 0.5 0 ",
            "ColorSequence: 0 1 0 0 0 1 0 1 0 0 ",
            "Font: Font { Family = rbxasset://fonts/families/GothamSSm.json, Weight = Bold, Style = Normal }",
            "TweenInfo: Time:1 DelayTime:0 RepeatCount:0 Reverses:False EasingDirection:Out EasingStyle:Quad",
            "BrickColor: Bright red",
        ],
    );
}

#[test]
fn equal_values_are_equal() {
    prints(
        "print(NumberRange.new(1, 2) == NumberRange.new(1, 2), NumberRange.new(1) == NumberRange.new(2))
        print(Rect.new(0, 0, 1, 1) == Rect.new(Vector2.zero, Vector2.one))
        print(NumberSequence.new(1) == NumberSequence.new(1, 1), NumberSequence.new(1) == NumberSequence.new(2))
        print(ColorSequence.new(Color3.new()) == ColorSequence.new(Color3.new()))
        print(Font.fromName('Arimo') == Font.new('rbxasset://fonts/families/Arimo.json'))
        print(TweenInfo.new(2) == TweenInfo.new(2), TweenInfo.new(2) == TweenInfo.new(3))
        print(BrickColor.new(21) == BrickColor.Red(), BrickColor.new(21) == BrickColor.new(26))",
        &["true false", "true", "true false", "true", "true", "true false", "true false"],
    );
}

#[test]
fn sequences_are_made_from_one_value_two_or_keypoints() {
    prints(
        "local function show(s) for _, k in s.Keypoints do print(k.Time, k.Value, k.Envelope) end end
        show(NumberSequence.new(3))
        show(NumberSequence.new({
            NumberSequenceKeypoint.new(0, 0),
            NumberSequenceKeypoint.new(0.5, 4, 0.25),
            NumberSequenceKeypoint.new(1, 1),
        }))
        local c = ColorSequence.new({
            ColorSequenceKeypoint.new(0, Color3.new(1, 0, 0)),
            ColorSequenceKeypoint.new(1, Color3.new(0, 0, 1)),
        })
        print(#c.Keypoints, c.Keypoints[2].Time, c.Keypoints[2].Value)",
        &["0 3 0", "1 3 0", "0 0 0", "0.5 4 0.25", "1 1 0", "2 1 0, 0, 1"],
    );
}

#[test]
fn a_sequence_must_run_in_order_from_zero_to_one() {
    let world = World::real();
    let of = |times: &str| {
        format!(
            "NumberSequence.new((function() local t = {{}} for i, n in {{{times}}} do \
             t[i] = NumberSequenceKeypoint.new(n, 0) end return t end)())"
        )
    };
    let cases = [
        ("", "NumberSequence: requires at least 2 keypoints"),
        ("0", "NumberSequence: requires at least 2 keypoints"),
        ("0.1, 1", "NumberSequence: must start at time 0.0"),
        ("0, 0.9", "NumberSequence: must end at time 1.0"),
        (
            "0, 0.6, 0.5, 1",
            "NumberSequence: all keypoints must be ordered by time",
        ),
        (
            "0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1",
            "NumberSequence: a maximum of 20 keypoints is allowed",
        ),
    ];
    for (times, message) in cases {
        world.refuses(&[(&of(times), message)]);
    }
    world.refuses(&[
        (
            "ColorSequence.new({1, 2})",
            "ColorSequence.new(): table of ColorSequenceKeypoints expected.",
        ),
        (
            "ColorSequence.new(4)",
            "invalid argument #1 to 'new' (Color3 expected, got number)",
        ),
    ]);
}

#[test]
fn ranges_and_rectangles() {
    prints(
        "local r = NumberRange.new(3) print(r.Min, r.Max)
        local b = Rect.new(5, 1, 2, 7) print(b.Min, b.Max, b.Width, b.Height)
        print(Rect.new(), Rect.new(Vector2.new(4, 4), Vector2.new(1, 9)))",
        &["3 3", "2, 1 5, 7 3 6", "0, 0, 0, 0 1, 4, 4, 9"],
    );
    World::real().refuses(&[("NumberRange.new(2, 1)", "NumberRange: invalid range")]);
}

#[test]
fn fonts() {
    prints(
        "local f = Font.new('rbxasset://fonts/families/Arimo.json', Enum.FontWeight.SemiBold, Enum.FontStyle.Italic)
        print(f.Family, f.Weight, f.Style, f.Bold)
        local g = Font.fromName('Jura') print(g.Family, g.Weight, g.Style, g.Bold)
        print(Font.fromId(123, Enum.FontWeight.Thin).Family)
        g.Bold = true print(g.Weight)
        g.Weight = Enum.FontWeight.Light print(g.Bold)
        g.Style = 'Italic' print(g.Style)",
        &[
            "rbxasset://fonts/families/Arimo.json Enum.FontWeight.SemiBold Enum.FontStyle.Italic true",
            "rbxasset://fonts/families/Jura.json Enum.FontWeight.Regular Enum.FontStyle.Normal false",
            "rbxassetid://123",
            "Enum.FontWeight.Bold",
            "false",
            "Enum.FontStyle.Italic",
        ],
    );
    World::real().refuses(&[
        (
            "Font.fromEnum(Enum.Font.Unknown)",
            "Cannot create a font from Enum.Font.Unknown",
        ),
        (
            "Font.fromName('Two Words')",
            "A font name can only contain letters, digits, underscores and hyphens, and cannot be empty",
        ),
    ]);
}

#[test]
fn a_tween_info_keeps_what_it_was_given() {
    prints(
        "local d = TweenInfo.new()
        print(d.Time, d.EasingStyle, d.EasingDirection, d.RepeatCount, d.Reverses, d.DelayTime)
        local t = TweenInfo.new(2.5, Enum.EasingStyle.Bounce, Enum.EasingDirection.InOut, -1, true, 0.5)
        print(t.Time, t.EasingStyle, t.EasingDirection, t.RepeatCount, t.Reverses, t.DelayTime)",
        &[
            "1 Enum.EasingStyle.Quad Enum.EasingDirection.Out 0 false 0",
            "2.5 Enum.EasingStyle.Bounce Enum.EasingDirection.InOut -1 true 0.5",
        ],
    );
    World::real().refuses(&[(
        "TweenInfo.new(1, Enum.EasingDirection.In)",
        "invalid argument #2 to 'new' (EasingStyle expected, got EnumItem)",
    )]);
}

#[test]
fn udim_arithmetic_and_constructors() {
    prints(
        "local a, b = UDim.new(0.5, 10), UDim.new(0.25, 4)
        print(a + b, '/', a - b, '/', -a)
        local p, q = UDim2.new(0.5, 10, 1, 20), UDim2.new(a, b)
        print(p + q) print(p - q) print(-p)
        print(UDim2.fromScale(0.5, 1), UDim2.fromOffset(3, 4))
        print(UDim2.new(0, 0, 0, 0):Lerp(UDim2.new(1, 100, 0.5, 50), 0.5))",
        &[
            "0.75, 14 / 0.25, 6 / -0.5, -10",
            "{1, 20}, {1.25, 24}",
            "{0, 0}, {0.75, 16}",
            "{-0.5, -10}, {-1, -20}",
            "{0.5, 0}, {1, 0} {0, 3}, {0, 4}",
            "{0.5, 50}, {0.25, 25}",
        ],
    );
    World::real().refuses(&[
        (
            "UDim2.new() * 2",
            "attempt to perform arithmetic (mul) on UDim2 and number",
        ),
        (
            "UDim2.new() + UDim.new()",
            "attempt to perform arithmetic (add) on UDim2 and UDim",
        ),
    ]);
}

#[test]
fn colours() {
    prints(
        "local red = Color3.fromHSV(0, 1, 1) print(red, Color3.fromHSV(1/3, 1, 1), Color3.fromHSV(1, 1, 1))
        print(Color3.fromHSV(0.5, 0.5, 1))
        print(Color3.new(0, 0, 1):ToHSV()) print(Color3.new(0.5, 0.5, 0.5):ToHSV())
        print(Color3.toHSV(Color3.new(0, 1, 1)))
        print(Color3.fromHex('#FF8000') == Color3.fromRGB(255, 128, 0), Color3.fromHex('f00'))
        print(Color3.fromRGB(255, 128, 10):ToHex())
        print(Color3.new(0, 0, 0):Lerp(Color3.new(1, 0.5, 0), 0.5))
        print(red.r, red:lerp(red, 1))",
        &[
            "1, 0, 0 0, 1, 0 1, 0, 0",
            "0.5, 1, 1",
            "0.6666666865348816 1 1",
            "0 0 0.5",
            "0.5 1 1",
            "true 1, 0, 0",
            "ff800a",
            "0.5, 0.25, 0",
            "1 1, 0, 0",
        ],
    );
    World::real().refuses(&[(
        "Color3.fromHex('nope')",
        "Unable to convert characters to hex value",
    )]);
}

#[test]
fn vector_methods() {
    prints(
        "local v = Vector2.new(-2.6, 5.1)
        print(v:Abs(), v:Ceil(), v:Floor(), v:Sign())
        print(v:Max(Vector2.new(0, 9), Vector2.new(1, 0)), v:Min(Vector2.new(0, 0)))
        print(Vector2.max(v, Vector2.zero), Vector2.min(v, Vector2.zero))
        print(Vector2.one:FuzzyEq(Vector2.new(1, 1.000001)), Vector2.one:FuzzyEq(Vector2.new(1, 1.1)))
        local right, up = Vector2.xAxis, Vector2.yAxis
        print(up:Angle(right) == math.pi / 2, right:Angle(up, true) > 0, up:Angle(right, true) < 0)
        print(Vector3.new(-1.5, 0, 2.5):Abs(), Vector3.new(-1.5, 0, 2.5):Sign())
        print(Vector3.new(-1.5, 0, 2.5):Floor(), Vector3.new(-1.5, 0, 2.5):Ceil())
        print(v.x, up.magnitude, up:lerp(right, 1), CFrame.new(1, 2, 3).p)",
        &[
            "2.6, 5.1 -2, 6 -3, 5 -1, 1",
            "1, 9 -2.6, 0",
            "0, 5.1 -2.6, 0",
            "true false",
            "false true true",
            "1.5, 0, 2.5 -1, 0, 1",
            "-2, 0, 2 -1, 0, 3",
            "-2.5999999046325684 1 1, 0 1, 2, 3",
        ],
    );
}

#[test]
fn brick_colours() {
    prints(
        "local red = BrickColor.new('Bright red')
        print(red.Name, red.Number, red.Color == Color3.fromRGB(196, 40, 28), red.r == red.Color.R)
        print(BrickColor.new('no such colour'), BrickColor.new(26), BrickColor.Black())
        print(BrickColor.new(Color3.fromRGB(196, 41, 28)), BrickColor.new(0, 0, 1))
        local part = Instance.new('Part')
        part.BrickColor = red
        print(part.Color == red.Color, part.BrickColor)
        part.Color = Color3.fromRGB(242, 243, 243)
        print(part.BrickColor)",
        &[
            "Bright red 21 true true",
            "Medium stone grey Black Black",
            "Bright red Really blue",
            "true Bright red",
            "White",
        ],
    );
}

#[test]
fn a_property_of_each_type_can_be_set_and_read_back() {
    prints(
        "local gradient = Instance.new('UIGradient')
        gradient.Color = ColorSequence.new(Color3.new(1, 0, 0))
        gradient.Transparency = NumberSequence.new(0, 1)
        print(gradient.Color.Keypoints[1].Value, gradient.Transparency == NumberSequence.new(0, 1))
        local image = Instance.new('ImageLabel')
        image.SliceCenter = Rect.new(1, 2, 3, 4) print(image.SliceCenter)
        image.Size = UDim2.fromScale(1, 1) print(image.Size)
        local particles = Instance.new('ParticleEmitter')
        particles.Lifetime = NumberRange.new(1, 2) print(particles.Lifetime)
        local corner = Instance.new('UICorner')
        corner.CornerRadius = UDim.new(0, 6) print(corner.TopRightRadius, corner.CornerRadius)
        local label = Instance.new('TextLabel')
        label.FontFace = Font.fromName('Jura') print(label.FontFace.Family, label.Font)
        label.Font = Enum.Font.GothamBold print(label.FontFace.Weight, label.Font)
        label.FontFace = Font.fromId(5) print(label.Font)
        local gui = Instance.new('ScreenGui')
        gui.IgnoreGuiInset = true print(gui.ScreenInsets)",
        &[
            "1, 0, 0 true",
            "1, 2, 3, 4",
            "{1, 0}, {1, 0}",
            "1 2",
            "0, 6 0, 6",
            "rbxasset://fonts/families/Jura.json Enum.Font.Jura",
            "Enum.FontWeight.Bold Enum.Font.GothamBold",
            "Enum.Font.Unknown",
            "Enum.ScreenInsets.DeviceSafeInsets",
        ],
    );
}

#[test]
fn fields_that_cannot_be_set_or_read_say_so() {
    let world = World::real();
    let set = |code: &str, message: &str| {
        let printed = world.printed(&format!(
            "local ok, e = pcall(function() {code} end) print(ok, e)"
        ));
        assert_eq!(printed, [format!("false test:1: {message}")]);
    };
    set("UDim2.new().X = 1", "X cannot be assigned to");
    set("TweenInfo.new().Time = 1", "Time cannot be assigned to");
    set(
        "Font.fromEnum(3).Colour = 1",
        "Colour is not a valid member of Font",
    );
    set(
        "local _ = Rect.new().Left",
        "Left is not a valid member of Rect",
    );
}

#[test]
fn a_table_keyed_by_an_enum_item_is_read_by_the_same_item() {
    let source = r#"
        local names = { [Enum.KeyCode.One] = "one", [Enum.Material.Wood] = "wood" }
        local part = Instance.new("Part")
        part.Material = Enum.Material.Wood
        print(names[Enum.KeyCode.One], names[part.Material], names[Enum.KeyCode.Two])
        "#;
    assert_eq!(World::real().printed(source), ["one wood nil"]);
}
