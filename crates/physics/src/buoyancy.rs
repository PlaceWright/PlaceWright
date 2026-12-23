//! How the terrain's water holds up and slows what is in it.

use placewright_core::part::PartShape;
use placewright_terrain::CHUNK_STUDS;

use crate::sync::Physics;
use crate::terrain::water;
use crate::world::{BodyId, Motion, PhysicsWorld};

/// The density of terrain water, in the units of a material's density: a part less
/// dense floats in it, and one more dense sinks.
pub const WATER_DENSITY: f32 = 1.0;

/// How fast water slows what moves in it, per second, for a body as dense as water
/// and wholly in it. A body less dense, or less deep, is slowed in proportion to the
/// water it displaces against its own mass.
pub const WATER_DRAG: f32 = 10.0;

/// The most points of a body, along each of its axes, tested against the water.
const MOST_WET_POINTS: usize = 4;

/// The widest a body's share tested at one point is along each axis, in studs.
const WET_POINT_SPAN: f32 = 2.0;

impl<W: PhysicsWorld> Physics<W> {
    /// Gives each moving part in the terrain's water the push of the water it
    /// displaces, and slows it by the water's drag, for the step to come.
    ///
    /// A part is tested at up to [`MOST_WET_POINTS`] points along each of its axes,
    /// each standing for an equal share of its box, by how much of that share's
    /// upright span is in water at that point. The push on each point is the water's
    /// weight in that share of the part's volume, so a part tips to float as it
    /// would. Only parts whose box reaches a chunk that holds water are tested, and of
    /// those only the ones awake or in a chunk whose water just changed.
    pub(crate) fn buoy(&mut self) {
        let water = self
            .terrain
            .as_ref()
            .filter(|terrain| !terrain.water.is_empty());
        let Some(terrain) = water else {
            for id in std::mem::take(&mut self.buoyed) {
                let body = BodyId::Instance(id);
                self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                self.world.wake(body);
            }
            return;
        };
        let Ok(live) = terrain.live.try_borrow() else {
            return;
        };
        let grid = live.grid();
        let gravity = self.world.gravity();
        for (id, tracked) in &self.tracked {
            if tracked.desc.motion != Motion::Dynamic {
                continue;
            }
            let body = BodyId::Instance(*id);
            let Some(frame) = self.world.transform(body) else {
                continue;
            };
            let extent = tracked.desc.shape.extent(tracked.desc.size);
            let half = extent.map(|e| e.abs() / 2.0);
            let r = frame.rotation;
            let reach = [0, 1, 2].map(|i| (0..3).map(|j| r[i][j].abs() * half[j]).sum::<f32>());
            let low =
                [0, 1, 2].map(|i| ((frame.position[i] - reach[i]) / CHUNK_STUDS).floor() as i32);
            let high =
                [0, 1, 2].map(|i| ((frame.position[i] + reach[i]) / CHUNK_STUDS).floor() as i32);
            let changed = !terrain.water_changed.is_empty()
                && terrain
                    .water_changed
                    .iter()
                    .any(|c| (0..3).all(|axis| low[axis] <= c[axis] && c[axis] <= high[axis]));
            if !changed && self.world.is_asleep(body) {
                continue;
            }
            let in_water = terrain.water.any_in(low, high);
            if !in_water {
                if self.buoyed.remove(id) {
                    self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                }
                if changed {
                    self.world.wake(body);
                }
                continue;
            }

            // The push of the water, point by point.
            let counts = extent
                .map(|e| ((e.abs() / WET_POINT_SPAN).ceil() as usize).clamp(1, MOST_WET_POINTS));
            let share = [0, 1, 2].map(|axis| extent[axis].abs() / counts[axis] as f32);
            let upright = (0..3)
                .map(|j| r[1][j].abs() * share[j] / 2.0)
                .sum::<f32>()
                .max(1e-3);
            let points = counts[0] * counts[1] * counts[2];
            let mut wet_sum = 0.0;
            let mut torque = [0.0f32; 3];
            for a in 0..counts[0] {
                for b in 0..counts[1] {
                    for c in 0..counts[2] {
                        let local = [
                            -half[0] + share[0] * (a as f32 + 0.5),
                            -half[1] + share[1] * (b as f32 + 0.5),
                            -half[2] + share[2] * (c as f32 + 0.5),
                        ];
                        let offset =
                            [0, 1, 2].map(|i| (0..3).map(|j| r[i][j] * local[j]).sum::<f32>());
                        let point = [0, 1, 2].map(|i| frame.position[i] + offset[i]);
                        let (wet, reads) = water::wet_fraction(
                            grid,
                            point[0],
                            point[2],
                            point[1] - upright,
                            point[1] + upright,
                        );
                        self.water_reads += reads;
                        wet_sum += wet;
                        // An upward push at the point turns the part about its centre.
                        torque[0] -= offset[2] * wet;
                        torque[2] += offset[0] * wet;
                    }
                }
            }
            self.water_points += points as u64;
            let wet = wet_sum / points as f32;
            if wet <= 0.0 {
                if self.buoyed.remove(id) {
                    self.world.set_push(body, [0.0; 3], [0.0; 3], 0.0);
                }
                continue;
            }
            let volume = volume(tracked.desc.shape, extent);
            // The weight of the water in one point's share of the part.
            let each = WATER_DENSITY * volume / points as f32 * gravity;
            let force = [0.0, each * wet_sum, 0.0];
            // Round parts are pushed through their middle, which their points only
            // roughly stand for.
            let torque = match tracked.desc.shape {
                PartShape::Ball | PartShape::Cylinder => [0.0; 3],
                _ => torque.map(|t| t * each),
            };
            // The drag: velocities fall away at a rate set by the water the part
            // displaces against its own mass.
            let density = tracked.desc.surface.density.max(1e-3);
            let drag = WATER_DRAG * wet * WATER_DENSITY / density;
            self.world.set_push(body, force, torque, drag);
            self.buoyed.insert(*id);
            if changed {
                self.world.wake(body);
            }
        }
        let world = &mut self.world;
        let tracked = &self.tracked;
        self.buoyed.retain(|id| {
            let keep = tracked.contains_key(id);
            if !keep {
                world.set_push(BodyId::Instance(*id), [0.0; 3], [0.0; 3], 0.0);
            }
            keep
        });
    }
}

/// The volume of a part's solid, from the box it fills.
fn volume(shape: PartShape, [x, y, z]: [f32; 3]) -> f32 {
    let (x, y, z) = (x.abs(), y.abs(), z.abs());
    match shape {
        PartShape::Block => x * y * z,
        PartShape::Ball => std::f32::consts::PI / 6.0 * x * y * z,
        PartShape::Cylinder => std::f32::consts::PI / 4.0 * x * y * z,
        PartShape::Wedge => x * y * z / 2.0,
        PartShape::CornerWedge => x * y * z / 3.0,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::disallowed_types)] // The timing uses the wall clock.

    use std::cell::RefCell;

    use placewright_core::{DataModel, Value};
    use placewright_terrain::{Live, Material};

    use super::*;
    use placewright_core::value::CFrame;
    use placewright_terrain::Voxel;

    /// A tree with a `Workspace` holding a `Terrain` and a lake: water 5 voxels deep,
    /// 320 studs square, its top at 20, over a floor of grass; and 100 plastic blocks
    /// 4 studs a side in it, 12 studs apart.
    fn lake() -> (DataModel, Physics) {
        let classes = std::rc::Rc::new(placewright_classdata::class_db());
        let mut model = DataModel::new(classes);
        let workspace = model.create_service("Workspace").unwrap();
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, Some(workspace)).unwrap();
        let mut physics = Physics::new();
        physics.sync(&model);
        {
            let live = model.attached::<RefCell<Live>>(terrain).unwrap();
            let mut live = live.borrow_mut();
            let grid = live.grid_mut();
            grid.fill([-40, -2, -40], [39, -1, 39], Voxel::full(Material::GRASS));
            let water = Voxel {
                material: Material::AIR,
                solid: 0,
                liquid: 255,
            };
            grid.fill([-40, 0, -40], [39, 4, 39], water);
        }
        for i in 0..100 {
            let x = (i % 10) as f32 * 12.0 - 54.0;
            let z = (i / 10) as f32 * 12.0 - 54.0;
            let block = model.create("Part").unwrap();
            let at = CFrame::from_position([x, 19.0, z]);
            model.set(block, "CFrame", Value::CFrame(at)).unwrap();
            model.set(block, "Size", Value::Vector3([4.0; 3])).unwrap();
            model.set_parent(block, Some(workspace)).unwrap();
        }
        physics.sync(&model);
        while physics.terrain_chunks_waiting() > 0 {
            physics.sync(&model);
        }
        (model, physics)
    }

    #[test]
    fn every_block_of_the_lake_is_pushed() {
        let (_, mut physics) = lake();
        physics.buoy();
        assert_eq!(physics.buoyed.len(), 100);
        assert_eq!(physics.water_work().0, 800);
    }

    #[test]
    #[ignore = "a timing, for a release build: cargo test --release -p placewright-physics --lib -- --ignored --nocapture"]
    fn time_the_water_on_a_hundred_blocks() {
        let (_, mut physics) = lake();
        let rounds = 1000;
        let started = std::time::Instant::now();
        for _ in 0..rounds {
            physics.buoy();
        }
        let elapsed = started.elapsed();
        let (points, reads) = physics.water_work();
        eprintln!(
            "100 blocks in water: {:?} a step, {} points and {} voxels read",
            elapsed / rounds,
            points / u64::from(rounds),
            reads / u64::from(rounds)
        );
    }
}
