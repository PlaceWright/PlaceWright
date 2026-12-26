//! A frame of the game, under the loading screen until the world can be seen, and the
//! detail it is drawn in.

use std::time::Instant;

use placewright_render::Presented;
use placewright_view::empty_frame;
use placewright_view::join::Step;
use placewright_view::work::Budget;
use winit::event_loop::ActiveEventLoop;

use super::app::{App, Phase};
use super::view::capture;
use crate::screens::menu::{self, Choice, Menu};
use crate::session::game::Game;
use crate::session::saves;

/// How long a frame under the loading screen may spend on the work spread over
/// frames, in seconds: building the terrain's body, meshing it, decoding images and
/// giving them to the renderer, and readying the graphics. A frame overruns it by one
/// piece of work at most.
const LOADING_WORK: f64 = 0.030;

/// The same, once the world is shown, for what still comes, so the game keeps its
/// pace.
const PLAYING_WORK: f64 = 0.004;

impl App {
    /// One frame of the game, under the loading screen until the world can be seen.
    pub fn playing(&mut self, mut game: Box<Game>, event_loop: &ActiveEventLoop) -> Phase {
        let began = Instant::now();
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        if let Some(gamepads) = &mut self.gamepads {
            gamepads.poll(&mut |event| game.hear(&mut self.menu, event));
            for asked in game.client.runtime.take_rumble() {
                gamepads.rumble(asked);
            }
        }
        let (mut shots, mut close) = if game.shown {
            game.replay_due(&mut self.menu, &mut view.ui)
        } else {
            (Vec::new(), false)
        };
        let menu_open = self.menu.as_ref().is_some_and(Menu::is_open);
        game.tell_window(menu_open, view.window.fullscreen().is_some());
        let clock = || began.elapsed().as_secs_f64();
        let length = if game.shown {
            PLAYING_WORK
        } else {
            LOADING_WORK
        };
        let budget = Budget::of(&clock, length);
        // Whether the client held its steps as the frame began: the first steps
        // after the terrain is built, which make the physics take in its body, are
        // run in a frame of their own before the world is drawn.
        let held = game.client.holds_steps();
        if held != game.held {
            game.held = held;
            self.timings.mark(if held {
                "steps held until the terrain's body is built"
            } else {
                "steps run"
            });
        }
        let frame = match game.step(view, self.focused, &budget, &mut self.timings) {
            Ok(frame) => frame,
            Err(words) => return self.failed(words, Some(game)),
        };
        if let Some(departure) = game.client.take_departure() {
            return self.depart(*game, departure);
        }
        if !game.shown {
            // The screen goes once a whole frame of the world can be presented.
            // Natively every frame is whole.
            let now = game.started.elapsed().as_secs_f64();
            let waits = game.loading.look(&game.client, &game.world, now);
            let ready = waits.is_none();
            if ready && game.warmed {
                self.take_loading_screenshot(&frame);
                game.shown = true;
                game.shown_at = game.client.runtime.time();
                self.timings.mark("showed the world");
                if let Some(view) = self.view.as_mut() {
                    view.renderer.set_overlay(Default::default());
                }
                self.menu_drawn = None;
            } else {
                let (step, share) = waits.unwrap_or((Step::LoadingWorld, Some(1.0)));
                // The world is drawn behind the screen once, when it is ready, so
                // that what the renderer makes of it the first time it is drawn is
                // made before it is shown; until then the screen covers nothing, as
                // drawing the world under it each frame would only slow it.
                if ready {
                    game.warmed = true;
                    self.draw_loading(step, share, &frame);
                } else {
                    self.draw_loading(step, share, &empty_frame());
                }
                self.hidden_turn();
                return Phase::Playing(game);
            }
        }
        if let Some(look) = game.client.take_look() {
            if let Err(error) = saves::keep_look(&self.setup.save, &look) {
                eprintln!("placewright-player: {error}");
            }
        }
        if let Some(menu) = &mut self.menu {
            let runtime = &game.client.runtime;
            menu.allow(menu::Allowed {
                button: runtime.has_top_bar(),
                reset: runtime.can_reset(),
                look: game.client.offers_look(),
            });
        }
        match self.draw_menu(&game.clock) {
            None => {}
            Some(Choice::Toggle | Choice::Resume) => {
                if let Some(menu) = &mut self.menu {
                    menu.toggle();
                }
            }
            Some(Choice::Fullscreen) => self.toggle_fullscreen(),
            Some(Choice::Quality(quality)) => {
                if let Some(view) = &mut self.view {
                    self.detail = game.world.choose_quality(
                        &mut self.automatic,
                        view.renderer.as_mut(),
                        quality,
                    );
                    game.client.runtime.set_quality(quality.number());
                }
            }
            Some(Choice::Reset) => {
                if let Some(menu) = &mut self.menu {
                    menu.toggle();
                }
                game.client.runtime.reset_character();
            }
            Some(Choice::Look) => {
                if let Some(menu) = &mut self.menu {
                    menu.toggle();
                }
                game.client.choose_look();
            }
            // As closing the window does.
            Some(Choice::Leave) => close = true,
        }
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        // When the timeline is told, the draw waits for the device to finish it, so
        // what it costs is the device's work too and not only handing it over.
        // Drawing waits for the display, so what the frame did before it is what counts.
        let worked = began.elapsed();
        let measured = self.timings.on();
        let presented = self.timings.part("draw", || {
            let presented = view.renderer.render(&frame);
            if measured {
                view.renderer.finish();
            }
            presented
        });
        if measured {
            self.timings.device(view.renderer.pass_times());
        }
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            close |= *left == 0;
        }
        if close {
            shots.extend(self.setup.screenshot.clone());
        }
        for path in &shots {
            if let Err(error) = capture(view.renderer.as_mut(), &frame, path) {
                self.failure = Some((error, false));
                close = true;
            }
        }
        if presented == Presented::Yes {
            self.pick_detail(&mut game, worked);
        }
        if close {
            event_loop.exit();
        }
        Phase::Playing(game)
    }

    /// Tells what picks the level, if it is not fixed, of a frame of play now shown,
    /// for which the player `worked` so long before drawing it, and has the renderer
    /// and the terrain draw as it says.
    fn pick_detail(&mut self, game: &mut Game, worked: std::time::Duration) {
        let Some(view) = self.view.as_mut() else {
            return;
        };
        let now = Instant::now();
        let Some(last) = self.last_shown.replace(now) else {
            return;
        };
        let picked = game.world.pick_detail(
            &mut self.automatic,
            view.renderer.as_mut(),
            (now - last).as_secs_f64(),
            worked.as_secs_f64(),
        );
        if let Some((detail, words)) = picked {
            self.detail = detail;
            self.timings.mark(&words);
        }
    }
}
