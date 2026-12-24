//! The window system's events: the window opened, its frames driven, and its input
//! handed on.

use std::sync::Arc;
use std::time::Instant;

use placewright_render::{Renderer, WgpuRenderer};
use placewright_view::Display;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CustomCursor, Fullscreen, Window, WindowId};

use super::app::{App, Phase};
use super::view::{Cursor, View};
use crate::machine::graphics;
use crate::screens::screen::Choice;
use crate::screens::ui::Ui;

/// A frame of a shown window takes this long at least, when showing it did not wait.
const SHORTEST_FRAME: std::time::Duration = std::time::Duration::from_millis(2);

/// A frame of a hidden window takes this long at least: its pictures are shown without
/// waiting for a display, so it keeps a display's pace of 60 frames a second itself,
/// and a check's `--frames` lasts as long on any machine.
const HIDDEN_FRAME: std::time::Duration = std::time::Duration::from_micros(16_667);

impl App {
    /// The display's scale, of which the system says `scale`: the one given on the
    /// command line, or, for a window no one sees, none, so that its pictures are the
    /// same on any machine.
    fn display(&self, scale: f64) -> Display {
        let scale = if self.setup.hidden { 1.0 } else { scale };
        Display::new(self.setup.scale.unwrap_or(scale))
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
        let attached = match self.graphics.take(window) {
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
        let mut renderer = WgpuRenderer::attached(*attached);
        // Pipelines are made on threads of their own, started at once.
        renderer.set_runner(graphics::runner());
        renderer.set_detail(self.detail);
        self.timings.mark("made the renderer");
        let cursors = placewright_scene::cursors::all()
            .into_iter()
            .filter_map(|(name, image, hot)| {
                let source = CustomCursor::from_rgba(
                    image.rgba().to_vec(),
                    u16::try_from(image.width()).ok()?,
                    u16::try_from(image.height()).ok()?,
                    u16::try_from(hot[0]).ok()?,
                    u16::try_from(hot[1]).ok()?,
                )
                .ok()?;
                Some(Cursor {
                    name,
                    system: event_loop.create_custom_cursor(source),
                })
            })
            .collect();
        let display = self.display(window.scale_factor());
        let ui = Ui::new(display.scale());
        let view = View {
            renderer: Box::new(renderer),
            window,
            display,
            cursors,
            ui,
        };
        eprintln!(
            "placewright-player: drawing with {}",
            view.renderer.description()
        );
        // A display that shows fewer than 60 pictures a second gives each frame longer.
        let display = view.window.current_monitor();
        let rate = display.and_then(|display| display.refresh_rate_millihertz());
        if let (Some(rate), Some(automatic)) = (rate, self.automatic.as_mut()) {
            automatic.set_display(1000.0 / f64::from(rate));
        }
        self.view = Some(view);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() || self.opening.is_some() {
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
            let display = self.display(*scale_factor);
            if let Some(view) = self.view.as_mut() {
                view.display = display;
                view.ui.set_scale(display.scale());
                // The menu is laid out anew.
                self.menu_drawn = None;
            }
            self.tell_size();
            return;
        }
        if let Some(view) = self.view.as_mut() {
            view.ui.window_event(&event);
        }
        match &event {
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
            WindowEvent::Resized(size) => {
                if let Some(view) = self.view.as_mut() {
                    view.renderer.resize(size.width, size.height);
                    view.window.request_redraw();
                }
                self.tell_size();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.frame(event_loop);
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
                if let Phase::Failed { words, fault, game } =
                    std::mem::replace(&mut self.phase, Phase::Opening)
                {
                    self.phase = self.chosen(Some(choice), words, fault, game, event_loop);
                }
                return;
            }
            _ => {}
        }
        match &mut self.phase {
            Phase::Playing(game) if game.shown => {
                let display = self.view.as_ref().map(|view| view.display);
                game.window_event(&event, &mut self.menu, display.unwrap_or_default());
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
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
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            return;
        }
        let started = Instant::now();
        self.frame(event_loop);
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
            (false, _) => SHORTEST_FRAME,
            (true, true) if self.setup.unpaced => std::time::Duration::ZERO,
            (true, true) => HIDDEN_FRAME,
            (true, false) => std::time::Duration::ZERO,
        };
        if let Some(left) = shortest.checked_sub(started.elapsed()) {
            std::thread::sleep(left);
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

    fn exiting(&mut self, _: &ActiveEventLoop) {
        // Let go of the renderer and the window while the event loop is still alive.
        self.view = None;
    }
}
