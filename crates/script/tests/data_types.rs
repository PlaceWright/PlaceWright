//! The data types beside those of an interface: vectors, frames, dates, random numbers,
//! query parameters, enums and the small older types.

mod support;

use support::World;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    assert_eq!(World::real().printed(source), expected);
}

#[test]
fn a_vector_is_luaus_own() {
    prints(
        "local v = Vector3.new(1, 2, 3)
        print(type(v), typeof(v), v, getmetatable(v))
        print(vector.magnitude(Vector3.new(3, 4, 0)), vector.create(1, 2, 3) == v)
        local t = { [v] = 'found' } print(t[Vector3.new(1, 2, 3)])
        print(v.x, v.Y, v.magnitude == v.Magnitude, v.unit == v.Unit, v:lerp(Vector3.zero, 1))
        print(Vector3.FromNormalId(Enum.NormalId.Left), Vector3.FromAxis(Enum.Axis.Y), Vector3.fromNormalId(Enum.NormalId.Back))
        print(Vector3.max(v, Vector3.new(0, 5, 0)), Vector3.min(v, Vector3.new(0, 5, 0)))
        print(v:isClose(Vector3.new(1, 2, 3.000001)), v:FuzzyEq(Vector3.zero))
        print(math.round(math.deg(Vector3.xAxis:Angle(Vector3.zAxis, Vector3.yAxis))))
        print(v + v, v - v, v * 2, 2 * v, v / 2, v // 2, -v, v * v)",
        &[
            "vector Vector3 1, 2, 3 The metatable is locked",
            "5 true",
            "found",
            "1 2 true true 0, 0, 0",
            "-1, 0, 0 0, 1, 0 0, 0, 1",
            "1, 5, 3 0, 2, 0",
            "true false",
            "-90",
            "2, 4, 6 0, 0, 0 2, 4, 6 2, 4, 6 0.5, 1, 1.5 0, 1, 1 -1, -2, -3 1, 4, 9",
        ],
    );
    World::real().refuses(&[
        ("Vector3.zero.Nope", "Nope is not a valid member of Vector3"),
        (
            "(function() local v = Vector3.zero v.X = 1 end)()",
            "X cannot be assigned to",
        ),
    ]);
}

#[test]
fn frames() {
    prints(
        "local r = math.rad
        local f = CFrame.fromEulerAngles(r(10), r(20), r(30), Enum.RotationOrder.ZXY)
        local x, y, z = f:ToEulerAngles(Enum.RotationOrder.ZXY)
        print(math.round(math.deg(x)), math.round(math.deg(y)), math.round(math.deg(z)))
        print(CFrame.fromEulerAngles(1, 0.5, 0.25) == CFrame.Angles(1, 0.5, 0.25))
        local axis, angle = CFrame.fromAxisAngle(Vector3.yAxis, 0.5):ToAxisAngle()
        print(axis, angle)
        print(math.round(100 * CFrame.Angles(0, 1, 0):AngleBetween(CFrame.new(5, 5, 5))))
        print(CFrame.new(1, 2, 3, 2, 0, 0, 0, 3, 0, 0, 0, 4):Orthonormalize())
        print((CFrame.fromRotationBetweenVectors(Vector3.yAxis, Vector3.xAxis) * Vector3.yAxis):FuzzyEq(Vector3.xAxis))
        print(#{CFrame.identity:components()}, #{CFrame.identity:toEulerAnglesXYZ()}, CFrame.new(1, 2, 3).p)",
        &[
            "10 20 30",
            "true",
            "0, 1, 0 0.5",
            "100",
            "1, 2, 3, 1, 0, 0, 0, 1, 0, 0, 0, 1",
            "true",
            "12 3 1, 2, 3",
        ],
    );
}

#[test]
fn contrast_of_colours() {
    prints(
        "local black, white = Color3.new(), Color3.new(1, 1, 1)
        print(black:GetLuminance(), white:GetLuminance())
        print(math.round(black:GetContrastRatio(white)), white:GetContrastRatio(white))
        print(white:GetContrastingColor(), black:GetContrastingColor(), white:GetContrastingColor(white, Color3.new(1, 0, 0)))",
        &["0 1", "21 1", "0, 0, 0 1, 1, 1 1, 0, 0"],
    );
}

#[test]
fn the_small_older_types() {
    prints(
        "local a = Axes.new(Enum.Axis.X, Enum.NormalId.Top)
        print(typeof(a), a, a.X, a.Y, a.Z, a.Top, a.Left, a.Front)
        local f = Faces.new(Enum.NormalId.Front, 'Nope', Enum.NormalId.Top)
        print(typeof(f), f, f.Front, f.Top, f.Left)
        local r = Ray.new(Vector3.new(0, 1, 0), Vector3.new(0, 0, 2))
        print(typeof(r), r, r.Unit.Direction, r.Unit:ClosestPoint(Vector3.new(3, 1, 5)), r.Unit:Distance(Vector3.new(3, 1, 5)))
        print(r.Unit:ClosestPoint(Vector3.new(0, 0, -5)), r == Ray.new(Vector3.yAxis, Vector3.new(0, 0, 2)))
        local v = Vector2int16.new(5, -3)
        print(typeof(v), v, v.X, v.y, v + v, v * 2, v / 2, v == Vector2int16.new(5, -3))
        print(Vector3int16.new(32768, 1.9, -1.1), Vector3int16.new(1, 2, 3) * Vector3int16.new(2, 2, 2), Vector3int16.new(1, 2, 3).z)
        local s = SecurityCapabilities.new(Enum.SecurityCapability.Basic)
        print(typeof(s), s:Contains(Enum.SecurityCapability.Basic), s:Contains(Enum.SecurityCapability.Audio))
        print(s:Add(Enum.SecurityCapability.Audio):Contains(Enum.SecurityCapability.Audio), s:Remove(s) == SecurityCapabilities.new())
        print(SecurityCapabilities.fromCurrent():Contains(s))",
        &[
            "Axes X, Y true true false true true false",
            "Faces Top, Front true true false",
            "Ray {0, 1, 0}, {0, 0, 2} 0, 0, 1 0, 1, 5 3",
            "0, 1, 0 true",
            "Vector2int16 5, -3 5 -3 10, -6 10, -6 2, -1 true",
            "-32768, 1, -2 2, 4, 6 3",
            "SecurityCapabilities true false",
            "true true",
            "true",
        ],
    );
}

#[test]
fn brick_colours_from_the_palette() {
    prints(
        "print(BrickColor.palette(87), BrickColor.New('Bright red').name, typeof(BrickColor.random()))
        local seen = {} for i = 1, 200 do seen[BrickColor.Random().Name] = true end
        local n = 0 for _ in seen do n += 1 end print(n > 50)",
        &["White Bright red BrickColor", "true"],
    );
    World::real().refuses(&[(
        "BrickColor.palette(128)",
        "BrickColor.palette: the index must be from 0 to 127",
    )]);
}

#[test]
fn enums_list_and_find_their_items() {
    prints(
        "print(#Enum:GetEnums() > 100, typeof(Enum:GetEnums()[1]), typeof(Enum))
        local items = Enum.Axis:GetEnumItems()
        print(#items, items[1], items[1] == Enum.Axis.X, typeof(items[1]))
        print(Enum.Material:FromName('Wood'), Enum.Material:FromValue(512), Enum.Material:FromName('No'), Enum.Material:FromValue(1.5))
        print(Enum.Axis.X:IsA('Axis'), Enum.Axis.X:IsA('NormalId'), Enum.Axis.X.EnumType == Enum.Axis)
        print(({ [Enum.Axis] = 1 })[Enum.Axis])",
        &[
            "true Enum Enums",
            "3 Enum.Axis.X true EnumItem",
            "Enum.Material.Wood Enum.Material.Wood nil nil",
            "true false true",
            "1",
        ],
    );
}

#[test]
fn physical_properties() {
    prints(
        "local p = PhysicalProperties.new(Enum.Material.Ice)
        print(typeof(p), p.Density > 0.9, p.FrictionWeight, p == PhysicalProperties.new(Enum.Material.Ice))
        local q = PhysicalProperties.new(500, 0.5, 0.25)
        print(q.Density, q.Friction, q.Elasticity, q.FrictionWeight, q.ElasticityWeight)
        print(PhysicalProperties.new(1, 1, 1, 1, 1, 0.5).AcousticAbsorption)
        local part = Instance.new('Part')
        print(part.CustomPhysicalProperties)
        part.CustomPhysicalProperties = q print(part.CustomPhysicalProperties == q)
        part.CustomPhysicalProperties = nil print(part.CustomPhysicalProperties)",
        &[
            "PhysicalProperties true 3 true",
            "100 0.5 0.25 1 1",
            "0.5",
            "nil",
            "true",
            "nil",
        ],
    );
}

#[test]
fn content() {
    prints(
        "local c = Content.fromUri('rbxassetid://5')
        print(typeof(c), c.SourceType, c.Uri, c.Object, c == Content.fromAssetId(5))
        print(Content.none.SourceType, Content.none.Uri, Content.fromUri('') == Content.none, Content.fromAssetId(0) == Content.none)
        local folder = Instance.new('Folder')
        local o = Content.fromObject(folder) print(o.SourceType, o.Object == folder, o.Uri)
        local image = Instance.new('ImageLabel')
        image.ImageContent = c print(image.Image, image.ImageContent == c)",
        &[
            "Content Enum.ContentSourceType.Uri rbxassetid://5 nil true",
            "Enum.ContentSourceType.None nil true true",
            "Enum.ContentSourceType.Object true nil",
            "rbxassetid://5 true",
        ],
    );
}

#[test]
fn waypoints_and_the_keys_of_curves() {
    prints(
        "local w = PathWaypoint.new(Vector3.new(1, 2, 3), Enum.PathWaypointAction.Jump, 'Gap')
        print(typeof(w), w.Position, w.Action, w.Label, w == PathWaypoint.new(w.Position, w.Action, 'Gap'))
        local k = FloatCurveKey.new(1, 2)
        print(typeof(k), k.Time, k.Value, k.Interpolation, k.LeftTangent, k.RightTangent)
        k.RightTangent = 0.5 print(k.RightTangent)
        k.Interpolation = Enum.KeyInterpolationMode.Linear print(k.RightTangent)
        print(pcall(function() k.RightTangent = 1 end))
        local r = RotationCurveKey.new(1, CFrame.identity, Enum.KeyInterpolationMode.Constant)
        print(typeof(r), r.Value == CFrame.identity, r.Interpolation)
        print(ValueCurveKey.new(0, 'text').Value)
        local p = Path2DControlPoint.new(UDim2.fromOffset(1, 2)) print(typeof(p), p.Position, p.LeftTangent)",
        &[
            "PathWaypoint 1, 2, 3 Enum.PathWaypointAction.Jump Gap true",
            "FloatCurveKey 1 2 Enum.KeyInterpolationMode.Cubic nil nil",
            "0.5",
            "nil",
            "false test:7: RightTangent can only be set on a key whose Interpolation is Cubic",
            "RotationCurveKey true Enum.KeyInterpolationMode.Constant",
            "text",
            "Path2DControlPoint {0, 1}, {0, 2} {0, 0}, {0, 0}",
        ],
    );
}

#[test]
fn random_numbers_follow_their_seed() {
    prints(
        "local a, b = Random.new(7), Random.new(7)
        print(typeof(a), a:NextInteger(1, 1000) == b:NextInteger(1, 1000), a:NextNumber() == b:NextNumber())
        local c = a:Clone() print(a:NextNumber() == c:NextNumber(), a:NextNumber() == b:NextNumber())
        local low, high = 9, 0
        for i = 1, 500 do local n = a:NextInteger(3, 1) low, high = math.min(low, n), math.max(high, n) end
        print(low, high)
        local inside = true
        for i = 1, 500 do local n = a:NextNumber(-2, 5) inside = inside and n >= -2 and n < 5 end
        print(inside, math.abs(a:NextUnitVector().Magnitude - 1) < 1e-5)
        local list = { 1, 2, 3, 4, 5, 6, 7, 8, 9 } a:Shuffle(list)
        print(#list, table.concat(list) ~= '123456789') table.sort(list) print(table.concat(list))
        print(Random.new(1.9):NextNumber() == Random.new(1):NextNumber(), Random.new(0/0):NextNumber() == Random.new(0):NextNumber())
        print(Random.new():NextNumber() ~= Random.new():NextNumber())",
        &[
            "Random true true",
            "true false",
            "1 3",
            "true true",
            "9 true",
            "123456789",
            "true true",
            "true",
        ],
    );
}

#[test]
fn a_seed_of_the_hosts_changes_what_is_random() {
    let first = |seed: Option<u64>| {
        let world = World::real();
        if let Some(seed) = seed {
            world.runtime.set_random_seed(seed);
        }
        world.printed("print(math.random(), Random.new():NextNumber(), BrickColor.random())")
    };
    assert_eq!(first(None), first(None));
    assert_eq!(first(Some(5)), first(Some(5)));
    assert_ne!(first(Some(5)), first(Some(6)));
}

#[test]
fn dates() {
    prints(
        "local d = DateTime.fromUniversalTime(1986, 9, 4, 20, 30, 25, 7)
        print(typeof(d), d, d.UnixTimestamp, d.UnixTimestampMillis, d == DateTime.fromUnixTimestampMillis(tostring(d) + 0))
        local t = d:ToUniversalTime() print(t.Year, t.Month, t.Day, t.Hour, t.Minute, t.Second, t.Millisecond)
        for _, f in { 'LT', 'LTS', 'L', 'l', 'LL', 'll', 'LLL', 'lll', 'LLLL', 'llll' } do
            print(d:FormatUniversalTime(f, 'en-us') .. ' | ' .. d:FormatUniversalTime(f, 'zh-cn'))
        end
        print(d:FormatUniversalTime('YY YYYY M MM MMM MMMM D DD DDD DDDD d dd ddd dddd', 'en-us'))
        print(d:FormatUniversalTime('H HH h hh m mm s ss S SS SSS A a', 'en-us'))
        print(d:FormatUniversalTime('LL', 'fr-fr') .. ' | ' .. d:FormatUniversalTime('LL', 'es') .. ' | ' .. d:FormatUniversalTime('LL', 'xx'))
        print(DateTime.fromUnixTimestamp(1577961045):ToIsoDate(), DateTime.fromIsoDate('2020-01-02T10:30:45Z').UnixTimestamp, DateTime.fromIsoDate('soon'))
        print(DateTime.fromUniversalTime(2020, 1, 1, 0, 90):ToIsoDate(), DateTime.fromUniversalTime().UnixTimestamp)
        print(pcall(DateTime.fromUniversalTime, 2021, 2, 29))",
        &[
            "DateTime 526249825007 526249825 526249825007 true",
            "1986 9 4 20 30 25 7",
            "8:30 PM | 20:30",
            "8:30:25 PM | 20:30:25",
            "09/04/1986 | 1986/09/04",
            "9/4/1986 | 1986/9/4",
            "September 4, 1986 | 1986年9月4日",
            "Sep 4, 1986 | 1986年9月4日",
            "September 4, 1986 8:30 PM | 1986年9月4日晚上8点30分",
            "Sep 4, 1986 8:30 PM | 1986年9月4日 20:30",
            "Thursday, September 4, 1986 8:30 PM | 1986年9月4日星期四晚上8点30分",
            "Thu, Sep 4, 1986 8:30 PM | 1986年9月4日星期四 20:30",
            "86 1986 9 09 Sep September 4 04 247 247 4 Th Thu Thursday",
            "20 20 8 08 30 30 25 25 0 00 007 PM pm",
            "4 septembre 1986 | 4 de septiembre de 1986 | September 4, 1986",
            "2020-01-02T10:30:45Z 1577961045 nil",
            "2020-01-01T01:30:00Z 0",
            "false Invalid date: the values do not name a day of the calendar",
        ],
    );
}

#[test]
fn the_hosts_clock_tells_the_time() {
    let world = World::real();
    world.runtime.set_wall_clock(|| 1_577_961_045.25);
    world.runtime.set_local_offset(|_| 7200.0);
    let printed = world.printed(
        "print(os.time(), DateTime.now().UnixTimestampMillis, os.date('!%H:%M'), os.date('%H:%M'))
        local now = DateTime.now() print(now:ToLocalTime().Hour, now:FormatLocalTime('LT', 'en-us'))
        print(DateTime.fromLocalTime(2020, 1, 2, 12, 30, 45).UnixTimestamp)",
    );
    assert_eq!(
        printed,
        [
            "1577961045 1577961045250 10:30 12:30",
            "12 12:30 PM",
            "1577961045"
        ]
    );
    // Without one, time is the scheduler's.
    let world = World::real();
    assert_eq!(world.printed("print(os.time(), os.clock())"), ["0 0"]);
}

#[test]
fn query_parameters() {
    prints(
        "local p = RaycastParams.new()
        print(typeof(p), #p.FilterDescendantsInstances, p.FilterType, p.IgnoreWater, p.CollisionGroup, p.RespectCanCollide, p.BruteForceAllSlow)
        print(p.ExcludeInstances, p.IncludeInstances, p.Margin, p.SizeGradient)
        p.FilterDescendantsInstances = { workspace } p:AddToFilter(game) p:AddToFilter({ workspace })
        p.FilterType = Enum.RaycastFilterType.Include p.ExcludeInstances = { game } p.CollisionGroup = 'Walls'
        print(#p.FilterDescendantsInstances, p.FilterType, p.ExcludeInstances[1], p.CollisionGroup)
        p.FilterType = Enum.RaycastFilterType.Blacklist print(p.FilterType)
        local o = OverlapParams.new() o.MaxParts = 5 print(typeof(o), o.MaxParts, o.Tolerance)",
        &[
            "RaycastParams 0 Enum.RaycastFilterType.Exclude false Default false false",
            "nil nil 0 0",
            "3 Enum.RaycastFilterType.Include Game Walls",
            "Enum.RaycastFilterType.Exclude",
            "OverlapParams 5 0",
        ],
    );
    World::real().refuses(&[
        (
            "RaycastParams.new().MaxParts",
            "MaxParts is not a valid member of RaycastParams",
        ),
        (
            "(function() RaycastParams.new().Margin = -1 end)()",
            "Margin must be finite and at least 0",
        ),
    ]);
}
