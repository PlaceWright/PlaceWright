//! Particles, beams, trails and lights: the instances that show them, read from the
//! tree and run from frame to frame.
//!
//! A host keeps one [`EffectsCache`] and asks it for each frame's [`Effects`]. It keeps
//! a list of the effects in the tree, found again only when something was moved in it,
//! and each one's settings, read again only when one of its properties changed. A place
//! with no effects costs a comparison of two numbers a frame.
//!
//! Effects run on the client alone and by the time it passes: nothing of a particle is
//! told to a server or kept in the tree.

mod curve;
mod emitter;
pub mod images;
pub(crate) mod math;
mod read;
mod ribbon;

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::effects::EffectCommand;
use placewright_core::workspace::wind;
use placewright_core::{DataModel, InstanceId, Reader};
use placewright_render::{
    Camera, Detail, EffectBatch, EffectKind, Effects, LightShape, LocalLight, Transform,
};

use crate::transform;

use emitter::{Eye, Settings, Source, System, World};
use math::{dot, length, sub, Random, Vector};

/// How long what cannot be seen is left before it is moved on, in seconds.
const UNSEEN_STEP: f32 = 0.25;
/// The longest a frame is taken to last, in seconds: after a stop, effects go on from
/// where they were.
const LONGEST_FRAME: f64 = 0.5;

/// An emitter's settings and what it has given off.
struct Emitter {
    settings: Settings,
    system: System,
}

/// What an instance shows.
enum Shown {
    /// A `ParticleEmitter`, `Fire`, `Smoke` or `Sparkles`.
    Particles(Vec<Emitter>),
    Beam {
        settings: Box<ribbon::BeamSettings>,
        ends: [Option<InstanceId>; 2],
        /// How far along the image is, in cycles.
        offset: f32,
    },
    Trail {
        settings: Box<ribbon::TrailSettings>,
        ends: [Option<InstanceId>; 2],
        trail: ribbon::Trail,
    },
    Light(read::Light),
}

/// One effect of the tree.
struct Effect {
    class: Class,
    /// The instance's edits when its settings were read.
    edits: u32,
    shown: Shown,
    /// Where what it is on was in the last frame, for how fast it moves.
    was: Option<Vector>,
    /// The time not yet run, while it is out of sight.
    owed: f32,
}

/// An explosion that has gone off: it burns out by itself, whatever becomes of its
/// instance.
struct Blast {
    emitters: Vec<Emitter>,
    source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    ParticleEmitter,
    Fire,
    Smoke,
    Sparkles,
    Explosion,
    Beam,
    Trail,
    PointLight,
    SpotLight,
    SurfaceLight,
}

impl Class {
    fn named(name: &str) -> Option<Class> {
        Some(match name {
            "ParticleEmitter" => Class::ParticleEmitter,
            "Fire" => Class::Fire,
            "Smoke" => Class::Smoke,
            "Sparkles" => Class::Sparkles,
            "Explosion" => Class::Explosion,
            "Beam" => Class::Beam,
            "Trail" => Class::Trail,
            "PointLight" => Class::PointLight,
            "SpotLight" => Class::SpotLight,
            "SurfaceLight" => Class::SurfaceLight,
            _ => return None,
        })
    }
}

/// The effects of a place, run from frame to frame.
pub struct EffectsCache {
    effects: BTreeMap<InstanceId, Effect>,
    blasts: Vec<Blast>,
    /// The explosions seen, so each goes off once.
    seen: Vec<InstanceId>,
    /// The tree's moves when the list of effects was made.
    moves: Option<u64>,
    detail: Detail,
    random: Random,
    out: Rc<Effects>,
    order: Vec<(f32, u32)>,
}

impl Default for EffectsCache {
    fn default() -> Self {
        EffectsCache {
            effects: BTreeMap::new(),
            blasts: Vec::new(),
            seen: Vec::new(),
            moves: None,
            detail: Detail::FULL,
            random: Random::new(0x2545_f491),
            out: Rc::default(),
            order: Vec::new(),
        }
    }
}

/// Where an attachment or a part is in the world, how large it is, and the part.
fn source(model: &DataModel, id: InstanceId) -> Option<(Source, InstanceId)> {
    let own = transform(model, id)?;
    if model.is_a(id, "BasePart") == Ok(true) {
        let size = model.read(id).vector("Size").unwrap_or_default();
        let source = Source {
            transform: own,
            size,
            velocity: [0.0; 3],
        };
        return Some((source, id));
    }
    if model.is_a(id, "Attachment") != Ok(true) {
        return None;
    }
    let (outer, part) = source(model, model.parent(id).ok()??)?;
    let outer = outer.transform;
    let columns = [0, 1, 2].map(|column| outer.direction_to_world(own.axis(column)));
    let transform = Transform {
        position: outer.point_to_world(own.position),
        rotation: [0, 1, 2].map(|row| [columns[0][row], columns[1][row], columns[2][row]]),
    };
    let source = Source {
        transform,
        size: [0.0; 3],
        velocity: [0.0; 3],
    };
    Some((source, part))
}

/// What of the world an eye can see, roughly: a cone round its look.
struct View {
    eye: Vector,
    /// How far to the side of the look the picture reaches, if that is as far everywhere.
    aside: Option<f32>,
    look: Vector,
    sin: f32,
    cos: f32,
    reach: f32,
}

impl View {
    fn new(camera: &Camera, reach: f32) -> View {
        // Wide enough for the corners of a picture two and a half times as wide as it
        // is high.
        let [wide, high] = camera.half_size(2.5);
        let reaches = wide.hypot(high);
        let corner = reaches.atan();
        View {
            eye: camera.transform.position,
            aside: camera.parallel.map(|_| reaches),
            look: camera.transform.look(),
            sin: corner.sin(),
            cos: corner.cos(),
            reach,
        }
    }

    /// How far a ball is, or `None` if none of it can be seen.
    fn sees(&self, middle: Vector, radius: f32) -> Option<f32> {
        let to = sub(middle, self.eye);
        let far = length(to);
        if far <= radius {
            return Some(0.0);
        }
        if far - radius > self.reach {
            return None;
        }
        let ahead = dot(to, self.look);
        let aside = (far * far - ahead * ahead).max(0.0).sqrt();
        if let Some(reaches) = self.aside {
            let seen = ahead > -radius && aside - radius <= reaches;
            return seen.then_some(far - radius);
        }
        // How far outside the cone's side the middle is.
        (aside * self.cos - ahead * self.sin <= radius).then_some(far - radius)
    }
}

/// What reading one effect gives the frame.
struct Frame<'a> {
    model: &'a DataModel,
    view: View,
    eye: Eye,
    passed: f32,
    world: World,
    random: &'a mut Random,
    order: &'a mut Vec<(f32, u32)>,
    out: &'a mut Effects,
}

impl EffectsCache {
    pub fn new() -> EffectsCache {
        EffectsCache::default()
    }

    /// How much is shown from now on: the budget of particles, how far effects show and
    /// how many lights there are.
    pub fn set_detail(&mut self, detail: &Detail) {
        self.detail = *detail;
    }

    /// How many particles there are.
    pub fn particles(&self) -> usize {
        let of = |emitters: &Vec<Emitter>| {
            emitters
                .iter()
                .map(|emitter| emitter.system.count())
                .sum::<usize>()
        };
        let effects = self.effects.values().map(|effect| match &effect.shown {
            Shown::Particles(emitters) => of(emitters),
            _ => 0,
        });
        effects.sum::<usize>()
            + self
                .blasts
                .iter()
                .map(|blast| of(&blast.emitters))
                .sum::<usize>()
    }

    /// Lets `passed` seconds go by and gives the effects to draw, or `None` where there
    /// are none. `asked` is what scripts asked of them since the last time.
    pub fn read(
        &mut self,
        model: &DataModel,
        camera: &Camera,
        passed: f64,
        asked: &[EffectCommand],
    ) -> Option<Rc<Effects>> {
        if self.moves != Some(model.moves()) {
            self.moves = Some(model.moves());
            self.find(model);
        }
        if self.effects.is_empty() && self.blasts.is_empty() {
            self.out = Rc::default();
            return None;
        }
        model.service("Workspace")?;
        let wind = wind(model);
        let live = self.particles();
        // The last frame's is let go of by now, so its room is used again.
        let mut out = Rc::try_unwrap(std::mem::take(&mut self.out)).unwrap_or_default();
        out.sprites.clear();
        out.ribbons.clear();
        out.batches.clear();
        out.lights.clear();
        let mut frame = Frame {
            model,
            view: View::new(camera, self.detail.effects_reach),
            eye: Eye {
                transform: Transform {
                    position: camera.seen_from(),
                    ..camera.transform
                },
            },
            passed: passed.clamp(0.0, LONGEST_FRAME) as f32,
            world: World {
                wind: if wind.iter().all(|n| n.is_finite()) {
                    wind
                } else {
                    [0.0; 3]
                },
                rate: self.detail.particle_rate,
                room: self.detail.particles.saturating_sub(live),
            },
            random: &mut self.random,
            order: &mut self.order,
            out: &mut out,
        };
        for (id, effect) in &mut self.effects {
            frame.refresh(*id, effect);
        }
        for command in asked {
            frame.obey(command, &mut self.effects);
        }
        for (id, effect) in &mut self.effects {
            frame.run(*id, effect);
        }
        self.blasts.retain_mut(|blast| frame.burn(blast));
        let eye = camera.transform.position;
        let near = |light: &LocalLight| length(sub(light.transform.position, eye)) - light.range;
        out.lights.sort_by(|a, b| near(a).total_cmp(&near(b)));
        self.out = Rc::new(out);
        Some(Rc::clone(&self.out))
    }

    /// Makes the list of effects anew, keeping what those still there have shown.
    fn find(&mut self, model: &DataModel) {
        let mut before = std::mem::take(&mut self.effects);
        let seen = std::mem::take(&mut self.seen);
        let Some(workspace) = model.service("Workspace") else {
            return;
        };
        for id in model.descendants(workspace).unwrap_or_default() {
            let Some(class) = model
                .class_name(id)
                .ok()
                .and_then(|name| Class::named(&name))
            else {
                continue;
            };
            if class == Class::Explosion {
                self.seen.push(id);
                if !seen.contains(&id) {
                    self.blasts.push(blast(model.read(id), &mut self.random));
                }
                continue;
            }
            let effect = before
                .remove(&id)
                .unwrap_or_else(|| effect(model.read(id), class));
            self.effects.insert(id, effect);
        }
    }
}

fn blast(of: Reader<'_>, random: &mut Random) -> Blast {
    let source = Source {
        transform: Transform::at(of.vector("Position").unwrap_or_default()),
        size: [0.0; 3],
        velocity: [0.0; 3],
    };
    let emitters = read::explosion(of).map(|(settings, count)| {
        let mut system = System::default();
        // One that cannot be seen has nothing to show.
        if settings.hidden < 1.0 {
            system.emit(&settings, &source, count, count, random);
        }
        Emitter { settings, system }
    });
    Blast {
        emitters: emitters.into(),
        source,
    }
}

/// What an instance shows, by its class and its properties.
fn shown(of: Reader<'_>, class: Class) -> Shown {
    let fresh = |settings| Emitter {
        settings,
        system: System::default(),
    };
    let ends = || [of.instance("Attachment0"), of.instance("Attachment1")];
    match class {
        Class::Fire => Shown::Particles(read::fire(of).map(fresh).into()),
        Class::Smoke => Shown::Particles(vec![fresh(read::smoke(of))]),
        Class::Sparkles => Shown::Particles(vec![fresh(read::sparkles(of))]),
        Class::ParticleEmitter | Class::Explosion => {
            Shown::Particles(vec![fresh(read::emitter(of))])
        }
        Class::Beam => Shown::Beam {
            settings: Box::new(read::beam(of)),
            ends: ends(),
            offset: 0.0,
        },
        Class::Trail => Shown::Trail {
            settings: Box::new(read::trail(of)),
            ends: ends(),
            trail: ribbon::Trail::default(),
        },
        Class::PointLight => Shown::Light(read::light(of, "PointLight")),
        Class::SpotLight => Shown::Light(read::light(of, "SpotLight")),
        Class::SurfaceLight => Shown::Light(read::light(of, "SurfaceLight")),
    }
}

fn effect(of: Reader<'_>, class: Class) -> Effect {
    Effect {
        class,
        edits: of.model.edits(of.id).unwrap_or_default(),
        shown: shown(of, class),
        was: None,
        owed: 0.0,
    }
}

impl Frame<'_> {
    /// Reads an effect's settings again if a property of it has changed.
    fn refresh(&self, id: InstanceId, effect: &mut Effect) {
        let Ok(edits) = self.model.edits(id) else {
            return;
        };
        if effect.edits == edits {
            return;
        }
        effect.edits = edits;
        let model = self.model;
        match (&mut effect.shown, shown(model.read(id), effect.class)) {
            (Shown::Particles(old), Shown::Particles(new)) => {
                for (old, new) in old.iter_mut().zip(new) {
                    old.settings = new.settings;
                }
            }
            (
                Shown::Beam { settings, ends, .. },
                Shown::Beam {
                    settings: new_settings,
                    ends: new_ends,
                    ..
                },
            ) => {
                *settings = new_settings;
                *ends = new_ends;
            }
            (
                Shown::Trail {
                    settings,
                    ends,
                    trail,
                },
                Shown::Trail {
                    settings: new_settings,
                    ends: new_ends,
                    ..
                },
            ) => {
                *settings = new_settings;
                if *ends != new_ends {
                    trail.clear();
                    *ends = new_ends;
                }
            }
            (old, new) => *old = new,
        }
    }

    fn obey(&mut self, command: &EffectCommand, effects: &mut BTreeMap<InstanceId, Effect>) {
        match *command {
            EffectCommand::Emit { emitter, count } => {
                let Some(source) = self.source(emitter) else {
                    return;
                };
                if let Some(Shown::Particles(emitters)) =
                    effects.get_mut(&emitter).map(|effect| &mut effect.shown)
                {
                    for emitter in emitters {
                        let before = emitter.system.count();
                        emitter.system.emit(
                            &emitter.settings,
                            &source,
                            count as usize,
                            self.world.room,
                            self.random,
                        );
                        let more = emitter.system.count() - before;
                        self.world.room = self.world.room.saturating_sub(more);
                    }
                }
            }
            EffectCommand::Clear { effect } => {
                match effects.get_mut(&effect).map(|effect| &mut effect.shown) {
                    Some(Shown::Particles(emitters)) => {
                        for emitter in emitters {
                            emitter.system.clear();
                        }
                    }
                    Some(Shown::Trail { trail, .. }) => trail.clear(),
                    _ => {}
                }
            }
            EffectCommand::TextureOffset { beam, offset } => {
                if let Some(Shown::Beam {
                    offset: now,
                    settings,
                    ..
                }) = effects.get_mut(&beam).map(|effect| &mut effect.shown)
                {
                    if settings.look.image.is_some() && offset.is_finite() {
                        *now = offset;
                    }
                }
            }
        }
    }

    /// Where what an effect is on is.
    fn source(&self, effect: InstanceId) -> Option<Source> {
        let parent = self.model.parent(effect).ok()??;
        Some(source(self.model, parent)?.0)
    }

    fn attachments(&self, ends: &[Option<InstanceId>; 2]) -> Option<[Transform; 2]> {
        let workspace = self.model.service("Workspace")?;
        let at = |id: Option<InstanceId>| {
            let id = id?;
            let (source, part) = source(self.model, id)?;
            (self.model.is_descendant_of(part, workspace) == Ok(true)).then_some(source.transform)
        };
        Some([at(ends[0])?, at(ends[1])?])
    }

    /// Runs one effect for the frame and adds what it shows.
    fn run(&mut self, id: InstanceId, effect: &mut Effect) {
        match &mut effect.shown {
            Shown::Particles(emitters) => {
                let parent = self.model.parent(id).ok().flatten();
                let Some((mut source, part)) = parent.and_then(|parent| source(self.model, parent))
                else {
                    // It is on nothing that gives off particles.
                    for emitter in emitters {
                        emitter.system.clear();
                    }
                    return;
                };
                if emitters
                    .iter()
                    .any(|emitter| emitter.settings.inheritance != 0.0)
                {
                    source.velocity = self.velocity(part, &source, effect.was);
                }
                if effect.class != Class::ParticleEmitter {
                    // The older ones give off from the middle of their part.
                    source.size = [0.0; 3];
                }
                effect.was = Some(source.transform.position);
                effect.owed += self.passed;
                let seen = emitters.iter().any(|emitter| {
                    let (middle, radius) = emitter.system.bounds();
                    let wide = radius + length(source.size) / 2.0;
                    self.view.sees(middle, wide).is_some()
                        || self
                            .view
                            .sees(source.transform.position, wide + 4.0)
                            .is_some()
                });
                if !seen && effect.owed < UNSEEN_STEP {
                    return;
                }
                let passed = std::mem::take(&mut effect.owed);
                for emitter in emitters {
                    self.particles(emitter, &source, passed);
                }
            }
            Shown::Beam {
                settings,
                ends,
                offset,
            } => {
                *offset = (*offset - settings.speed * self.passed).rem_euclid(1.0);
                if !settings.look.enabled || settings.look.hidden >= 1.0 {
                    return;
                }
                let Some([from, to]) = self.attachments(ends) else {
                    return;
                };
                let (a, b) = (from.position, to.position);
                let middle = math::between(a, b, 0.5);
                let wide = length(sub(a, b)) / 2.0
                    + settings.curves[0].abs().max(settings.curves[1].abs())
                    + settings.widths[0].max(settings.widths[1]);
                if self.view.sees(middle, wide).is_none() {
                    return;
                }
                let start = self.out.ribbons.len();
                let eye = self.eye.transform.position;
                ribbon::beam(settings, &from, &to, *offset, eye, &mut self.out.ribbons);
                self.batch(
                    EffectKind::Ribbons,
                    start,
                    &settings.look.image,
                    middle,
                    settings.look.nearer,
                );
            }
            Shown::Trail {
                settings,
                ends,
                trail,
            } => {
                let at = self
                    .attachments(ends)
                    .map(|[a, b]| [a.position, b.position]);
                trail.step(settings, at, self.passed);
                if settings.look.hidden >= 1.0 {
                    return;
                }
                let start = self.out.ribbons.len();
                let eye = self.eye.transform.position;
                if let Some(middle) = trail.show(settings, eye, &mut self.out.ribbons) {
                    self.batch(
                        EffectKind::Ribbons,
                        start,
                        &settings.look.image,
                        middle,
                        settings.look.nearer,
                    );
                }
            }
            Shown::Light(light) => {
                if !light.enabled {
                    return;
                }
                let Some(source) = self.source(id) else {
                    return;
                };
                let placed = light.placed(&source);
                let wide = match placed.shape {
                    LightShape::Surface { size, .. } => size[0].hypot(size[1]) / 2.0,
                    _ => 0.0,
                };
                let reaches = placed.range + wide;
                if placed.range > 0.0
                    && placed.brightness > 0.0
                    && self.view.sees(placed.transform.position, reaches).is_some()
                {
                    self.out.lights.push(placed);
                }
            }
        }
    }

    /// How fast a part moves: as the physics has it, or for one a script moves, by how
    /// far it has come since the last frame.
    fn velocity(&self, part: InstanceId, source: &Source, was: Option<Vector>) -> Vector {
        let model = self.model;
        let told = model
            .read(part)
            .vector("AssemblyLinearVelocity")
            .unwrap_or_default();
        if told != [0.0; 3] && told.iter().all(|n| n.is_finite()) {
            return told;
        }
        match was {
            Some(was) if self.passed > 0.0 => {
                math::scale(sub(source.transform.position, was), 1.0 / self.passed)
            }
            _ => [0.0; 3],
        }
    }

    /// Runs one emitter for `passed` seconds and adds the particles that can be seen.
    fn particles(&mut self, emitter: &mut Emitter, source: &Source, passed: f32) {
        let Emitter { settings, system } = emitter;
        let before = system.count();
        system.step(settings, source, passed, &self.world, self.random);
        let more = system.count().saturating_sub(before);
        self.world.room = self.world.room.saturating_sub(more);
        let (middle, radius) = system.bounds();
        if system.count() == 0
            || settings.image.is_none()
            || settings.hidden >= 1.0
            || self.view.sees(middle, radius).is_none()
        {
            return;
        }
        let start = self.out.sprites.len();
        system.show(
            settings,
            source,
            &self.eye,
            self.order,
            &mut self.out.sprites,
        );
        self.batch(
            EffectKind::Sprites,
            start,
            &settings.image,
            middle,
            settings.nearer,
        );
    }

    /// Burns an explosion on, and says whether there is any of it left.
    fn burn(&mut self, blast: &mut Blast) -> bool {
        let Blast { emitters, source } = blast;
        for emitter in emitters.iter_mut() {
            self.particles(emitter, source, self.passed);
        }
        emitters.iter().any(|emitter| emitter.system.count() > 0)
    }

    /// Makes one batch of what was added from `start` on.
    fn batch(
        &mut self,
        kind: EffectKind,
        start: usize,
        image: &Option<Rc<str>>,
        middle: Vector,
        nearer: f32,
    ) {
        let end = match kind {
            EffectKind::Sprites => self.out.sprites.len(),
            EffectKind::Ribbons => self.out.ribbons.len(),
        };
        if end > start {
            self.out.batches.push(EffectBatch {
                kind,
                range: start as u32..end as u32,
                image: image.clone(),
                middle,
                nearer,
            });
        }
    }
}
