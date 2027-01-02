//! The images and the custom meshes a picture names, fetched from the game's pack as they
//! are first named and given to the renderer as they arrive.
//!
//! Until an image has come, a surface that names it is not drawn, so a part shows its
//! own colour, and a sky face shows the clear colour: parts appear plain and fill in,
//! as they do on Roblox while textures load. A part that shows a mesh is not drawn until
//! the mesh has come.

use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use super::drawn::Drawn;
use super::helpers::{Help, Helpers, Task};
use super::make::{is_shape, make, Done, Made, Use};
use super::videos::Videos;
use crate::names::shared;
use crate::parts::changing::Changing;
use crate::parts::fitting::{made_of, Fetch, Fitting, Piece};
use crate::parts::recipe::{is_fitted, Recipe};
use crate::parts::worn::Worn;
use crate::parts::{made, models};
use placewright_core::made::{Made as GameFiles, DRAWN, SCHEME};
use placewright_core::DataModel;
use placewright_pack::ids::Form;
use placewright_pack::{Loaded, Loader};
use placewright_render::{
    family_of, is_texture, Block, Blocks, Families, Frame, Lighting, ModelMap, ModelMesh, Renderer,
    Runner, Terrain, TerrainMaterial, TERRAIN_MATERIALS,
};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

/// A file the running game made, and which putting of it was read.
pub(super) type Putting = Option<(Arc<str>, u64)>;

/// What a runner hands back.
type Back = (Done, Putting);

/// Feeds a renderer the images and meshes its pictures name.
///
/// Decoding an image and handing it to the renderer each take a while for a large
/// one, so a host that must not hold up a frame does both under a budget of its own
/// clock, with [`poll_within`](ImageFeed::poll_within) and
/// [`deliver_within`](ImageFeed::deliver_within); what is left waits for the next. A
/// host that can run work elsewhere has the decoding done there, with
/// [`set_runner`](ImageFeed::set_runner).
pub struct ImageFeed {
    loader: Loader,
    asked: HashSet<(Arc<str>, Use)>,
    /// What each thing still to come, or come and not yet decoded, is wanted as.
    uses: HashMap<Arc<str>, Vec<Use>>,
    /// What has come and is not yet decoded: what is [`urgent`](Self::is_urgent), then
    /// meshes, then the rest, each in the order it came.
    arrived: VecDeque<Loaded>,
    /// Where decoding is run, and how many at once, if the host gave somewhere.
    runner: Option<(Runner, usize)>,
    /// Who does it instead where nothing is shared with whoever does.
    help: Option<Help>,
    /// How many are being decoded by the runner, and what they are handed back through.
    away: usize,
    back: (Sender<Back>, Receiver<Back>),
    /// What is given before all else and whatever the budget: the meshes the running game
    /// makes and those fitted to a body, and what is let go of. A script that puts such a
    /// mesh in the place of another counts on it being drawn at once.
    first: VecDeque<(String, Made)>,
    /// What waits to be given after that, the meshes first.
    ready: VecDeque<(String, Made)>,
    /// How many more bytes of meshes the game made, or that garments are fitted by, may be
    /// read at once in this frame.
    at_once: usize,
    /// What went wrong with those, for the next poll to tell.
    wrong: Vec<String>,
    /// The meshes and images the running game makes, which are in no pack, and those of
    /// them asked for: which putting of each, and how many had been dropped then.
    game: Rc<GameFiles>,
    fitting: Fitting,
    /// The clothes that are waited for before they are shown.
    changing: Rc<Changing>,
    /// The next garment to fit, until there is time for it.
    next_fit: Option<(Arc<str>, Rc<Recipe>)>,
    of_game: HashMap<(Arc<str>, Use), u64>,
    drops: u64,
    /// The images of its that scripts draw on.
    drawn: Drawn,
    /// What its videos show.
    videos: Videos,
    /// Whether the renderer takes images in blocks.
    blocks: Families,
    /// The images the renderer has been given.
    given: HashSet<Arc<str>>,
    /// The width and height of each image that has come.
    sizes: HashMap<Arc<str>, [u32; 2]>,
    /// The blocks of the last frame, then of each picture within it.
    seen: Vec<Seen>,
    /// The terrain's materials and which of them were used when their images were last asked
    /// for, unless one names what the running game makes.
    ground: Option<(Arc<Vec<TerrainMaterial>>, [bool; TERRAIN_MATERIALS])>,
    /// What was warned of, and whether another renderer is fed since, for which what cannot be
    /// had is asked for in vain once more.
    warned: HashSet<String>,
    renewed: bool,
    /// The meshes given since they were last taken, for who asks to be told of them.
    told: Option<Vec<(Arc<str>, ModelMesh)>>,
}

/// The blocks of a picture whose images and meshes have been asked for.
#[derive(Default)]
struct Seen {
    stamps: Vec<u64>,
    /// The places of those that name something the running game makes.
    made: BTreeSet<usize>,
}

/// The mesh a block shows, and the images over it.
fn of_model(block: &Block) -> impl Iterator<Item = (&Arc<str>, Use)> {
    block.model.iter().flat_map(|model| {
        let maps = model
            .skin
            .iter()
            .flat_map(|skin| skin.maps(block.transparency));
        let over = block.surfaces.iter().flat_map(|surface| surface.maps());
        let maps = maps.chain(over).flatten();
        std::iter::once((&model.mesh, Use::Mesh))
            .chain(maps.map(|(name, kind)| (name, Use::Map(kind))))
    })
}

/// How many things that have come may wait to be decoded before no more are taken from
/// the loader, so a game with many large images does not hold them all at once.
const MOST_ARRIVED: usize = 32;

/// How many bytes of meshes the running game made, or that garments are fitted by, are
/// read in the frame that first needs them. More than that wait their turn.
const MOST_AT_ONCE: usize = 1 << 20;

/// How many bytes a mesh the game made has before lesser levels of detail are made of it.
const LEAST_LEVELLED: usize = 1 << 12;

/// Whether there is next to no work in what came: the pack has made it ready, or it cannot
/// be had.
fn is_ready(came: &Loaded) -> bool {
    let is_file = Form::split(&came.id).1.is_none();
    let ready = |bytes: &Vec<u8>| !is_file && (ModelMesh::is_kept(bytes) || is_texture(bytes));
    came.result.as_ref().map_or(true, ready)
}

/// The file of the mesh a picture names.
fn file_of(name: &str) -> &str {
    models::of_smoothed(name).map_or(name, |(file, _)| file)
}

impl ImageFeed {
    /// Takes images and meshes from a loader over the game's pack.
    pub fn new(loader: Loader) -> ImageFeed {
        ImageFeed {
            loader,
            asked: HashSet::default(),
            uses: HashMap::default(),
            arrived: VecDeque::new(),
            runner: None,
            help: None,
            away: 0,
            back: channel(),
            first: VecDeque::new(),
            ready: VecDeque::new(),
            at_once: MOST_AT_ONCE,
            wrong: Vec::new(),
            game: Rc::default(),
            fitting: Fitting::default(),
            changing: Rc::default(),
            next_fit: None,
            of_game: HashMap::default(),
            drops: 0,
            drawn: Drawn::default(),
            videos: Videos::default(),
            blocks: Families::default(),
            given: HashSet::default(),
            sizes: HashMap::default(),
            seen: Vec::new(),
            ground: None,
            warned: HashSet::default(),
            renewed: false,
            told: None,
        }
    }

    /// Hears that what it feeds from now on is another renderer, which holds nothing and
    /// takes images in `blocks`: all the last one was given is asked for again as
    /// pictures name it, from the pack or the running game's tree. No copy of it is kept for
    /// this. What is on its way or being decoded goes on.
    pub fn renew(&mut self, blocks: Families) {
        self.blocks = blocks;
        self.renewed = true;
        self.asked.clear();
        self.given.clear();
        self.sizes.clear();
        self.of_game.clear();
        self.seen.clear();
        self.ground = None;
        // They are asked for again with the rest.
        self.first.clear();
        self.ready.clear();
        self.next_fit = None;
        self.fitting.renew();
        self.drawn = Drawn::default();
        self.videos.renew();
    }

    /// Takes the meshes and images the running game makes from its tree, and has the
    /// renderer let go of those it no longer has.
    pub fn follow(&mut self, model: &DataModel) {
        self.at_once = MOST_AT_ONCE;
        if let Some(gone) = self.fitting.follow(Worn::of(model)) {
            let gone = gone.into_iter();
            // Not told of as one that cannot be had: that is drawn as a box, and the same
            // look may be wanted again.
            self.first
                .extend(gone.map(|name| (name.to_string(), Made::Gone)));
            // A piece let go of is asked for again when it is next needed.
            let (fitting, uses) = (&self.fitting, &self.uses);
            self.asked.retain(|(name, used)| {
                !matches!(used, Use::Piece(_)) || fitting.has(name) || uses.contains_key(name)
            });
            let let_go = self.fitting.let_go();
            if let Some(help) = self.help.as_mut().filter(|_| !let_go.is_empty()) {
                help.tell(&Task::LetGo(let_go));
            }
            for (piece, fetch) in self.fitting.begin() {
                self.ask(&piece, Use::Piece(fetch));
            }
        }
        self.changing = Changing::of(model);
        for image in self.changing.begin() {
            self.ask(&image, Use::Image);
        }
        self.videos.follow(model);
        let game = GameFiles::of(model);
        let same = Rc::ptr_eq(&self.game, &game);
        if same && self.drops == game.drops() {
            return;
        }
        self.drops = game.drops();
        let named = self.of_game.keys().map(|(name, _)| name);
        let gone: HashSet<Arc<str>> = named
            .chain(self.drawn.names())
            .filter(|name| !(same && game.has(file_of(name))))
            .cloned()
            .collect();
        self.of_game.retain(|(name, _), _| !gone.contains(name));
        for name in gone {
            self.drawn.forget(&name);
            self.sizes.remove(&name);
            // What was still to be given of it is of no use.
            self.ready.retain(|(of, _)| **of != *name);
            self.first.push_back((name.to_string(), Made::Gone));
        }
        self.game = game;
    }

    /// Reads a file the running game made, once for each time it is made anew. One it has
    /// not is not drawn, and looked for again with the next picture.
    fn ask_game(&mut self, name: &Arc<str>, used: Use) {
        if name.starts_with(DRAWN) {
            let kind = match used {
                Use::Image => None,
                Use::Map(kind) => Some(kind),
                Use::Mesh | Use::Smoothed(_) | Use::Piece(_) => return,
            };
            if let Some(size) = self.drawn.want(&self.game, name, kind) {
                self.sizes.insert(Arc::clone(name), size);
            }
            return;
        }
        let file = file_of(name);
        let Some(serial) = self.game.serial(file) else {
            return;
        };
        let key = (Arc::clone(name), used);
        if self.of_game.get(&key) == Some(&serial) {
            return;
        }
        let Some(bytes) = self.game.file(file) else {
            return;
        };
        self.of_game.insert(key, serial);
        let used = match models::of_smoothed(name) {
            Some((_, degrees)) if used == Use::Mesh => Use::Smoothed(degrees),
            _ => used,
        };
        // What it was before is not worth reading any more.
        self.arrived.retain(|came| came.id != file);
        if matches!(used, Use::Mesh | Use::Smoothed(_)) && bytes.len() <= self.at_once {
            self.at_once -= bytes.len();
            let (made, wrong) = make(file, Ok(bytes.to_vec()), &[used], false, true);
            self.ready.retain(|(of, _)| **of != **name);
            self.first.extend(made);
            let is_whole = wrong.is_none();
            self.wrong.extend(wrong);
            // Its lesser levels of detail take longer, and follow where they are made
            // elsewhere.
            let levelled = is_whole && self.is_done_away() && bytes.len() >= LEAST_LEVELLED;
            if !levelled && !self.uses.contains_key(file) {
                return;
            }
            if levelled {
                self.use_as(file.into(), used);
            }
        } else {
            self.use_as(file.into(), used);
        }
        self.arrive(Loaded {
            id: file.to_owned(),
            result: Ok(bytes.to_vec()),
        });
    }

    /// Whether something that came is waited for by what is to show at once: it is of the
    /// running game, or a garment is fitted by it.
    fn is_urgent(&self, id: &str) -> bool {
        let of_fit = |uses: &Vec<Use>| uses.iter().any(|used| matches!(used, Use::Piece(_)));
        id.starts_with(SCHEME) || self.uses.get(id).is_some_and(of_fit)
    }

    /// Puts something that came among what is to be decoded. A part without its mesh is not
    /// drawn, and one without an image is, so meshes are before images.
    fn arrive(&mut self, came: Loaded) {
        let rank = |id: &str| {
            let is_mesh = |used: &Use| matches!(used, Use::Mesh | Use::Smoothed(_));
            let uses = self.uses.get(id);
            match self.is_urgent(id) {
                true => 0,
                false if uses.is_some_and(|uses| uses.iter().any(is_mesh)) => 1,
                false => 2,
            }
        };
        let own = rank(&came.id);
        let behind = self.arrived.iter().rev();
        let behind = behind.take_while(|one| rank(&one.id) > own).count();
        self.arrived.insert(self.arrived.len() - behind, came);
    }

    /// Has what comes decoded by `runner`, at most `at_once` at a time, and not where
    /// it is polled.
    pub fn set_runner(&mut self, runner: Runner, at_once: usize) {
        self.runner = Some((runner, at_once.max(1)));
    }

    /// Has what comes decoded by `helpers`, which share no memory with the feed.
    pub fn set_helpers(&mut self, helpers: Box<dyn Helpers>) {
        self.help = Help::new(helpers);
    }

    /// Whether what takes long is done away from the frames.
    fn is_done_away(&self) -> bool {
        self.runner.is_some() || self.help.is_some()
    }

    /// Has images the pack holds in blocks asked for as those, where the renderer
    /// [takes them](Renderer::takes_blocks). It is said before anything is asked for.
    pub fn take_blocks(&mut self, takes: Families) {
        self.blocks = takes;
    }

    /// Asks for something that has not been asked for as this before.
    fn ask(&mut self, name: &Arc<str>, used: Use) {
        if name.starts_with(SCHEME) {
            return self.ask_game(name, used);
        }
        if used == Use::Mesh && is_fitted(name) {
            // It was begun on when its garment was read from the tree.
            return;
        }
        let key = (name.clone(), used);
        if self.asked.contains(&key) {
            return;
        }
        self.asked.insert(key);
        if let Some(mesh) = made::mesh(name).filter(|_| used == Use::Mesh) {
            let mesh = Made::Mesh(Some(ModelMesh::new(mesh)));
            self.ready.push_back((name.to_string(), mesh));
            return;
        }
        let (of, used) = match models::of_smoothed(name).filter(|_| used == Use::Mesh) {
            Some((mesh, degrees)) => (mesh.into(), Use::Smoothed(degrees)),
            None => (name.clone(), used),
        };
        let is_kept = match used {
            Use::Image | Use::Map(_) => self.blocks.any(),
            Use::Mesh => true,
            Use::Smoothed(_) | Use::Piece(_) => false,
        };
        let of = if is_kept {
            Form::Drawn.of(&of).into()
        } else {
            of
        };
        self.request(of, used);
    }

    fn request(&mut self, id: Arc<str>, used: Use) {
        self.loader.request(&id);
        self.use_as(id, used);
    }

    /// Notes what something that is to come is wanted as.
    fn use_as(&mut self, id: Arc<str>, used: Use) {
        let uses = self.uses.entry(id).or_default();
        if !uses.contains(&used) {
            uses.push(used);
        }
    }

    /// Asks for every image the blocks and the lighting name that has not been
    /// asked for before.
    pub fn want(&mut self, blocks: &[Block], lighting: &Lighting) {
        for block in blocks {
            self.want_block(block);
        }
        self.want_sky(lighting);
    }

    fn want_block(&mut self, block: &Block) {
        for surface in &block.surfaces {
            self.ask(&surface.image, Use::Image);
        }
    }

    fn want_sky(&mut self, lighting: &Lighting) {
        let sky = lighting.sky.iter().flat_map(|sky| {
            [
                &sky.back, &sky.down, &sky.front, &sky.left, &sky.right, &sky.up, &sky.sun,
                &sky.moon,
            ]
            .into_iter()
            .flatten()
        });
        for name in sky {
            self.ask_whole(name);
        }
    }

    /// Asks for an image that is made into something else where it is shown, so that it
    /// is given whole each time it changes.
    fn ask_whole(&mut self, name: &Arc<str>) {
        self.ask(name, Use::Image);
        if self.drawn.has(name) {
            self.drawn.want_whole(name);
        }
    }

    /// Asks for the images of each material some of the terrain's ground is made of,
    /// that have not been asked for before.
    pub fn want_terrain(&mut self, terrain: Option<&Terrain>) {
        let Some(terrain) = terrain else {
            return;
        };
        let used = terrain.mesh.used_materials();
        let same = |(materials, was): &(Arc<_>, _)| {
            Arc::ptr_eq(materials, &terrain.materials) && *was == used
        };
        if self.ground.as_ref().is_some_and(same) {
            return;
        }
        let wanted = terrain
            .materials
            .iter()
            .zip(used)
            .filter(|(_, used)| *used)
            .flat_map(|(material, _)| material.images());
        let mut made = false;
        for name in wanted {
            made |= name.starts_with(SCHEME);
            self.ask_whole(name);
        }
        self.ground = (!made).then(|| (Arc::clone(&terrain.materials), used));
    }

    /// Asks for the custom meshes the blocks show, and the images over them, that have
    /// not been asked for before.
    pub fn want_models(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.want_model(block);
        }
    }

    fn want_model(&mut self, block: &Block) {
        for (name, used) in of_model(block) {
            self.ask(name, used);
        }
    }

    /// As [`want`](Self::want) and [`want_models`](Self::want_models) of the blocks of the
    /// `which`th picture of a frame: those that have changed since the last frame, and those
    /// that name what the running game makes, which may be made anew.
    fn want_changed(&mut self, which: usize, blocks: &Blocks) {
        if self.seen.len() <= which {
            self.seen.resize_with(which + 1, Seen::default);
        }
        let mut seen = std::mem::take(&mut self.seen[which]);
        let count = blocks.len();
        seen.made.split_off(&count);
        let same = seen.stamps == blocks.stamps();
        seen.stamps.resize(count, 0);
        for (at, (stamp, last)) in blocks
            .stamps()
            .iter()
            .zip(&mut seen.stamps)
            .enumerate()
            .filter(|_| !same)
        {
            if stamp == last {
                continue;
            }
            *last = *stamp;
            let block = &blocks[at];
            let images = block.surfaces.iter().map(|surface| &surface.image);
            let mut names = images.chain(of_model(block).map(|(name, _)| name));
            if names.any(|name| name.starts_with(SCHEME)) {
                seen.made.insert(at);
            } else {
                seen.made.remove(&at);
                self.want_block(block);
                self.want_model(block);
            }
        }
        for at in &seen.made {
            self.want_block(&blocks[*at]);
            self.want_model(&blocks[*at]);
        }
        self.seen[which] = seen;
    }

    /// Asks for everything a frame names: its blocks' images and meshes, its sky's
    /// images and its terrain's, and those of the pictures within it.
    pub fn want_frame(&mut self, frame: &Frame) {
        let within = frame.viewports.iter().map(|view| &*view.frame);
        self.seen.truncate(1 + frame.viewports.len());
        for (which, frame) in std::iter::once(frame).chain(within).enumerate() {
            self.want_changed(which, &frame.blocks);
            self.want_sky(&frame.lighting);
        }
        self.want_terrain(frame.terrain.as_ref());
        let batches = frame.effects.iter().flat_map(|effects| &effects.batches);
        for name in batches.filter_map(|batch| batch.image.as_ref()) {
            self.ask(name, Use::Image);
        }
        let adorns = frame.adorns.iter().filter_map(|adorn| adorn.image.as_ref());
        for name in adorns.filter(|name| !crate::adorn::is_letter(name)) {
            self.ask(name, Use::Image);
        }
    }

    /// How large an image is, for what cuts or fits it, once it has come. Asks for one
    /// that has not been asked for before.
    pub fn size_of(&mut self, name: &str) -> Option<[u32; 2]> {
        let size = self.sizes.get(name).copied();
        if size.is_none() {
            self.ask(&shared(name), Use::Image);
        }
        size
    }

    /// The name and the size of the picture a `VideoDisplay` shows, if it shows one.
    pub fn video_on(&self, display: placewright_core::InstanceId) -> Option<(Rc<str>, [u32; 2])> {
        self.videos.on(display)
    }

    /// Another number each time an image has come, or a `VideoDisplay` shows another
    /// video.
    pub fn came(&self) -> u64 {
        self.sizes.len() as u64 + self.videos.changes()
    }

    /// Takes what has come and decodes it, keeping each thing until
    /// [`deliver`](Self::deliver). `now` is the host's clock in seconds. Returns a
    /// warning for each that cannot be had.
    pub fn poll(&mut self, now: f64) -> Vec<String> {
        self.poll_within(now, &mut || true)
    }

    /// As [`poll`](Self::poll), decoding the images that have come for as long as
    /// `more` says so, asked before each. The rest wait for the next call.
    pub fn poll_within(&mut self, now: f64, more: &mut dyn FnMut() -> bool) -> Vec<String> {
        // Images in plenty must not hold up a mesh, without which a part is not drawn.
        let mut uses = self.uses.values().flatten();
        if self.arrived.len() < MOST_ARRIVED || uses.any(is_shape) {
            for came in self.loader.poll(now) {
                self.arrive(came);
            }
        }
        let mut warnings = std::mem::take(&mut self.wrong);
        while let Ok((mut done, putting)) = self.back.1.try_recv() {
            self.away -= 1;
            // The game may have made it anew meanwhile, or let it go.
            if putting.is_some_and(|(file, serial)| self.game.serial(&file) != Some(serial)) {
                done.0.clear();
            }
            self.keep(done, &mut warnings);
        }
        self.hear(&mut warnings);
        self.hold_pieces();
        self.read_pieces(&mut warnings);
        self.fit(more, &mut warnings);
        while let Some(next) = self.arrived.front() {
            let is_away = self.help.is_some() && !is_ready(next);
            let mut uses = self.uses.get(&*next.id).into_iter().flatten();
            // A helper reads a mesh in no time, so none waits behind an image.
            let is_urgent = self.is_urgent(&next.id) || (is_away && uses.any(is_shape));
            if (is_away || self.runner.is_some()) && !self.has_room(is_urgent) {
                break;
            }
            // Sending it away takes no time worth counting.
            if !is_away && self.runner.is_none() && !more() {
                break;
            }
            let Some(Loaded { id, result }) = self.arrived.pop_front() else {
                break;
            };
            // Asked for twice while on its way, it comes twice and is wanted once.
            let Some(uses) = self.uses.remove(&*id) else {
                continue;
            };
            let (of, form) = Form::split(&id);
            // Blocks the device does not read are all the pack has of the image, and are read
            // to pixels as where they come for its file.
            let family = result.as_ref().ok().and_then(|bytes| family_of(bytes));
            let other = family.is_some_and(|family| !self.blocks.has(family));
            let (id, file) = (of.to_owned(), form.is_none() || other);
            let result = result.map_err(|error| error.to_string());
            if let Some(help) = self.help.as_mut().filter(|_| is_away) {
                let which = help.free(is_urgent).unwrap_or_default();
                let serial = self.game.serial(&id);
                let putting = serial.map(|serial| (id.as_str().into(), serial));
                let bytes = result.unwrap_or_default();
                let task = Task::Make {
                    id,
                    bytes,
                    uses,
                    file,
                };
                help.give(which, task, putting);
                continue;
            }
            match &self.runner {
                None => {
                    let done = make(&id, result, &uses, false, file);
                    self.keep(done, &mut warnings);
                }
                Some((run, _)) => {
                    let back = self.back.0.clone();
                    let serial = self.game.serial(&id);
                    let putting = serial.map(|serial| (id.as_str().into(), serial));
                    self.away += 1;
                    run(Box::new(move || {
                        // One that stops the work is told as one that does not load, and
                        // not waited for for ever.
                        let work = || make(&id, result, &uses, true, file);
                        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                            .unwrap_or_else(|_| {
                                make(
                                    &id,
                                    Err("it could not be read".to_owned()),
                                    &uses,
                                    true,
                                    file,
                                )
                            });
                        // The feed is gone if its game has been left.
                        let _ = back.send((done, putting));
                    }));
                }
            }
        }
        if self.renewed {
            warnings.retain(|warning| !self.warned.contains(warning));
        }
        self.warned.extend(warnings.iter().cloned());
        warnings
    }

    /// Takes what the helpers have done. Where they can do no more, what they were at is
    /// done here from now on.
    fn hear(&mut self, warnings: &mut Vec<String>) {
        let Some(help) = &mut self.help else {
            return;
        };
        match help.answers(warnings) {
            Ok(answers) => {
                for (out, done) in answers {
                    let Some(mut done) = done else {
                        self.redo(out.task);
                        continue;
                    };
                    let is_old =
                        |(file, serial): (Arc<str>, u64)| self.game.serial(&file) != Some(serial);
                    if out.putting.is_some_and(is_old) {
                        done.0.clear();
                    }
                    self.keep(done, warnings);
                }
            }
            Err(why) => {
                warnings.push(format!("what is loaded is made ready more slowly: {why}"));
                let lost = self.help.take().into_iter().flat_map(Help::lost);
                for task in lost.collect::<Vec<Task>>() {
                    self.redo(task);
                }
                for (piece, fetch) in self.fitting.lose() {
                    self.request(piece, Use::Piece(fetch));
                }
            }
        }
    }

    /// Has a task that was not done by a helper done after all.
    fn redo(&mut self, task: Task) {
        match task {
            Task::Make {
                id,
                bytes,
                uses,
                file,
            } => {
                let id = if file { id } else { Form::Drawn.of(&id) };
                self.uses
                    .entry(id.as_str().into())
                    .or_default()
                    .extend(uses);
                self.arrive(Loaded {
                    id,
                    result: Ok(bytes),
                });
            }
            Task::Fit { name, .. } => self.fitting.again(&name),
            Task::Hold { .. } | Task::LetGo(_) | Task::Clear => {}
        }
    }

    /// Has the helpers hold what has come that garments are fitted by.
    fn hold_pieces(&mut self) {
        let Some(help) = &mut self.help else {
            return;
        };
        let (uses, fitting) = (&mut self.uses, &mut self.fitting);
        self.arrived.retain(|came| {
            let (Some(of), Ok(bytes)) = (uses.get_mut(&*came.id), &came.result) else {
                return true;
            };
            of.retain(|used| {
                let Use::Piece(fetch) = *used else {
                    return true;
                };
                help.tell(&Task::Hold {
                    id: came.id.clone(),
                    bytes: bytes.clone(),
                    fetch,
                });
                fitting.take(&came.id, Piece::Away);
                false
            });
            let is_done = of.is_empty();
            if is_done {
                uses.remove(&*came.id);
            }
            !is_done
        });
    }

    /// Reads the meshes that have come that garments are fitted by. It takes next to no
    /// time, and a garment is made of a good many: were each to wait for a turn, a script
    /// that shows a new look as soon as Roblox would have fitted it shows it bare.
    fn read_pieces(&mut self, warnings: &mut Vec<String>) {
        const PIECE: Use = Use::Piece(Fetch::Mesh);
        let mut done = Vec::new();
        let (uses, at_once) = (&mut self.uses, &mut self.at_once);
        self.arrived.retain(|came| {
            let (Some(of), Ok(bytes)) = (uses.get_mut(&*came.id), &came.result) else {
                return true;
            };
            if !of.contains(&PIECE) || bytes.len() > *at_once {
                return true;
            }
            *at_once -= bytes.len();
            of.retain(|used| *used != PIECE);
            let (id, form) = Form::split(&came.id);
            let bytes = Ok(bytes.clone());
            done.push(make(id, bytes, &[PIECE], false, form.is_none()));
            let is_done = of.is_empty();
            if is_done {
                uses.remove(&*came.id);
            }
            !is_done
        });
        for done in done {
            self.keep(done, warnings);
        }
    }

    /// Whether the runner is given another thing. Something large may hold it for a while,
    /// so what is urgent has room of its own.
    fn has_room(&self, is_urgent: bool) -> bool {
        if let Some(help) = &self.help {
            return help.free(is_urgent).is_some();
        }
        let runner = self.runner.as_ref();
        runner.is_none_or(|(_, most)| self.away < most * if is_urgent { 2 } else { 1 })
    }

    /// Has garments fitted for as long as `more` says so.
    fn fit(&mut self, more: &mut dyn FnMut() -> bool, warnings: &mut Vec<String>) {
        loop {
            let next = self.next_fit.take();
            let Some((name, recipe)) = next.or_else(|| self.fitting.next(&self.game)) else {
                break;
            };
            // Sending it away takes no time worth counting.
            if !self.has_room(true) || !(self.is_done_away() || more()) {
                self.next_fit = Some((name, recipe));
                break;
            }
            if let Some(help) = &mut self.help {
                let made = made_of(&recipe).filter_map(|mesh| {
                    let bytes = self.game.file(mesh)?;
                    Some((mesh.clone(), bytes.to_vec()))
                });
                let task = Task::Fit {
                    name,
                    made: made.collect(),
                    recipe: (*recipe).clone(),
                };
                help.give(help.free(true).unwrap_or_default(), task, None);
                continue;
            }
            let work = self.fitting.work(&recipe, &self.game);
            let name = name.to_string();
            let failed = (vec![(name.clone(), Made::Mesh(None))], None);
            let make = move || {
                let mesh = work().map(ModelMesh::new);
                (vec![(name, Made::Mesh(mesh))], None)
            };
            match &self.runner {
                None => self.keep(make(), warnings),
                Some((run, _)) => {
                    let back = self.back.0.clone();
                    self.away += 1;
                    run(Box::new(move || {
                        let make = std::panic::AssertUnwindSafe(make);
                        let done = std::panic::catch_unwind(make).unwrap_or(failed);
                        let _ = back.send((done, None));
                    }));
                }
            }
        }
    }

    fn keep(&mut self, (made, wrong): Done, warnings: &mut Vec<String>) {
        warnings.extend(wrong);
        for (name, thing) in &made {
            let size = match thing {
                Made::Image(image) => [image.width(), image.height()],
                Made::Blocks(image) => image.size(),
                _ => continue,
            };
            self.sizes.insert(name.as_str().into(), size);
        }
        for (name, thing) in made {
            match thing {
                Made::Piece(piece) => self.fitting.take(&name, piece),
                Made::Again(used) => self.request(name.into(), used),
                // What it was made for has changed since.
                Made::Mesh(_) if is_fitted(&name) => {
                    if self.fitting.wants(&name) {
                        self.first.push_back((name, thing));
                    }
                }
                // Before the images, as a part without its mesh is not drawn.
                Made::Mesh(_) => {
                    let is_mesh = |one: &&(String, Made)| matches!(one.1, Made::Mesh(_));
                    let before = self.ready.iter().take_while(is_mesh).count();
                    self.ready.insert(before, (name, thing));
                }
                thing => self.ready.push_back((name, thing)),
            }
        }
    }

    /// Gives the renderer everything that has come.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        self.deliver_within(renderer, &mut || true);
    }

    /// As [`deliver`](Self::deliver), giving images for as long as `more` says so,
    /// asked before each, and the renderer has room. The rest wait for the next call.
    ///
    /// What scripts drew, what videos show, and the meshes the running game made or that
    /// are fitted to a body are given whatever `more` says, so that they show at once.
    pub fn deliver_within(&mut self, renderer: &mut dyn Renderer, more: &mut dyn FnMut() -> bool) {
        self.drawn.deliver(&self.game, renderer);
        self.videos.deliver(renderer);
        for (name, thing) in std::mem::take(&mut self.first) {
            self.give(renderer, &name, thing);
        }
        while !self.ready.is_empty() && renderer.has_room() && more() {
            if let Some((name, thing)) = self.ready.pop_front() {
                self.give(renderer, &name, thing);
            }
        }
        // With nothing more to come, what has not come cannot be had.
        let is_done = self.pending() + self.ready() == 0;
        let (given, changing) = (&self.given, &self.changing);
        changing.settle(|image| is_done || given.contains(image));
    }

    /// Asks for our own pieces of a look before anything shows them, so that a player who
    /// puts one on sees it at once.
    pub fn want_ahead(&mut self, pieces: impl IntoIterator<Item = (Arc<str>, bool)>) {
        for (name, is_mesh) in pieces {
            self.ask(&name, if is_mesh { Use::Mesh } else { Use::Image });
        }
    }

    fn give(&mut self, renderer: &mut dyn Renderer, name: &str, thing: Made) {
        let in_blocks = match &thing {
            Made::Blocks(image) => Some(image.family()),
            Made::Map(_, map) => map.as_ref().and_then(ModelMap::family),
            _ => None,
        };
        if in_blocks.is_some_and(|family| !self.blocks.has(family)) {
            // It was on its way for a renderer that took them, and comes again as pixels.
            return;
        }
        match thing {
            Made::Image(_) | Made::Blocks(_) => {
                self.given.insert(name.into());
            }
            Made::Gone => {
                self.given.remove(name);
            }
            _ => {}
        }
        match thing {
            Made::Image(image) => renderer.set_image(name, &image),
            Made::Blocks(image) => renderer.set_block_image(name, image),
            Made::Mesh(mesh) => {
                if is_fitted(name) {
                    self.fitting.given(name, mesh.is_some());
                }
                if let (Some(told), Some(mesh)) = (&mut self.told, &mesh) {
                    told.push((name.into(), mesh.clone()));
                }
                renderer.set_mesh(name, mesh);
            }
            Made::Map(kind, map) => renderer.set_map(name, kind, map),
            Made::Gone => renderer.forget(name),
            Made::Piece(_) | Made::Again(_) => {}
        }
    }

    /// The meshes the renderer was given since this was last asked, from the first time it
    /// is: for an editor, where the pointer meets the mesh itself and not the box round it.
    pub fn take_meshes(&mut self) -> Vec<(Arc<str>, ModelMesh)> {
        self.told.replace(Vec::new()).unwrap_or_default()
    }

    /// How many things have come, are decoded and wait for [`deliver`](Self::deliver).
    pub fn ready(&self) -> usize {
        self.first.len() + self.ready.len()
    }

    /// How many things are asked for and are not yet decoded: those still to come
    /// and those that have come and wait for [`poll_within`](Self::poll_within), with
    /// the garments still to be fitted.
    pub fn pending(&self) -> usize {
        self.loader.pending()
            + self.arrived.len()
            + self.away
            + self.help.as_ref().map_or(0, Help::out)
            + self.fitting.due()
            + usize::from(self.next_fit.is_some())
    }

    /// How many things have been asked for in all.
    pub fn asked(&self) -> usize {
        self.asked.len()
    }
}
