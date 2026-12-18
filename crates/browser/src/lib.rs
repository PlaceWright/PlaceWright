//! The browser client: the same [`Client`] the native player runs, in a WebAssembly
//! module that a page starts and gives frames.
//!
//! The page loads the module, hands the WASI functions its memory, and calls
//! [`start`] with its canvas. Each `requestAnimationFrame` it calls
//! [`BrowserClient::frame`]. Everything after startup is the shared client and
//! renderer; what is the browser's own is where time, output and the surface come
//! from, and the frame loop, which the page holds.
//!
//! The client has no game server to join yet: it is connected to a loopback whose far
//! end a game server would hold. Started with no pack, its tree holds only its own
//! camera and the picture is the empty scene. Started with the URL of a client pack,
//! it shows the [static scene](scene) the pack gives: the place's view, sent from the
//! far end as a server would send it, the default rig and the images, all fetched
//! through the pack loader over the page's [`fetch`](fetch::PageFetch). Its Luau state
//! runs [`GREETING`].
#![cfg(target_arch = "wasm32")]

mod c_runtime;
mod fetch;
mod scene;

use placewright_client::Client;
use placewright_render::{Color, Frame, Renderer, WgpuRenderer};
use placewright_script::{Outcome, OutputLevel};
use placewright_simulation::pace::Pace;
use placewright_transport::{Connection, Connector, Listener};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use scene::PackScene;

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

/// The client in a page, and what draws its picture to the canvas.
#[wasm_bindgen]
pub struct BrowserClient {
    client: Client,
    renderer: WgpuRenderer,
    pace: Pace,
    /// The page's clock at the last frame, in seconds.
    last_frame: Option<f64>,
    frames: u32,
    /// The far end of the client's connection, held so that it stays open, and what
    /// a static scene is sent from.
    far_end: (Box<dyn Listener>, Option<Box<dyn Connection>>),
    /// The static scene from a pack, if the page named one.
    scene: Option<PackScene>,
}

/// The page's clock, in seconds: `performance.now()`, the clock `requestAnimationFrame`
/// gives its time in.
fn page_clock() -> Result<impl Fn() -> f64, JsError> {
    let performance = web_sys::window()
        .and_then(|window| window.performance())
        .ok_or_else(|| JsError::new("the page has no clock"))?;
    Ok(move || performance.now() / 1000.0)
}

/// Where the client's output goes: the console. A script's error is a console error.
fn console(level: OutputLevel, text: &str) {
    let text = JsValue::from_str(text);
    match level {
        OutputLevel::Print => web_sys::console::log_1(&text),
        OutputLevel::Warn => web_sys::console::warn_1(&text),
        OutputLevel::Error => web_sys::console::error_1(&text),
    }
}

/// Startup: makes the client and the renderer for `canvas`, and runs [`GREETING`].
/// With `pack`, the URL of a client pack, starts fetching the static scene it gives.
/// The one place the browser client chooses what stands behind the client's
/// connection.
#[wasm_bindgen]
pub async fn start(
    canvas: HtmlCanvasElement,
    pack: Option<String>,
) -> Result<BrowserClient, JsError> {
    c_runtime::initialise();
    std::panic::set_hook(Box::new(|info| {
        web_sys::console::error_1(&JsValue::from_str(&format!("placewright-browser: {info}")));
    }));

    // No game server yet: a loopback whose far end is held and never speaks.
    let network = placewright_transport::LoopbackNetwork::new();
    let mut listener = network.listen("local:browser")?;
    let connection = network.connector().connect("local:browser")?;
    let far = listener.accept();
    let client =
        Client::new(connection, console, page_clock()?).map_err(|error| JsError::new(&error))?;

    let (width, height) = (canvas.width().max(1), canvas.height().max(1));
    let renderer = WgpuRenderer::new(wgpu::SurfaceTarget::Canvas(canvas), width, height).await?;
    client
        .runtime
        .set_viewport_size([width as f32, height as f32]);
    web_sys::console::log_1(&JsValue::from_str(&format!(
        "placewright-browser: drawing with {}",
        renderer.description()
    )));
    if client.runtime.run_source("Greeting", GREETING) == Outcome::Failed {
        return Err(JsError::new("the greeting script failed"));
    }
    Ok(BrowserClient {
        client,
        renderer,
        pace: Pace::default(),
        last_frame: None,
        frames: 0,
        far_end: (Box::new(listener), far),
        scene: pack.as_deref().map(PackScene::open),
    })
}

#[wasm_bindgen]
impl BrowserClient {
    /// One frame, at `now`, the time `requestAnimationFrame` gave, in milliseconds:
    /// the client's frame, then the picture of its tree.
    pub fn frame(&mut self, now: f64) -> Result<(), JsError> {
        let now = now / 1000.0;
        let passed = (now - self.last_frame.replace(now).unwrap_or(now)).clamp(0.0, 0.25);
        let steps = self.pace.steps_due(now);
        if let (Some(scene), Some(far)) = (self.scene.as_mut(), self.far_end.1.as_deref_mut()) {
            for line in scene
                .before(now, &self.client, far)
                .map_err(|error| JsError::new(&error))?
            {
                web_sys::console::log_1(&JsValue::from_str(&line));
            }
        }
        self.client
            .frame(steps, passed)
            .map_err(|error| JsError::new(&error))?;
        let frame = {
            let model = self.client.runtime.model().borrow();
            Frame {
                clear: BACKGROUND,
                camera: placewright_scene::camera(&model).unwrap_or_default(),
                lighting: placewright_scene::lighting(&model),
                blocks: placewright_scene::blocks(&model),
                pointer: None,
            }
        };
        if let Some(scene) = self.scene.as_mut() {
            let (warnings, said) =
                scene.images(now, &frame.blocks, &frame.lighting, &mut self.renderer);
            for line in warnings {
                web_sys::console::warn_1(&JsValue::from_str(&format!(
                    "placewright-browser: {line}"
                )));
            }
            for line in said {
                web_sys::console::log_1(&JsValue::from_str(&line));
            }
        }
        self.renderer.render(&frame);
        self.frames += 1;
        Ok(())
    }

    /// Takes the canvas's new size in pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.renderer.resize(width, height);
        self.client
            .runtime
            .set_viewport_size([width as f32, height as f32]);
    }

    /// Whether the static scene from a pack is drawn whole: the place, the rig and
    /// every image they name. False with no pack.
    pub fn shown(&self) -> bool {
        self.scene.as_ref().is_some_and(PackScene::complete)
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
