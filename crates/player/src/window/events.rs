//! The window system's events: the window opened, its frames driven, and its input
//! handed on.

use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_render::{Attached, Renderer, Threaded, WgpuRenderer};
use placewright_script::{InputEvent, Key};
use placewright_view::Display;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Fullscreen, Window, WindowId};

use super::app::{App, Phase};
use super::away::UNSEEN_FRAME;
use super::kept::{self, Kept};
use super::view::{picture_size, Cursor, View};
use crate::machine::graphics;
use crate::machine::hand::Press;
use crate::machine::life::{self, Said};
use crate::machine::program::IN_HAND;
use crate::machine::{hand, log, memory};
use crate::screens::screen::Choice;
use crate::screens::ui::Ui;

/// A frame of a shown window takes this long at least, when showing it did not wait.
const SHORTEST_FRAME: Duration = Duration::from_millis(2);

/// A frame of a hidden window takes this long at least: its pictures are shown without
/// waiting for a display, so it keeps a display's pace of 60 frames a second itself,
/// and a check's `--frames` lasts as long on any machine.
const HIDDEN_FRAME: Duration = Duration::from_micros(16_667);

/// When the frames of a window that does not wait for a display are due.
#[derive(Debug, Default)]
pub struct Pace {
    /// When the last frame was to be over.
    due: Option<Instant>,
}

impl Pace {
    /// How long to wait at `now`, after a frame that began at `started`, for it to have
    /// lasted `shortest`. It is counted from when the frame was due and not from when it
    /// began, so that waits which end a little late do not add up to fewer frames a
    /// second. A frame that was late is not made up for.
    fn wait(&mut self, started: Instant, now: Instant, shortest: Duration) -> Duration {
        let from = self.due.map_or(started, |due| due.min(started));
        let due = (from + shortest).max(now);
        self.due = Some(due);
        due - now
    }
}

impl App {
    /// The display's scale, of which the system says `scale`: the one given on the
    /// command line, or, for a window no one sees, none, so that its pictures are the
    /// same on any machine.
    fn display(&self, scale: f64) -> Display {
        let scale = if self.setup.hidden { 1.0 } else { scale };
        let scale = self.setup.scale.unwrap_or(scale);
        match IN_HAND {
            true => Display::in_hand(scale),
            false => Display::new(scale),
        }
    }

    /// The same with what of the window is no place for an interface now.
    fn fitted(&self, scale: f64) -> Display {
        let share = self.share(scale);
        let beyond = hand::beyond().map(|side| side * share);
        self.display(scale).with_beyond(beyond)
    }

    /// Follows how the device is held, and what of its screen is safe then; and has it held
    /// as the game asks.
    fn follow_hand(&mut self) {
        const SENSOR: u32 = 4;
        let asked = self
            .game_mut()
            .map_or(SENSOR, |game| game.client.runtime.screen_orientation());
        hand::turn(self.setup.options.orientation(asked));
        let Some(view) = &self.view else {
            return;
        };
        let display = self.fitted(view.window.scale_factor());
        if display != view.display {
            if let Some(view) = &mut self.view {
                view.display = display;
            }
            self.menu_drawn = None;
            self.tell_size();
        }
    }

    /// How many of the picture's pixels one of the window's is, whose scale the system says.
    fn share(&self, scale: f64) -> f32 {
        match IN_HAND {
            true => (self.display(scale).scale() / scale as f32).min(1.0),
            false => 1.0,
        }
    }

    /// Tells the game the size of the window, if it has one.
    fn tell_size(&mut self) {
        let Some((size, display)) = self.view.as_ref().map(|view| (view.size(), view.display))
        else {
            return;
        };
        if size[0] > 0 && size[1] > 0 {
            if let Some(game) = self.game_mut() {
                display.tell(&game.client.runtime, size);
            }
        }
    }

    /// Takes the graphics device once its thread has made it, and readies the window
    /// with it: the renderer, the pointers and the screens drawn over the picture.
    fn take_graphics(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.opening.as_ref() else {
            return;
        };
        let share = self.share(window.scale_factor());
        let size = picture_size(window, share);
        let Some(graphics) = self.graphics.as_mut() else {
            return;
        };
        let attached = match graphics.take(window, size) {
            Ok(graphics::Taken::Waiting) => return,
            Ok(graphics::Taken::Attached(attached, at)) => {
                self.timings.mark_at("made the graphics device", at);
                attached
            }
            Err(error) => {
                // No window to show it in: the message box shows it instead.
                self.opening = None;
                self.failure = Some((error, false));
                event_loop.exit();
                return;
            }
        };
        let Some(window) = self.opening.take() else {
            return;
        };
        self.graphics = None;
        let (renderer, beside) = self.renderer(*attached, &window);
        let display = self.fitted(window.scale_factor());
        let cursors = Cursor::all(event_loop, display);
        let ui = Ui::new(display.scale());
        self.view = Some(View {
            renderer,
            beside,
            window,
            display,
            share,
            cursors,
            ui,
            hidden: self.setup.hidden,
        });
    }

    /// A renderer that draws to `window` with a device readied for it, and whether it does so
    /// on a thread of its own.
    pub fn renderer(&mut self, attached: Attached, window: &Window) -> (Box<dyn Renderer>, bool) {
        let mut renderer = WgpuRenderer::attached(attached);
        // Pipelines are made on threads of their own, started at once.
        renderer.set_runner(graphics::runner());
        renderer.set_detail(self.detail);
        self.timings.mark("made the renderer");
        // It draws on a thread of its own, or here where none can be started.
        let clock = self.opened;
        let clock = Arc::new(move || clock.elapsed().as_secs_f64());
        let (mut renderer, beside): (Box<dyn Renderer>, bool) =
            match Threaded::new(renderer, &graphics::runner(), clock) {
                Ok(threaded) => (Box::new(threaded), true),
                Err(renderer) => (Box::new(renderer), false),
            };
        log::say(&format!("drawing with {}", renderer.description()));
        // A display that shows fewer than 60 pictures a second gives each frame longer.
        let display = window.current_monitor();
        let rate = display.and_then(|display| display.refresh_rate_millihertz());
        let period = rate.map(|rate| 1000.0 / f64::from(rate));
        if let Some(period) = period {
            self.automatic.set_display(period);
        }
        renderer.set_display(match (self.setup.hidden, self.setup.unpaced) {
            (false, _) => period.or(Some(HIDDEN_FRAME.as_secs_f64())),
            (true, false) => Some(HIDDEN_FRAME.as_secs_f64()),
            (true, true) => None,
        });
        (renderer, beside)
    }
}

impl App {
    /// Does what one of the buttons of a fault does.
    fn choose(&mut self, choice: Choice, event_loop: &ActiveEventLoop) {
        if !matches!(self.phase, Phase::Failed { .. }) {
            return;
        }
        if let Phase::Failed { words, fault, game } =
            std::mem::replace(&mut self.phase, Phase::Opening)
        {
            self.phase = self.chosen(Some(choice), words, fault, game, event_loop);
        }
    }

    /// Takes in what no key tells of. Back does what Escape does: it leaves the box that is
    /// typed in, or opens or closes the core menu, or is the game's where that is hidden, and
    /// closes a fault.
    fn pressed(&mut self, press: Press, event_loop: &ActiveEventLoop) {
        let (key, drawn) = match press {
            Press::Back => (Key::Escape, egui::Key::Escape),
            Press::Return => (Key::Return, egui::Key::Enter),
            Press::Edit(asked) => return self.edit_asked(asked),
        };
        match &mut self.phase {
            Phase::Playing(game) if game.shown => {
                game.hear(&mut self.menu, InputEvent::KeyDown(key));
                game.hear(&mut self.menu, InputEvent::KeyUp(key));
            }
            Phase::LogIn(_) => {
                if let Some(view) = &mut self.view {
                    view.ui.key(drawn);
                }
            }
            Phase::Failed { .. } if press == Press::Back => self.choose(Choice::Close, event_loop),
            _ => {}
        }
    }
}

/// The event with where it happened in the picture's pixels, of which one of the window's is
/// `share`.
fn on_picture(mut event: WindowEvent, share: f32) -> WindowEvent {
    let at = match &mut event {
        WindowEvent::Touch(touch) => &mut touch.location,
        WindowEvent::CursorMoved { position, .. } => position,
        _ => return event,
    };
    at.x *= f64::from(share);
    at.y *= f64::from(share);
    event
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() || self.opening.is_some() {
            self.away.window_taken = false;
            return;
        }
        // The window is shown once its first frame is drawn, so it never shows a
        // blank or stale picture while the device is readied.
        let attributes = Window::default_attributes()
            .with_title(self.setup.title.clone())
            .with_visible(false);
        let attributes = match self.setup.size {
            Some((wide, high)) => attributes.with_inner_size(PhysicalSize::new(wide, high)),
            // One no one sees is as large on any machine.
            None if self.setup.hidden => {
                let scale = f64::from(self.display(1.0).scale());
                attributes
                    .with_inner_size(LogicalSize::new(1280.0, 720.0).to_physical::<u32>(scale))
            }
            None => attributes.with_inner_size(LogicalSize::new(1280.0, 720.0)),
        };
        let kept = self.setup.keep_window.as_deref().and_then(Kept::read);
        // Of one no one sees what is recorded has the size it was recorded for.
        let tile = self.setup.tile.filter(|_| !self.setup.hidden);
        let attributes = match (kept, tile) {
            (Some(kept), _) => kept.laid_on(attributes, event_loop),
            (None, Some(tile)) => kept::tiled(attributes, event_loop, tile),
            (None, None) => attributes,
        };
        let fills = self.setup.fullscreen && !self.setup.hidden;
        let attributes = attributes.with_fullscreen(fills.then_some(Fullscreen::Borderless(None)));
        match event_loop.create_window(attributes) {
            Ok(window) => {
                self.timings.mark("opened the window");
                // Its surface is made, and given to the graphics thread, as soon as
                // that thread has what it is made with.
                self.opening = Some(Arc::new(window));
            }
            Err(error) => {
                // No window to show it in: the message box shows it instead.
                self.failure = Some((format!("cannot open a window: {error}"), false));
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = &event {
            let display = self.fitted(*scale_factor);
            let share = self.share(*scale_factor);
            if let Some(view) = self.view.as_mut() {
                view.display = display;
                view.share = share;
                view.cursors = Cursor::all(event_loop, display);
                view.ui.set_scale(display.scale());
                // The menu is laid out anew.
                self.menu_drawn = None;
            }
            self.tell_size();
            return;
        }
        let event = on_picture(event, self.view.as_ref().map_or(1.0, |view| view.share));
        if let Some(view) = self.view.as_mut() {
            view.ui.window_event(&event);
        }
        match &event {
            WindowEvent::Touch(touch) => self.touched(touch),
            WindowEvent::CloseRequested => {
                // Closing the window at a fault is the same as **Close**; at any other
                // time it ends the game, or the join, which is dropped.
                if let Phase::Failed { words, .. } = &self.phase {
                    let words = words.clone();
                    self.end_failed(words, true, event_loop);
                } else {
                    event_loop.exit();
                }
                return;
            }
            WindowEvent::Resized(_) => {
                if let Some(view) = self.view.as_mut() {
                    let [width, height] = view.size();
                    view.renderer.resize(width, height);
                    view.window.request_redraw();
                }
                self.tell_size();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.run_frame(event_loop);
                return;
            }
            WindowEvent::Focused(focused) => self.focused = *focused,
            // F11 is the window's own, in the game and out of it.
            WindowEvent::KeyboardInput { event: key, .. }
                if key.physical_key == PhysicalKey::Code(KeyCode::F11) =>
            {
                if key.state.is_pressed() && !key.repeat {
                    self.toggle_fullscreen();
                }
                return;
            }
            WindowEvent::KeyboardInput { event: key, .. }
                if key.state.is_pressed() && matches!(self.phase, Phase::Failed { .. }) =>
            {
                // Enter tries again and Escape closes, as the buttons do.
                let choice = match key.physical_key {
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => Choice::Retry,
                    PhysicalKey::Code(KeyCode::Escape) => Choice::Close,
                    _ => return,
                };
                self.choose(choice, event_loop);
                return;
            }
            _ => {}
        }
        match &mut self.phase {
            Phase::LogIn(_) => {
                if let WindowEvent::KeyboardInput { event: key, .. } = &event {
                    self.login_key(key);
                }
            }
            Phase::Playing(game) if game.shown => {
                let display = self.view.as_ref().map(|view| view.display);
                game.window_event(&event, &mut self.menu, display.unwrap_or_default());
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.follow_player(event_loop) {
            return;
        }
        // Every frame is driven from here, once the events that have come are taken.
        // A frame drawn only when the window system asks for a repaint is held back
        // for as long as input keeps coming, which a moving mouse does: the picture
        // then stands still for several frames at a time while the camera turns.
        if self.view.is_none() {
            self.take_graphics(event_loop);
        }
        if self.view.is_none() {
            // The loop is kept from spinning while the device is readied.
            if !event_loop.exiting() {
                std::thread::sleep(Duration::from_millis(1));
            }
            return;
        }
        let started = Instant::now();
        self.follow_hand();
        for press in hand::take_presses() {
            self.pressed(press, event_loop);
        }
        self.run_frame(event_loop);
        self.follow_edit_menu();
        // The window is shown once its first frame is drawn.
        if !self.visible {
            self.visible = true;
            if !self.setup.hidden {
                if let Some(view) = &self.view {
                    view.window.set_visible(true);
                }
            }
        }
        // Showing a picture waits for the display. Where it does not, as for a window
        // that is minimised, the loop is kept from spinning; a hidden window's never
        // does, and keeps a display's pace once the game is shown, as it waits a turn
        // a frame under the loading screen already.
        let shortest = match (self.setup.hidden, self.shown_game().is_some()) {
            _ if self.away.is() => UNSEEN_FRAME,
            // With no device there is no display to wait for either.
            (false, _) if self.restoring.is_making() => HIDDEN_FRAME,
            (false, true) => {
                (self.automatic.shortest()).map_or(SHORTEST_FRAME, Duration::from_secs_f64)
            }
            (false, false) => SHORTEST_FRAME,
            (true, true) if self.setup.unpaced => Duration::ZERO,
            (true, true) => HIDDEN_FRAME,
            (true, false) => Duration::ZERO,
        };
        let now = Instant::now();
        let left = self.pace.wait(started, now, shortest);
        if !left.is_zero() {
            std::thread::sleep(left);
            self.timings.paced(now.elapsed());
        }
        // The wait for a picture to draw to comes before the input that has come meanwhile is
        // taken, so that what the next frame shows of it is as new as can be.
        if let Some(view) = self.view.as_mut().filter(|_| !event_loop.exiting()) {
            let now = Instant::now();
            view.renderer.acquire();
            self.timings.waited(now.elapsed());
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        let Some(game) = self.shown_game() else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta: (x, y) } = event {
            game.camera.mouse_moved(x as f32, y as f32);
            // A mouse reports many times a frame: the movement is added up and told
            // once, with the frame.
            if game.mouse.held_at().is_some() {
                game.motion = [game.motion[0] + x as f32, game.motion[1] + y as f32];
            }
        }
    }

    /// Android takes the window away, as it does when the player leaves the app. Nothing may
    /// be drawn to it once this returns.
    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.away.window_taken = true;
        if !self.follow_player(event_loop) && event_loop.exiting() {
            self.let_go();
        }
    }

    /// The system runs short of memory. What the scripts hold no more is let go of at once,
    /// and the server is asked for less of the world with the next frames. Android says the
    /// same to every app the player leaves, which tells nothing of how much there is.
    fn memory_warning(&mut self, _: &ActiveEventLoop) {
        let left = self.away.is() || self.away.window_taken || life::said() == Said::Away;
        if !left {
            memory::warned();
        }
        let before = memory::used();
        if let Some(game) = self.game_mut() {
            game.client.runtime.collect_garbage();
        }
        let megabytes = |used: Option<u64>| used.unwrap_or(0) >> 20;
        log::note(&format!(
            "the system asks for memory: {} MB in use, {} MB after letting go",
            megabytes(before),
            megabytes(memory::used())
        ));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // A game that stands still is left as any is, with what its scripts do as it ends.
        self.go_on();
        if let (Some(file), Some(view)) = (&self.setup.keep_window, &self.view) {
            if let Err(error) = Kept::of(&view.window).map_or(Ok(()), |kept| kept.write(file)) {
                eprintln!("placewright-player: {error}");
            }
        }
        // Let go of the renderer and the window while the event loop is still alive.
        self.view = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_that_end_late_do_not_add_up() {
        let ms = Duration::from_millis;
        let mut pace = Pace::default();
        let start = Instant::now();
        // Frames of 5 ms, each begun a millisecond after it was due.
        assert_eq!(pace.wait(start, start + ms(5), ms(16)), ms(11));
        for n in 1..5 {
            let began = start + ms(16 * n + 1);
            assert_eq!(pace.wait(began, began + ms(5), ms(16)), ms(10));
        }
        // One of 40 ms: the next is due a whole frame after it, not sooner.
        let began = start + ms(80);
        assert_eq!(pace.wait(began, began + ms(40), ms(16)), Duration::ZERO);
        let began = began + ms(40);
        assert_eq!(pace.wait(began, began + ms(5), ms(16)), ms(11));
        // No pace to keep.
        let began = began + ms(5);
        assert_eq!(
            pace.wait(began, began + ms(5), Duration::ZERO),
            Duration::ZERO
        );
    }
}
