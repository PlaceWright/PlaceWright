//! The images and the custom meshes a picture names, fetched from the game's pack as they
//! are first named and given to the renderer as they arrive.
//!
//! Until an image has come, a surface that names it is not drawn, so a part shows its
//! own colour, and a sky face shows the clear colour: parts appear plain and fill in,
//! as they do on Roblox while textures load. A part that shows a mesh is not drawn until
//! the mesh has come.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use super::drawn::Drawn;
use super::videos::Videos;
use crate::parts::fitting::{Fetch, Fitting, Piece};
use crate::parts::recipe::is_fitted;
use crate::parts::worn::Worn;
use crate::parts::{made, models};
use placewright_core::made::{Made as GameFiles, DRAWN, SCHEME};
use placewright_core::DataModel;
use placewright_pack::{image, Loaded, Loader};
use placewright_render::{
    Block, Frame, Image, Lighting, MapKind, ModelMap, ModelMesh, Renderer, Runner, Terrain,
};

/// What something in the pack is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Use {
    /// An image on a face, in the sky or of the ground.
    Image,
    Mesh,
    /// A mesh with its faces smoothed where they meet within this many degrees.
    Smoothed(u8),
    /// An image over a custom mesh.
    Map(MapKind),
    /// Something a garment is fitted by.
    Piece(Fetch),
}

/// Something the renderer is given, or `None` where it is told it cannot be had.
enum Made {
    Image(Image),
    Mesh(Option<ModelMesh>),
    Map(MapKind, Option<ModelMap>),
    /// The running game let go of it.
    Gone,
    /// It is for the fitting of garments, and not for the renderer.
    Piece(Piece),
}

/// What became of one thing that came: what was made of it, each under its name, and what
/// went wrong.
type Done = (Vec<(String, Made)>, Option<String>);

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
    asked: HashSet<(Rc<str>, Use)>,
    /// What each thing still to come, or come and not yet decoded, is wanted as.
    uses: HashMap<Rc<str>, Vec<Use>>,
    /// What has come and is not yet decoded, in the order it came.
    arrived: VecDeque<Loaded>,
    /// Where decoding is run, and how many at once, if the host gave somewhere.
    runner: Option<(Runner, usize)>,
    /// How many are being decoded there, and what they are handed back through.
    away: usize,
    back: (Sender<Done>, Receiver<Done>),
    ready: VecDeque<(String, Made)>,
    /// The meshes and images the running game makes, which are in no pack, and those of
    /// them asked for: which putting of each, and how many had been dropped then.
    game: Rc<GameFiles>,
    fitting: Fitting,
    of_game: HashMap<(Rc<str>, Use), u64>,
    drops: u64,
    /// The images of its that scripts draw on.
    drawn: Drawn,
    /// What its videos show.
    videos: Videos,
    /// The width and height of each image that has come.
    sizes: HashMap<Rc<str>, [u32; 2]>,
}

/// How many things that have come may wait to be decoded before no more are taken from
/// the loader, so a game with many large images does not hold them all at once.
const MOST_ARRIVED: usize = 32;

/// The file of the mesh a picture names.
fn file_of(name: &str) -> &str {
    models::of_smoothed(name).map_or(name, |(file, _)| file)
}

/// Makes of what came each thing it is wanted as.
fn make(id: &str, result: Result<Vec<u8>, String>, uses: &[Use]) -> Done {
    let mut made = Vec::new();
    let mut wrong = None;
    let mut told = |what: &str, why: String| {
        wrong.get_or_insert_with(|| format!("cannot load the {what} `{id}`: {why}"));
    };
    let shape = |used: &Use| matches!(used, Use::Mesh | Use::Smoothed(_) | Use::Piece(Fetch::Mesh));
    if uses.iter().any(shape) {
        let read = result
            .clone()
            .and_then(|bytes| placewright_mesh::read(&bytes).map_err(|why| why.to_string()));
        let read = read.map_err(|why| told("mesh", why)).ok();
        for used in uses.iter().filter(|used| shape(used)) {
            if matches!(used, Use::Piece(_)) {
                let mesh = read.clone().map(|mesh| Piece::Mesh(Arc::new(mesh)));
                let piece = Made::Piece(mesh.unwrap_or(Piece::Gone));
                made.push((id.to_owned(), piece));
                continue;
            }
            let (name, mesh) = match (used, &read) {
                (Use::Smoothed(degrees), mesh) => (
                    models::smoothed_name(id, *degrees),
                    mesh.as_ref().map(|mesh| mesh.smoothed(f32::from(*degrees))),
                ),
                (_, mesh) => (id.to_owned(), mesh.clone()),
            };
            made.push((name, Made::Mesh(mesh.map(ModelMesh::new))));
        }
    }
    if !uses.iter().all(shape) {
        let decoded = result
            .and_then(|bytes| image::decode(&bytes))
            .and_then(|image| {
                Image::new(image.width, image.height, image.rgba)
                    .ok_or_else(|| "its pixels do not fill it".to_owned())
            })
            .map_err(|why| told("image", why))
            .ok();
        for used in uses {
            match (*used, &decoded) {
                (Use::Image, Some(image)) => {
                    made.push((id.to_owned(), Made::Image(image.clone())));
                }
                (Use::Map(kind), image) => {
                    let map = image.clone().map(|image| ModelMap::new(kind, image));
                    made.push((id.to_owned(), Made::Map(kind, map)));
                }
                (Use::Piece(Fetch::Image), image) => {
                    let piece = image.as_ref().map_or(Piece::Gone, |image| {
                        let red = image.rgba().chunks(4).map(|pixel| pixel[0]).collect();
                        let [width, height] = [image.width(), image.height()];
                        Piece::Red(width as usize, height as usize, Arc::new(red))
                    });
                    made.push((id.to_owned(), Made::Piece(piece)));
                }
                _ => {}
            }
        }
    }
    (made, wrong)
}

impl ImageFeed {
    /// Takes images and meshes from a loader over the game's pack.
    pub fn new(loader: Loader) -> ImageFeed {
        ImageFeed {
            loader,
            asked: HashSet::new(),
            uses: HashMap::new(),
            arrived: VecDeque::new(),
            runner: None,
            away: 0,
            back: channel(),
            ready: VecDeque::new(),
            game: Rc::default(),
            fitting: Fitting::default(),
            of_game: HashMap::new(),
            drops: 0,
            drawn: Drawn::default(),
            videos: Videos::default(),
            sizes: HashMap::new(),
        }
    }

    /// Takes the meshes and images the running game makes from its tree, and has the
    /// renderer let go of those it no longer has.
    pub fn follow(&mut self, model: &DataModel) {
        if let Some(gone) = self.fitting.follow(Worn::of(model)) {
            let gone = gone.into_iter();
            self.ready
                .extend(gone.map(|name| (name.to_string(), Made::Mesh(None))));
            // A piece let go of is asked for again when it is next needed.
            let (fitting, uses) = (&self.fitting, &self.uses);
            self.asked.retain(|(name, used)| {
                !matches!(used, Use::Piece(_)) || fitting.has(name) || uses.contains_key(name)
            });
            for (piece, fetch) in self.fitting.begin() {
                self.ask(&piece, Use::Piece(fetch));
            }
        }
        self.videos.follow(model);
        let game = GameFiles::of(model);
        let same = Rc::ptr_eq(&self.game, &game);
        if same && self.drops == game.drops() {
            return;
        }
        self.drops = game.drops();
        let named = self.of_game.keys().map(|(name, _)| name);
        let gone: HashSet<Rc<str>> = named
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
            self.ready.push_back((name.to_string(), Made::Gone));
        }
        self.game = game;
    }

    /// Reads a file the running game made, once for each time it is made anew. One it has
    /// not is not drawn, and looked for again with the next picture.
    fn ask_game(&mut self, name: &Rc<str>, used: Use) {
        if name.starts_with(DRAWN) {
            let kind = match used {
                Use::Image => None,
                Use::Map(kind) => Some(kind),
                Use::Mesh | Use::Smoothed(_) | Use::Piece(_) => return,
            };
            if let Some(size) = self.drawn.want(&self.game, name, kind) {
                self.sizes.insert(Rc::clone(name), size);
            }
            return;
        }
        let file = file_of(name);
        let Some(serial) = self.game.serial(file) else {
            return;
        };
        let key = (Rc::clone(name), used);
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
        self.uses.entry(file.into()).or_default().push(used);
        // What it was before is not worth reading any more.
        self.arrived.retain(|came| came.id != file);
        self.arrived.push_back(Loaded {
            id: file.to_owned(),
            result: Ok(bytes.to_vec()),
        });
    }

    /// Has what comes decoded by `runner`, at most `at_once` at a time, and not where
    /// it is polled.
    pub fn set_runner(&mut self, runner: Runner, at_once: usize) {
        self.runner = Some((runner, at_once.max(1)));
    }

    /// Asks for something that has not been asked for as this before.
    fn ask(&mut self, name: &Rc<str>, used: Use) {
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
        self.uses.entry(Rc::clone(&of)).or_default().push(used);
        self.loader.request(&of);
    }

    /// Asks for every image the blocks and the lighting name that has not been
    /// asked for before.
    pub fn want(&mut self, blocks: &[Block], lighting: &Lighting) {
        let surfaces = blocks
            .iter()
            .flat_map(|block| &block.surfaces)
            .map(|surface| &surface.image);
        let sky = lighting.sky.iter().flat_map(|sky| {
            [
                &sky.back, &sky.down, &sky.front, &sky.left, &sky.right, &sky.up, &sky.sun,
                &sky.moon,
            ]
            .into_iter()
            .flatten()
        });
        for name in surfaces {
            self.ask(name, Use::Image);
        }
        for name in sky {
            self.ask_whole(name);
        }
    }

    /// Asks for an image that is made into something else where it is shown, so that it
    /// is given whole each time it changes.
    fn ask_whole(&mut self, name: &Rc<str>) {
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
        let wanted = terrain
            .materials
            .iter()
            .zip(used)
            .filter(|(_, used)| *used)
            .flat_map(|(material, _)| material.images());
        for name in wanted {
            self.ask_whole(name);
        }
    }

    /// Asks for the custom meshes the blocks show, and the images over them, that have
    /// not been asked for before.
    pub fn want_models(&mut self, blocks: &[Block]) {
        for block in blocks {
            let Some(model) = &block.model else {
                continue;
            };
            self.ask(&model.mesh, Use::Mesh);
            let maps = model
                .skin
                .iter()
                .flat_map(|skin| skin.maps(block.transparency));
            let over = block.surfaces.iter().flat_map(|surface| surface.maps());
            for (name, kind) in maps.chain(over).flatten() {
                self.ask(name, Use::Map(kind));
            }
        }
    }

    /// Asks for everything a frame names: its blocks' images and meshes, its sky's
    /// images and its terrain's, and those of the pictures within it.
    pub fn want_frame(&mut self, frame: &Frame) {
        let within = frame.viewports.iter().map(|view| &*view.frame);
        for frame in std::iter::once(frame).chain(within) {
            self.want(&frame.blocks, &frame.lighting);
            self.want_models(&frame.blocks);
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
    pub fn size_of(&mut self, name: &Rc<str>) -> Option<[u32; 2]> {
        let size = self.sizes.get(name).copied();
        if size.is_none() {
            self.ask(name, Use::Image);
        }
        size
    }

    /// How many images have come in all.
    pub fn came(&self) -> u64 {
        self.sizes.len() as u64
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
        if self.arrived.len() < MOST_ARRIVED {
            self.arrived.extend(self.loader.poll(now));
        }
        let mut warnings = Vec::new();
        while let Ok(done) = self.back.1.try_recv() {
            self.away -= 1;
            self.keep(done, &mut warnings);
        }
        let room = |away: usize, runner: &Option<(Runner, usize)>| {
            runner.as_ref().is_none_or(|(_, at_once)| away < *at_once)
        };
        while !self.arrived.is_empty() && room(self.away, &self.runner) && more() {
            let Some(Loaded { id, result }) = self.arrived.pop_front() else {
                break;
            };
            // Asked for twice while on its way, it comes twice and is wanted once.
            let Some(uses) = self.uses.remove(&*id) else {
                continue;
            };
            let result = result.map_err(|error| error.to_string());
            match &self.runner {
                None => {
                    let done = make(&id, result, &uses);
                    self.keep(done, &mut warnings);
                }
                Some((run, _)) => {
                    let back = self.back.0.clone();
                    self.away += 1;
                    run(Box::new(move || {
                        // One that stops the work is told as one that does not load, and
                        // not waited for for ever.
                        let work = || make(&id, result, &uses);
                        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                            .unwrap_or_else(|_| {
                                make(&id, Err("it could not be read".to_owned()), &uses)
                            });
                        // The feed is gone if its game has been left.
                        let _ = back.send(done);
                    }));
                }
            }
        }
        while room(self.away, &self.runner) && more() {
            let Some((name, work)) = self.fitting.next(&self.game) else {
                break;
            };
            let name = name.to_string();
            let failed = (vec![(name.clone(), Made::Mesh(None))], None);
            let make = move || {
                let mesh = work().map(ModelMesh::new);
                (vec![(name, Made::Mesh(mesh))], None)
            };
            match &self.runner {
                None => self.keep(make(), &mut warnings),
                Some((run, _)) => {
                    let back = self.back.0.clone();
                    self.away += 1;
                    run(Box::new(move || {
                        let make = std::panic::AssertUnwindSafe(make);
                        let done = std::panic::catch_unwind(make).unwrap_or(failed);
                        let _ = back.send(done);
                    }));
                }
            }
        }
        warnings
    }

    fn keep(&mut self, (made, wrong): Done, warnings: &mut Vec<String>) {
        warnings.extend(wrong);
        for (name, thing) in &made {
            if let Made::Image(image) = thing {
                let size = [image.width(), image.height()];
                self.sizes.insert(name.as_str().into(), size);
            }
        }
        for (name, thing) in made {
            match thing {
                Made::Piece(piece) => self.fitting.take(&name, piece),
                // What it was made for has changed since.
                Made::Mesh(_) if is_fitted(&name) && !self.fitting.wants(&name) => {}
                thing => self.ready.push_back((name, thing)),
            }
        }
    }

    /// Gives the renderer everything that has come.
    pub fn deliver(&mut self, renderer: &mut dyn Renderer) {
        self.deliver_within(renderer, &mut || true);
    }

    /// As [`deliver`](Self::deliver), giving images for as long as `more` says so,
    /// asked before each. The rest wait for the next call.
    ///
    /// What scripts drew and what videos show is given whatever `more` says, so that it
    /// shows at once.
    pub fn deliver_within(&mut self, renderer: &mut dyn Renderer, more: &mut dyn FnMut() -> bool) {
        self.drawn.deliver(&self.game, renderer);
        self.videos.deliver(renderer);
        while !self.ready.is_empty() && more() {
            match self.ready.pop_front() {
                Some((name, Made::Image(image))) => renderer.set_image(&name, &image),
                Some((name, Made::Mesh(mesh))) => {
                    if is_fitted(&name) {
                        self.fitting.given(&name, mesh.is_some());
                    }
                    renderer.set_mesh(&name, mesh);
                }
                Some((name, Made::Map(kind, map))) => renderer.set_map(&name, kind, map),
                Some((name, Made::Gone)) => renderer.forget(&name),
                Some((_, Made::Piece(_))) | None => {}
            }
        }
    }

    /// How many things have come, are decoded and wait for [`deliver`](Self::deliver).
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    /// How many things are asked for and are not yet decoded: those still to come
    /// and those that have come and wait for [`poll_within`](Self::poll_within), with
    /// the garments still to be fitted.
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.arrived.len() + self.away + self.fitting.due()
    }

    /// How many things have been asked for in all.
    pub fn asked(&self) -> usize {
        self.asked.len()
    }
}
