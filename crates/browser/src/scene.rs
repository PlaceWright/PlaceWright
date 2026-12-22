//! A static scene from a pack, until the browser client can join a game server: the
//! place as a client is first told of it, the default rig standing on the spawn
//! location, and the images both name, all fetched from the pack.
//!
//! This is a development aid for M7 slice 2's check, not the way a client gets a
//! place. The place's view reaches the client through its own connection, sent from
//! the loopback's far end as a game server would send it, so the client's tree is
//! filled by the same path a join fills it by. The rig is built on the client and
//! anchored, since no server owns it.

use placewright_client::Client;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{Loader, Location, Side};
use placewright_render::Renderer;
use placewright_rig::{bundled, Rig};
use placewright_roles::BUILD_ID;
use placewright_scene::images::ImageFeed;
use placewright_transport::{frame_len, Channel, Connection};

use crate::fetch::PageFetch;

/// The reference of the place shown: the view of the pack's start place, whatever its
/// id, as `placewright_assets::content::START_VIEW` names it.
const PLACE_VIEW: &str = "placewright://places/start/view";

/// Where the camera looks from and at, from the top of the spawn location.
const EYE: [f32; 3] = [0.0, 7.0, 13.0];
const LOOK: [f32; 3] = [0.0, 3.0, 0.0];

enum Stage {
    /// Waiting for the place's view and the rig.
    Fetching {
        loader: Loader,
        view: Option<Vec<u8>>,
        rig: Option<Vec<u8>>,
    },
    /// The view is sent; the rig is built once the client has applied it.
    Placing {
        loader: Loader,
        rig: Vec<u8>,
    },
    /// Shown; the images fill in as they come.
    Showing {
        feed: ImageFeed,
        images: usize,
    },
    Failed,
}

/// The scene a pack gives, as it arrives.
pub struct PackScene {
    stage: Stage,
    /// Whether every image asked for has come, said once.
    complete: bool,
}

/// A loader of the client pack at `url`, a folder or a `.pwpack` file, over the page's
/// `fetch`.
pub fn loader(url: &str) -> Loader {
    let location = if url.ends_with(".pwpack") {
        Location::Bundle(url.to_owned())
    } else {
        Location::Folder(url.trim_end_matches('/').to_owned())
    };
    Loader::new(Box::new(PageFetch), location)
        .expect_build(BUILD_ID)
        .expect_side(Side::Client)
}

impl PackScene {
    /// Starts fetching from the client pack at `url`, a folder or a `.pwpack` file.
    pub fn open(url: &str) -> PackScene {
        let mut loader = loader(url);
        loader.request(PLACE_VIEW);
        loader.request(bundled::DEFAULT_RIG);
        PackScene {
            stage: Stage::Fetching {
                loader,
                view: None,
                rig: None,
            },
            complete: false,
        }
    }

    /// Before the client's frame: takes what came, and sends the place's view to the
    /// client from the far end of its connection, or builds the rig once it is in.
    /// Returns what to log.
    pub fn before(
        &mut self,
        now: f64,
        client: &Client,
        far: &mut dyn Connection,
    ) -> Result<Vec<String>, String> {
        let mut said = Vec::new();
        match std::mem::replace(&mut self.stage, Stage::Failed) {
            Stage::Fetching {
                mut loader,
                mut view,
                mut rig,
            } => {
                for loaded in loader.poll(now) {
                    let bytes = loaded
                        .result
                        .map_err(|error| format!("cannot load `{}`: {error}", loaded.id))?;
                    if loaded.id == PLACE_VIEW {
                        view = Some(bytes);
                    } else {
                        rig = Some(bytes);
                    }
                }
                self.stage = match (view, rig) {
                    (Some(view), Some(rig)) => {
                        send_frames(&view, far)?;
                        said.push(format!(
                            "placewright-browser: the place and the rig came from the pack ({} and {} bytes)",
                            view.len(),
                            rig.len()
                        ));
                        Stage::Placing { loader, rig }
                    }
                    (view, rig) => Stage::Fetching { loader, view, rig },
                };
            }
            Stage::Placing { loader, rig } => {
                if client.replicated() == 0 {
                    self.stage = Stage::Placing { loader, rig };
                    return Ok(said);
                }
                let text = String::from_utf8(rig).map_err(|_| "the rig is not text")?;
                let rig = Rig::parse(&text).map_err(|error| format!("the rig: {error}"))?;
                stand(&mut client.runtime.model().borrow_mut(), &rig)?;
                self.stage = Stage::Showing {
                    feed: ImageFeed::new(loader),
                    images: 0,
                };
            }
            other => self.stage = other,
        }
        Ok(said)
    }

    /// The images, once the place shows.
    pub fn feed(&mut self) -> Option<&mut ImageFeed> {
        match &mut self.stage {
            Stage::Showing { feed, .. } => Some(feed),
            _ => None,
        }
    }

    /// After the client's frame: asks for the images the picture names and gives the
    /// renderer those that came. Returns what to warn of and what to log.
    pub fn images(
        &mut self,
        now: f64,
        frame: &placewright_render::Frame,
        renderer: &mut dyn Renderer,
    ) -> (Vec<String>, Vec<String>) {
        let Stage::Showing { feed, images } = &mut self.stage else {
            return (Vec::new(), Vec::new());
        };
        feed.want_frame(frame);
        let warnings = feed.poll(now);
        *images += feed.ready();
        feed.deliver(renderer);
        let mut said = Vec::new();
        if feed.pending() == 0 && !self.complete && *images > 0 {
            self.complete = true;
            said.push(format!(
                "placewright-browser: drew the place from the pack with {images} images"
            ));
        }
        (warnings, said)
    }

    /// Whether the place, the rig and every image they name are in.
    pub fn complete(&self) -> bool {
        self.complete
    }
}

/// Sends the frames of a place's view, as a game server sends them.
fn send_frames(mut bytes: &[u8], far: &mut dyn Connection) -> Result<(), String> {
    while !bytes.is_empty() {
        let len = frame_len(bytes)
            .map_err(|error| error.to_string())?
            .filter(|len| *len <= bytes.len())
            .ok_or("the place's view ends early")?;
        far.send(Channel::Reliable, &bytes[..len])
            .map_err(|error| format!("cannot give the client the place: {error:?}"))?;
        bytes = &bytes[len..];
    }
    Ok(())
}

fn child(model: &DataModel, parent: InstanceId, name: &str) -> Option<InstanceId> {
    model
        .children(parent)
        .ok()?
        .into_iter()
        .find(|id| model.name(*id).ok().as_deref() == Some(name))
}

/// Builds the rig standing on the spawn location, anchored, and puts the camera
/// behind it.
fn stand(model: &mut DataModel, rig: &Rig) -> Result<(), String> {
    let error = |error: placewright_core::Error| error.to_string();
    let workspace = model
        .service("Workspace")
        .ok_or("the place has no Workspace")?;
    let spawn = child(model, workspace, "SpawnLocation").ok_or("the place has no SpawnLocation")?;
    let (Ok(Value::CFrame(at)), Ok(Value::Vector3(size))) =
        (model.get(spawn, "CFrame"), model.get(spawn, "Size"))
    else {
        return Err("the spawn location has no place".to_owned());
    };
    let top = [
        at.position[0],
        at.position[1] + size[1] / 2.0,
        at.position[2],
    ];
    let character = rig.build(model).map_err(error)?;
    let root = child(model, character, "HumanoidRootPart").ok_or("the rig has no root part")?;
    let Ok(Value::CFrame(rest)) = model.get(root, "CFrame") else {
        return Err("the rig's root part has no place".to_owned());
    };
    let moved = CFrame::from_position([
        rest.position[0] + top[0],
        rest.position[1] + top[1],
        rest.position[2] + top[2],
    ]);
    model
        .set(root, "CFrame", Value::CFrame(moved))
        .map_err(error)?;
    model
        .set(root, "Anchored", Value::Bool(true))
        .map_err(error)?;
    model
        .set_parent(character, Some(workspace))
        .map_err(error)?;
    placewright_rig::assemble(model);

    let Ok(Value::Instance(Some(camera))) = model.get(workspace, "CurrentCamera") else {
        return Err("the client has no camera".to_owned());
    };
    let offset = |by: [f32; 3]| [top[0] + by[0], top[1] + by[1], top[2] + by[2]];
    let view = CFrame::look_at(offset(EYE), offset(LOOK), [0.0, 1.0, 0.0]);
    model
        .set(camera, "CFrame", Value::CFrame(view))
        .map_err(error)?;
    Ok(())
}
