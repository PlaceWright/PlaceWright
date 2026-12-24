//! The meshes parts collide as, fetched from the game's pack as parts that need them
//! come. Until one has come its parts collide as their boxes.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use placewright_core::made::Made;
use placewright_core::DataModel;
use placewright_pack::{Loaded, Loader};
use placewright_physics::MeshShape;

use crate::World;

/// Feeds a physics world the meshes its parts collide as.
pub struct MeshFeed {
    loader: Loader,
    /// What has not come yet, and whether a part is to collide as it.
    asked: BTreeMap<Rc<str>, bool>,
    /// What has come and is not yet cut into hulls.
    arrived: VecDeque<Loaded>,
}

impl MeshFeed {
    /// Takes meshes from a loader over the game's pack.
    pub fn new(loader: Loader) -> MeshFeed {
        MeshFeed {
            loader,
            asked: BTreeMap::new(),
            arrived: VecDeque::new(),
        }
    }

    /// Asks for the meshes first needed since the last call and hands over one that has
    /// come: cutting a large one into hulls takes a while, so the next waits for the
    /// next call. The host calls it between steps; `now` is its clock in seconds.
    /// Returns a warning for a mesh that cannot be had, whose parts stay boxes.
    pub fn run(&mut self, model: &DataModel, world: &World, now: f64) -> Option<String> {
        let made = Made::of(model);
        let wanted: Vec<Rc<str>> = world.borrow().wanted_meshes().collect();
        // Scripts ask for meshes too, to work on, and for images.
        let by_scripts = made.take_wanted().into_iter().map(|name| (name, false));
        for (name, collides) in wanted
            .into_iter()
            .map(|name| (name, true))
            .chain(by_scripts)
        {
            let collides_too = self.asked.entry(Rc::clone(&name)).or_insert_with(|| {
                self.loader.request(&name);
                false
            });
            *collides_too |= collides;
        }
        self.arrived.extend(self.loader.poll(now));
        let Loaded { id, result } = self.arrived.pop_front()?;
        // One changed for another and back is asked for again.
        let collides = self.asked.remove(id.as_str()).unwrap_or(true);
        if made.is_awaited(&id) {
            let came = result.as_ref().map(|bytes| Rc::from(&**bytes));
            made.give(&id, came.map_err(|error| error.to_string()));
        }
        if !collides {
            return None;
        }
        let read = result
            .map_err(|error| error.to_string())
            .and_then(|bytes| placewright_mesh::read(&bytes).map_err(|error| error.to_string()));
        let mut world = world.borrow_mut();
        match read {
            Ok(mesh) => {
                let corners: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
                let shape = MeshShape {
                    corners: &corners,
                    triangles: &mesh.triangles,
                };
                world.give_mesh(model, &id, Some(shape));
                None
            }
            Err(error) => {
                world.give_mesh(model, &id, None);
                Some(format!(
                    "cannot load the mesh `{id}` to collide as: {error}"
                ))
            }
        }
    }

    /// How many meshes are asked for and not yet handed over.
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.arrived.len()
    }
}
