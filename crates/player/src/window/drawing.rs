//! Draws the loading and fault screens.

use placewright_render::Frame;
use placewright_view::empty_frame;
use placewright_view::join::Step;

use super::app::App;
use super::view::capture;
use crate::screens::menu;
use crate::screens::screen::{self, Choice, Shown};
use crate::session::game::Game;
use crate::session::join::Fault;
use winit::window::Theme;

impl App {
    /// The time to draw a screen that covers the picture at: the window's own clock's,
    /// or that of the core menu before it, where a recording's even frames took that
    /// further.
    fn screen_time(&mut self) -> f64 {
        self.over_time = self.over_time.max(self.opened.elapsed().as_secs_f64());
        self.over_time
    }

    /// Draws the loading screen on `step`, `share` of the way along if that is
    /// known, over `frame`.
    pub fn draw_loading(&mut self, step: Step, share: Option<f32>, frame: &Frame) {
        self.timings.step(step.words());
        self.draw_step(step, share);
        if let Some(view) = self.view.as_mut() {
            self.timings.part("draw", || view.renderer.render(frame));
        }
    }

    /// Lays the loading screen on `step` over the pictures from now on.
    pub fn draw_step(&mut self, step: Step, share: Option<f32>) {
        let time = self.screen_time();
        let Some(view) = self.view.as_mut() else {
            return;
        };
        let size = view.size();
        let name = &self.setup.name;
        self.timings.part("draw", || {
            view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
                screen::draw(ui, name, &Shown::Loading(step.words(), share), time)
            });
        });
    }

    /// Draws the fault screen, over the game if there is one. Returns the player's
    /// choice, if one was made.
    pub fn draw_failure(&mut self, fault: &Fault, game: Option<&mut Game>) -> Option<Choice> {
        let time = self.screen_time();
        let view = self.view.as_mut()?;
        let size = view.size();
        let name = &self.setup.name;
        let shown = Shown::Failed(fault, game.is_some());
        let choice = view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
            screen::draw(ui, name, &shown, time)
        });
        let frame = game.map_or_else(empty_frame, Game::still);
        view.renderer.render(&frame);
        if self.setup.hidden {
            if let Some(path) = &self.setup.screenshot {
                if let Err(error) = capture(view.renderer.as_mut(), &frame, path) {
                    eprintln!("placewright-player: {error}");
                }
            }
        }
        choice
    }

    /// Draws the core menu over the game, if the game has one, and a tool that is open, unless
    /// all looks as when it was last drawn. Returns what the player chose in the menu.
    pub fn draw_menu(&mut self, game: &Game) -> Option<menu::Choice> {
        let real = self.opened.elapsed().as_secs_f64();
        self.over_time = game.clock.over(self.over_time, real);
        let time = self.over_time;
        let view = self.view.as_mut()?;
        let size = view.size();
        let menu = (self.menu.as_ref()).map(|menu| (menu.is_open(), menu.allowed()));
        let menu_open = menu.is_some_and(|(open, _)| open);
        let tool = (self.tool.as_ref()).filter(|tool| !menu_open && tool.borrow().is_open());
        let now = (size, menu, tool.is_some());
        let same = match self.menu_drawn {
            Some(drawn) => drawn == now,
            None => menu.is_none() && tool.is_none(),
        };
        let hears = menu.is_some() && view.ui.has_heard();
        if !menu_open && tool.is_none() && !hears && same {
            view.ui.forget();
            return None;
        }
        self.menu_drawn = Some(now);
        let dark = view.window.theme() != Some(Theme::Light);
        let (menu, clock) = (&mut self.menu, &self.clock);
        let fullscreen = view.is_fullscreen();
        let corner = view.display.corner().map(|n| n / view.display.scale());
        let quality = self.automatic.chosen();
        let chosen = self.timings.part("menu", || {
            view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
                let chosen =
                    (menu.as_mut()).and_then(|menu| menu.show(ui, corner, fullscreen, quality));
                if let Some(tool) = tool {
                    (tool.borrow_mut()).show(ui, &game.client, clock, dark);
                }
                chosen
            })
        });
        if let (Some(text), Some(clipboard)) = (view.ui.take_copied(), &mut self.clipboard) {
            clipboard.put(&text, false);
        }
        chosen
    }

    /// Writes the loading screen as it is drawn over `frame`, if its picture was
    /// asked for and not yet taken.
    pub fn take_loading_screenshot(&mut self, frame: &Frame) {
        let (Some(path), Some(view)) = (self.setup.loading_screenshot.take(), self.view.as_mut())
        else {
            return;
        };
        if let Err(error) = capture(view.renderer.as_mut(), frame, &path) {
            eprintln!("placewright-player: {error}");
        }
    }
}
