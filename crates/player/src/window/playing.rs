//! A frame of the game, under the loading screen until the world can be seen, and the
//! detail it is drawn in.

use std::time::Instant;

use placewright_render::{FrameTimes, Presented};
use winit::event_loop::ActiveEventLoop;

use super::app::{App, Phase};
use super::view::{capture, empty_frame};
use crate::session::game::Game;
use crate::session::join::Step;
use crate::session::work::{Budget, LOADING_WORK, PLAYING_WORK};

/// How long the loading screen waits for the images the world names before it shows
/// the world without them, from when the player is let in.
const IMAGE_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

impl App {
    /// One frame of the game, under the loading screen until the world can be seen.
    pub fn playing(&mut self, mut game: Box<Game>, event_loop: &ActiveEventLoop) -> Phase {
        let began = Instant::now();
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        let (mut shots, mut close) = if game.shown {
            game.replay_due()
        } else {
            (Vec::new(), false)
        };
        let budget = Budget::of(if game.shown {
            PLAYING_WORK
        } else {
            LOADING_WORK
        });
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
        if !game.shown {
            // The screen goes once a whole frame of the world can be presented: the
            // player is let in, the world has come, and so have its images, or they
            // have been waited for long enough, and the terrain's body is built, so
            // the world can move. Natively every frame is whole.
            let images_left = game.images.pending() + game.images.ready();
            let images = images_left == 0 || game.let_in.elapsed() > IMAGE_WAIT;
            let meshed = game.terrain.borrow().waiting() == 0;
            let ground = !held && !game.client.holds_steps() && meshed;
            let graphics = game.graphics_left == 0;
            let ready = game.client.replicated() > 0 && images && ground && graphics;
            if ready && game.warmed {
                self.take_loading_screenshot(&frame);
                game.shown = true;
                self.timings.mark("showed the world");
                if let Some(view) = self.view.as_mut() {
                    view.renderer.set_overlay(Default::default());
                }
            } else {
                let asked = game.images.asked();
                let (step, share) = if ready {
                    (Step::LoadingWorld, Some(1.0))
                } else if !images && asked > 0 {
                    let share = 1.0 - images_left as f32 / asked as f32;
                    (Step::LoadingWorld, Some(share))
                } else if !ground {
                    let waiting = game.client.terrain_waiting() + game.terrain.borrow().waiting();
                    game.terrain_most = game.terrain_most.max(waiting);
                    let share = 1.0 - waiting as f32 / game.terrain_most.max(1) as f32;
                    (Step::BuildingTerrain, Some(share))
                } else if !graphics {
                    game.graphics_most = game.graphics_most.max(game.graphics_left);
                    let share = 1.0 - game.graphics_left as f32 / game.graphics_most as f32;
                    (Step::PreparingGraphics, Some(share))
                } else {
                    (Step::LoadingWorld, None)
                };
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
            self.pick_detail(&game, worked);
        }
        if close {
            event_loop.exit();
        }
        Phase::Playing(game)
    }

    /// Tells what picks the level, if it is not fixed, of a frame of play now shown,
    /// for which the player `worked` so long before drawing it, and has the renderer
    /// and the terrain draw as it says.
    fn pick_detail(&mut self, game: &Game, worked: std::time::Duration) {
        let (Some(automatic), Some(view)) = (self.automatic.as_mut(), self.view.as_mut()) else {
            return;
        };
        let now = Instant::now();
        let Some(last) = self.last_shown.replace(now) else {
            return;
        };
        let change = automatic.frame(FrameTimes {
            interval: (now - last).as_secs_f64(),
            work: worked.as_secs_f64(),
            device: view.renderer.device_time(),
        });
        if let Some(change) = change {
            self.detail = change.to.detail();
            view.renderer.set_detail(self.detail);
            game.terrain.borrow_mut().set_detail(&self.detail);
            game.effects.borrow_mut().set_detail(&self.detail);
            self.timings.mark(&format!(
                "quality level {} to {}: a frame took {:.1} ms to draw",
                change.from.number(),
                change.to.number(),
                change.took * 1000.0
            ));
        }
    }
}
