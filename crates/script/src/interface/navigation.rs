//! `GuiService`: going about the interface with a gamepad or the keyboard, and what the
//! service says of the screen.

use std::cell::{Cell, RefCell};

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::input::{InputEvent, Key, PadButton, Stick};
use placewright_core::players::local_player;
use placewright_core::value::Rect;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::{Response, Way, INSET};

use super::{item, nothing, one, Methods};
use crate::instance::set_if_changed;
use crate::runtime::call::{fail, missing, Args};
use crate::runtime::signal::fire;
use crate::runtime::Shared;

const SERVICE: &str = "GuiService";
const BAR_INSET: &str = "TopbarInset";

pub(super) const METHODS: Methods = (
    SERVICE,
    &[
        ("Select", select),
        ("GetInsetArea", get_inset_area),
        ("IsTenFootInterface", no),
        ("GetEmotesMenuOpen", no),
        ("SetEmotesMenuOpen", ignore),
        ("GetInspectMenuEnabled", get_inspect),
        ("SetInspectMenuEnabled", set_inspect),
        ("CloseInspectMenu", ignore),
        ("InspectPlayerFromUserId", ignore),
        ("InspectPlayerFromHumanoidDescription", ignore),
        ("GetGameplayPausedNotificationEnabled", get_paused),
        ("SetGameplayPausedNotificationEnabled", set_paused),
        ("SendNotification", send_notification),
        ("DismissNotification", dismiss_notification),
        ("AddSelectionParent", add_group),
        ("AddSelectionTuple", add_group),
        ("RemoveSelectionGroup", remove_group),
    ],
);

/// The host's own menu.
pub(super) const SIGNALS: &[&str] = &["MenuOpened", "MenuClosed"];
pub(super) const OBJECT_SIGNALS: &[&str] = &["SelectionGained", "SelectionLost"];
pub(super) const BASE_SIGNALS: &[&str] = &["SelectionChanged"];

/// What the player's settings are, which no host here lets them set: the number of the
/// `PreferredTextSize`, and whether motion is to be spared.
pub(super) const TEXT_SIZE: u32 = 1;
pub(super) const REDUCED_MOTION: bool = false;

/// How long a direction is held before the selection goes on by itself, and how long
/// between its steps then, in seconds.
const HOLD: f64 = 0.4;
const AGAIN: f64 = 0.12;

/// How far a stick is pushed to be a direction.
const PUSHED: f32 = 0.6;

/// How far a stick is pushed that is not at rest.
const REST: f32 = 0.1;

/// How fast the other stick scrolls, in pixels a second.
const SCROLL: f32 = 900.0;

/// The numbers of the `GuiNavigationDirection` items.
fn number(way: Option<Way>) -> u32 {
    match way {
        None => 0,
        Some(Way::Up) => 1,
        Some(Way::Down) => 2,
        Some(Way::Left) => 3,
        Some(Way::Right) => 4,
    }
}

/// What is selected, and the direction that is held.
pub(crate) struct NavigationState {
    /// The object that was last told it is selected.
    selected: Cell<Option<InstanceId>>,
    /// Which way the selection goes now, for what is told of it.
    going: Cell<Option<Way>>,
    held: Cell<Option<Way>>,
    /// How far the stick is pushed, and whether that drags what is selected.
    push: Cell<[f32; 2]>,
    drags: Cell<bool>,
    /// Seconds until the next step in that direction.
    next: Cell<f64>,
    scroll: Cell<[f32; 2]>,
    inspect: Cell<bool>,
    paused: Cell<bool>,
    /// Whether the host's own menu is over the game.
    menu: Cell<bool>,
    /// The older groups: a name, and what is in each.
    groups: RefCell<Vec<(String, Vec<InstanceId>)>>,
    /// The buttons that press the selection and are held: a bit for each.
    down: Cell<u32>,
}

impl NavigationState {
    fn is_down(&self, button: PadButton) -> bool {
        self.down.get() & (1 << button as u32) != 0
    }

    fn set_down(&self, button: PadButton, down: bool) {
        let bit = 1 << button as u32;
        let others = self.down.get() & !bit;
        self.down.set(if down { others | bit } else { others });
    }
}

impl Default for NavigationState {
    fn default() -> Self {
        NavigationState {
            selected: Cell::new(None),
            going: Cell::new(None),
            held: Cell::new(None),
            push: Cell::new([0.0; 2]),
            drags: Cell::new(false),
            next: Cell::new(0.0),
            scroll: Cell::new([0.0; 2]),
            inspect: Cell::new(true),
            paused: Cell::new(true),
            menu: Cell::new(false),
            groups: RefCell::default(),
            down: Cell::new(0),
        }
    }
}

fn flag(shared: &Shared, name: &str) -> bool {
    let model = shared.model.borrow();
    let service = model.service(SERVICE);
    service.is_none_or(|service| model.read(service).flag(name, true))
}

fn selected(shared: &Shared) -> Option<InstanceId> {
    let model = shared.model.borrow();
    model
        .read(model.service(SERVICE)?)
        .instance("SelectedObject")
}

fn select_object(shared: &Shared, id: Option<InstanceId>, way: Option<Way>) {
    {
        let mut model = shared.model.borrow_mut();
        let Ok(service) = model.create_service(SERVICE) else {
            return;
        };
        set_if_changed(&mut model, service, "SelectedObject", Value::Instance(id));
    }
    shared.navigation.going.set(way);
    settle(shared);
    shared.navigation.going.set(None);
}

/// Tells the objects that the selection came to or left.
fn settle(shared: &Shared) {
    let now = selected(shared);
    let before = shared.navigation.selected.replace(now);
    if before == now {
        return;
    }
    let way = number(shared.navigation.going.get());
    let way = [Value::enum_item("GuiNavigationDirection", way)];
    let there = |id: &InstanceId| shared.model.borrow().contains(*id);
    if let Some(before) = before.filter(there) {
        super::gui::with(shared, |gui, _, _| gui.choice_gone());
        fire(shared, before, "SelectionLost", &way);
    }
    if let Some(now) = now.filter(there) {
        super::gui::with(shared, |gui, model, _| gui.show_choice(model, now));
        fire(shared, now, "SelectionGained", &way);
    }
    // What holds either of them is told too.
    let mut told: Vec<(InstanceId, bool)> = Vec::new();
    {
        let model = shared.model.borrow();
        for (id, is) in [(before, false), (now, true)] {
            let mut at = id.filter(|id| model.contains(*id));
            while let Some(id) = at {
                if model.is_a(id, "GuiBase2d") == Ok(true) && !told.iter().any(|t| t.0 == id) {
                    told.push((id, is && Some(id) == now));
                }
                at = model.parent(id).ok().flatten();
            }
        }
    }
    let objects = [Value::Instance(before), Value::Instance(now)];
    for (id, is) in told {
        let [before, now] = objects.clone();
        fire(
            shared,
            id,
            "SelectionChanged",
            &[Value::Bool(is), before, now],
        );
    }
}

pub(super) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    if property == "SelectedObject" && shared.model.borrow().is_a(id, SERVICE) == Ok(true) {
        settle(shared);
    }
}

/// Where in the older groups an object is: what else is in the same.
fn in_group(shared: &Shared, from: InstanceId, to: InstanceId) -> bool {
    let groups = shared.navigation.groups.borrow();
    let model = shared.model.borrow();
    let holds = |all: &[InstanceId], id: InstanceId| {
        all.iter()
            .any(|own| *own == id || model.is_descendant_of(id, *own) == Ok(true))
    };
    let own = groups.iter().find(|(_, all)| holds(all, from));
    own.is_none_or(|(_, all)| holds(all, to))
}

/// Moves the selection one step.
fn go(shared: &Shared, way: Way) {
    let Some(from) = selected(shared) else {
        return;
    };
    super::gui::refresh(shared);
    let next = super::gui::with(shared, |gui, model, _| gui.next_choice(model, from, way));
    if let Some(next) = next.filter(|next| in_group(shared, from, *next)) {
        select_object(shared, Some(next), Some(way));
    }
}

fn hold(shared: &Shared, way: Option<Way>) {
    let state = &shared.navigation;
    if state.held.replace(way) == way {
        return;
    }
    if let Some(way) = way {
        state.next.set(HOLD);
        go(shared, way);
    }
}

/// Starts choosing, or stops.
fn toggle(shared: &Shared) {
    if selected(shared).is_some() {
        select_object(shared, None, None);
        return;
    }
    let own = {
        let model = shared.model.borrow();
        let player = local_player(&model);
        player.and_then(|player| model.find_first_child_of_class(player, "PlayerGui").ok()?)
    };
    super::gui::refresh(shared);
    let first = super::gui::with(shared, |gui, model, _| gui.first_choice(model, own));
    select_object(shared, first, None);
}

fn way_of_key(key: Key) -> Option<Way> {
    Some(match key {
        Key::Up | Key::W => Way::Up,
        Key::Down | Key::S => Way::Down,
        Key::Left | Key::A => Way::Left,
        Key::Right | Key::D => Way::Right,
        _ => return None,
    })
}

fn way_of_stick([x, y]: [f32; 2]) -> Option<Way> {
    if x.abs().max(y.abs()) < PUSHED {
        return None;
    }
    Some(match (x.abs() > y.abs(), x > 0.0, y > 0.0) {
        (true, true, _) => Way::Right,
        (true, false, _) => Way::Left,
        (false, _, true) => Way::Up,
        (false, _, false) => Way::Down,
    })
}

/// Takes what moves or presses the selection. None for an event that is not for it.
pub(super) fn take(shared: &Shared, event: InputEvent) -> Option<Response> {
    if !flag(shared, "GuiNavigationEnabled") {
        return None;
    }
    let taken = || {
        Some(Response {
            sunk: true,
            ..Response::default()
        })
    };
    // Nothing is chosen while something is typed.
    let typing = shared.gui.gui.borrow().focused().is_some();
    match event {
        InputEvent::PadButton { pad, .. } | InputEvent::PadStick { pad, .. }
            if !shared.devices.navigates(pad) =>
        {
            return None;
        }
        InputEvent::KeyDown(key) if typing || shared.input.is_held(key) => return None,
        _ => {}
    }
    if let Some(response) = super::cursor::take(shared, event) {
        return Some(response);
    }
    let toggles = match event {
        InputEvent::KeyDown(Key::BackSlash) => true,
        InputEvent::PadButton {
            button: PadButton::Select,
            value,
            ..
        } => value > 0.0,
        _ => false,
    };
    if toggles && matches!(event, InputEvent::PadButton { .. }) && super::cursor::is_given(shared) {
        super::cursor::toggle(shared);
        return taken();
    }
    if toggles && flag(shared, "AutoSelectGuiEnabled") {
        toggle(shared);
        return taken();
    }
    let chosen = selected(shared)?;
    let press = |down: bool| {
        Some(super::gui::with(shared, |gui, model, _| {
            gui.press_choice(model, chosen, down)
        }))
    };
    let scroll = |by: [f32; 2]| {
        super::gui::with(shared, |gui, model, _| gui.scroll_choice(model, chosen, by));
    };
    let page = || {
        let page = super::gui::with(shared, |gui, _, _| gui.page_of_choice(chosen));
        page.map_or(0.0, |page| page[1])
    };
    let again = || {
        let fires = super::gui::with(shared, |gui, _, _| gui.press_choice_again(chosen));
        Some(Response { fires, sunk: true })
    };
    match event {
        InputEvent::KeyDown(Key::Return | Key::KeypadEnter)
            if [Key::LeftAlt, Key::RightAlt]
                .into_iter()
                .any(|key| shared.input.is_held(key)) =>
        {
            again()
        }
        InputEvent::KeyDown(Key::Return | Key::KeypadEnter) => press(true),
        InputEvent::KeyUp(Key::Return | Key::KeypadEnter) => press(false),
        InputEvent::KeyDown(Key::PageUp) => {
            scroll([0.0, -page()]);
            taken()
        }
        InputEvent::KeyDown(Key::PageDown) => {
            scroll([0.0, page()]);
            taken()
        }
        InputEvent::KeyDown(Key::Home) => {
            scroll([0.0, f32::MIN / 4.0]);
            taken()
        }
        InputEvent::KeyDown(Key::End) => {
            scroll([0.0, f32::MAX / 4.0]);
            taken()
        }
        InputEvent::KeyDown(key) => {
            hold(shared, Some(way_of_key(key)?));
            taken()
        }
        InputEvent::KeyUp(key) => {
            let way = way_of_key(key)?;
            if shared.navigation.held.get() == Some(way) {
                hold(shared, None);
            }
            taken()
        }
        InputEvent::PadButton { button, value, .. } => {
            let way = match button {
                PadButton::A | PadButton::R2 => {
                    let down = shared.navigation.is_down(button);
                    let now = value > 0.0;
                    return if down == now {
                        taken()
                    } else {
                        shared.navigation.set_down(button, now);
                        press(now)
                    };
                }
                // The bumpers turn pages where there are any.
                PadButton::L1 | PadButton::R1 => {
                    let next = button == PadButton::R1;
                    return if value > 0.0 {
                        turn(shared, chosen, next)
                    } else {
                        None
                    };
                }
                PadButton::R3 => {
                    return if value > 0.0 { again() } else { taken() };
                }
                PadButton::B => {
                    // Back, where nothing else is made of it.
                    return None;
                }
                PadButton::Up => Way::Up,
                PadButton::Down => Way::Down,
                PadButton::Left => Way::Left,
                PadButton::Right => Way::Right,
                _ => return None,
            };
            if value > 0.0 {
                hold(shared, Some(way));
            } else if shared.navigation.held.get() == Some(way) {
                hold(shared, None);
            }
            taken()
        }
        InputEvent::PadStick {
            stick: Stick::Left,
            position,
            ..
        } => {
            let rests = position.iter().all(|n| n.abs() < REST);
            let push = if rests { [0.0; 2] } else { position };
            shared.navigation.push.set(push);
            // It takes hold of what can be dragged, and else chooses.
            drag(shared, Some(chosen), 0.0);
            if !shared.navigation.drags.get() {
                hold(shared, way_of_stick(position));
            }
            taken()
        }
        InputEvent::PadStick {
            stick: Stick::Right,
            position,
            ..
        } => {
            shared.navigation.scroll.set(position);
            taken()
        }
        _ => None,
    }
}

/// Turns the pages what is selected is on, and selects what the new page has. None if it
/// is on none.
fn turn(shared: &Shared, chosen: InstanceId, next: bool) -> Option<Response> {
    super::gui::refresh(shared);
    let (fires, choice) =
        super::gui::with(shared, |gui, model, _| gui.turn_choice(model, chosen, next))?;
    if choice.is_some() {
        select_object(shared, choice, None);
    }
    Some(Response { fires, sunk: true })
}

/// Drags what is selected as far as the stick is pushed, if it can be dragged, or lets go
/// of it.
fn drag(shared: &Shared, chosen: Option<InstanceId>, seconds: f64) {
    let state = &shared.navigation;
    let [x, y] = state.push.get();
    let pushed = x != 0.0 || y != 0.0;
    let (drags, fires) = match chosen.filter(|_| pushed) {
        // Up on a stick is up on the screen, where down is more.
        Some(id) => super::gui::with(shared, |gui, model, _| {
            gui.push_choice(model, id, [x, -y], seconds as f32)
        }),
        None => (false, Vec::new()),
    };
    let fires = if !drags && state.drags.get() {
        super::gui::with(shared, |gui, _, _| gui.rest_choice())
    } else {
        fires
    };
    if drags && !state.drags.get() {
        hold(shared, None);
    }
    state.drags.set(drags);
    super::gui::tell(shared, Response { fires, sunk: true }, None);
}

/// Goes on in the direction that is held, scrolls, and lets go of what can no longer be
/// selected.
pub(crate) fn advance(shared: &Shared, seconds: f64) {
    let Some(chosen) = selected(shared) else {
        shared.navigation.held.set(None);
        shared.navigation.scroll.set([0.0; 2]);
        shared.navigation.push.set([0.0; 2]);
        drag(shared, None, seconds);
        settle(shared);
        return;
    };
    super::gui::refresh(shared);
    let still = super::gui::with(shared, |gui, model, _| gui.is_selectable(model, chosen));
    if !still {
        select_object(shared, None, None);
        return;
    }
    drag(shared, Some(chosen), seconds);
    if let Some(way) = shared.navigation.held.get() {
        let next = shared.navigation.next.get() - seconds;
        shared
            .navigation
            .next
            .set(if next <= 0.0 { AGAIN } else { next });
        if next <= 0.0 {
            go(shared, way);
        }
    }
    let [x, y] = shared.navigation.scroll.get();
    if [x, y] != [0.0; 2] {
        let by = SCROLL * seconds as f32;
        super::gui::with(shared, |gui, model, _| {
            gui.scroll_choice(model, chosen, [x * by, -y * by])
        });
    }
}

pub(super) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    let value = match key {
        "MenuIsOpen" => Value::Bool(shared.navigation.menu.get()),
        "IsModalDialog" => Value::Bool(false),
        "ReducedMotionEnabled" => Value::Bool(REDUCED_MOTION),
        "IsWindows" => Value::Bool(cfg!(windows)),
        "PreferredTransparency" => Value::Number(1.0),
        "PreferredTextSize" => Value::enum_item("PreferredTextSize", TEXT_SIZE),
        // By the shorter side, as phones have it.
        "ViewportDisplaySize" => {
            let [wide, high] = screen(model);
            let small = wide.min(high) < 600.0;
            let large = wide.min(high) >= 2000.0;
            let size = if small {
                0
            } else if large {
                2
            } else {
                1
            };
            Value::enum_item("DisplaySize", size)
        }
        BAR_INSET => {
            let [wide, _] = screen(model);
            Value::Rect(Rect {
                min: [taken_of_bar(shared).min(wide), 0.0],
                max: [wide, INSET],
            })
        }
        _ => return None,
    };
    (model.is_a(id, SERVICE) == Ok(true)).then_some(value)
}

/// Keeps `TopbarInset` as the bar's buttons are, so that a change of it is told.
pub(super) fn begin_frame(shared: &Shared) {
    let mut model = shared.model.borrow_mut();
    let Some(service) = model.service(SERVICE) else {
        return;
    };
    if let Some(inset) = worked_out(shared, &model, service, BAR_INSET) {
        set_if_changed(&mut model, service, BAR_INSET, inset);
    }
}

/// How much of the top bar, from its left, its own buttons take.
fn taken_of_bar(shared: &Shared) -> f32 {
    shared
        .gui
        .gui
        .try_borrow()
        .map_or(0.0, |gui| gui.start_of_bar())
}

/// The host's own menu came over the game, or went.
pub(super) fn menu(shared: &Shared, open: bool) {
    if shared.navigation.menu.replace(open) == open {
        return;
    }
    shared.navigation.scroll.set([0.0; 2]);
    shared.navigation.held.set(None);
    shared.navigation.push.set([0.0; 2]);
    shared.navigation.down.set(0);
    if open {
        crate::market::menu_opened(shared);
    }
    let service = shared.model.borrow_mut().create_service(SERVICE);
    if let Ok(service) = service {
        let name = if open { "MenuOpened" } else { "MenuClosed" };
        fire(shared, service, name, &[]);
    }
}

/// The size of the picture, in pixels.
pub(crate) fn screen(model: &DataModel) -> [f32; 2] {
    let camera = crate::world::camera::current(model);
    let size = camera.and_then(|camera| model.read(camera).pair("ViewportSize"));
    size.unwrap_or_default()
}

// ----- Methods -----

fn select(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let Some(within) = args.optional_instance(1)? else {
        return missing(1);
    };
    let inside = {
        let model = s.model.borrow();
        let mut at = Some(within);
        loop {
            match at {
                Some(id) if model.is_a(id, "PlayerGui") == Ok(true) => break true,
                Some(id) => at = model.parent(id).ok().flatten(),
                None => break false,
            }
        }
    };
    if !inside {
        return fail("GuiService:Select needs the PlayerGui or something in it");
    }
    super::gui::refresh(s);
    let first = super::gui::with(s, |gui, model, _| gui.first_choice(model, Some(within)));
    select_object(s, first, None);
    nothing()
}

/// The areas differ by the bar at the top, and by what of the picture is beside a camera in
/// the screen.
fn get_inset_area(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let kind = item(args, 1, "ScreenInsets")?;
    let [wide, high] = screen(&s.model.borrow());
    let bottom = high - INSET;
    let left = if kind == 3 {
        taken_of_bar(s).min(wide)
    } else {
        0.0
    };
    let (top, bottom) = match kind {
        // `CoreUISafeInsets`, and beside the bar's own buttons `TopbarSafeInsets`.
        2 => (0.0, bottom),
        3 => (-INSET, 0.0),
        _ => (-INSET, bottom),
    };
    let [beside, above, past, below] = match kind {
        0 => s.camera.beyond.get(),
        _ => [0.0; 4],
    };
    let area = Rect {
        min: [left - beside, top - above],
        max: [wide + past, bottom + below],
    };
    one(lua, s, &Value::Rect(area))
}

fn no(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Bool(false))
}

/// Nothing here shows a notification, so none has a name.
/// Roblox has not turned these on for any game.
fn send_notification(_: &Lua, _: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    fail("GuiService:SendNotification is not yet enabled!")
}

fn dismiss_notification(
    _: &Lua,
    _: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    fail("GuiService:DismissNotification is not yet enabled!")
}

/// What belongs to a menu that does not exist here.
fn ignore(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    nothing()
}

fn is_true(args: &Args) -> bool {
    !matches!(args.get(1), LuaValue::Nil | LuaValue::Boolean(false))
}

fn get_inspect(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Bool(s.navigation.inspect.get()))
}

fn set_inspect(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    s.navigation.inspect.set(is_true(args));
    nothing()
}

fn get_paused(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Bool(s.navigation.paused.get()))
}

fn set_paused(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    s.navigation.paused.set(is_true(args));
    nothing()
}

fn add_group(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.string(1)?;
    let mut all = Vec::new();
    for n in 2..args.all().len() {
        all.extend(args.optional_instance(n)?);
    }
    let mut groups = s.navigation.groups.borrow_mut();
    groups.retain(|(own, _)| *own != name);
    groups.push((name, all));
    nothing()
}

fn remove_group(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let name = args.string(1)?;
    let mut groups = s.navigation.groups.borrow_mut();
    groups.retain(|(own, _)| *own != name);
    nothing()
}

impl crate::Runtime {
    /// Whether the player is told when the game stands still for want of the place, as
    /// `GuiService:SetGameplayPausedNotificationEnabled` says.
    pub fn tells_of_pauses(&self) -> bool {
        self.shared.navigation.paused.get()
    }
}
