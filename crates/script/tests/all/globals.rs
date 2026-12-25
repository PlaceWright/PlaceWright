//! The globals and the libraries beyond Luau's own.

mod support;

use placewright_core::Value;
use placewright_script::OutputLevel;
use support::World;

fn check(source: &str, expected: &[&str]) {
    let w = World::real();
    w.run(source);
    w.steps(10);
    w.assert_no_errors();
    assert_eq!(w.lines(), expected);
}

#[test]
fn every_documented_global_and_library_function_is_there() {
    check(
        r#"
        local function has(name, table, members)
            for member in members:gmatch("%S+") do
                if table[member] == nil then print("missing", name, member) end
            end
        end
        has("globals", getfenv(), "_G _VERSION assert collectgarbage error gcinfo getfenv"
            .. " getmetatable ipairs loadstring newproxy next pairs pcall print rawequal rawget"
            .. " rawlen rawset require select setfenv setmetatable tonumber tostring type unpack"
            .. " xpcall Enum game shared workspace delay elapsedTime printidentity settings spawn"
            .. " stats tick time typeof UserSettings version wait warn ypcall Game Workspace")
        has("bit32", bit32, "arshift band bnot bor btest bxor byteswap countlz countrz extract"
            .. " replace lrotate lshift rrotate rshift")
        has("buffer", buffer, "create fromstring tostring len readbits readi8 readu8 readi16 readu16"
            .. " readi32 readu32 readf32 readvectorf32x2 readvectorf32x3 readf64 writebits writei8"
            .. " writeu8 writei16 writeu16 writei32 writeu32 writef32 writevectorf32x2"
            .. " writevectorf32x3 writef64 readstring writestring copy fill")
        has("coroutine", coroutine, "close create finally isyieldable resume running status wrap yield")
        has("debug", debug, "traceback info profilebegin profileend getmemorycategory"
            .. " setmemorycategory resetmemorycategory dumpcodesize")
        has("math", math, "e huge nan phi pi sqrt2 tau abs acos asin atan atan2 ceil clamp cos cosh"
            .. " deg exp floor fmod frexp isfinite isinf isnan ldexp lerp log log10 map max min modf"
            .. " noise pow rad random randomseed round sign sin sinh sqrt tan tanh")
        has("os", os, "clock date difftime time")
        has("string", string, "byte char find format gmatch gsub len lower match pack packsize rep"
            .. " reverse split sub unpack upper")
        has("table", table, "clear clone concat create find foreach foreachi freeze getn insert"
            .. " isfrozen maxn move pack remove sort unpack")
        has("task", task, "spawn defer delay wait cancel")
        has("utf8", utf8, "charpattern char codes codepoint len offset graphemes nfcnormalize"
            .. " nfdnormalize")
        has("vector", vector, "zero one create magnitude normalize cross dot angle floor ceil abs"
            .. " sign clamp lerp max min")
        print("checked")
        "#,
        &["checked"],
    );
}

#[test]
fn the_added_library_functions_do_what_is_documented() {
    check(
        r#"
        print(math.isnan(0 / 0), math.isnan(1), math.isinf(-1 / 0), math.isfinite(1 / 0), math.isfinite(2))
        print(math.lerp(2, 4, 0.25), math.lerp(1, 3, 1), math.map(5, 0, 10, 20, 40))
        print(math.nan ~= math.nan, math.tau == 2 * math.pi, math.floor(math.phi * 1000))
        print(pcall(math.lerp, 1, "x", 2))
        local b = buffer.create(12)
        buffer.writevectorf32x3(b, 0, Vector3.new(1, 2, 3))
        print(buffer.readvectorf32x3(b, 0), buffer.readvectorf32x2(b, 4))
        print(pcall(buffer.writevectorf32x3, b, 4, Vector3.new(9, 9, 9)))
        print(buffer.readf32(b, 4))
        print(#utf8.nfdnormalize("é"), #utf8.nfcnormalize("e\u{301}"))
        for first, last in utf8.graphemes("ae\u{301}🇬🇧") do print(first, last) end
        print(debug.setmemorycategory("mine"), debug.getmemorycategory())
        debug.resetmemorycategory()
        debug.profilebegin("work") debug.profileend()
        print(pcall(debug.dumpcodesize))
        "#,
        &[
            "true false true false true",
            "2.5 3 30",
            "true true 1618",
            "false invalid argument #2 to 'lerp' (number expected, got string)",
            "1, 2, 3 2, 3, 0",
            "false buffer access out of bounds",
            "2",
            "3 2",
            "1 1",
            "2 4",
            "5 12",
            " mine",
            "false debug.dumpcodesize can only be called from the command bar",
        ],
    );
}

#[test]
fn a_coroutine_tells_what_finally_registered_how_it_ended() {
    check(
        r#"
        local function watch(name, thread)
            coroutine.finally(thread, function(...) print(name, "first", ...) end)
            coroutine.finally(thread, function(...) print(name, "last", ...) end)
            return thread
        end
        print(coroutine.resume(watch("done", coroutine.create(function() return 1, 2 end))))
        print(coroutine.resume(watch("broken", coroutine.create(function() error("no", 0) end))))
        print(coroutine.close(watch("closed", coroutine.create(print))))
        task.cancel(watch("cancelled", task.delay(1, print)))
        watch("waited", task.spawn(function() task.wait() return "late" end))
        print(pcall(coroutine.finally, coroutine.create(print), 5))
        "#,
        &[
            "done last finished 1 2",
            "done first finished 1 2",
            "true 1 2",
            "broken last error no",
            "broken first error no",
            "false no",
            "closed last cancelled",
            "closed first cancelled",
            "true",
            "cancelled last cancelled",
            "cancelled first cancelled",
            "false invalid argument #2 to 'finally' (function expected, got number)",
            "waited last finished late",
            "waited first finished late",
        ],
    );
}

#[test]
fn the_older_globals_work() {
    check(
        r#"
        print(Game == game, Workspace == workspace, shared ~= _G, ypcall(error, "x"))
        shared.kept = 5
        print(shared.kept, typeof(tick()), typeof(elapsedTime()), typeof(version()), time())
        spawn(function(waited, now) print("spawned", waited >= 0.029, now == time()) end)
        delay(0.1, function(waited) print("delayed", waited >= 0.1) end)
        print(collectgarbage("count") > 0, pcall(collectgarbage, "collect"))
        printidentity()
        printidentity("I am")
        print(getmetatable(game), getmetatable("").__index == string, pcall(setmetatable, game, {}))
        "#,
        &[
            "true true true false x",
            "5 number number string 0",
            "true false collectgarbage must be called with 'count'; use gcinfo() instead",
            "Current identity is 2",
            "I am 2",
            "The metatable is locked true false invalid argument #1 to 'setmetatable' (table expected, got Instance)",
            "spawned true true",
            "delayed true",
        ],
    );
}

#[test]
fn loadstring_works_only_where_the_place_allows_it() {
    let source = r#"
        local f, problem = loadstring("local x = ... return x + offset")
        offset = 5
        print(f and f(2), problem)
        print(loadstring("return ="))
    "#;
    let w = World::real();
    w.run(source);
    assert!(w.errors()[0].contains("loadstring() is not available"));
    let w = World::real();
    let service = w.service("ServerScriptService");
    w.model
        .borrow_mut()
        .set_unchecked(service, "LoadStringEnabled", Value::Bool(true))
        .unwrap();
    w.run(source);
    w.assert_no_errors();
    let lines = w.lines();
    assert_eq!(lines[0], "7 nil");
    assert!(
        lines[1].starts_with("nil [string \"return =\"]:1:"),
        "{lines:?}"
    );
    // A client never has it.
    let w = World::real();
    w.runtime.follow_server();
    w.run(source);
    assert!(w.errors()[0].contains("loadstring() is not available"));
}

#[test]
fn the_settings_objects_answer() {
    check(
        r#"
        local user = UserSettings()
        local game_settings = user:GetService("UserGameSettings")
        print(user == UserSettings(), user.GameSettings == game_settings, user.ClassName)
        print(game_settings.MouseSensitivity, game_settings:GetCameraYInvertValue())
        game_settings.RotationType = Enum.RotationType.CameraRelative
        print(game_settings.RotationType, game_settings:InFullScreen(), game_settings:InStudioMode())
        user:Reset()
        print(game_settings.RotationType, user:IsUserFeatureEnabled("UserAny"))
        print(game_settings:GetOnboardingCompleted("a"), game_settings:SetOnboardingCompleted("a"))
        print(game_settings:GetOnboardingCompleted("a"))
        print(pcall(settings))
        print(stats() == game:GetService("Stats"), stats():GetTotalMemoryUsageMb() > 0)
        local before = stats().InstanceCount
        Instance.new("Folder", workspace)
        print(stats().InstanceCount - before)
        "#,
        &[
            "true true UserSettings",
            "1 1",
            "Enum.RotationType.CameraRelative false false",
            "Enum.RotationType.MovementRelative false",
            "false nil",
            "true",
            "false The current thread cannot call 'settings' (lacking capability Plugin)",
            "true true",
            "1",
        ],
    );
}

#[test]
fn the_log_keeps_and_tells_what_was_written() {
    let w = World::real();
    w.run(
        r#"
        local LogService = game:GetService("LogService")
        LogService.MessageOut:Connect(function(text, kind, context)
            -- What a listener writes is not told again.
            print("heard", text, kind.Name, context and context.val)
        end)
        print("one")
        warn("two")
        LogService:Info("Value = {{result}}: {val} {none}", { val = 42 })
        LogService:Output("in {part}", { part = workspace, 7, f = print })
        local ok, thrown = pcall(function() LogService:Error("Failed: {why}", { why = "late" }) end)
        print(ok, tostring(thrown), thrown.message, thrown.template, thrown.context.why)
        LogService:Log(Enum.MessageType.MessageWarning, "logged")
        local history = LogService:GetLogHistory()
        print(#history, history[1].message, history[2].messageType, history[3].context.val,
            history[4].context["1"], history[4].context.f, history[4].context.part)
        LogService:ClearOutput()
        print(#LogService:GetLogHistory())
        "#,
    );
    w.steps(2);
    let printed: Vec<String> = w.of(OutputLevel::Print);
    assert_eq!(
        printed,
        [
            "one",
            "Value = {result}: 42 {none}",
            "in Workspace",
            "false Failed: late Failed: late Failed: {why} late",
            "7 one Enum.MessageType.MessageWarning 42 7 <function> Workspace",
            "0",
            "heard one MessageOutput nil",
            "heard two MessageWarning nil",
            "heard Value = {result}: 42 {none} MessageInfo 42",
            "heard in Workspace MessageOutput nil",
            "heard Failed: late MessageError nil",
            "heard false Failed: late Failed: late Failed: {why} late MessageOutput nil",
            "heard logged MessageWarning nil",
            "heard 7 one Enum.MessageType.MessageWarning 42 7 <function> Workspace MessageOutput nil",
            "heard 0 MessageOutput nil",
        ]
    );
    assert_eq!(w.of(OutputLevel::Warn), ["two", "logged"]);
}

#[test]
fn a_logger_tells_those_above_it() {
    let w = World::real();
    w.run(
        r#"
        local LogService = game:GetService("LogService")
        local combat = LogService:GetLogger("Combat")
        local damage = combat:GetLogger("Damage")
        print(damage.Name, damage.FullPath, combat:GetLogger("Damage") == damage)
        combat.MessageOut:Connect(function(text, kind) print("combat", text, kind.Name) end)
        damage.MessageOut:Connect(function(text) print("damage", text) end)
        LogService:GetLogger("Other").MessageOut:Connect(function() print("never") end)
        damage:Error("lost {n}", { n = 3 })
        print(pcall(function() combat:GetLogger("a.b") end))
        "#,
    );
    w.steps(1);
    assert_eq!(w.of(OutputLevel::Error), ["lost 3"]);
    assert_eq!(
        w.of(OutputLevel::Print),
        [
            "Damage Combat.Damage true",
            "false test:10: Logger name cannot contain '.' or control characters",
            "damage lost 3",
            "combat lost 3 MessageError",
        ]
    );
}

#[test]
fn an_error_no_script_caught_is_told_with_its_script() {
    let w = World::real();
    let server = w.service("ServerScriptService");
    w.add_script(
        "Script",
        "Bad",
        server,
        "local function f()\n\terror('oh')\nend\nf()",
    );
    w.run(
        r#"
        game:GetService("ScriptContext").Error:Connect(function(message, trace, script)
            print(message, script:GetFullName())
            print(trace)
        end)
        "#,
    );
    w.runtime.start_scripts();
    w.steps(1);
    assert_eq!(
        w.of(OutputLevel::Print),
        [
            "ServerScriptService.Bad:2: oh ServerScriptService.Bad",
            "ServerScriptService.Bad:2: in function 'f'\nServerScriptService.Bad:4: in function <ServerScriptService.Bad:1>",
        ]
    );
}

#[test]
fn a_wrapped_coroutine_tells_too_and_behaves_as_luaus_own() {
    check(
        r#"
        local function wrapped(body)
            return coroutine.wrap(function(...)
                coroutine.finally(coroutine.running(), print)
                return body(...)
            end)
        end
        local count = wrapped(function(first)
            for n = first, first + 1 do coroutine.yield(n, "more") end
            return "end"
        end)
        print(count(3))
        print(count())
        print(count())
        print(pcall(count))
        print(pcall(wrapped(function() error("no", 0) end)))
        print(pcall(coroutine.wrap, 5))
        "#,
        &[
            "3 more",
            "4 more",
            "finished end",
            "end",
            "false cannot resume dead coroutine",
            "error no",
            "false no",
            "false invalid argument #1 to 'wrap' (function expected, got number)",
        ],
    );
}

#[test]
fn the_graphics_quality_is_the_one_the_player_chose() {
    let w = World::real();
    w.run(
        r#"
        local settings = UserSettings().GameSettings
        print(settings.SavedQualityLevel)
        settings:GetPropertyChangedSignal("SavedQualityLevel"):Connect(function()
            print("now", settings.SavedQualityLevel.Name)
        end)
        "#,
    );
    w.runtime.set_quality(Some(3));
    w.runtime.step(1.0 / 60.0);
    w.run(
        r#"
        local settings = UserSettings():GetService("UserGameSettings")
        print(pcall(function() settings.SavedQualityLevel = Enum.SavedQualitySetting.QualityLevel9 end))
        UserSettings():Reset()
        print(settings.SavedQualityLevel.Value)
        "#,
    );
    w.runtime.set_quality(None);
    w.runtime.step(1.0 / 60.0);
    assert_eq!(
        w.lines(),
        [
            "Enum.SavedQualitySetting.Automatic",
            "now QualityLevel3",
            "false test:3: The current thread cannot set 'render quality level' (lacking capability RobloxScript)",
            "3",
            "now Automatic",
        ]
    );
    // One asked for only after the player chose is told all the same.
    let late = World::real();
    late.runtime.set_quality(Some(10));
    late.run("print(UserSettings().GameSettings.SavedQualityLevel)");
    assert_eq!(late.lines(), ["Enum.SavedQualitySetting.QualityLevel10"]);
}
