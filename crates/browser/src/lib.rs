//! The browser client: the same [`Client`] the native player runs, in a WebAssembly
//! module that a page starts and gives frames.
//!
//! The page loads the module, hands the WASI functions its memory, and calls
//! [`start`] with its canvas. Each `requestAnimationFrame` it calls
//! [`BrowserClient::frame`]. Everything after startup is the shared client and
//! renderer; what is the browser's own is where time, output and the surface come
//! from, and the frame loop, which the page holds.
//!
//! Given a coordinator, the client logs in through the page's `fetch`, as a guest or, in a
//! game with other ways, as the player chooses on the page's [login screen](login), asks
//! to join, and connects to the game server it is given over WebTransport with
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
mod helpers;
mod input;
mod login;
mod menu;
mod restoring;
mod scene;
mod storage;
mod typing;
mod words;
mod worklet;

use coordinator::FetchCoordinator;
use placewright_client::{limits, Client, Departure};
use placewright_core::players;
use placewright_login::{GuestKey, KeyStore, MemoryKeyStore, SEED_LEN};
use placewright_pack::{Fetches, Index, Loader};
use placewright_render::{Automatic, Presented, Renderer, WgpuRenderer};
use placewright_roles::{CoordinatorLink, ServerAddress};
use placewright_scene::images::ImageFeed;
use placewright_script::{Outcome, OutputLevel, Runtime};
use placewright_sound::Output;
use placewright_starter::defaults::Wanted;
use placewright_transport::address::split_relay;
use placewright_transport::routes::{RouteChoice, RoutedConnector};
use placewright_transport::web_socket::WebSocketConnector;
use placewright_transport::{Connection, Connector, Listener};
use placewright_view::join::{AnswerWait, Step, Target};
use placewright_view::work::Budget;
use placewright_view::{Display, Loading, Mouse, Restoring, Shot, Tally, WorldView};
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
    /// `None` from when its device was lost until another is there.
    renderer: Option<WgpuRenderer>,
    canvas: HtmlCanvasElement,
    /// How far a drawing that was lost is on its way back, and the renderer that is asked for.
    restoring: Restoring,
    coming: Option<restoring::Coming>,
    /// What is kept between frames to run and draw them, with the images the picture
    /// names, from the client pack.
    world: WorldView,
    /// The page's clock when it last called for a frame that was not too soon, in seconds.
    last_turn: f64,
    /// The page's clock when it last called for a frame at all, and how long it was then held.
    called: f64,
    spent: f64,
    /// Whether that was most of the time since: the page's own work is what frames wait for.
    busy: bool,
    /// The page's clock at the last frame, in seconds.
    last_frame: Option<f64>,
    /// The same when a picture was last drawn, and how long the page has worked since in
    /// frames that drew none.
    last_shown: Option<f64>,
    worked: f64,
    /// Whether the last frame has yet to be drawn, as its scripts were cut short.
    owes_picture: bool,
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
    tally: Tally,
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
    /// In a game with a login screen, where the login is kept and the coordinator it is
    /// with.
    login: Option<(storage::LocalLoginStore, FetchCoordinator)>,
    /// The game and its coordinator, which keeps an account of the player, a guest's too.
    account: Option<(placewright_roles::GameId, FetchCoordinator)>,
    /// The page's audio, started at the first key or button.
    audio: audio::PageAudio,
    helpers: helpers::PageHelpers,
}

/// The page's clock, in seconds: `performance.now()`, the clock `requestAnimationFrame`
/// gives its time in.
fn page_clock() -> Result<impl Fn() -> f64 + Clone, JsError> {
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

/// How much of that is left for the picture's part of it at the least, whatever the frame's
/// steps have taken: on a phone they take all of it.
const LOADING_LEAST: f64 = 0.020;

/// The same, once the world is shown, for what still comes.
const PLAYING_WORK: f64 = 0.008;

/// How far into a frame under the loading screen scripts may run, in seconds, before what
/// they are at waits for the next frame: a page that is held for longer seems to have
/// locked up.
const LOADING_TURN: f64 = 0.050;

/// The same, once the world is shown. A frame cut short takes two calls of the page, so a phone,
/// whose scripts take most of a thirtieth of a second, draws half as many with a shorter one.
const PLAYING_TURN: f64 = 0.045;

/// How many pictures the graphics may be behind before no other is handed to them, where that
/// is watched.
const MOST_AHEAD: usize = 2;

/// How long after the last frame the next waits, in seconds, for graphics that are behind. The
/// steps a frame may run make up for no more, so past that the game goes on unseen.
/// **Proposed.**
const LONGEST_HOLD: f64 = 0.060;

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
async fn index_of(pack: &str, fetches: &Fetches) -> Result<Option<Index>, String> {
    let mut loader = scene::loader(pack).report_to(fetches);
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

/// The routes the page's address asks for: `?route=quic` or `?route=websocket` for one
/// alone, to find what is wrong.
fn route_asked() -> RouteChoice {
    let search = web_sys::window().and_then(|window| window.location().search().ok());
    let search = search.unwrap_or_default();
    let mut fields = search.trim_start_matches('?').split('&');
    fields
        .find_map(|field| RouteChoice::parse(field.strip_prefix("route=")?))
        .unwrap_or_default()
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
    if IN_HAND.with(|in_hand| *in_hand) {
        Display::in_hand(scale)
    } else {
        Display::new(scale)
    }
}

thread_local! {
    /// Whether the page is on a device held in the hand, as a phone or a tablet, by what it is
    /// pointed at with first: a finger. Found out once.
    static IN_HAND: bool = web_sys::window()
        .and_then(|window| window.match_media("(pointer: coarse)").ok()?)
        .is_some_and(|coarse| coarse.matches());
}

/// How many of the canvas's pixels the page is to give one of its own, across and down.
#[wasm_bindgen]
pub fn picture_scale() -> f64 {
    f64::from(page_display().scale())
}

/// A client on a connection, its content from the client pack at `pack` and its sounds,
/// if they are heard, on `audio`.
fn client_of(
    connection: Box<dyn Connection>,
    pack: Option<&str>,
    audio: Option<&audio::PageAudio>,
    [width, height]: [u32; 2],
    fetches: Fetches,
) -> Result<Client, JsError> {
    let mut client = Client::with_fetches(connection, console, page_clock()?, fetches)
        .map_err(|error| JsError::new(&error))?;
    give_page_time(&client.runtime)?;
    page_display().tell(&client.runtime, [width, height]);
    let language = web_sys::window().and_then(|window| window.navigator().language());
    client.set_locale(language.as_deref().unwrap_or_default());
    client.set_look(storage::look());
    if let Some(pack) = pack {
        let output = audio.map(|audio| Box::new(audio.clone()) as Box<dyn Output>);
        let open = || Ok::<_, JsError>(scene::loader(pack));
        client.set_pack(open, output, None)?;
    }
    if let Some(words) = words::drawn() {
        client.runtime.gui().fonts.draw_text_with(words);
    }
    Ok(client)
}

/// What feeds the renderer from `loader`, with its slow work done beside the page.
fn feed_of(loader: Loader, helpers: &helpers::PageHelpers) -> ImageFeed {
    let mut feed = ImageFeed::new(loader);
    feed.set_helpers(Box::new(helpers.clone()));
    feed
}

/// Startup: makes the client and the renderer for `canvas`, and runs [`GREETING`].
///
/// With `coordinator`, `https://host:port` or the empty string for the one that served
/// the page, it first joins the game through it, and takes images from the client
/// pack at `pack`; `progress`, if given, is told how the join goes, and `screen` shows the
/// login screen, in a game that has one. `back` is what a provider's page sent the page back
/// with. Without a coordinator, `pack`
/// names a client pack to show the static scene of.
/// The one place the browser client chooses what stands behind the client's
/// connection and its coordinator.
#[wasm_bindgen]
pub async fn start(
    canvas: HtmlCanvasElement,
    pack: Option<String>,
    coordinator: Option<String>,
    progress: Option<js_sys::Function>,
    screen: Option<js_sys::Function>,
    back: Option<String>,
) -> Result<BrowserClient, JsError> {
    c_runtime::initialise();
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("placewright-browser: {info}")));
    }));

    // The renderer first: in a browser it starts compiling the block shader away from
    // the page, which goes on while the game is joined.
    let (width, height) = (canvas.width().max(1), canvas.height().max(1));
    let mut renderer = restoring::renderer_of(canvas.clone())
        .await
        .map_err(|error| JsError::new(&error))?;
    let quality = if IN_HAND.with(|in_hand| *in_hand) {
        Automatic::in_hand()
    } else {
        Automatic::new()
    };
    renderer.set_detail(quality.detail());
    // They start while the game is joined.
    let helpers = helpers::PageHelpers::start();
    // What it asked the browser to compile is sent on its way before the rest is done.
    coordinator::sleep(0).await;

    let joining = coordinator.is_some();
    let fetches = Fetches::default();
    // What reaches the game servers, the first and each one a teleport goes to.
    let mut connector: Box<dyn Connector> =
        Box::new(placewright_transport::web::WebTransportConnector::new());
    let mut user_id = None;
    let mut options = menu::NO_GAME;
    let (mut login, mut account) = (None, None);
    let (connection, ticket, far_end) = match coordinator {
        Some(coordinator) => {
            // The game's build is in its client pack: read it before asking to join,
            // so that a coordinator of another build of the game refuses this one.
            // It gives the game's id and its start place's too.
            let mut target = Target::default();
            if let Some(pack) = pack.as_deref() {
                if let Some(index) = index_of(pack, &fetches)
                    .await
                    .map_err(|e| JsError::new(&e))?
                {
                    target = Target::of(Some(&index));
                    options = menu::options_of(&index);
                    let build = &index.build;
                    placewright_roles::build::set_game(build).map_err(|e| JsError::new(&e))?;
                    log(&format!("placewright-browser: the game is build {build}"));
                }
            }
            let mut link = FetchCoordinator::new(&coordinator, guest_key()?);
            let clock = page_clock()?;
            let (mut ways, host) = login::Ways::asked(&mut link, &coordinator, screen, &clock)
                .await
                .map_err(|error| JsError::new(&error))?;
            options.chat = host.chat.unwrap_or(options.chat);
            if let Some(ways) = &mut ways {
                let entry = match ways.returned(&mut link, target.game, back).await {
                    Ok(Some(entry)) => entry,
                    none => {
                        let notice = none.err().unwrap_or_default();
                        let entry = ways.log_in(&mut link, target.game, notice).await;
                        entry.map_err(|error| JsError::new(&error))?
                    }
                };
                link.enter_as(entry);
            }
            connector = Box::new(RoutedConnector::new(
                connector,
                Box::new(WebSocketConnector::new(&link.address())),
                route_asked(),
                storage::LocalRoute::new(&coordinator),
                clock.clone(),
            ));
            let mut asked = clock();
            let mut wait = AnswerWait::from(asked);
            link.ask_join(target.game, target.place);
            let mut told = None;
            let (answer, user) = loop {
                match (link.poll_join(), &mut ways) {
                    (Some(Err(why)), Some(ways)) if link.session_ended() => {
                        // The login that was kept is good no longer.
                        ways.forget();
                        let entry = ways.log_in(&mut link, target.game, why).await;
                        link.enter_as(entry.map_err(|error| JsError::new(&error))?);
                        asked = clock();
                        wait = AnswerWait::from(asked);
                        link.ask_join(target.game, target.place);
                    }
                    (Some(joined), _) => break joined.map_err(|error| JsError::new(&error))?,
                    (None, _) => {}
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
                // Without the relay's pass, which is the player's alone.
                split_relay(&answer.address.0).0,
                (clock() - asked) * 1000.0
            ));
            user_id = Some(user.user.0);
            account = Some((target.game, link.another()));
            login = ways.map(|ways| (ways.store(), link));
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
    let mut client = client_of(connection, content, heard, [width, height], fetches)?;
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
    let detail = quality.detail();
    window.tell(&mut client);
    let (scene, images) = match (joining, pack.as_deref()) {
        (true, Some(pack)) => {
            let loader = scene::loader(pack).report_to(client.fetches());
            (None, Some(feed_of(loader, &helpers)))
        }
        (false, Some(pack)) => (Some(PackScene::open(pack)), None),
        (_, None) => (None, None),
    };
    let mut world = WorldView::new(images);
    world.set_detail(&detail);
    Ok(BrowserClient {
        client: Some(client),
        connector,
        pack,
        travelled: false,
        scripts_started: false,
        renderer: Some(renderer),
        canvas,
        restoring: Restoring::default(),
        coming: None,
        world,
        last_turn: f64::NEG_INFINITY,
        called: f64::NEG_INFINITY,
        spent: 0.0,
        busy: false,
        last_frame: None,
        last_shown: None,
        worked: 0.0,
        owes_picture: false,
        frames: 0,
        far_end,
        scene,
        loading: None,
        playing: false,
        quality,
        tally: Tally::default(),
        ready: false,
        user: user_id,
        size: [width, height],
        mouse: Mouse::default(),
        pointer_seen: None,
        pointer_drawn: false,
        devices: devices::PageDevices::default(),
        window,
        login,
        account,
        audio,
        helpers,
    })
}

#[wasm_bindgen]
impl BrowserClient {
    /// One frame, at `now`, the time `requestAnimationFrame` gave, in milliseconds:
    /// the client's frame, then the picture of its tree.
    pub fn frame(&mut self, now: f64) -> Result<(), JsError> {
        let clock = page_clock()?;
        let began = clock();
        self.busy = self.spent > (began - self.called) / 2.0;
        self.called = began;
        let done = self.turn(now / 1000.0);
        self.spent = clock() - began;
        done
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
                None if !self.renderer.as_ref().is_some_and(WgpuRenderer::whole) => {
                    (Step::PreparingGraphics, None)
                }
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
        if let Some(renderer) = &mut self.renderer {
            renderer.resize(width, height);
        }
        self.size = [width, height];
        if let Some(client) = &self.client {
            page_display().tell(&client.runtime, self.size);
        }
    }

    /// Whether the last frame drew every block as it looks: not while the renderer's
    /// block shaders are still being compiled.
    pub fn whole(&self) -> bool {
        self.renderer.as_ref().is_some_and(WgpuRenderer::whole)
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
        let mut out = Vec::new();
        for player in players::all(&model) {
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

    /// How the game has run since this was last asked, at `now` in milliseconds: some lines of
    /// words to show over it.
    pub fn stats(&mut self, now: f64) -> String {
        let quality = &self.quality;
        let Some(renderer) = &mut self.renderer else {
            return String::new();
        };
        self.tally.tell(now / 1000.0, quality, renderer, self.size)
    }

    /// The device the picture is drawn with.
    pub fn renderer(&self) -> String {
        let description = self.renderer.as_ref().map(WgpuRenderer::description);
        description.unwrap_or_default()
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
    /// One frame, at `now` in seconds.
    fn turn(&mut self, now: f64) -> Result<(), JsError> {
        self.tally.turn(now);
        // A frame cut short is gone on with at once: it is late already.
        let anew = self.playing && !self.owes_picture;
        if anew && self.quality.too_soon(now - self.last_turn) {
            return Ok(());
        }
        if now - self.last_turn < LONGEST_HOLD && self.is_behind() {
            // The whole frame waits, and not its picture alone: steps that are not seen would
            // have all that moves leap in the next picture.
            return Ok(());
        }
        self.last_turn = now;
        let clock = page_clock()?;
        let began = clock();
        if self.client.is_some() {
            self.restore(began)?;
        }
        // Under a screen that covers the picture, a frame may take longer.
        let seen = self.playing && !self.restoring.is_going_on();
        let turn = if seen { PLAYING_TURN } else { LOADING_TURN };
        // What scripts had no time for in the last frame is done before anything else is.
        let caught_up = |client: &Client| client.runtime.begin_turn(turn);
        if !self.client.as_ref().is_none_or(caught_up) {
            self.worked += clock() - began;
            return Ok(());
        }
        let length = if seen { PLAYING_WORK } else { LOADING_WORK };
        if std::mem::take(&mut self.owes_picture) {
            // Shown before the next frame is begun: where scripts are cut short in every
            // frame, there would else never be a picture.
            let budget = Budget::of(&clock, length);
            return self.show(now, began, &budget);
        }
        self.last_frame = Some(now);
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
        if let Some(page) = client.take_shop_page() {
            // One a browser will not open by itself is opened by the button on the panel.
            let window = web_sys::window();
            let opened = window.map(|window| window.open_with_url_and_target(&page, "_blank"));
            if !matches!(opened, Some(Ok(Some(_)))) {
                log("placewright-browser: the page to pay on was not opened");
            }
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
            client.runtime.set_shop_back(shop_back());
        }
        if client.runtime.is_behind() {
            // Scripts are in the middle of something, which no picture shows half done.
            self.owes_picture = true;
            self.worked += clock() - began;
            return Ok(());
        }
        self.show(now, began, &budget)
    }

    /// Whether the graphics are so far behind that one more picture would only be shown later,
    /// and hold up all else the device draws.
    fn is_behind(&mut self) -> bool {
        let seen = self.playing && !self.restoring.is_going_on();
        let Some(renderer) = self.renderer.as_mut().filter(|_| seen) else {
            return false;
        };
        // A page that is itself busy hears late of what is done, so where the device does not
        // tell how long it takes, what is not known to be done says nothing.
        (!self.busy || renderer.device_time().is_some()) && renderer.not_done() >= MOST_AHEAD
    }

    /// Draws the picture of the client's tree in a frame that began at `began` on the
    /// page's clock, with `budget` for the work spread over frames.
    fn show(&mut self, now: f64, began: f64, budget: &Budget) -> Result<(), JsError> {
        let clock = page_clock()?;
        if self.is_behind() {
            self.worked += clock() - began;
            return Ok(());
        }
        let Some(client) = &mut self.client else {
            return Ok(());
        };
        let Some(renderer) = &mut self.renderer else {
            // The game goes on while another is made.
            self.worked += clock() - began;
            return Ok(());
        };
        let seen = self.playing && !self.restoring.is_going_on();
        let least = if seen { 0.0 } else { LOADING_LEAST };
        let budget = &budget.at_least(least);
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
            .picture(client, renderer, shot, budget, &mut ())
            .map_err(|error| JsError::new(&error))?;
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
        let presented = renderer.render(&picture.frame);
        self.frames += 1;
        let work = std::mem::take(&mut self.worked) + clock() - began;
        self.ready |= renderer.whole()
            && self.world.graphics_left() == 0
            && self.world.terrain_left(client) == 0;
        let interval = now - self.last_shown.replace(now).unwrap_or(now);
        self.playing |= self.ready && self.scene.as_ref().is_some_and(PackScene::complete);
        self.tally.picture(work);
        self.quality.set_display(self.tally.display());
        if self.ready && presented == Presented::Yes {
            let picked = self
                .world
                .pick_detail(&mut self.quality, renderer, interval, work);
            if let Some((_, words)) = picked {
                log(&format!("placewright-browser: {words}"));
            }
        }
        self.restored(clock());
        Ok(())
    }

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
        let mut client = client_of(
            connection,
            pack,
            Some(&self.audio),
            self.size,
            Fetches::default(),
        )?;
        client
            .join_from(departure)
            .map_err(|error| JsError::new(&error))?;
        self.window.menu_open = false;
        self.window.tell(&mut client);
        let loader = pack.map(|pack| scene::loader(pack).report_to(client.fetches()));
        self.client = Some(client);
        self.world = WorldView::new(loader.map(|loader| feed_of(loader, &self.helpers)));
        self.world.set_detail(&self.quality.detail());
        self.scripts_started = false;
        self.loading = None;
        self.playing = false;
        self.ready = false;
        self.owes_picture = false;
        self.travelled = true;
        Ok(())
    }
}

/// The page of the client's own files that a provider sends a player back to once they are
/// done on the page they pay on.
fn shop_back() -> Option<String> {
    let location = web_sys::window()?.location();
    let (origin, path) = (location.origin().ok()?, location.pathname().ok()?);
    let (folder, _) = path.rsplit_once('/')?;
    Some(format!("{origin}{folder}/back.html"))
}
