//! The arithmetic of `CFrame`, `Vector3` and `Vector2` from a script. The expected
//! numbers are the ones Studio printed for the same expressions.

mod support;

use support::World;

/// Prints frames and vectors rounded to four decimals, so the last bits of a float do
/// not matter.
const ROUND: &str = r#"
    local function round(n)
        local text = string.format("%.4f", n)
        if text == "-0.0000" then text = "0.0000" end
        return text
    end
    function _G.show(...)
        local out = {}
        for _, value in { ... } do
            local parts = {}
            if typeof(value) == "CFrame" then
                for _, n in { value:GetComponents() } do table.insert(parts, round(n)) end
            elseif typeof(value) == "Vector3" then
                parts = { round(value.X), round(value.Y), round(value.Z) }
            elseif typeof(value) == "Vector2" then
                parts = { round(value.X), round(value.Y) }
            elseif typeof(value) == "number" then
                parts = { round(value) }
            else
                parts = { tostring(value) }
            end
            table.insert(out, table.concat(parts, " "))
        end
        print(table.concat(out, " | "))
    end
    _G.a = CFrame.new(1, 2, 3) * CFrame.Angles(0.3, -0.7, 1.1)
    _G.b = CFrame.new(-4, 5, 6) * CFrame.fromOrientation(-0.4, 2.0, 0.5)
"#;

const A: &str =
    "1.0000 2.0000 3.0000 0.3469 -0.6816 -0.6442 0.7650 0.6030 -0.2260 0.5425 -0.4144 0.7307";

fn world() -> World {
    let world = World::new();
    world.run(ROUND);
    world
}

#[test]
fn frames_are_made_from_positions_angles_and_points_to_look_at() {
    let world = world();
    world.run(
        r#"
        local show, a = _G.show, _G.a
        show(a)
        show(CFrame.new(), CFrame.identity == CFrame.new(), CFrame.new(Vector3.new(1, 2, 3)) == CFrame.new(1, 2, 3))
        show(CFrame.lookAt(Vector3.new(1, 2, 3), Vector3.new(4, -5, 6)))
        show(CFrame.new(Vector3.new(1, 2, 3), Vector3.new(4, -5, 6)))
        show(CFrame.lookAt(Vector3.new(1, 2, 3), Vector3.new(4, -5, 6), Vector3.xAxis))
        show(CFrame.lookAt(Vector3.zero, Vector3.new(0, 5, 0)))
        show(CFrame.lookAlong(Vector3.new(1, 2, 3), Vector3.new(0, 0, 5)))
        show(CFrame.fromAxisAngle(Vector3.new(1, 2, 3), 0.8))
        show(CFrame.new(1, 2, 3, 0.1, 0.2, 0.3, 0.4))
        show(CFrame.new(1, 2, 3, 0, 0, 1, 1, 0, 0, 0, 1, 0))
        show(CFrame.fromMatrix(Vector3.new(1, 2, 3), Vector3.new(0, 0, -1), Vector3.new(0, 1, 0)))
        show(CFrame.fromEulerAnglesXYZ(0.3, -0.7, 1.1) == CFrame.Angles(0.3, -0.7, 1.1),
            CFrame.fromEulerAnglesYXZ(-0.4, 2, 0.5) == CFrame.fromOrientation(-0.4, 2, 0.5))
        show(typeof(a), pcall(CFrame.new, 1, 2, 3, 4))
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            A,
            "0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 | true | true",
            "1.0000 2.0000 3.0000 -0.7071 0.6047 -0.3665 0.0000 0.5183 0.8552 0.7071 0.6047 -0.3665",
            "1.0000 2.0000 3.0000 -0.7071 0.6047 -0.3665 0.0000 0.5183 0.8552 0.7071 0.6047 -0.3665",
            "1.0000 2.0000 3.0000 0.0000 0.9304 -0.3665 0.3939 0.3369 0.8552 0.9191 -0.1444 -0.3665",
            "0.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 -1.0000 -1.0000 0.0000 0.0000",
            "1.0000 2.0000 3.0000 -1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 -1.0000",
            "0.0000 0.0000 0.0000 0.7184 -0.5318 0.4484 0.6185 0.7834 -0.0617 -0.3185 0.3217 0.8917",
            "1.0000 2.0000 3.0000 0.1333 -0.6667 0.7333 0.9333 0.3333 0.1333 -0.3333 0.6667 0.6667",
            "1.0000 2.0000 3.0000 0.0000 0.0000 1.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000",
            "1.0000 2.0000 3.0000 0.0000 0.0000 1.0000 0.0000 1.0000 0.0000 -1.0000 0.0000 0.0000",
            "true | true",
            "CFrame | false | Invalid number of arguments: 4",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn frames_multiply_invert_and_interpolate() {
    let world = world();
    world.run(
        r#"
        local show, a, b = _G.show, _G.a, _G.b
        show(a * b)
        show(a:Inverse())
        show(a:ToObjectSpace(b))
        show(a:ToWorldSpace(b) == a * b, a:Inverse() * b == a:ToObjectSpace(b))
        show(a:Lerp(b, 0.25))
        show(a:Lerp(b, 1.5))
        show(a + Vector3.one)
        show(a - Vector3.one)
        show(a.Rotation, a.Position, a.X, a.Y, a.Z)
        show((a * a:Inverse()):FuzzyEq(CFrame.identity), a:FuzzyEq(b), a:FuzzyEq(a + Vector3.one * 0.01, 0.1))
        show(select('#', a:ToWorldSpace(b, b)), select('#', a:GetComponents()), select('#', a:components()))
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "-7.6612 0.5987 3.1417 -0.0226 -0.9620 0.2720 0.0198 0.2716 0.9622 -0.9995 0.0271 0.0129",
            "-3.5046 0.7190 -1.0958 0.3469 0.7650 0.5425 -0.6816 0.6030 -0.4144 -0.6442 -0.2260 0.7307",
            "2.1881 3.9739 4.7351 -0.2385 0.8935 0.3805 0.9294 0.3236 -0.1772 -0.2815 0.3114 -0.9076",
            "true | true",
            "-0.2500 2.7500 3.7500 0.5278 -0.8460 -0.0755 0.8482 0.5296 -0.0053 0.0445 -0.0613 0.9971",
            "-6.5000 6.5000 7.5000 -0.9489 0.2502 -0.1922 0.2565 0.9665 -0.0078 0.1838 -0.0567 -0.9813",
            "2.0000 3.0000 4.0000 0.3469 -0.6816 -0.6442 0.7650 0.6030 -0.2260 0.5425 -0.4144 0.7307",
            "0.0000 1.0000 2.0000 0.3469 -0.6816 -0.6442 0.7650 0.6030 -0.2260 0.5425 -0.4144 0.7307",
            "0.0000 0.0000 0.0000 0.3469 -0.6816 -0.6442 0.7650 0.6030 -0.2260 0.5425 -0.4144 0.7307 | 1.0000 2.0000 3.0000 | 1.0000 | 2.0000 | 3.0000",
            "true | false | true",
            "2.0000 | 12.0000 | 12.0000",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn frames_move_points_and_directions_between_spaces() {
    let world = world();
    world.run(
        r#"
        local show, a, b = _G.show, _G.a, _G.b
        local v = Vector3.new(1, 2, 3)
        show(a * v, a:PointToWorldSpace(v), a:PointToObjectSpace(v))
        show(a:VectorToWorldSpace(v), a:VectorToObjectSpace(v))
        show(a.LookVector, a.RightVector, a.UpVector)
        show(a.XVector == a.RightVector, a.YVector == a.UpVector, a.ZVector == -a.LookVector)
        show(a:ToEulerAnglesXYZ())
        show(b:ToOrientation())
        show(a:ToEulerAnglesYXZ())
        show(a:PointToWorldSpace(), select('#', a:PointToWorldSpace(v, v)))
        show(CFrame.Angles(0, math.rad(90), 0):ToEulerAnglesXYZ())
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "-1.9490 3.2930 4.9057 | -1.9490 3.2930 4.9057 | 0.0000 0.0000 0.0000",
            "-2.9490 1.2930 1.9057 | 3.5046 -0.7190 1.0958",
            "0.6442 0.2260 -0.7307 | 0.3469 0.7650 0.5425 | -0.6816 0.6030 -0.4144",
            "true | true | true",
            "0.3000 | -0.7000 | 1.1000",
            "-0.4000 | 2.0000 | 0.5000",
            "0.2280 | -0.7226 | 0.9033",
            "1.0000 2.0000 3.0000 | 2.0000",
            "0.0000 | 1.5708 | 0.0000",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn vectors_have_their_products_and_interpolation() {
    let world = world();
    world.run(
        r#"
        local show = _G.show
        local v, w = Vector3.new(1, 2, 3), Vector3.new(-4, 5, 0.5)
        show(v:Dot(w), v:Cross(w), v:Lerp(w, 0.3))
        show(v.Unit, v.Magnitude, v:FuzzyEq(w), v:FuzzyEq(v), v:Angle(w))
        show(v:Max(w), v:Min(w), v // 2, v * w, v / w, -v)
        show(Vector3.xAxis, Vector3.yAxis, Vector3.zAxis)
        local q, r = Vector2.new(3, 4), Vector2.new(-1, 2)
        show(q:Dot(r), q:Cross(r), q:Lerp(r, 0.5), q.Unit, q.Magnitude)
        show(Vector2.xAxis, Vector2.yAxis, q // 2)
        print(Vector3.zero.Unit.X ~= Vector3.zero.Unit.X)
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "7.5000 | -14.0000 -12.5000 13.0000 | -0.5000 2.9000 2.2500",
            "0.2673 0.5345 0.8018 | 3.7417 | false | true | 1.2534",
            "1.0000 5.0000 3.0000 | -4.0000 2.0000 0.5000 | 0.0000 1.0000 1.0000 | -4.0000 10.0000 1.5000 | -0.2500 0.4000 6.0000 | -1.0000 -2.0000 -3.0000",
            "1.0000 0.0000 0.0000 | 0.0000 1.0000 0.0000 | 0.0000 0.0000 1.0000",
            "5.0000 | 10.0000 | 1.0000 3.0000 | 0.6000 0.8000 | 5.0000",
            "1.0000 0.0000 | 0.0000 1.0000 | 1.0000 2.0000",
            "true",
        ]
    );
    world.assert_no_errors();
}

#[test]
fn wrong_operands_and_arguments_raise() {
    let world = world();
    world.run(
        r#"
        local a, v = _G.a, Vector3.new(1, 2, 3)
        print(pcall(function() return a * 2 end))
        print(pcall(function() return v * a end))
        print(pcall(function() return a + a end))
        print(pcall(function() return a / 2 end))
        print(pcall(function() return a:Lerp(1, 2) end))
        print(pcall(function() return v:Dot() end))
        print(pcall(function() return v.Dot(1, v) end))
        print(pcall(function() return a.Nope end))
        print(pcall(function() return v.Inverse end))
        print(pcall(function() return CFrame.lookAt(v) end))
        print(pcall(function() return Vector2.one:Lerp(v, 1) end))
    "#,
    );
    assert_eq!(
        world.lines(),
        [
            "false test:3: invalid argument #2 (Vector3 expected, got number)",
            "false test:4: invalid argument #1 (CFrame expected, got Vector3)",
            "false test:5: invalid argument #2 (Vector3 expected, got CFrame)",
            "false test:6: attempt to perform arithmetic (div) on CFrame",
            "false test:7: invalid argument #2 to 'Lerp' (CFrame expected, got number)",
            "false test:8: missing argument #2 (Vector3 expected)",
            "false test:9: Expected ':' not '.' calling member function Dot",
            "false test:10: Nope is not a valid member of CFrame",
            "false test:11: Inverse is not a valid member of Vector3",
            "false test:12: missing argument #2 to 'lookAt' (Vector3 expected)",
            "false test:13: invalid argument #2 to 'Lerp' (Vector2 expected, got Vector3)",
        ]
    );
}
