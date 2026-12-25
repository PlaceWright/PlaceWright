//! `TextService`.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_roles::{FilterRequest, RequestId, TextContext, TextFilter, UserId};
use placewright_script::Outside;

use super::support::World;

/// Shows a text with who will read it before it, and fails for one with "broken" in it.
#[derive(Clone, Default)]
struct FakeFilter {
    asked: Rc<RefCell<Vec<FilterRequest>>>,
    due: Rc<RefCell<Vec<(RequestId, Result<String, String>)>>>,
}

impl TextFilter for FakeFilter {
    fn request(&mut self, request: FilterRequest) -> RequestId {
        self.asked.borrow_mut().push(request.clone());
        let id = RequestId(self.asked.borrow().len() as u64);
        let to = request.to.map_or("all".to_owned(), |to| to.0.to_string());
        let answer = match request.text.contains("broken") {
            true => Err("the service said no".to_owned()),
            false => Ok(format!("{to}: {}", request.text)),
        };
        self.due.borrow_mut().push((id, answer));
        id
    }

    fn poll(&mut self) -> Vec<(RequestId, Result<String, String>)> {
        std::mem::take(&mut self.due.borrow_mut())
    }
}

const PRELUDE: &str = r#"
    shared.fails = function(words, f, ...)
        local ok, message = pcall(f, ...)
        assert(not ok, "it should fail with: " .. words)
        assert(string.find(tostring(message), words, 1, true), tostring(message))
    end
    shared.is = function(a, b)
        assert(a == b, `{a} is not {b}`)
    end
    shared.text = game:GetService("TextService")
    shared.user = game.Players:GetPlayers()[1].UserId
"#;

/// Runs a script that ends by printing "done", over some steps.
#[track_caller]
fn check(world: &World, source: &str) {
    world.clear();
    world.run(source);
    world.steps(30);
    world.assert_no_errors();
    let lines = world.lines();
    assert!(lines.iter().any(|line| line == "done"), "{lines:?}");
}

fn world() -> World {
    let world = World::played();
    world.printed(PRELUDE);
    world
}

#[test]
fn a_text_is_filtered_by_the_games_own_filter() {
    let world = world();
    let filter = FakeFilter::default();
    world.runtime.set_outside(Outside {
        filter: Some(Box::new(filter.clone())),
        ..Outside::default()
    });
    check(
        &world,
        r#"
        local text, user = shared.text, shared.user
        local result = text:FilterStringAsync("hello", user, Enum.TextFilterContext.PublicChat)
        assert(result:IsA("TextFilterResult"))
        shared.is(result:GetNonChatStringForBroadcastAsync(), "all: hello")
        shared.is(result:GetNonChatStringForUserAsync(7), "7: hello")
        shared.is(result:GetChatForUserAsync(8), "8: hello")
        shared.fails("The text could not be filtered: the service said no",
            text.FilterStringAsync, text, "broken", user)
        shared.fails("The sender must be connected to the current server",
            text.FilterStringAsync, text, "hello", 987654)
        shared.fails("no longer supported",
            text.FilterAndTranslateStringAsync, text, "hello", user, { "de" })
        print("done")
        "#,
    );
    let asked = filter.asked.borrow();
    assert_eq!(asked.len(), 4);
    assert_eq!((asked[0].to, asked[0].context), (None, TextContext::Public));
    assert_eq!(asked[1].to, Some(UserId(7)));
    assert_eq!(asked[1].context, TextContext::Public);
}

#[test]
fn a_text_is_shown_as_it_is_without_a_filter() {
    let world = world();
    check(
        &world,
        r#"
        for _, words in { "hello", "" } do
            local result = shared.text:FilterStringAsync(words, shared.user)
            shared.is(result:GetNonChatStringForBroadcastAsync(), words)
            shared.is(result:GetNonChatStringForUserAsync(1), words)
        end
        print("done")
        "#,
    );
}

#[test]
fn text_is_measured_and_a_family_described() {
    let world = world();
    check(
        &world,
        r#"
        local text = shared.text
        local params = Instance.new("GetTextBoundsParams")
        shared.is(params.Size, 20) shared.is(params.Width, 0) shared.is(params.RichText, false)
        shared.is(params.Font, Font.new("rbxasset://fonts/families/SourceSansPro.json"))
        params.Text = "<b>Hello</b> world"
        local plain = text:GetTextBoundsAsync(params)
        params.RichText = true
        local rich = text:GetTextBoundsAsync(params)
        assert(rich.X < plain.X and rich.Y == 20, tostring(rich))
        params.Width = rich.X - 5
        shared.is(text:GetTextBoundsAsync(params).Y, 40)
        shared.is(text:GetTextSizeOffsetAsync(14, params.Font), 0)
        shared.fails("Argument 1 missing or nil", text.GetTextBoundsAsync, text)

        local font = Enum.Font.SourceSans
        local size = text:GetTextSize("Hello world", 14, font, Vector2.zero)
        shared.is(size.Y, 14)
        shared.is(text:GetTextSize("Hello world", 14, font, Vector2.new(size.X - 5, 0)).Y, 28)
        shared.is(text:GetTextSize("Hello world", 200, font, Vector2.zero).Y, 200)
        shared.is(text:GetTextSize("", 14, font, Vector2.zero), Vector2.new(0, 14))
        shared.is(text:GetTextSize("a\nb", 14, font, Vector2.zero).Y, 28)

        local info = text:GetFamilyInfoAsync("rbxasset://fonts/families/SourceSansPro.json")
        shared.is(info.Name, "Source Sans Pro")
        shared.is(info.Faces[1].Weight, Enum.FontWeight.ExtraLight)
        shared.is(info.Faces[2].Style, Enum.FontStyle.Italic)
        shared.is(info.Faces[2].Name, "Extra Light Italic")
        shared.fails("Temp read failed.",
            text.GetFamilyInfoAsync, text, "rbxasset://fonts/families/Nope.json")
        -- Nothing brings fonts here.
        shared.fails("Temp read failed.", text.GetFamilyInfoAsync, text, "rbxassetid://5")
        print("done")
        "#,
    );
}
