//! Style sheets made and read by scripts, and what a style makes of an object.

mod support;

use support::World;

fn world() -> World {
    let world = World::played();
    world.printed(
        r#"
        _G.sheet = Instance.new("StyleSheet")
        _G.sheet.Parent = game:GetService("ReplicatedStorage")
        _G.rule = function(selector, name)
            local rule = Instance.new("StyleRule")
            rule.Name = name or selector
            rule.Selector = selector
            return rule
        end
        local screen = Instance.new("ScreenGui")
        local link = Instance.new("StyleLink")
        link.StyleSheet = _G.sheet
        link.Parent = screen
        local frame = Instance.new("Frame")
        frame.Size = UDim2.fromOffset(50, 50)
        frame.Parent = screen
        screen.Parent = game:GetService("Players").LocalPlayer.PlayerGui
        _G.frame = frame
        "#,
    );
    world
}

#[test]
fn a_rule_keeps_what_a_script_says_of_properties() {
    let world = world();
    let lines = world.printed(
        r#"
        local rule = _G.rule("Frame")
        rule:SetProperty("BackgroundTransparency", 0.5)
        rule:SetProperty("Nope", "$Token")
        rule:SetProperty("BorderMode", Enum.BorderMode.Inset)
        print(rule:GetProperty("BackgroundTransparency"), rule:GetProperty("Nope"))
        print(rule:GetProperty("BorderMode"), rule:GetProperty("Other"))
        rule:SetProperty("Nope", nil)
        local names = {}
        for name in rule:GetProperties() do table.insert(names, name) end
        table.sort(names)
        print(table.concat(names, " "))
        rule:SetProperties({ Size = UDim2.fromOffset(1, 2) })
        print(rule:GetProperty("Size"), rule:GetProperty("BorderMode"))
        "#,
    );
    assert_eq!(
        lines,
        [
            "0.5 $Token",
            "Enum.BorderMode.Inset nil",
            "BackgroundTransparency BorderMode",
            "{0, 1}, {0, 2} nil",
        ]
    );
    world.refuses(&[
        ("_G.rule('A'):SetProperties(4)", "Unable to cast double to Dictionary"),
        ("_G.rule('A'):GetProperty()", "Argument 1 missing or nil"),
        (
            "_G.rule('A'):GetPropertyResolved('Size')",
            "The current thread cannot call 'GetPropertyResolved' (lacking capability RobloxScript)",
        ),
    ]);
}

#[test]
fn a_sheet_takes_its_rules_in_order_and_tells_when_they_change() {
    let world = world();
    world.run(
        r#"
        local sheet = _G.sheet
        sheet.StyleRulesChanged:Connect(function(...) print("changed", select('#', ...)) end)
        _G.a, _G.b, _G.c = _G.rule("A"), _G.rule("B"), _G.rule("C")
        _G.c.Parent = sheet
        _G.show = function()
            local names = {}
            for _, rule in sheet:GetStyleRules() do
                table.insert(names, rule.Name .. rule.Priority)
            end
            print(table.concat(names, " "))
        end
        "#,
    );
    world.steps(1);
    world.run("_G.sheet:SetStyleRules({ _G.b, _G.a }) print(_G.c.Parent) _G.show()");
    world.steps(1);
    world.run("_G.sheet:InsertStyleRule(_G.c, 5) _G.show()");
    world.steps(1);
    world.run("_G.a.Priority = 9 _G.show()");
    world.steps(1);
    world.run("_G.a.Selector = 'Frame'");
    world.steps(1);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "changed 0",
            "nil",
            "B0 A1",
            "changed 0",
            "B0 A1 C5",
            "changed 0",
            "B0 C5 A9",
            "changed 0",
        ]
    );
    world.refuses(&[
        (
            "_G.sheet:SetStyleRules(3)",
            "Expected table argument, got number",
        ),
        (
            "_G.sheet:SetStyleRules({ Instance.new('Folder') })",
            "Expected StyleRule at index 0, got Folder",
        ),
        (
            "_G.sheet:InsertStyleRule(nil)",
            "InsertStyleRule(): Expected StyleRule, got nil",
        ),
        (
            "_G.a:InsertStyleRule(_G.a)",
            "InsertStyleRule(): a StyleRule cannot be put in itself",
        ),
    ]);
}

#[test]
fn a_sheet_derives_from_others_and_never_from_itself() {
    let world = world();
    let lines = world.printed(
        r#"
        local one, two = Instance.new("StyleSheet"), Instance.new("StyleSheet")
        one.Name, two.Name = "One", "Two"
        _G.one = one
        _G.sheet:SetDerives({ one })
        _G.sheet:SetDerives({ one, two })
        for _, derive in _G.sheet:GetChildren() do
            print(derive.ClassName, derive.Name, derive.Priority, derive.StyleSheet)
        end
        print(#_G.sheet:GetDerives(), _G.sheet:GetDerives()[2])
        "#,
    );
    assert_eq!(
        lines,
        [
            "StyleDerive Derive from One 0 One",
            "StyleDerive Derive from Two 1 Two",
            "2 Two",
        ]
    );
    let loops = "Call to SetDerives creates a circular derive loop. Ignoring";
    world.refuses(&[
        ("_G.sheet:SetDerives({ _G.sheet })", loops),
        ("_G.one:SetDerives({ _G.sheet })", loops),
        (
            "_G.sheet:SetDerives({ _G.rule('A') })",
            "Expected StyleSheet at index 0, got StyleRule",
        ),
        ("_G.sheet:SetDerives()", "Argument 1 missing or nil"),
    ]);
}

#[test]
fn a_script_reads_what_a_style_makes_of_an_object_and_hears_of_it() {
    let world = world();
    world.run(
        r#"
        local rule, corner = _G.rule("Frame"), _G.rule("Frame::UICorner")
        rule:SetProperty("BackgroundTransparency", 0.25)
        corner:SetProperty("CornerRadius", UDim.new(0, 7))
        _G.sheet:SetStyleRules({ rule, corner })
        _G.own, _G.corner = rule, corner
        "#,
    );
    world.frame(&[]);
    world.run(
        r#"
        local frame = _G.frame
        print(frame:GetStyled("BackgroundTransparency"), frame.BackgroundTransparency)
        print(frame:GetStyled("CornerRadius", "::UICorner"), frame:GetStyled("Name"))
        print(workspace:GetStyled("Name"))
        local styled = frame:GetStyledPropertyChangedSignal("BackgroundTransparency")
        print(styled)
        styled:Connect(function(...) print("styled", select('#', ...)) end)
        frame.StyledPropertiesChanged:Connect(function(...) print("any", select('#', ...)) end)
        "#,
    );
    world.run("_G.own:SetProperty('BackgroundTransparency', 0.75)");
    world.frame(&[]);
    world.run("print(_G.frame:GetStyled('BackgroundTransparency'))");
    world.run("_G.corner:SetProperty('CornerRadius', UDim.new(0, 9))");
    world.frame(&[]);
    // A property of its own is not the style's.
    world.run("_G.frame.BackgroundTransparency = 0.5");
    world.frame(&[]);
    world.run("print(_G.frame:GetStyled('BackgroundTransparency'))");
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "0.25 0",
            "0, 7 Frame",
            "Workspace",
            "Signal BackgroundTransparencyChanged",
            "any 0",
            "styled 0",
            "0.75",
            "any 0",
            "0.5",
        ]
    );
    world.refuses(&[
        (
            "_G.frame:GetStyled('Nope')",
            "GetStyled(): No such property named `Nope`",
        ),
        (
            "_G.frame:GetStyled('Thickness', '::UIStroke')",
            "GetStyled: Selector segment 'UIStroke' not found (pseudo-instance does not exist)",
        ),
        (
            "Instance.new('Frame'):GetStyled('CornerRadius', '::UICorner')",
            "GetStyled: Instance has no active styles, cannot resolve selector '::UICorner'",
        ),
        (
            "_G.frame:GetStyledPropertyChangedSignal('Nope')",
            "Nope is not a valid property name.",
        ),
    ]);
}

#[test]
fn a_query_holds_while_its_conditions_do() {
    let world = world();
    world.run(
        r#"
        local query = Instance.new("StyleQuery")
        query.Name = "Wide"
        query:SetConditions({ MinSize = Vector2.new(100, 0), Other = "kept" })
        query.Parent = _G.frame
        _G.query = query
        local rule = _G.rule("Frame@Wide")
        rule:SetProperty("BackgroundTransparency", 0.5)
        rule.Parent = _G.sheet
        local wrong = _G.rule("Frame >")
        wrong.Parent = _G.sheet
        _G.wrong = wrong
        "#,
    );
    let show = "print(_G.query.IsActive, _G.frame:GetStyled('BackgroundTransparency'))";
    assert_eq!(world.printed(show), ["false 0"]);
    world.printed("_G.frame.Size = UDim2.fromOffset(200, 50)");
    assert_eq!(world.printed(show), ["true 0.5"]);
    let conditions = world.printed(
        r#"
        print(_G.query:GetCondition("MinSize"), _G.query:GetCondition("Other"))
        _G.query:SetCondition("MinSize", Vector2.new(300, 0))
        _G.query:SetCondition("Other", nil)
        local count = 0
        for name, value in _G.query:GetConditions() do count += 1 print(name, value) end
        print(count, _G.wrong.SelectorError ~= "")
        "#,
    );
    assert_eq!(conditions, ["100, 0 kept", "MinSize 300, 0", "1 true"]);
    assert_eq!(world.printed(show), ["false 0"]);
    world.printed(
        "_G.query:SetConditions({ PreferredInput = Enum.PreferredInput.KeyboardAndMouse })",
    );
    world.frame(&[]);
    assert_eq!(world.printed(show), ["true 0.5"]);
    world.assert_no_errors();
}

#[test]
fn a_rule_says_how_its_properties_change() {
    let world = world();
    let told = world.printed(
        r#"
        local rule = _G.rule("Frame")
        print(rule:GetDefaultPropertyTransition())
        rule:SetDefaultPropertyTransition(TweenInfo.new(2))
        rule:SetPropertyTransition("BackgroundTransparency", TweenInfo.new(1, Enum.EasingStyle.Linear))
        rule:SetPropertyTransition("Size", "$Slow")
        -- What cannot be one is passed over in silence.
        rule:SetPropertyTransition("Rotation", 5)
        rule:SetPropertyTransition("Position", function() end)
        local all = rule:GetPropertyTransitions()
        print(rule:GetDefaultPropertyTransition().Time, all.BackgroundTransparency.Time, all.Size, all.Rotation, all.Position)
        rule:SetPropertyTransition("Size", nil)
        print(rule:GetPropertyTransitions().Size)
        rule:SetPropertyTransitions({ BackgroundTransparency = TweenInfo.new(1, Enum.EasingStyle.Linear) })
        print(rule:GetDefaultPropertyTransition())
        print(pcall(function() return rule.GetPropertyTransition end))
        rule.Parent = _G.sheet
        _G.moving = rule
        "#,
    );
    let last = "GetPropertyTransition is not a valid member of StyleRule";
    assert_eq!(told[..4], ["nil", "2 1 $Slow nil nil", "nil", "nil"]);
    assert!(told[4].contains(last), "{told:?}");
    world.frame(&[]);
    world.printed("_G.moving:SetProperty('BackgroundTransparency', 1)");
    for _ in 0..30 {
        world.frame(&[]);
    }
    let now = world.printed("print(_G.frame:GetStyled('BackgroundTransparency'))");
    let now: f32 = now[0].parse().unwrap();
    assert!((0.3..0.7).contains(&now), "{now}");
    world.assert_no_errors();
}
