//! What the host gives a client to load from the game's pack: fonts, meshes, animations,
//! sounds and videos. And whether the loading screen may go before they have come.

use std::rc::Rc;

use placewright_pack::{FetchState, Fetches, Loader};
use placewright_sound::Output;

use crate::{limits, AnimationFeed, Client, ContentFeed, DetailFeed, FontFeed, MeshFeed};
use crate::{video, Sounds, Videos};

impl Client {
    /// Gives the client everything it loads from the game's pack: its sounds and videos,
    /// the interface's fonts, the game's own animations, what the pack says of its assets,
    /// the meshes parts collide as, and what scripts preload. The host does it at startup,
    /// before the client's scripts start; what a client lacks without each is said at the
    /// method that gives it.
    ///
    /// `open` makes a loader of the pack, once for each of them, and each tells
    /// [`fetches`](Self::fetches) what it fetches. The sounds are heard through `output`;
    /// with none the client has no sounds to hear. `runner` decodes the videos, reads
    /// the sounds and the animations, cuts the meshes into hulls and makes the terrain's body,
    /// if the host has somewhere to do that between the frames.
    pub fn set_pack<E>(
        &mut self,
        open: impl Fn() -> Result<Loader, E>,
        output: Option<Box<dyn Output>>,
        runner: Option<video::Runner>,
    ) -> Result<(), E> {
        let fetches = self.fetches.clone();
        let open = || open().map(|loader| loader.report_to(&fetches));
        let runner = runner.map(Rc::new);
        if let Some(output) = output {
            let mut sounds = Sounds::new(open()?, output);
            if let Some(runner) = runner.clone() {
                sounds.set_runner(Box::new(move |job| runner(job)));
            }
            self.set_sounds(sounds);
        }
        let (mut videos, mut meshes) = (Videos::new(open()?), MeshFeed::new(open()?));
        let mut animations = AnimationFeed::new(open()?);
        if let Some(runner) = runner {
            let (cuts, ground) = (Rc::clone(&runner), Rc::clone(&runner));
            let reads = Rc::clone(&runner);
            animations = animations.with_runner(Box::new(move |job| reads(job)));
            videos.set_runner(Box::new(move |job| runner(job)));
            meshes = meshes.with_runner(Box::new(move |job| cuts(job)));
            (self.world.borrow_mut()).make_terrain_with(Box::new(move |job| ground(job)));
        }
        self.set_videos(videos);
        self.set_fonts(FontFeed::new(open()?));
        self.set_animations(animations);
        self.set_details(DetailFeed::new(open()?));
        self.set_meshes(meshes);
        self.set_content(ContentFeed::new(open()?));
        Ok(())
    }

    /// Gives the client the pack its interface's fonts come from. The host does it at
    /// startup. A client given nothing lays words out and has no letters to draw.
    pub fn set_fonts(&mut self, fonts: FontFeed) {
        self.fonts = Some(fonts);
    }

    /// Gives the client the pack the meshes its parts collide as come from. The host does
    /// it at startup. A client given nothing has them collide as their boxes.
    pub fn set_meshes(&mut self, meshes: MeshFeed) {
        self.meshes = Some(meshes);
    }

    /// Asks for the meshes parts collide as and takes one that has come.
    /// [`receive`](Self::receive) does it, before the frame's steps.
    pub(crate) fn load_meshes(&mut self) {
        let warning = self.meshes.as_mut().and_then(|meshes| {
            let model = self.runtime.model().borrow();
            meshes.run(&model, &self.world, (self.clock)())
        });
        if let Some(warning) = warning {
            self.warn(&warning);
        }
    }

    /// Asks for the fonts the interface needs and takes those that have come.
    /// [`frame`](Self::frame) does it before the render step, which lays out the words
    /// that waited for them.
    pub fn load_fonts(&mut self) {
        let Some(fonts) = self.fonts.as_mut() else {
            return;
        };
        let warnings = fonts.run(&mut self.runtime.gui(), (self.clock)());
        for warning in warnings {
            self.warn(&warning);
        }
    }

    /// Gives the client the pack the game's own animations come from. The host does it at
    /// startup, before the client's scripts start. A client given nothing has the
    /// engine's own alone.
    pub fn set_animations(&mut self, animations: AnimationFeed) {
        self.animations = animations;
    }

    /// Gives the client what the game's pack says of its assets, its bundles and its
    /// places. The host does it at startup. In a client given nothing, nothing is known
    /// of any.
    pub fn set_details(&mut self, details: DetailFeed) {
        self.details = details;
    }

    /// Whether the game has the default loading screen taken away before the world is
    /// ready: a script called `ReplicatedFirst:RemoveDefaultLoadingScreen`, the player
    /// brought an interface to show on the way from another place, or there is
    /// something in `ReplicatedFirst` and the player was let in more than
    /// [`limits::OWN_SCREEN_AFTER`] ago, `waited` being how long.
    pub fn removes_loading_screen(&self, waited: f64) -> bool {
        self.runtime.loading_screen_removed()
            || self.runtime.shows_arriving_gui()
            || waited > limits::OWN_SCREEN_AFTER && {
                let model = self.runtime.model().borrow();
                let first = model.service("ReplicatedFirst");
                first.is_some_and(|first| model.children(first).is_ok_and(|c| !c.is_empty()))
            }
    }

    /// Where every loader of the game's pack is to say what it fetches, for what
    /// `ContentProvider` tells scripts. See
    /// [`Loader::report_to`](placewright_pack::Loader::report_to).
    pub fn fetches(&self) -> &Fetches {
        &self.fetches
    }

    /// Gives the client the pack what scripts preload comes from. The host does it at
    /// startup, before the client's scripts start. In a client given nothing, nothing
    /// a script preloads is ever had.
    pub fn set_content(&mut self, content: ContentFeed) {
        self.content = Some(content);
    }

    /// Asks for what scripts preload and tells the runtime what every loader's fetches
    /// have come to. [`frame`](Self::frame) does it before the render step.
    pub(crate) fn load_content(&mut self) {
        let wanted = self.runtime.take_preloads();
        match self.content.as_mut() {
            Some(content) => {
                for warning in content.run(wanted, &self.fetches, (self.clock)()) {
                    self.warn(&warning);
                }
            }
            None => {
                for asset in wanted {
                    self.runtime.content_fetched(&asset.id, Some(false));
                }
            }
        }
        for (id, state) in self.fetches.take_changes() {
            let came = match state {
                FetchState::Loading => None,
                FetchState::Come if self.content.as_mut().is_some_and(|all| all.hold(&id)) => {
                    continue;
                }
                FetchState::Come => Some(true),
                FetchState::Failed => {
                    if let Some(content) = &mut self.content {
                        content.forget(&id);
                    }
                    Some(false)
                }
            };
            self.runtime.content_fetched(&id, came);
        }
        for id in self.content.iter_mut().flat_map(ContentFeed::whole) {
            self.runtime.content_fetched(&id, Some(true));
        }
        self.runtime.set_content_queue(self.fetches.pending());
    }

    /// Gives the client what its sounds are heard through: the clips come from the
    /// game's pack and play on the host's output. The host does it at startup, before
    /// the client's scripts start. A client given nothing keeps its sounds' state and
    /// plays none.
    pub fn set_sounds(&mut self, sounds: Sounds) {
        self.runtime.hear_sounds();
        self.sounds = Some(sounds);
    }

    /// Gives the client the pack its videos come from. The host does it at startup. A
    /// client given nothing shows none.
    pub fn set_videos(&mut self, videos: Videos) {
        self.videos = Some(videos);
    }

    /// Has each `VideoFrame` and `VideoPlayer` go on by `passed` seconds. [`frame`](Self::frame) does it
    /// before it [plays the sounds](Self::play_sounds), those of videos among them.
    pub fn play_videos(&mut self, passed: f64) {
        let Some(videos) = self.videos.as_mut() else {
            self.runtime.play_videos(passed, &mut |_| None);
            return;
        };
        videos.take((self.clock)());
        let known = &mut |content: &str| videos.known(content);
        self.runtime.play_videos(passed, known);
        let (loaded, displays) = (self.runtime.videos(), self.runtime.video_displays());
        let listener = self.runtime.listener();
        let turn = {
            let mut model = self.runtime.model().borrow_mut();
            videos.run(&mut model, self.player, listener, passed, loaded, displays)
        };
        if let Some(sounds) = self.sounds.as_mut() {
            sounds.hear_videos(turn.clips, turn.heard);
        }
        for warning in turn.warnings {
            self.warn(&warning);
        }
    }

    /// What scripts asked of effects since the last time, for whatever shows them.
    pub fn take_effect_commands(&self) -> Vec<placewright_core::effects::EffectCommand> {
        self.runtime.take_effect_commands()
    }

    /// Hands what the runtime asked of its sounds since the last frame to the output,
    /// and tells the runtime of each clip that has come. [`frame`](Self::frame) does
    /// it last; a host that runs a frame's parts itself calls it after the render
    /// step.
    pub fn play_sounds(&mut self) {
        let Some(sounds) = self.sounds.as_mut() else {
            return;
        };
        let commands = self.runtime.take_sound_commands();
        let began = (self.clock)();
        let more = || (self.clock)() - began < limits::SOUNDS_A_FRAME;
        let turn = sounds.run(commands, began, &more);
        for (content, seconds) in turn.loaded {
            self.runtime.sound_loaded(&content, seconds);
        }
        for (ticket, samples) in turn.waveforms {
            self.runtime.waveform_read(ticket, &samples);
        }
        self.runtime.sound_measured(turn.reading);
        for warning in turn.warnings {
            self.warn(&warning);
        }
    }
}
