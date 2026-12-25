//! `Lighting` from scripts: its methods, and when `LightingChanged` fires.

mod support;

use support::World;

fn said(source: &str) -> Vec<String> {
    let world = World::real();
    world.runtime.run_source("test", source);
    for _ in 0..30 {
        world.runtime.step(1.0 / 60.0);
    }
    let output = world.output.take();
    output.into_iter().map(|(_, text)| text).collect()
}

#[test]
fn the_time_of_day_is_told_and_set_in_minutes() {
    let said = said(
        r#"
        local lighting = game:GetService("Lighting")
        lighting.TimeOfDay = "06:30:00"
        print(lighting:GetMinutesAfterMidnight())
        lighting:SetMinutesAfterMidnight(60 * 25)
        print(lighting.ClockTime, lighting:getMinutesAfterMidnight())
        lighting:setMinutesAfterMidnight(-60)
        print(lighting.ClockTime, lighting:GetMoonPhase())
        print(pcall(lighting.SetMinutesAfterMidnight, lighting))
        "#,
    );
    let last = "false Argument 1 missing or nil";
    assert_eq!(said, ["390", "1 60", "23 0.75", last]);
}

#[test]
fn the_sun_and_the_moon_are_across_from_each_other() {
    let said = said(
        r#"
        local lighting = game:GetService("Lighting")
        lighting.GeographicLatitude = 23.5
        lighting.ClockTime = 12
        print(lighting:GetSunDirection():FuzzyEq(Vector3.yAxis, 1e-4))
        print(lighting:GetMoonDirection():FuzzyEq(-Vector3.yAxis, 1e-4))
        "#,
    );
    assert_eq!(said, ["true", "true"]);
}

#[test]
fn lighting_changed_says_whether_the_sky_did() {
    let said = said(
        r#"
        local lighting = game:GetService("Lighting")
        lighting.LightingChanged:Connect(function(sky) print(sky) end)
        local function step(name, change)
            print(name)
            change()
            task.wait()
        end
        task.spawn(function()
            local sky = Instance.new("Sky")
            local air = Instance.new("Atmosphere")
            -- The service this script made is listened to once it has come.
            task.wait()
            step("time", function() lighting.ClockTime = 3 end)
            step("quiet", function()
                lighting.GlobalShadows = not lighting.GlobalShadows
                lighting.FogEnd = 50
                lighting.Name = "Light"
            end)
            step("sky", function() sky.Parent = lighting end)
            step("stars", function() sky.StarCount = 5 end)
            step("turned", function() sky.SkyboxOrientation = Vector3.xAxis end)
            step("air", function() air.Parent = lighting end)
            step("haze", function() air.Haze = 2 end)
            step("gone", function() sky.Parent = nil end)
            step("out", function() sky.StarCount = 6 end)
        end)
        "#,
    );
    let told = "time false quiet sky true stars true turned false air haze false gone true out";
    assert_eq!(said.join(" "), told);
}
