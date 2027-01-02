//! A frame of the game, under the loading screen until the world can be seen, and the
//! detail it is drawn in.

use std::time::Instant;

use placewright_render::{Presented, Quality};
use placewright_view::empty_frame;
use placewright_view::join::Step;
use placewright_view::work::Budget;
use winit::event_loop::ActiveEventLoop;

use super::app::{App, Phase};
use super::view::capture;
use crate::dev::replay::Loss;
use crate::dev::timings::{DRAWING, SCREENSHOT};
use crate::machine::log;
use crate::machine::pages::{NoPages, Pages, SystemPages, PAYS_ON_PAGES};
use crate::screens::menu::{self, Choice, Menu};
use crate::session::game::Game;
use crate::session::saves;

/// How long a frame under the loading screen may spend on the work spread over
/// frames, in seconds: building the terrain's body, meshing it, decoding images and
/// giving them to the renderer, and readying the graphics. A frame overruns it by one
/// piece of work at most.
pub const LOADING_WORK: f64 = 0.030;

/// The same, once the world is shown, for what still comes, so the game keeps its
/// pace.
pub const PLAYING_WORK: f64 = 0.004;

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
        // There is no picture to take meanwhile, however long a slow machine is at it.
        let holds = self.restoring.is_going_on();
        if holds && game.shown {
            game.hold_replay();
        }
        let (mut shots, mut close) = if game.shown && !holds {
            game.replay_due(
                &mut self.menu,
                &mut view.ui,
                view.display,
                &mut self.timings,
            )
        } else {
            (Vec::new(), false)
        };
        let menu_open = self.menu.as_ref().is_some_and(Menu::is_open);
        game.tell_window(menu_open, view.is_fullscreen());
        game.take_typed(&self.menu);
        let clock = || began.elapsed().as_secs_f64();
        let length = if game.shown && !self.restoring.is_going_on() {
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
        if let Some(tool) = &self.tool {
            tool.borrow_mut().turn(&game.client, &self.clock);
        }
        let frame = match game.step(view, self.focused, &self.clock, &budget, &mut self.timings) {
            Ok(frame) => frame,
            Err(words) => return self.failed(words, Some(game)),
        };
        if let Some(departure) = game.client.take_departure() {
            self.setup.replay = game.take_replay(shots, close);
            return self.depart(*game, departure);
        }
        if !game.shown {
            // The screen goes once a whole frame of the world can be presented.
            // Natively every frame is whole.
            let now = self.clock.seconds() - game.started;
            let waits = game.loading.look(&game.client, &game.world, now);
            let ready = waits.is_none();
            if ready && game.warmed {
                self.take_loading_screenshot(&frame);
                game.shown = true;
                game.shown_at = game.client.runtime.time();
                self.timings.mark("showed the world");
                log::playing(&self.setup.name);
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
        // The page the player pays on sends them to one of this machine's that says to go
        // back to the game. It is listened for from the first thing they are asked to buy.
        if PAYS_ON_PAGES && self.shop_pages.is_none() && !self.setup.hidden {
            let runtime = &game.client.runtime;
            if runtime.shop_prompt().is_some() {
                let mut pages = SystemPages::default();
                match pages.listen() {
                    Ok(back) => runtime.set_shop_back(Some(back)),
                    Err(error) => eprintln!("placewright-player: {error}"),
                }
                self.shop_pages = Some(pages);
            }
        }
        if let Some(page) = (game.client.take_shop_page()).filter(|_| PAYS_ON_PAGES) {
            self.open_page(&page);
        }
        if let Some(menu) = &mut self.menu {
            let runtime = &game.client.runtime;
            let logoff = self.login.logins.has_screen();
            // Alone with no login screen, they are nobody that anything is kept of by name.
            let delete = logoff || !self.stands_alone;
            menu.allow(menu::Allowed {
                button: runtime.has_top_bar(),
                reset: runtime.can_reset(),
                look: game.client.offers_look(),
                subscriptions: game.client.offers_subscriptions(),
                policy: self.setup.privacy_policy.is_some(),
                logoff,
                delete,
            });
            if menu.is_open() && (logoff || delete) {
                menu.name_player(game.client.player_name());
            }
        }
        if let Some((quality, share)) = game.quality_asked.take() {
            self.automatic.fix_resolution(share);
            self.choose_quality(&mut game, quality);
        }
        let chosen = match self.cover() {
            true => None,
            false => self.draw_menu(&game),
        };
        match chosen {
            None => {}
            Some(Choice::Toggle | Choice::Resume) => {
                if let Some(menu) = &mut self.menu {
                    menu.toggle();
                }
            }
            Some(Choice::Fullscreen) => self.toggle_fullscreen(),
            Some(Choice::Quality(quality)) => {
                self.choose_quality(&mut game, quality);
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
            Some(Choice::Subscriptions) => {
                if let Some(menu) = &mut self.menu {
                    menu.toggle();
                }
                game.client.show_subscriptions();
            }
            Some(Choice::Policy) => {
                let address = self.setup.privacy_policy.as_deref();
                self.open_page(address.unwrap_or_default());
            }
            Some(Choice::Logoff) => return self.log_off(*game),
            Some(Choice::Delete) => return self.ask_to_delete(*game),
            // As closing the window does.
            Some(Choice::Leave) => close = true,
        }
        let Some(view) = self.view.as_mut() else {
            return Phase::Playing(game);
        };
        let worked = began.elapsed();
        let name = if view.beside { DRAWING } else { "draw" };
        let closes = close || self.frames_left == Some(1);
        // One no picture is taken of is let go of where it is drawn.
        let kept = (closes || !shots.is_empty()).then(|| frame.clone());
        let presented = (self.timings).part(name, || view.renderer.show(frame));
        if self.timings.on() {
            self.timings.beside(view.renderer.beside());
            let device = view.renderer.device_time();
            self.timings.device(device, view.renderer.pass_times());
        }
        if let Some(left) = self.frames_left.as_mut() {
            *left = left.saturating_sub(1);
            close |= *left == 0;
        }
        if close {
            shots.extend(self.setup.screenshot.clone());
        }
        for path in &shots {
            let Some(frame) = &kept else {
                break;
            };
            let renderer = view.renderer.as_mut();
            let taken = (self.timings).part(SCREENSHOT, || capture(renderer, frame, path));
            if let Err(error) = taken {
                self.failure = Some((error, false));
                close = true;
            }
        }
        if let Some(how) = game.loses.take() {
            self.loses_again |= how == Loss::Again;
            view.renderer.lose(how == Loss::Panic);
            // So that the next frame finds it gone.
            view.renderer.finish();
        }
        if let Some(seconds) = game.leaves.take() {
            self.away.until = Some(Instant::now() + seconds);
        }
        if presented == Presented::Yes {
            self.timings.shown();
            // How long it takes to give a new device all it lacks says nothing of the game.
            if !self.restoring.is_going_on() {
                self.pick_detail(&mut game, worked);
            }
        }
        if close {
            event_loop.exit();
        }
        Phase::Playing(game)
    }

    /// Opens a page in the player's browser. A hidden run opens none.
    fn open_page(&self, address: &str) {
        let opened = match self.setup.hidden {
            true => NoPages.open(address),
            false => SystemPages::default().open(address),
        };
        if let Err(error) = opened {
            eprintln!("placewright-player: {error}");
        }
    }

    /// Has the world drawn at this quality from the next frame on.
    fn choose_quality(&mut self, game: &mut Game, quality: Quality) {
        if let Some(view) = &mut self.view {
            let renderer = view.renderer.as_mut();
            self.detail = (game.world).choose_quality(&mut self.automatic, renderer, quality);
            game.client.runtime.set_quality(quality.number());
        }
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
        let after = (now - last).as_secs_f64();
        self.going.on(after, self.automatic.level().number().into());
        let picked = game.world.pick_detail(
            &mut self.automatic,
            view.renderer.as_mut(),
            after,
            worked.as_secs_f64(),
        );
        if let Some((detail, words)) = picked {
            self.detail = detail;
            log::note(&words);
            self.timings.mark(&words);
        }
    }
}
