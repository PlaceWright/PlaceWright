//! From the join to the game: the join taken step by step, the game's files awaited,
//! and the game started.

use std::rc::Rc;

use placewright_gui::bar::TAKEN_BY_MENU;
use placewright_scene::images::ImageFeed;
use placewright_script::{terminal_output, InputEvent, MouseBehavior, Outcome};
use placewright_starter::defaults::Wanted;
use placewright_transport::Connection;
use placewright_view::join::Step;
use placewright_view::{empty_frame, Display, FlyCamera, Loading, Mouse, WorldView};

use super::app::{App, Coming, Phase};
use crate::client::Client;
use crate::dev::replay::FrameClock;
use crate::host::give_real_time;
use crate::machine::typing::TextEntry;
use crate::machine::{audio, emoji, graphics, input, store};
use crate::session::game::Game;
use crate::session::join::{Join, Joined, Progress};
use crate::session::saves;

/// Where the free camera starts: above the ground, back from the
/// middle and looking at it.
const START: ([f32; 3], [f32; 3]) = ([0.0, 14.0, 28.0], [0.0, 0.0, 0.0]);

impl App {
    /// Takes the join one step on, and shows where it is.
    pub fn joining(&mut self, mut join: Box<Join>) -> Phase {
        let now = self.clock.seconds();
        let progress = {
            let App {
                coordinator,
                connector,
                failed,
                client_started,
                locale,
                setup,
                clock,
                tool,
                ..
            } = self;
            let mut make = |connection: Box<dyn Connection>| {
                let started = clock.seconds();
                let reads = clock.clone();
                *client_started = started;
                let failed = Rc::clone(failed);
                let mut client = Client::new(
                    connection,
                    terminal_output(move || failed.set(true)),
                    move || reads.seconds() - started,
                )?;
                give_real_time(&client.runtime);
                if let Some(pulse) = client.runtime.pulse() {
                    placewright_native::work::pulse(clock, "client scripts", move || pulse.beat());
                }
                let maker = placewright_native::work::runner("script code");
                client.runtime.make_code_with(maker);
                if let Some(tool) = tool {
                    tool.borrow_mut().before(&client.runtime, clock);
                }
                client.set_options(&setup.options);
                client.set_locale(locale);
                client.set_look(saves::look(&setup.save));
                if let Some(store) = setup.sells_in_store.then(store::open).flatten() {
                    client.set_device_store(store);
                }
                Ok(client)
            };
            self.timings.part("join", || {
                join.poll(&mut **coordinator, &mut **connector, &mut make, now)
            })
        };
        match progress {
            Progress::Going(step) => {
                self.draw_loading(step, None, &empty_frame());
                self.hidden_turn();
                Phase::Joining(join)
            }
            Progress::Joined(joined) => {
                self.timings.mark("let in");
                self.entering(joined)
            }
            Progress::Failed(words) => self.join_failed(words),
        }
    }

    /// Starts the game the player was let into once the game's files have come,
    /// and shows where it is.
    pub fn entering(&mut self, mut joined: Box<Joined>) -> Phase {
        match self.content() {
            Err(words) => return self.failed(words, None),
            Ok(false) => {
                // What the server sends meanwhile is taken, as during the join.
                if let Err(words) = joined.client.receive() {
                    return self.failed(words, None);
                }
                self.draw_loading(Step::LoadingFiles, None, &empty_frame());
                self.hidden_turn();
                return Phase::Entering(joined);
            }
            Ok(true) => {}
        }
        match self.enter(*joined) {
            Ok(game) => {
                self.draw_loading(Step::LoadingWorld, None, &empty_frame());
                Phase::Playing(Box::new(game))
            }
            Err(words) => self.failed(words, None),
        }
    }

    /// Whether the game's content has come; takes it once it has, and gives the
    /// window the game's icon.
    pub fn content(&mut self) -> Result<bool, String> {
        let Coming::Thread(thread) = &mut self.content else {
            return Ok(true);
        };
        if !thread.as_ref().is_some_and(|thread| thread.is_finished()) {
            return Ok(false);
        }
        let Some(thread) = thread.take() else {
            return Ok(false);
        };
        let content = thread
            .join()
            .map_err(|_| "the game's files could not be read".to_owned())??;
        self.timings.mark("read the game's files");
        if let (Some(view), Some((rgba, width, height))) = (&self.view, &content.icon) {
            let icon = winit::window::Icon::from_rgba(rgba.clone(), *width, *height).ok();
            view.window.set_window_icon(icon);
        }
        self.content = Coming::Come(content);
        Ok(true)
    }

    /// Starts the game a join let the player into: its pack, its animations and the
    /// player's own scripts.
    fn enter(&mut self, joined: Joined) -> Result<Game, String> {
        let Joined {
            mut client,
            server,
            user,
        } = joined;
        let Coming::Come(content) = &self.content else {
            return Err("the game's files have not come".to_owned());
        };
        let found = self.setup.found.as_ref();
        let open = || content.open(found);
        // A hidden window opens no audio device.
        let output = audio::output(self.setup.hidden);
        client.set_pack(open, Some(output), Some(graphics::runner()))?;
        let mut images = ImageFeed::new(open()?.report_to(client.fetches()));
        // Images are decoded on threads of their own, leaving some for the game.
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let at_once = (threads / 2).clamp(1, 8);
        images.set_runner(graphics::runner(), at_once);
        images.take_blocks(
            (self.view.as_ref()).map_or_else(Default::default, |view| view.renderer.takes_blocks()),
        );
        let typing = TextEntry::new(self.setup.hidden);
        if let Some(clipboard) = typing.clipboard() {
            client.runtime.gui().clipboard = Some(clipboard);
        }
        if let Some(emoji) = emoji::drawn() {
            client.runtime.gui().fonts.draw_emoji_with(emoji);
        }
        let system = placewright_native::system_fonts::finder();
        (client.runtime.gui().fonts).find_system_fonts_with(system);
        // Before any script asks where the top bar begins.
        if self.menu.is_some() {
            client.runtime.take_of_bar(TAKEN_BY_MENU);
        }
        client.runtime.set_quality(self.automatic.chosen().number());
        // The free camera takes the place of the default control and camera scripts.
        let fly = self.setup.fly;
        client.start_scripts(Wanted {
            control: !fly,
            camera: !fly,
            ..Wanted::ALL
        })?;
        let runtime = &client.runtime;
        for (id, clip) in content.clips().iter().chain(&self.setup.clips) {
            runtime.add_animation(id, clip.clone());
        }
        for (path, source) in &self.setup.sources {
            if runtime.run_file(path, source, "LocalScript") == Outcome::Failed {
                self.failed.set(true);
            }
        }
        if let Some(view) = &self.view {
            let size = view.size();
            if size[0] > 0 && size[1] > 0 {
                view.display.tell(runtime, size);
            }
        }
        let mut world = WorldView::new(Some(images));
        world.set_detail(&self.detail);
        world.mesh_with(graphics::runner(), at_once);
        let let_in = self.clock.seconds() - self.client_started;
        let runtime = &client.runtime;
        runtime.push_input(InputEvent::Devices(input::devices()));
        if let Some(gamepads) = &mut self.gamepads {
            gamepads.tell_all(&mut |event| runtime.push_input(event));
        }
        let replay = self.setup.replay.take();
        let even = replay.is_some() && self.setup.hidden && !self.setup.unpaced;
        Ok(Game {
            client,
            server,
            user,
            world,
            started: self.client_started,
            clock: FrameClock::new(even),
            // The client's own camera starts with nothing to look at, so the free one
            // starts above the middle of the place.
            camera: FlyCamera::looking_at(START.0, START.1),
            fly,
            replay,
            quality_asked: None,
            shown_at: 0.0,
            replayed_to: 0.0,
            mouse: Mouse::default(),
            // Not what a runtime starts with, so the first frame sets the pointer up.
            pointer_mode: (
                MouseBehavior::Default,
                false,
                String::new(),
                Display::default(),
            ),
            motion: [0.0, 0.0],
            loading: Loading::new(let_in),
            loses: None,
            leaves: None,
            warmed: false,
            shown: false,
            held: false,
            tool: self.tool.clone(),
            stepped: self.clock.steps(),
            menu_open: false,
            fullscreen: false,
            typing,
            memory_asked: 0.0,
        })
    }
}
