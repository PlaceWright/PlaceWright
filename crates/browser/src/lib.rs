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
mod devices;
mod fetch;
mod input;
mod menu;
mod scene;
mod storage;
mod typing;
mod worklet;

use coordinator::FetchCoordinator;
use placewright_client::{
    limits, AnimationFeed, Client, ContentFeed, Departure, DetailFeed, FontFeed, MeshFeed, Sounds,
    Videos,
};
use placewright_login::{GuestKey, KeyStore, MemoryKeyStore, SEED_LEN};
use placewright_pack::Index;
use placewright_render::{Automatic, Presented, Renderer, WgpuRenderer};
use placewright_roles::{CoordinatorLink, ServerAddress};
use placewright_scene::images::ImageFeed;
use placewright_script::{Outcome, OutputLevel, Runtime};
use placewright_starter::defaults::Wanted;
use placewright_transport::{Connection, Connector, Listener};
use placewright_view::join::{AnswerWait, Step, Target};
use placewright_view::work::Budget;
use placewright_view::{Display, Loading, Mouse, Shot, WorldView};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use scene::PackScene;
use storage::LocalKeyStore;

/// How often a join looks for the coordinator's answer; how long it waits is
/// [`AnswerWait`]'s, shared with the native player.
const ANSWER_LOOK_MS: i32 = 20;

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
    connector: Box<dyn Connector>,
    /// The client pack the game's content comes from.
    pack: Option<String>,
    /// Whether the player has been teleported since the page last asked.
    travelled: bool,
    /// Whether the player's own scripts have been started, once the server said
    /// which player is the client's.
    scripts_started: bool,
    renderer: WgpuRenderer,
    /// What is kept between frames to run and draw them, with the images the picture
    /// names, from the client pack.
    world: WorldView,
    /// The page's clock at the last frame, in seconds.
    last_frame: Option<f64>,
    frames: u32,
    /// With no coordinator, the far end of the client's connection, held so that it
    /// stays open, and what a static scene is sent from.
    far_end: Option<FarEnd>,
    /// The static scene from a pack, if the page named one and no coordinator.
    scene: Option<PackScene>,
    /// The wait for the world to be ready to be shown, from when the player is let in.
    loading: Option<Loading>,
    /// Whether a whole frame of the world, or of the static scene, has been drawn, so
    /// the loading screen goes.
    playing: bool,
    /// Picks how much detail is drawn, by how long frames take.
    quality: Automatic,
    /// Whether a picture has been whole, from when frames are told to what picks it:
    /// until then what is slow is readying the picture.
    ready: bool,
    /// The user the coordinator logged the page in as, once joined.
    user: Option<i64>,
    /// The canvas's size in pixels.
    size: [u32; 2],
    /// Where the pointer is reported to be, and where scripts hold it.
    mouse: Mouse,
    /// Where the page last saw the pointer, to take movement from.
    pointer_seen: Option<[f32; 2]>,
    /// Whether the last picture held the pointer, so the page's own is not to show.
    pointer_drawn: bool,
    devices: devices::PageDevices,
    /// What the page has told of the core menu and of whether it fills the screen.
    window: menu::PageWindow,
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

/// Gives a runtime the page's time of day, the player's time zone, and a seed of its own
/// for what is random.
fn give_page_time(runtime: &Runtime) -> Result<(), JsError> {
    runtime.set_wall_clock(|| js_sys::Date::now() / 1000.0);
    runtime.set_local_offset(|seconds| {
        let date = js_sys::Date::new(&JsValue::from_f64(seconds * 1000.0));
        // The page gives how many minutes local time is behind UTC.
        -date.get_timezone_offset() * 60.0
    });
    let mut seed = [0u8; 8];
    getrandom::fill(&mut seed)
        .map_err(|error| JsError::new(&format!("the page has no randomness: {error}")))?;
    runtime.set_random_seed(u64::from_le_bytes(seed));
    Ok(())
}

/// How long a frame under the loading screen may spend on the work spread over frames,
/// in seconds: building the terrain's body, meshing the terrain, decoding images and
/// giving them to the renderer, and readying the graphics. The kinds take turns at it,
/// and the rest waits for the next frame.
const LOADING_WORK: f64 = 0.030;

/// The same, once the world is shown, for what still comes.
const PLAYING_WORK: f64 = 0.008;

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

/// How long the page waits for its client pack's index before it joins.
const INDEX_WAIT_MS: i32 = 30_000;

/// The index of the client pack at `pack`: it gives the game's build id, what a join asks
/// for and what the developer chose of the window. `None` if the pack has no index there,
/// as in development with no pack; the runtime's own id is kept.
async fn index_of(pack: &str) -> Result<Option<Index>, String> {
    let mut loader = scene::loader(pack);
    let mut waited = 0;
    loop {
        loader.poll(f64::from(waited) / 1000.0);
        if let Some(index) = loader.index() {
            return Ok(Some(index.clone()));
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

/// Tells the page how the join goes, if it asked: a name for the moment, and the words
/// its loading screen shows. It is `waiting` once the coordinator has been reached,
/// `slow` once its answer is taking long, as when it starts a game server, and
/// `answered` once it has given one.
fn tell(progress: Option<&js_sys::Function>, step: Step) {
    let name = match step {
        Step::Joining => "waiting",
        Step::StartingServer => "slow",
        _ => "answered",
    };
    if let Some(progress) = progress {
        let words = JsValue::from_str(step.words());
        let _ = progress.call2(&JsValue::NULL, &JsValue::from_str(name), &words);
    }
}

/// Opens a connection to a game server.
fn connect(
    connector: &mut dyn Connector,
    address: &ServerAddress,
) -> Result<Box<dyn Connection>, JsError> {
    connector
        .connect(&address.0)
        .map_err(|error| JsError::new(&limits::cannot_connect(&error.to_string())))
}

/// How many of the canvas's pixels one of the page's is.
pub(crate) fn page_display() -> Display {
    let scale = web_sys::window().map_or(1.0, |window| window.device_pixel_ratio());
    Display::new(scale)
}

/// A client on a connection, its content from the client pack at `pack` and its sounds,
/// if they are heard, on `audio`.
fn client_of(
    connection: Box<dyn Connection>,
    pack: Option<&str>,
    audio: Option<&audio::PageAudio>,
    [width, height]: [u32; 2],
) -> Result<Client, JsError> {
    let mut client =
        Client::new(connection, console, page_clock()?).map_err(|error| JsError::new(&error))?;
    give_page_time(&client.runtime)?;
    page_display().tell(&client.runtime, [width, height]);
    let language = web_sys::window().and_then(|window| window.navigator().language());
    client.set_locale(language.as_deref().unwrap_or_default());
    client.set_look(storage::look());
    if let Some(pack) = pack {
        let fetches = client.fetches().clone();
        let loader = || scene::loader(pack).report_to(&fetches);
        if let Some(audio) = audio {
            client.set_sounds(Sounds::new(loader(), Box::new(audio.clone())));
        }
        client.set_videos(Videos::new(loader()));
        client.set_fonts(FontFeed::new(loader()));
        client.set_animations(AnimationFeed::new(loader()));
        client.set_details(DetailFeed::new(loader()));
        client.set_meshes(MeshFeed::new(loader()));
        client.set_content(ContentFeed::new(loader()));
    }
    Ok(client)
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
    // What it asked the browser to compile is sent on its way before the rest is done.
    coordinator::sleep(0).await;

    let joining = coordinator.is_some();
    // What reaches the game servers, the first and each one a teleport goes to.
    let mut connector: Box<dyn Connector> =
        Box::new(placewright_transport::web::WebTransportConnector::new());
    let mut user_id = None;
    let mut options = menu::NO_GAME;
    let (connection, ticket, far_end) = match coordinator {
        Some(coordinator) => {
            // The game's build is in its client pack: read it before asking to join,
            // so that a coordinator of another build of the game refuses this one.
            // It gives the game's id and its start place's too.
            let mut target = Target::default();
            if let Some(pack) = pack.as_deref() {
                if let Some(index) = index_of(pack).await.map_err(|e| JsError::new(&e))? {
                    target = Target::of(Some(&index));
                    options = menu::options_of(&index);
                    let build = &index.build;
                    placewright_roles::build::set_game(build).map_err(|e| JsError::new(&e))?;
                    log(&format!("placewright-browser: the game is build {build}"));
                }
            }
            let mut link = FetchCoordinator::new(&coordinator, guest_key()?);
            let clock = page_clock()?;
            let asked = clock();
            let wait = AnswerWait::from(asked);
            link.ask_join(target.game, target.place);
            let mut told = None;
            let (answer, user) = loop {
                if let Some(joined) = link.poll_join() {
                    break joined.map_err(|error| JsError::new(&error))?;
                }
                let unreached = (!link.reached()).then(|| link.address());
                let step = wait
                    .look(clock(), unreached.as_deref())
                    .map_err(|error| JsError::new(&error))?;
                // The page says it is joining until the coordinator is reached.
                if unreached.is_none() && told != Some(step) {
                    tell(progress.as_ref(), step);
                    told = Some(step);
                }
                coordinator::sleep(ANSWER_LOOK_MS).await;
            };
            tell(progress.as_ref(), Step::Connecting);
            log(&format!(
                "placewright-browser: user {} given a ticket to game server {} at {} after {:.0} ms",
                user.user,
                answer.server,
                answer.address.0,
                (clock() - asked) * 1000.0
            ));
            user_id = Some(user.user.0);
            let connection = connect(&mut *connector, &answer.address)?;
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
    // A joined client's sounds come from its client pack.
    let audio = audio::PageAudio::default();
    let content = pack.as_deref();
    let heard = joining.then_some(&audio);
    let mut client = client_of(connection, content, heard, [width, height])?;
    if let Some(ticket) = &ticket {
        // The server answers with the place and then with which player is the
        // client's, or closes the connection if it refuses the ticket.
        client.join(ticket).map_err(|error| JsError::new(&error))?;
    }

    log(&format!(
        "placewright-browser: drawing with {}",
        renderer.description()
    ));
    if client.runtime.run_source("Greeting", GREETING) == Outcome::Failed {
        return Err(JsError::new("the greeting script failed"));
    }
    let window = menu::PageWindow::new(options, joining);
    window.tell(&client.runtime);
    let (scene, images) = match (joining, pack.as_deref()) {
        (true, Some(pack)) => {
            let loader = scene::loader(pack).report_to(client.fetches());
            (None, Some(ImageFeed::new(loader)))
        }
        (false, Some(pack)) => (Some(PackScene::open(pack)), None),
        (_, None) => (None, None),
    };
    Ok(BrowserClient {
        client: Some(client),
        connector,
        pack,
        travelled: false,
        scripts_started: false,
        renderer,
        world: WorldView::new(images),
        last_frame: None,
        frames: 0,
        far_end,
        scene,
        loading: None,
        playing: false,
        quality: Automatic::new(),
        ready: false,
        user: user_id,
        size: [width, height],
        mouse: Mouse::default(),
        pointer_seen: None,
        pointer_drawn: false,
        devices: devices::PageDevices::default(),
        window,
        audio,
    })
}

#[wasm_bindgen]
impl BrowserClient {
    /// One frame, at `now`, the time `requestAnimationFrame` gave, in milliseconds:
    /// the client's frame, then the picture of its tree.
    pub fn frame(&mut self, now: f64) -> Result<(), JsError> {
        let now = now / 1000.0;
        let clock = page_clock()?;
        let began = clock();
        let interval = now - self.last_frame.replace(now).unwrap_or(now);
        let error = |error: String| JsError::new(&error);
        let Some(client) = &mut self.client else {
            return Ok(());
        };
        let far = self
            .far_end
            .as_mut()
            .and_then(|(_, far)| far.as_deref_mut());
        if let (Some(scene), Some(far)) = (self.scene.as_mut(), far) {
            for line in scene
                .before(now, client, &mut self.world, far)
                .map_err(error)?
            {
                log(&line);
            }
        }
        let length = if self.playing {
            PLAYING_WORK
        } else {
            LOADING_WORK
        };
        let budget = Budget::of(&clock, length);
        client.set_low_memory(is_short_of_memory());
        self.world
            .step(client, now, &budget, &mut ())
            .map_err(error)?;
        if let Some(departure) = client.take_departure() {
            return self.depart(departure);
        }
        self.hold_pointer();
        let Some(client) = &mut self.client else {
            return Ok(());
        };
        if let Some(Err(error)) = client.take_look().map(|look| storage::keep_look(&look)) {
            console(OutputLevel::Warn, &format!("placewright-browser: {error}"));
        }
        if !self.scripts_started && client.local_player().is_some() {
            self.scripts_started = true;
            self.loading = Some(Loading::new(now));
            log(&format!(
                "placewright-browser: joined the game server, {} instances replicated",
                client.replicated()
            ));
            // The player's own scripts run once the server has said which player is
            // the client's, as in the native player.
            client.start_scripts(Wanted::ALL).map_err(error)?;
        }
        let shot = Shot {
            camera: placewright_view::camera(client).unwrap_or_default(),
            // Where no mouse was seen there is no pointer to draw.
            pointer: self
                .pointer_seen
                .or(self.mouse.held_at())
                .filter(|_| !self.window.menu_open)
                .and_then(|_| self.world.pointer(client, &self.mouse, page_display())),
        };
        self.pointer_drawn = shot.pointer.is_some();
        let picture = self
            .world
            .picture(client, &mut self.renderer, shot, &budget, &mut ())
            .map_err(error)?;
        for line in picture.warnings {
            console(OutputLevel::Warn, &format!("placewright-browser: {line}"));
        }
        if let Some(line) = self
            .scene
            .as_mut()
            .and_then(|scene| scene.after(&self.world))
        {
            log(&line);
        }
        let presented = self.renderer.render(&picture.frame);
        self.frames += 1;
        let work = clock() - began;
        self.ready |= self.renderer.whole()
            && self.world.graphics_left() == 0
            && self.world.terrain_left(client) == 0;
        self.playing |= self.ready && self.scene.as_ref().is_some_and(PackScene::complete);
        if self.ready && presented == Presented::Yes {
            let picked =
                self.world
                    .pick_detail(&mut self.quality, &mut self.renderer, interval, work);
            if let Some((_, words)) = picked {
                log(&format!("placewright-browser: {words}"));
            }
        }
        Ok(())
    }

    /// Whether the player has been teleported to another game server since this was last
    /// asked: the page then shows its loading screen again.
    pub fn travelled(&mut self) -> bool {
        std::mem::take(&mut self.travelled)
    }

    /// When joined, what the loading screen says after the last frame, as JSON:
    /// `{"words": "Building the terrain…", "share": 0.5}`, with a `null` share where how
    /// far along it is is not known; or nothing once a whole frame of the world has
    /// been drawn.
    pub fn loading(&mut self) -> Option<String> {
        let now = self.last_frame.unwrap_or(0.0);
        let client = self.client.as_ref()?;
        let (step, share) = match &mut self.loading {
            None if client.connected() => (Step::LoadingWorld, None),
            None => (Step::Connecting, None),
            Some(loading) => match loading.look(client, &self.world, now) {
                Some(waits) => waits,
                None if !self.renderer.whole() => (Step::PreparingGraphics, None),
                None => {
                    self.playing = true;
                    return None;
                }
            },
        };
        let share = share.map_or("null".to_owned(), |share| share.to_string());
        Some(format!(r#"{{"words":{:?},"share":{share}}}"#, step.words()))
    }

    /// Takes the canvas's new size in pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.renderer.resize(width, height);
        self.size = [width, height];
        if let Some(client) = &self.client {
            page_display().tell(&client.runtime, self.size);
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

    /// With a pack, how many images have been given to the renderer.
    pub fn images(&self) -> usize {
        self.world.images_given()
    }

    /// With a pack, how many images the picture names that have not yet
    /// been given to the renderer.
    pub fn images_pending(&self) -> usize {
        self.world.images_left()
    }

    /// How many pieces of what the picture needs the renderer has still to ready: its
    /// pipelines, the terrain's chunks on the device and the grass near the camera.
    pub fn graphics_waiting(&self) -> usize {
        self.world.graphics_left()
    }

    /// How many chunks of the terrain wait to be meshed or to have their body built:
    /// the world is not ready to be shown until none do.
    pub fn terrain_waiting(&self) -> usize {
        self.client
            .as_ref()
            .map_or(0, |client| self.world.terrain_left(client))
    }

    /// Leaves the game: closes the connection to the game server, which tells the
    /// coordinator. Frames after it draw nothing new.
    pub fn leave(&mut self) {
        self.client = None;
        self.audio.silence();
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
            let character = model.read(player).instance("Character");
            let place = character
                .and_then(|character| model.find_first_child(character, "HumanoidRootPart").ok()?)
                .and_then(|root| model.read(root).cframe("CFrame"));
            let position =
                place.map_or_else(|| "null".to_owned(), |at| format!("{:?}", at.position));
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
        let camera = placewright_view::camera(client).unwrap_or_default();
        format!(
            r#"{{"position":{:?},"rotation":{:?},"fieldOfView":{}}}"#,
            camera.transform.position, camera.transform.rotation, camera.field_of_view
        )
    }

    /// How many seconds of sound have been played.
    pub fn sound_time(&self) -> f64 {
        self.audio.heard().0
    }

    /// How many sounds are being heard.
    pub fn sounds_heard(&self) -> usize {
        self.audio.heard().1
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

/// How much memory the page may have taken before it runs short, in bytes: a page has no
/// more than four gigabytes. **Proposed.**
const MOST_MEMORY: usize = 3 << 30;

/// Whether the page has taken nearly all the memory a page may have. It never gives any
/// back, so it stays short of it from then on.
fn is_short_of_memory() -> bool {
    const PAGE: usize = 65536;
    core::arch::wasm32::memory_size(0) >= MOST_MEMORY / PAGE
}

impl BrowserClient {
    /// Goes with a teleported player to the server its own names: the client is closed,
    /// whose server hears the player leave, and another made that joins the next.
    fn depart(&mut self, departure: Departure) -> Result<(), JsError> {
        log(&format!(
            "placewright-browser: teleported to place {} on game server {}",
            departure.place, departure.answer.server
        ));
        self.client = None;
        self.audio.silence();
        let connection = connect(&mut *self.connector, &departure.answer.address)?;
        let pack = self.pack.as_deref();
        let mut client = client_of(connection, pack, Some(&self.audio), self.size)?;
        client
            .join_from(departure)
            .map_err(|error| JsError::new(&error))?;
        self.window.menu_open = false;
        self.window.tell(&client.runtime);
        let loader = pack.map(|pack| scene::loader(pack).report_to(client.fetches()));
        self.client = Some(client);
        self.world = WorldView::new(loader.map(ImageFeed::new));
        self.world.set_detail(&self.quality.level().detail());
        self.scripts_started = false;
        self.loading = None;
        self.playing = false;
        self.ready = false;
        self.travelled = true;
        Ok(())
    }
}
