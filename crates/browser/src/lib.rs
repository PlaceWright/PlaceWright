//! The browser client: the same [`Client`] the native player runs, in a WebAssembly
//! module that a page starts and gives frames.
//!
//! The page loads the module, hands the WASI functions its memory, and calls
//! [`start`] with its canvas. Each `requestAnimationFrame` it calls
//! [`BrowserClient::frame`]. Everything after startup is the shared client and
//! renderer; what is the browser's own is where time, output and the surface come
//! from, and the frame loop, which the page holds.
//!
//! Given a coordinator, the client logs in as a guest through the page's `fetch`,
//! asks to join, and connects to the game server it is given over WebTransport with
//! its ticket; the images its picture names and the sounds its scripts play come
//! from the client pack through the pack loader over the page's
//! [`fetch`](fetch::PageFetch), as they do for the native player. Sounds are heard
//! through the page's [audio](audio::PageAudio).
//!
//! Given none, it is connected to a loopback whose far end a game server would hold.
//! Started with no pack, its tree holds only its own camera and the picture is the
//! empty scene. Started with the URL of a client pack, it shows the
//! [static scene](scene) the pack gives: the place's view, sent from the far end as a
//! server would send it, the default rig and the images. Either way its Luau state
//! runs [`GREETING`].
#![cfg(target_arch = "wasm32")]

mod audio;
mod c_runtime;
mod coordinator;
mod fetch;
mod input;
mod scene;
mod storage;

use coordinator::FetchCoordinator;
use placewright_client::{limits, Client, FontFeed, Sounds};
use placewright_core::Value;
use placewright_login::{GuestKey, KeyStore, MemoryKeyStore, SEED_LEN};
use placewright_render::{Automatic, Color, Frame, FrameTimes, Presented, Renderer, WgpuRenderer};
use placewright_roles::{CoordinatorLink, GameId, PlaceId};
use placewright_scene::gui::GuiPainter;
use placewright_scene::images::ImageFeed;
use placewright_scene::{EffectsCache, TerrainCache};
use placewright_script::{Outcome, OutputLevel};
use placewright_simulation::pace::Pace;
use placewright_starter::defaults::Wanted;
use placewright_transport::{Connection, Connector, Listener};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use input::Pointer;
use scene::PackScene;
use storage::LocalKeyStore;

/// The game and place a join asks for: a place that was never published has the game
/// id and the place id 0, as the native player's does.
const GAME: GameId = GameId(0);
const PLACE: PlaceId = PlaceId(0);

/// How often a join looks for the coordinator's answer; how long it waits is
/// `placewright_client::limits`, shared with the native player.
const ANSWER_LOOK_MS: i32 = 20;

/// What the canvas shows where there is no sky, as in the native player.
const BACKGROUND: Color = Color::new(0.45, 0.62, 0.84);

/// A script compiled in, run once the client is up: it shows that Luau runs, and that
/// the frames step its scheduler.
pub const GREETING: &str = r#"
local total = 0
for i = 1, 10 do
    total += i
end
print(`placewright-browser: Luau runs in the page ({_VERSION}, sum {total})`)
task.wait(0.25)
print("placewright-browser: the scheduler resumed a script after a quarter of a second")
"#;

/// A loopback's listener and the connection it accepted.
type FarEnd = (Box<dyn Listener>, Option<Box<dyn Connection>>);

/// The client in a page, and what draws its picture to the canvas.
#[wasm_bindgen]
pub struct BrowserClient {
    /// `None` once the player has left.
    client: Option<Client>,
    /// Whether the player's own scripts have been started, once the server said
    /// which player is the client's.
    scripts_started: bool,
    renderer: WgpuRenderer,
    pace: Pace,
    /// The page's clock at the last frame, in seconds.
    last_frame: Option<f64>,
    frames: u32,
    /// With no coordinator, the far end of the client's connection, held so that it
    /// stays open, and what a static scene is sent from.
    far_end: Option<FarEnd>,
    /// The static scene from a pack, if the page named one and no coordinator.
    scene: Option<PackScene>,
    /// When joined, the images the picture names, from the client pack.
    images: Option<ImageFeed>,
    /// The interface as it was last painted.
    gui: GuiPainter,
    /// How many images the feed has given the renderer.
    images_given: usize,
    /// How many pieces of what the last frame needed the renderer had still to ready.
    graphics_waiting: usize,
    /// The terrain's mesh, kept while the terrain stays the same.
    terrain: TerrainCache,
    effects: EffectsCache,
    /// Picks how much detail is drawn, by how long frames take.
    quality: Automatic,
    /// Whether a picture has been whole, from when frames are told to what picks it:
    /// until then what is slow is readying the picture.
    ready: bool,
    /// The user the coordinator logged the page in as, once joined.
    user: Option<i64>,
    /// The canvas's size in pixels.
    size: [u32; 2],
    /// Where the pointer is and what scripts asked of it.
    pointer: Pointer,
    /// The page's audio, started at the first key or button.
    audio: audio::PageAudio,
}

/// The page's clock, in seconds: `performance.now()`, the clock `requestAnimationFrame`
/// gives its time in.
fn page_clock() -> Result<impl Fn() -> f64, JsError> {
    let performance = web_sys::window()
        .and_then(|window| window.performance())
        .ok_or_else(|| JsError::new("the page has no clock"))?;
    Ok(move || performance.now() / 1000.0)
}

/// How long a frame may spend on the work spread over frames, in seconds: building
/// the terrain's body, meshing the terrain, decoding images and giving them to the
/// renderer, in that order. The rest waits for the next frame.
const WORK_BUDGET: f64 = 0.008;

/// Where the client's output goes: the console. A script's error is a console error.
fn console(level: OutputLevel, text: &str) {
    let text = JsValue::from_str(text);
    match level {
        OutputLevel::Print => web_sys::console::log_1(&text),
        OutputLevel::Warn => web_sys::console::warn_1(&text),
        OutputLevel::Error => web_sys::console::error_1(&text),
    }
}

fn log(text: &str) {
    web_sys::console::log_1(&JsValue::from_str(text));
}

/// The guest key kept in the origin's storage, or a new one kept there: a guest who
/// loads the page again is the same user. A page with no storage it may use plays as
/// a guest who lasts as long as the page, and says so.
fn guest_key() -> Result<GuestKey, JsError> {
    let random = || {
        let mut seed = [0u8; SEED_LEN];
        getrandom::fill(&mut seed)
            .map_err(|error| format!("the page has no randomness: {error}"))?;
        Ok(seed)
    };
    let mut store: Box<dyn KeyStore> = match LocalKeyStore::open() {
        Ok(store) => Box::new(store),
        Err(why) => {
            web_sys::console::warn_1(&JsValue::from_str(&format!(
                "placewright-browser: {why}, so this guest lasts as long as the page"
            )));
            Box::new(MemoryKeyStore::default())
        }
    };
    GuestKey::load_or_make(store.as_mut(), random).map_err(|error| JsError::new(&error))
}

/// Tells the page how the join goes, if it asked: `step` is `waiting` once the
/// coordinator has been reached, `slow` once its answer is taking long, as when it
/// starts a game server, and `answered` once it has given one.
/// How long the page waits for its client pack's index before it joins.
const INDEX_WAIT_MS: i32 = 30_000;

/// The build id of the client pack at `pack`, from its index. `None` if the pack has
/// no index there, as in development with no pack; the runtime's own id is kept.
async fn game_build(pack: &str) -> Result<Option<String>, String> {
    let mut loader = scene::loader(pack);
    let mut waited = 0;
    loop {
        loader.poll(f64::from(waited) / 1000.0);
        if let Some(index) = loader.index() {
            return Ok(Some(index.build.clone()));
        }
        match loader.failure() {
            Some(placewright_pack::LoadError::Missing { .. }) => return Ok(None),
            Some(error) => return Err(format!("cannot read the game's files: {error}")),
            None => {}
        }
        if waited > INDEX_WAIT_MS {
            return Err("the game's files did not load in time".to_owned());
        }
        coordinator::sleep(ANSWER_LOOK_MS).await;
        waited += ANSWER_LOOK_MS;
    }
}

fn tell(progress: Option<&js_sys::Function>, step: &str) {
    if let Some(progress) = progress {
        let _ = progress.call1(&JsValue::NULL, &JsValue::from_str(step));
    }
}

/// Startup: makes the client and the renderer for `canvas`, and runs [`GREETING`].
///
/// With `coordinator`, `https://host:port` or the empty string for the one that served
/// the page, it first joins the game through it, and takes images from the client
/// pack at `pack`; `progress`, if given, is told how the join goes. Without, `pack`
/// names a client pack to show the static scene of.
/// The one place the browser client chooses what stands behind the client's
/// connection and its coordinator.
#[wasm_bindgen]
pub async fn start(
    canvas: HtmlCanvasElement,
    pack: Option<String>,
    coordinator: Option<String>,
    progress: Option<js_sys::Function>,
) -> Result<BrowserClient, JsError> {
    c_runtime::initialise();
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("placewright-browser: {info}")));
    }));

    // The renderer first: in a browser it starts compiling the block shader away from
    // the page, which goes on while the game is joined.
    let (width, height) = (canvas.width().max(1), canvas.height().max(1));
    let renderer = WgpuRenderer::new(wgpu::SurfaceTarget::Canvas(canvas), width, height).await?;

    let joining = coordinator.is_some();
    let mut user_id = None;
    let (connection, ticket, far_end) = match coordinator {
        Some(coordinator) => {
            // The game's build is in its client pack: read it before asking to join,
            // so that a coordinator of another build of the game refuses this one.
            if let Some(pack) = pack.as_deref() {
                if let Some(build) = game_build(pack).await.map_err(|e| JsError::new(&e))? {
                    placewright_roles::build::set_game(&build).map_err(|e| JsError::new(&e))?;
                    log(&format!("placewright-browser: the game is build {build}"));
                }
            }
            let mut link = FetchCoordinator::new(&coordinator, guest_key()?);
            link.ask_join(GAME, PLACE);
            let limit = |limit: std::time::Duration| limit.as_millis() as i32;
            let (mut waited, mut told) = (0, "");
            let (answer, user) = loop {
                if let Some(joined) = link.poll_join() {
                    break joined.map_err(|error| JsError::new(&error))?;
                }
                if !link.reached() && waited > limit(limits::REACH_LIMIT) {
                    let why = format!(
                        "{} did not answer within {} seconds",
                        link.address(),
                        limits::REACH_LIMIT.as_secs()
                    );
                    return Err(JsError::new(&limits::cannot_reach(&why)));
                }
                if waited > limit(limits::JOIN_ANSWER_LIMIT) {
                    return Err(JsError::new(limits::NO_ANSWER));
                }
                let step = match (link.reached(), waited > limit(limits::SLOW_ANSWER)) {
                    (false, _) => "",
                    (true, false) => "waiting",
                    (true, true) => "slow",
                };
                if step != told {
                    tell(progress.as_ref(), step);
                    told = step;
                }
                coordinator::sleep(ANSWER_LOOK_MS).await;
                waited += ANSWER_LOOK_MS;
            };
            tell(progress.as_ref(), "answered");
            log(&format!(
                "placewright-browser: user {} given a ticket to game server {} at {} after {} ms",
                user.user, answer.server, answer.address.0, waited
            ));
            user_id = Some(user.user.0);
            let connection = placewright_transport::web::WebTransportConnector::new()
                .connect(&answer.address.0)
                .map_err(|error| JsError::new(&limits::cannot_connect(&error.to_string())))?;
            (connection, Some(answer.ticket), None)
        }
        None => {
            // No game server: a loopback whose far end is held, and speaks only for a
            // static scene.
            let network = placewright_transport::LoopbackNetwork::new();
            let mut listener = network.listen("local:browser")?;
            let connection = network.connector().connect("local:browser")?;
            let far = listener.accept();
            let far_end: Box<dyn Listener> = Box::new(listener);
            (connection, None, Some((far_end, far)))
        }
    };
    let mut client =
        Client::new(connection, console, page_clock()?).map_err(|error| JsError::new(&error))?;
    if let Some(ticket) = &ticket {
        // The server answers with the place and then with which player is the
        // client's, or closes the connection if it refuses the ticket.
        client.join(ticket).map_err(|error| JsError::new(&error))?;
    }

    client
        .runtime
        .set_viewport_size([width as f32, height as f32]);
    log(&format!(
        "placewright-browser: drawing with {}",
        renderer.description()
    ));
    if client.runtime.run_source("Greeting", GREETING) == Outcome::Failed {
        return Err(JsError::new("the greeting script failed"));
    }
    let (scene, images) = match (joining, pack.as_deref()) {
        (true, Some(pack)) => (None, Some(ImageFeed::new(scene::loader(pack)))),
        (false, Some(pack)) => (Some(PackScene::open(pack)), None),
        (_, None) => (None, None),
    };
    // A joined client's sounds come from its client pack.
    let audio = audio::PageAudio::default();
    if let (true, Some(pack)) = (joining, pack.as_deref()) {
        client.set_sounds(Sounds::new(scene::loader(pack), Box::new(audio.clone())));
    }
    if let Some(pack) = pack.as_deref() {
        client.set_fonts(FontFeed::new(scene::loader(pack)));
    }
    Ok(BrowserClient {
        client: Some(client),
        scripts_started: false,
        renderer,
        pace: Pace::default(),
        last_frame: None,
        frames: 0,
        far_end,
        scene,
        images,
        gui: GuiPainter::new(),
        images_given: 0,
        graphics_waiting: 0,
        terrain: TerrainCache::new(),
        effects: EffectsCache::new(),
        quality: Automatic::new(),
        ready: false,
        user: user_id,
        size: [width, height],
        pointer: Pointer::default(),
        audio,
    })
}

#[wasm_bindgen]
impl BrowserClient {
    /// One frame, at `now`, the time `requestAnimationFrame` gave, in milliseconds:
    /// the client's frame, then the picture of its tree.
    pub fn frame(&mut self, now: f64) -> Result<(), JsError> {
        let now = now / 1000.0;
        let began = page_clock().ok().map(|clock| clock());
        let interval = now - self.last_frame.replace(now).unwrap_or(now);
        let passed = interval.clamp(0.0, 0.25);
        let steps = self.pace.steps_due(now);
        let into_next = self.pace.into_next();
        let Some(client) = &mut self.client else {
            return Ok(());
        };
        client.set_into_next(into_next);
        let far = self
            .far_end
            .as_mut()
            .and_then(|(_, far)| far.as_deref_mut());
        if let (Some(scene), Some(far)) = (self.scene.as_mut(), far) {
            for line in scene
                .before(now, client, far)
                .map_err(|error| JsError::new(&error))?
            {
                log(&line);
            }
        }
        // A large terrain takes seconds to build and mesh, and images to decode: a
        // little each frame, while the budget lasts. With no clock, nothing is spread.
        let clock = page_clock().ok();
        let until = clock.as_ref().map(|clock| clock() + WORK_BUDGET);
        let mut more = || match (&clock, until) {
            (Some(clock), Some(until)) => clock() < until,
            _ => true,
        };
        client.build_terrain(&mut more);
        client
            .frame(steps, passed)
            .map_err(|error| JsError::new(&error))?;
        self.hold_pointer();
        let Some(client) = &mut self.client else {
            return Ok(());
        };
        if !self.scripts_started && client.local_player().is_some() {
            self.scripts_started = true;
            log(&format!(
                "placewright-browser: joined the game server, {} instances replicated",
                client.replicated()
            ));
            // The player's own scripts run once the server has said which player is
            // the client's, as in the native player.
            client
                .start_scripts(Wanted {
                    control: true,
                    camera: true,
                    animate: true,
                    sounds: true,
                })
                .map_err(|error| JsError::new(&error))?;
        }
        let mut frame = {
            let asked = client.take_effect_commands();
            let model = client.runtime.model().borrow();
            let (blocks, highlights) = placewright_scene::blocks_and_highlights(&model);
            let camera = placewright_scene::camera(&model).unwrap_or_default();
            Frame {
                clear: BACKGROUND,
                effects: self.effects.read(&model, &camera, passed, &asked),
                camera,
                lighting: placewright_scene::lighting(&model),
                blocks,
                highlights,
                terrain: self.terrain.read_within(&model, &mut more),
                time: client.runtime.time(),
                vignette: placewright_scene::death_vignette(client.dying()),
                post: placewright_scene::post(&model, client.runtime.time()),
                gui: Vec::new(),
                pointer: None,
            }
        };
        // The interface's images come from the pack, with the rest of the picture's.
        let feed = match self.images.as_mut() {
            Some(feed) => Some(feed),
            None => self.scene.as_mut().and_then(PackScene::feed),
        };
        if let Some(feed) = feed {
            let mut gui = client.runtime.gui();
            frame.gui = self.gui.paint(&mut gui, feed, &frame.lighting);
            self.gui.deliver(&mut self.renderer);
        }
        if let Some(scene) = self.scene.as_mut() {
            let (warnings, said) = scene.images(now, &frame, &mut self.renderer);
            for line in warnings {
                web_sys::console::warn_1(&JsValue::from_str(&format!(
                    "placewright-browser: {line}"
                )));
            }
            for line in said {
                log(&line);
            }
        }
        if let Some(feed) = self.images.as_mut() {
            feed.want_frame(&frame);
            // A piece at least each frame, so images come however busy the rest is.
            let mut first = true;
            let mut decode = || std::mem::take(&mut first) || more();
            for line in feed.poll_within(now, &mut decode) {
                web_sys::console::warn_1(&JsValue::from_str(&format!(
                    "placewright-browser: {line}"
                )));
            }
            let ready = feed.ready();
            let mut first = true;
            let mut give = || std::mem::take(&mut first) || more();
            feed.deliver_within(&mut self.renderer, &mut give);
            self.images_given += ready - feed.ready();
        }
        // What the frame needs is readied under the same budget, a piece at least each
        // frame, so the graphics keep coming while the rest is busy.
        let mut first = true;
        self.graphics_waiting = self
            .renderer
            .prepare(&frame, &mut || std::mem::take(&mut first) || more())
            .map_err(|error| JsError::new(&error.to_string()))?;
        let presented = self.renderer.render(&frame);
        self.frames += 1;
        let work = clock
            .as_ref()
            .zip(began)
            .map_or(0.0, |(clock, began)| clock() - began);
        self.ready |=
            self.renderer.whole() && self.graphics_waiting == 0 && self.terrain.waiting() == 0;
        let change = (self.ready && presented == Presented::Yes).then(|| {
            self.quality.frame(FrameTimes {
                interval,
                work,
                device: self.renderer.device_time(),
            })
        });
        if let Some(change) = change.flatten() {
            let detail = change.to.detail();
            self.renderer.set_detail(detail);
            self.terrain.set_detail(&detail);
            self.effects.set_detail(&detail);
            log(&format!(
                "placewright-browser: quality level {} to {}: a frame took {:.1} ms to draw",
                change.from.number(),
                change.to.number(),
                change.took * 1000.0
            ));
        }
        Ok(())
    }

    /// Takes the canvas's new size in pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.renderer.resize(width, height);
        self.size = [width, height];
        if let Some(client) = &self.client {
            client
                .runtime
                .set_viewport_size([width as f32, height as f32]);
        }
    }

    /// Whether the last frame drew every block as it looks: not while the renderer's
    /// block shaders are still being compiled.
    pub fn whole(&self) -> bool {
        self.renderer.whole()
    }

    /// Whether the static scene from a pack is drawn whole: the place, the rig and
    /// every image they name. False with no pack.
    pub fn shown(&self) -> bool {
        self.scene.as_ref().is_some_and(PackScene::complete)
    }

    /// Whether the game server has let the player in: it has said which player is the
    /// client's.
    pub fn joined(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| client.local_player().is_some())
    }

    /// Whether the connection to the game server is open.
    pub fn connected(&self) -> bool {
        self.client.as_ref().is_some_and(Client::connected)
    }

    /// How many instances the game server has told of.
    pub fn replicated(&self) -> usize {
        self.client.as_ref().map_or(0, Client::replicated)
    }

    /// When joined with a pack, how many images have been given to the renderer.
    pub fn images(&self) -> usize {
        self.images_given
    }

    /// When joined with a pack, how many images the picture names that have not yet
    /// been given to the renderer.
    pub fn images_pending(&self) -> usize {
        self.images
            .as_ref()
            .map_or(0, |feed| feed.pending() + feed.ready())
    }

    /// How many pieces of what the picture needs the renderer has still to ready: its
    /// pipelines, the terrain's chunks on the device and the grass near the camera.
    pub fn graphics_waiting(&self) -> usize {
        self.graphics_waiting
    }

    /// How many chunks of the terrain wait to be meshed or to have their body built:
    /// the world is not ready to be shown until none do.
    pub fn terrain_waiting(&self) -> usize {
        let body = self.client.as_ref().map_or(0, Client::terrain_waiting);
        body + self.terrain.waiting()
    }

    /// Leaves the game: closes the connection to the game server, which tells the
    /// coordinator. Frames after it draw nothing new.
    pub fn leave(&mut self) {
        self.client = None;
    }

    /// The user the coordinator logged the page in as, or 0 before a join.
    pub fn user(&self) -> f64 {
        self.user.map_or(0.0, |user| user as f64)
    }

    /// Each player's name and where its character's `HumanoidRootPart` is, as JSON:
    /// `[{"name": "Guest1", "local": true, "position": [x, y, z]}]`. A player with no
    /// character yet has no position. For checks that watch the page.
    pub fn characters(&self) -> String {
        let Some(client) = &self.client else {
            return "[]".to_owned();
        };
        let model = client.runtime.model().borrow();
        let local = client.local_player();
        let players = model
            .service("Players")
            .and_then(|players| model.children(players).ok())
            .unwrap_or_default();
        let mut out = Vec::new();
        for player in players {
            let name = model
                .name(player)
                .map(|name| name.to_string())
                .unwrap_or_default();
            let root = match model.get(player, "Character") {
                Ok(Value::Instance(Some(character))) => model
                    .find_first_child(character, "HumanoidRootPart")
                    .ok()
                    .flatten(),
                _ => None,
            };
            let position = match root.map(|root| model.get(root, "CFrame")) {
                Some(Ok(Value::CFrame(frame))) => format!("{:?}", frame.position),
                _ => "null".to_owned(),
            };
            out.push(format!(
                r#"{{"name":{name:?},"local":{},"position":{position}}}"#,
                Some(player) == local
            ));
        }
        format!("[{}]", out.join(","))
    }

    /// The camera as the picture is drawn: its position, its rotation's rows (whose
    /// columns are its right, up and back) and its vertical field of view in degrees,
    /// as JSON. For checks that watch the page.
    pub fn camera(&self) -> String {
        let Some(client) = &self.client else {
            return "null".to_owned();
        };
        let model = client.runtime.model().borrow();
        let camera = placewright_scene::camera(&model).unwrap_or_default();
        format!(
            r#"{{"position":{:?},"rotation":{:?},"fieldOfView":{}}}"#,
            camera.transform.position, camera.transform.rotation, camera.field_of_view
        )
    }

    /// How many frames have been drawn.
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// The device the picture is drawn with.
    pub fn renderer(&self) -> String {
        self.renderer.description()
    }
}
