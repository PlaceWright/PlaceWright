//! The view: the world in the middle of the window, the camera flown through it, and the
//! tool in use with what it draws over the world. The world itself is drawn by the engine's
//! renderer where this leaves room for it.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Event, Key, Mesh, PointerButton, Pos2, Rect, Sense,
    TextureId, Ui, WidgetInfo,
};
use placewright_render::Overlay;
use placewright_view::Control;

use placewright_core::InstanceId;

use super::bar;
use crate::pick;
use crate::registry::Registry;
use crate::selection::Pick;
use crate::state::State;
use crate::theme::Use;
use crate::view::{Shown, ViewInput};

/// The world's picture, as the renderer's overlay names it.
pub const WORLD: TextureId = TextureId::User(Overlay::PICTURE);

/// No tint: the picture is as it was drawn. It is no colour of the editor's.
const AS_IT_IS: Color32 = Color32::WHITE;

/// Seconds of flying one notch of the wheel is worth, and a point of a drag sideways.
const WHEEL: f32 = 0.004;
const PAN: f32 = 0.0015;

/// The longest a picture is taken to have lasted, in seconds: a slow one is no leap.
const LONGEST: f32 = 0.1;

const KEYS: &[(Key, Control)] = &[
    (Key::W, Control::Forward),
    (Key::S, Control::Back),
    (Key::A, Control::Left),
    (Key::D, Control::Right),
    (Key::E, Control::Up),
    (Key::Q, Control::Down),
];

pub fn show(ui: &mut Ui, state: &mut State, registry: &Registry) {
    let rect = whole_pixels(ui.available_rect_before_wrap(), ui.pixels_per_point());
    if !rect.is_positive() {
        return;
    }
    let id = ui.scope_id().with("world");
    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Canvas, true, "World"));
    if response.clicked() || response.drag_started() {
        // What was typed in is done with.
        ui.ctx().memory_mut(|memory| memory.stop_text_input());
    }
    fly(ui, state, &response);

    ui.painter().add(picture(rect));
    let shown = Shown {
        rect,
        camera: state.camera.camera(),
    };
    state.shown = Some(shown);
    let looking =
        response.dragged_by(PointerButton::Secondary) || response.dragged_by(PointerButton::Middle);
    let pointer = response.hover_pos().filter(|_| !looking);
    // While something is held nothing is clicked, and there is no need to look.
    let looks = pointer.filter(|_| state.held.is_none());
    let over = looks.and_then(|pointer| state.part_under(&shown, pointer));
    if response.secondary_clicked() {
        state.aimed = response.interact_pointer_pos();
    } else if state.inserting.is_none() && !ui.ctx().any_popup_open() {
        state.aimed = pointer;
    }
    if let Some(tool) = registry.tools.get(&state.tool) {
        let mut over_world = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        over_world.set_clip_rect(rect);
        let input = ViewInput {
            ui: &over_world,
            shown,
            response: &response,
            over,
        };
        (tool.run)(&input, state);
    }
    if state.shows_game() {
        // So that nobody takes the running game for the place.
        let line = egui::Stroke::new(2.0, state.colour(Use::Accent));
        let inside = egui::StrokeKind::Inside;
        ui.painter()
            .rect_stroke(rect, CornerRadius::ZERO, line, inside);
    }
    menu(state, &response, over, registry);
    if !state.flown {
        hint(ui, state, rect);
    }
}

/// A click with the right button opens the menu of what is done to what is under it.
fn menu(
    state: &mut State,
    response: &egui::Response,
    over: Option<InstanceId>,
    registry: &Registry,
) {
    if response.secondary_clicked() {
        let model = state.document.as_ref().map(|document| document.model());
        let alone = response.ctx.input(|input| input.modifiers.alt);
        let over = over.zip(model);
        if let Some(id) = over.map(|(part, model)| pick::picked(model, part, alone)) {
            if !state.selection.contains(id) {
                state.select_in_view(id, Pick::Only);
            }
        }
    }
    response.context_menu(|ui| bar::menu(ui, state, registry, bar::EDIT));
}

/// A rectangle with its edges on the window's pixels, so that the world is not smeared.
fn whole_pixels(rect: Rect, scale: f32) -> Rect {
    let snap = |at: Pos2| {
        pos2(
            (at.x * scale).round() / scale,
            (at.y * scale).round() / scale,
        )
    };
    Rect::from_min_max(snap(rect.min), snap(rect.max))
}

fn picture(rect: Rect) -> Mesh {
    let mut mesh = Mesh::with_texture(WORLD);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    mesh.add_rect_with_uv(rect, whole, AS_IT_IS);
    mesh
}

/// The camera by mouse and keys, as Studio has them: the right button looks about, the middle
/// one moves it sideways, the wheel goes ahead and back, W, A, S, D, Q and E fly, and Shift
/// flies slowly.
fn fly(ui: &Ui, state: &mut State, response: &egui::Response) {
    let typing = ui.ctx().text_edit_focused();
    let speed = state.preferences.camera_speed;
    let camera = &mut state.camera;
    camera.set_speed(speed);
    // Held where it is, the cursor tells nothing, and the mouse itself is asked. Each
    // movement is counted once.
    let moved = match state.cursor_held {
        true => {
            let (moved, reports, passed) = ui.input(|input| {
                let moves = input.events.iter().filter_map(|event| match event {
                    Event::MouseMoved(by) => Some(*by),
                    _ => None,
                });
                let (mut all, mut reports) = (egui::Vec2::ZERO, 0);
                for by in moves {
                    all += by;
                    reports += 1;
                }
                (all, reports, input.unstable_dt)
            });
            let shown = state.steady.show(moved.into(), reports, passed);
            shown.into()
        }
        false => {
            state.steady.stop();
            response.drag_delta()
        }
    };
    let by_mouse =
        response.dragged_by(PointerButton::Secondary) || response.dragged_by(PointerButton::Middle);
    state.looking = by_mouse && ui.input(|input| input.focused);
    if by_mouse {
        // At the display's own pace: the mouse's is another, and the two together stutter.
        ui.ctx().request_repaint();
    }
    if response.dragged_by(PointerButton::Secondary) {
        camera.hold(Control::Look, true);
        camera.mouse_moved(moved.x, moved.y);
        camera.hold(Control::Look, false);
        state.flown |= moved != egui::Vec2::ZERO;
    }
    if response.dragged_by(PointerButton::Middle) {
        camera.slide([-moved.x * speed * PAN, moved.y * speed * PAN, 0.0]);
        state.flown |= moved != egui::Vec2::ZERO;
    }
    let (wheel, passed, focused, held) = ui.input(|input| {
        let plain = !input.modifiers.command && !input.modifiers.alt;
        let held = KEYS
            .iter()
            .map(|(key, control)| (*control, plain && input.key_down(*key)));
        let held: Vec<(Control, bool)> = held.collect();
        (
            input.smooth_scroll_delta.y,
            input.stable_dt.min(LONGEST),
            input.focused,
            (held, input.modifiers.shift),
        )
    });
    if response.hovered() && wheel != 0.0 {
        camera.slide([0.0, 0.0, wheel * speed * WHEEL]);
        state.flown = true;
    }
    let (held, slow) = held;
    for (control, held) in held {
        camera.hold(control, held && !typing && focused);
    }
    camera.hold(Control::Slow, slow);
    if camera.is_flying() {
        camera.advance(passed);
        state.flown = true;
        ui.ctx().request_repaint();
    }
}

/// How to move, at the foot of the view, until the person has.
fn hint(ui: &Ui, state: &State, rect: Rect) {
    let words = "Hold the right button to look about; W A S D Q E fly, Shift slowly; the wheel \
                 goes ahead";
    let font = egui::FontId::proportional(12.0);
    let colour = state.colour(Use::Text);
    let text = ui.painter().layout_no_wrap(words.to_owned(), font, colour);
    let size = text.size() + vec2(20.0, 10.0);
    if size.x > rect.width() {
        return;
    }
    let at = Align2::CENTER_BOTTOM.anchor_size(rect.center_bottom() - vec2(0.0, 12.0), size);
    let painter = ui.painter();
    painter.rect_filled(at, CornerRadius::same(5), state.colour(Use::MarkGround));
    painter.galley(at.min + vec2(10.0, 5.0), text, colour);
}
