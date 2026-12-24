//! Particles: what an emitter gives off, how each particle moves, and how it shows.
//!
//! One [`System`] is what one emitter gives off. A `ParticleEmitter` has one; a
//! `Fire`, `Smoke`, `Sparkles` or an explosion has one for each part of its look, with
//! settings of our own.

use std::rc::Rc;

use placewright_render::{Sprite, Transform};

use super::curve::{packed, Colors, Curve};
use super::math::{
    add, along, between, cross, direction, dot, hashed, length, mix, scale, sub, turned, unit,
    Random, Vector,
};

/// How many particles one emitter gives off a second at the most, as documented.
pub const MOST_RATE: f32 = 400.0;
/// How long a particle lives at the most, as documented.
pub const MOST_LIFETIME: f32 = 20.0;
/// The fastest a flipbook plays, as documented.
const MOST_FRAMES: f32 = 30.0;
/// The longest step particles are moved in, in seconds: a curved path keeps its shape.
const STEP: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    FacingCamera,
    FacingCameraWorldUp,
    VelocityParallel,
    VelocityPerpendicular,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Box,
    Sphere,
    Cylinder,
    Disc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InOut {
    Outward,
    Inward,
    InAndOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Loop,
    OneShot,
    PingPong,
    Random,
}

/// How a sheet of frames is played.
#[derive(Clone, Debug, PartialEq)]
pub struct Flipbook {
    /// How many frames across and down the image holds.
    pub across: u32,
    pub down: u32,
    pub play: Play,
    pub rate: [f32; 2],
    pub start_random: bool,
    pub blend: bool,
}

/// All that sets how an emitter's particles look and move.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub image: Option<Rc<str>>,
    pub enabled: bool,
    pub rate: f32,
    pub lifetime: [f32; 2],
    pub speed: [f32; 2],
    /// Degrees either way about the two axes across the direction of emission.
    pub spread: [f32; 2],
    pub acceleration: Vector,
    pub drag: f32,
    pub wind: bool,
    pub inheritance: f32,
    pub locked: bool,
    pub time_scale: f32,
    /// Degrees, counterclockwise.
    pub rotation: [f32; 2],
    pub spin: [f32; 2],
    /// How wide a particle is.
    pub size: Curve,
    /// What the size of a particle given off now is multiplied by all its life.
    pub scale: f32,
    pub transparency: Curve,
    pub squash: Curve,
    pub erosion: Curve,
    pub color: Colors,
    pub emission: f32,
    pub influence: f32,
    pub brightness: f32,
    pub nearer: f32,
    /// How much it is hidden on this client alone.
    pub hidden: f32,
    pub orientation: Orientation,
    /// The face it gives off from, by its number in `NormalId`.
    pub face: u32,
    pub shape: Shape,
    pub surface: bool,
    pub in_out: InOut,
    pub partial: f32,
    pub flipbook: Option<Flipbook>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            image: None,
            enabled: true,
            rate: 20.0,
            lifetime: [5.0, 10.0],
            speed: [5.0, 5.0],
            spread: [0.0; 2],
            acceleration: [0.0; 3],
            drag: 0.0,
            wind: false,
            inheritance: 0.0,
            locked: false,
            time_scale: 1.0,
            rotation: [0.0; 2],
            spin: [0.0; 2],
            size: Curve::flat(1.0),
            scale: 1.0,
            transparency: Curve::flat(0.0),
            squash: Curve::flat(0.0),
            erosion: Curve::flat(0.0),
            color: Colors::flat([1.0; 3]),
            emission: 0.0,
            influence: 0.0,
            brightness: 1.0,
            nearer: 0.0,
            hidden: 0.0,
            orientation: Orientation::FacingCamera,
            face: 1,
            shape: Shape::Box,
            surface: false,
            in_out: InOut::Outward,
            partial: 1.0,
            flipbook: None,
        }
    }
}

/// Where an emitter is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub transform: Transform,
    /// The part's size, or nothing for a point.
    pub size: Vector,
    /// How fast what it is on moves, if that is known otherwise than by its place.
    pub velocity: Vector,
}

#[derive(Clone, Copy, Debug)]
struct Particle {
    position: Vector,
    velocity: Vector,
    age: f32,
    life: f32,
    /// Radians, clockwise.
    angle: f32,
    spin: f32,
    scale: f32,
    /// Flipbook frames a second.
    frames: f32,
    /// What all that is random about it later is worked out from.
    seed: u32,
}

/// What steps of every emitter are told.
#[derive(Clone, Copy, Debug)]
pub struct World {
    pub wind: Vector,
    /// What share of an emitter's rate is given off.
    pub rate: f32,
    /// How many more particles there is room for.
    pub room: usize,
}

/// What draws are told.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub transform: Transform,
}

/// What one emitter has given off.
#[derive(Clone, Debug, Default)]
pub struct System {
    particles: Vec<Particle>,
    /// The part of a particle the rate has come to since the last.
    owed: f32,
    /// Where the emitter was at the last step.
    was: Option<Transform>,
    /// A ball that holds the particles, of the last step.
    middle: Vector,
    radius: f32,
}

/// The direction of a face by its number in `NormalId`, and the two axes a spread
/// opens about: for the top, X and then Z.
fn face(number: u32) -> [Vector; 3] {
    const X: Vector = [1.0, 0.0, 0.0];
    const Y: Vector = [0.0, 1.0, 0.0];
    const Z: Vector = [0.0, 0.0, 1.0];
    match number {
        0 => [X, Y, Z],
        2 => [Z, X, Y],
        3 => [[-1.0, 0.0, 0.0], Y, Z],
        4 => [[0.0, -1.0, 0.0], X, Z],
        5 => [[0.0, 0.0, -1.0], X, Y],
        _ => [Y, X, Z],
    }
}

/// A place on or in an emitter's shape, along the part's own axes from its middle,
/// and the way out of the shape there.
fn start(settings: &Settings, size: Vector, random: &mut Random) -> (Vector, Vector) {
    let [out, a, b] = face(settings.face);
    if size == [0.0; 3] {
        return ([0.0; 3], out);
    }
    let half = scale(size, 0.5);
    let reach = |axis: Vector| (axis[0] * half[0] + axis[1] * half[1] + axis[2] * half[2]).abs();
    let (h_out, h_a, h_b) = (reach(out), reach(a), reach(b));
    let place = |x: f32, y: f32, z: f32| {
        add(
            scale(out, x * h_out),
            add(scale(a, y * h_a), scale(b, z * h_b)),
        )
    };
    let partial = settings.partial.clamp(0.0, 1.0);
    match settings.shape {
        Shape::Box => {
            let deep = if settings.surface { 1.0 } else { random.side() };
            (place(deep, random.side(), random.side()), out)
        }
        Shape::Sphere => {
            let lowest = (std::f32::consts::PI * partial).cos();
            let up = random.range([lowest, 1.0]);
            let round = random.share() * std::f32::consts::TAU;
            let flat = (1.0 - up * up).max(0.0).sqrt();
            let far = if settings.surface {
                1.0
            } else {
                random.share().cbrt()
            };
            let way = [up, flat * round.cos(), flat * round.sin()];
            let direction = add(scale(out, way[0]), add(scale(a, way[1]), scale(b, way[2])));
            (place(way[0] * far, way[1] * far, way[2] * far), direction)
        }
        Shape::Cylinder => {
            let up = random.side();
            let round = random.share() * std::f32::consts::TAU;
            let wide = mix(1.0, partial, (up + 1.0) / 2.0);
            let far = if settings.surface {
                1.0
            } else {
                random.share().sqrt()
            };
            let (y, z) = (round.cos(), round.sin());
            let direction = add(scale(a, y), scale(b, z));
            (place(up, y * far * wide, z * far * wide), direction)
        }
        Shape::Disc => {
            let round = random.share() * std::f32::consts::TAU;
            let far = if settings.surface {
                1.0
            } else {
                // Evenly over the ring from the inner edge to the rim.
                random.range([partial * partial, 1.0]).sqrt()
            };
            (place(0.0, round.cos() * far, round.sin() * far), out)
        }
    }
}

/// `way` opened at random by up to `spread` degrees either way.
fn spread(way: Vector, settings: &Settings, random: &mut Random) -> Vector {
    if settings.spread == [0.0; 2] {
        return way;
    }
    let [out, a, b] = face(settings.face);
    // The axes across it: those of the face, turned as the way out is.
    let (a, b) = if dot(way, out) > 0.9999 {
        (a, b)
    } else {
        let a = unit(cross(cross(way, a), way), unit(cross(way, b), a));
        (a, cross(a, way))
    };
    let [x, y] = settings.spread.map(|n| n.abs().min(180.0).to_radians());
    turned(turned(way, a, random.side() * x), b, random.side() * y)
}

fn sorted([a, b]: [f32; 2]) -> [f32; 2] {
    [a.min(b), a.max(b)]
}

impl System {
    pub fn count(&self) -> usize {
        self.particles.len()
    }

    pub fn clear(&mut self) {
        self.particles.clear();
    }

    /// A ball that holds every particle: its middle and how wide it is from it.
    pub fn bounds(&self) -> (Vector, f32) {
        (self.middle, self.radius)
    }

    /// Gives off `count` particles at once.
    pub fn emit(
        &mut self,
        settings: &Settings,
        source: &Source,
        count: usize,
        room: usize,
        random: &mut Random,
    ) {
        for _ in 0..count.min(room) {
            self.give(settings, source, source.transform, 0.0, [0.0; 3], random);
        }
        self.bound(settings, source);
    }

    /// Gives off one particle `ago` seconds ago, when the emitter was at `from`.
    fn give(
        &mut self,
        settings: &Settings,
        source: &Source,
        from: Transform,
        ago: f32,
        wind: Vector,
        random: &mut Random,
    ) {
        let life = random
            .range(sorted(settings.lifetime))
            .clamp(0.0, MOST_LIFETIME);
        if life <= 0.0 || ago >= life {
            return;
        }
        let (at, out) = start(settings, source.size, random);
        let mut way = spread(out, settings, random);
        if settings.in_out == InOut::Inward
            || (settings.in_out == InOut::InAndOut && random.whole() & 256 == 0)
        {
            way = scale(way, -1.0);
        }
        let speed = random.range(settings.speed);
        let mut position = at;
        let mut velocity = scale(way, speed);
        if !settings.locked {
            position = from.point_to_world(at);
            velocity = along(
                from.direction_to_world(velocity),
                source.velocity,
                settings.inheritance,
            );
        }
        let book = settings.flipbook.as_ref();
        let mut particle = Particle {
            position,
            velocity,
            age: 0.0,
            life,
            angle: random.range(settings.rotation).to_radians(),
            spin: random.range(settings.spin).to_radians(),
            scale: settings.scale,
            frames: book.map_or(0.0, |book| {
                random.range(sorted(book.rate)).clamp(0.0, MOST_FRAMES)
            }),
            seed: random.whole(),
        };
        advance(&mut particle, settings, settings.acceleration, wind, ago);
        self.particles.push(particle);
    }

    /// Lets `passed` seconds go by: moves each particle, lets go of those whose life is
    /// over and gives off new ones, spread over the time and over the emitter's way.
    pub fn step(
        &mut self,
        settings: &Settings,
        source: &Source,
        passed: f32,
        world: &World,
        random: &mut Random,
    ) {
        let was = self.was.replace(source.transform);
        let was = was.unwrap_or(source.transform);
        let passed = passed * settings.time_scale.clamp(0.0, 1.0);
        if passed > 0.0 {
            let mut left = passed;
            while left > 0.0 {
                let step = left.min(STEP);
                left -= STEP;
                self.travel(settings, source, step, world);
            }
            self.release(settings, source, was, passed, world, random);
        }
        self.bound(settings, source);
    }

    fn travel(&mut self, settings: &Settings, source: &Source, step: f32, world: &World) {
        // A locked particle lives along the part's own axes, where what pulls it one
        // way in the world is turned as the part is.
        let (mut pull, mut wind) = (settings.acceleration, world.wind);
        if settings.locked {
            let own = |v: Vector| [0, 1, 2].map(|axis| dot(v, source.transform.axis(axis)));
            (pull, wind) = (own(pull), own(wind));
        }
        let wind = if settings.wind { wind } else { [0.0; 3] };
        let mut index = 0;
        while let Some(particle) = self.particles.get_mut(index) {
            if particle.age + step >= particle.life {
                self.particles.swap_remove(index);
                continue;
            }
            advance(particle, settings, pull, wind, step);
            index += 1;
        }
    }

    fn release(
        &mut self,
        settings: &Settings,
        source: &Source,
        was: Transform,
        passed: f32,
        world: &World,
        random: &mut Random,
    ) {
        if !settings.enabled {
            self.owed = 0.0;
            return;
        }
        let rate = settings.rate.clamp(0.0, MOST_RATE) * world.rate;
        if rate <= 0.0 {
            return;
        }
        let wind = if settings.wind { world.wind } else { [0.0; 3] };
        self.owed += rate * passed;
        let count = self.owed.floor();
        self.owed -= count;
        let count = (count as usize).min(world.room);
        for index in 0..count {
            // The last came when what is owed now began to be.
            let ago = ((self.owed + index as f32) / rate).min(passed);
            let share = 1.0 - ago / passed;
            let from = Transform {
                position: between(was.position, source.transform.position, share),
                ..source.transform
            };
            self.give(settings, source, from, ago, wind, random);
        }
    }

    fn bound(&mut self, settings: &Settings, source: &Source) {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for particle in &self.particles {
            for axis in 0..3 {
                low[axis] = low[axis].min(particle.position[axis]);
                high[axis] = high[axis].max(particle.position[axis]);
            }
        }
        if low[0] > high[0] {
            self.middle = source.transform.position;
            self.radius = 0.0;
            return;
        }
        let middle = between(low, high, 0.5);
        let largest = self
            .particles
            .iter()
            .fold(0.0_f32, |most, particle| most.max(particle.scale));
        let long = settings.size.most() * largest * (1.0 + settings.squash.farthest());
        self.radius = length(sub(high, low)) / 2.0 + long;
        self.middle = if settings.locked {
            source.transform.point_to_world(middle)
        } else {
            middle
        };
    }

    /// Adds the particles as an eye sees them to `out`, the farthest first where they
    /// cover each other. `order` is room to work in.
    pub fn show(
        &self,
        settings: &Settings,
        source: &Source,
        eye: &Eye,
        order: &mut Vec<(f32, u32)>,
        out: &mut Vec<Sprite>,
    ) {
        let look = Look::new(settings, source, eye);
        out.reserve(self.particles.len());
        if settings.emission >= 1.0 {
            // What only adds comes to the same in any order.
            out.extend(self.particles.iter().filter_map(|p| look.sprite(p)));
            return;
        }
        order.clear();
        let ahead = eye.transform.look();
        order.extend(self.particles.iter().enumerate().map(|(index, particle)| {
            let place = look.place(particle.position);
            (dot(place, ahead), index as u32)
        }));
        order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let sprites = order
            .iter()
            .filter_map(|(_, index)| look.sprite(&self.particles[*index as usize]));
        out.extend(sprites);
    }
}

/// Moves one particle on by `step` seconds.
fn advance(particle: &mut Particle, settings: &Settings, pull: Vector, wind: Vector, step: f32) {
    particle.age += step;
    particle.angle += particle.spin * step;
    let mut velocity = along(particle.velocity, pull, step);
    // Half way through the step, for the place.
    let mut mean = along(particle.velocity, pull, step / 2.0);
    if settings.drag != 0.0 {
        let keep = |time: f32| (-settings.drag * time).exp2();
        // With no wind the air is still, and drag slows a particle to a stop.
        let slowed = |v: Vector, keep: f32| add(wind, scale(sub(v, wind), keep));
        mean = slowed(mean, keep(step / 2.0));
        velocity = slowed(velocity, keep(step));
    }
    particle.position = along(particle.position, mean, step);
    particle.velocity = velocity;
}

/// What is the same for every particle an emitter shows.
struct Look<'a> {
    settings: &'a Settings,
    source: &'a Source,
    eye: Vector,
    right: Vector,
    up: Vector,
    squashes: bool,
    erodes: bool,
}

impl<'a> Look<'a> {
    fn new(settings: &'a Settings, source: &'a Source, eye: &Eye) -> Look<'a> {
        Look {
            settings,
            source,
            eye: eye.transform.position,
            right: eye.transform.axis(0),
            up: eye.transform.axis(1),
            squashes: !settings.squash.is_nothing(),
            erodes: !settings.erosion.is_nothing(),
        }
    }

    fn place(&self, position: Vector) -> Vector {
        if self.settings.locked {
            self.source.transform.point_to_world(position)
        } else {
            position
        }
    }

    /// The particle's right and up, each one stud long, before it is turned. `None` for one
    /// that lies by how it moves and does not move, which Studio does not draw.
    fn facing(&self, particle: &Particle, position: Vector) -> Option<(Vector, Vector)> {
        let way = || {
            let velocity = if self.settings.locked {
                self.source.transform.direction_to_world(particle.velocity)
            } else {
                particle.velocity
            };
            direction(velocity)
        };
        Some(match self.settings.orientation {
            Orientation::FacingCamera => (self.right, self.up),
            Orientation::FacingCameraWorldUp => {
                let up = [0.0, 1.0, 0.0];
                (unit(cross(up, sub(self.eye, position)), self.right), up)
            }
            Orientation::VelocityParallel => {
                // The picture's right goes first.
                let right = way()?;
                let up = cross(right, sub(self.eye, position));
                (right, unit(up, self.up))
            }
            Orientation::VelocityPerpendicular => {
                // The picture's back goes first.
                let out = way()?;
                let right = if out[1].abs() > 0.999 {
                    [-1.0, 0.0, 0.0]
                } else {
                    unit(cross(out, [0.0, 1.0, 0.0]), self.right)
                };
                (right, cross(right, out))
            }
        })
    }

    fn sprite(&self, particle: &Particle) -> Option<Sprite> {
        let settings = self.settings;
        let at = particle.age / particle.life;
        let shown = (1.0
            - settings
                .transparency
                .at(at, particle.seed ^ 0x51)
                .clamp(0.0, 1.0))
            * (1.0 - settings.hidden);
        let half = settings.size.at(at, particle.seed) * particle.scale / 2.0;
        if shown < 0.002 || half <= 0.0 {
            return None;
        }
        let position = self.place(particle.position);
        let (right, up) = self.facing(particle, position)?;
        let (sin, cos) = particle.angle.sin_cos();
        let (mut wide, mut high) = (half, half);
        if self.squashes {
            // Taller by as much as it is narrower, or the other way about.
            let squash = settings.squash.at(at, particle.seed ^ 0xa7);
            let by = 1.0 + squash.abs();
            (wide, high) = if squash > 0.0 {
                (half / by, half * by)
            } else {
                (half * by, half / by)
            };
        }
        let mut sprite = Sprite {
            position,
            right: scale(along(scale(right, cos), up, sin), wide),
            up: scale(along(scale(up, cos), right, -sin), high),
            color: packed(settings.color.at(at), 1.0 - shown),
            brightness: settings.brightness,
            emission: settings.emission.clamp(0.0, 1.0),
            influence: settings.influence.clamp(0.0, 1.0),
            nearer: settings.nearer,
            frame_size: [1.0, 1.0],
            ..Sprite::default()
        };
        if self.erodes {
            sprite.erosion = settings
                .erosion
                .at(at, particle.seed ^ 0x3d)
                .clamp(0.0, 1.0);
        }
        if let Some(book) = &settings.flipbook {
            let (now, next, mixed) = frames(book, particle, at);
            let corner = |frame: u32| {
                [
                    (frame % book.across) as f32 / book.across as f32,
                    (frame / book.across) as f32 / book.down as f32,
                ]
            };
            sprite.frame = corner(now);
            sprite.next_frame = corner(next);
            sprite.frame_size = [1.0 / book.across as f32, 1.0 / book.down as f32];
            sprite.mix = if book.blend { mixed } else { 0.0 };
        }
        Some(sprite)
    }
}

/// The frame a particle shows, the next, and how far it is from one to the other. `at`
/// is how much of its life has gone.
fn frames(book: &Flipbook, particle: &Particle, at: f32) -> (u32, u32, f32) {
    let count = (book.across * book.down).max(1);
    let first = if book.start_random {
        (hashed(particle.seed, 0xf1) * count as f32) as u32 % count
    } else {
        0
    };
    let gone = match book.play {
        Play::OneShot => at.clamp(0.0, 1.0) * count as f32,
        _ => particle.age * particle.frames,
    };
    let turns = gone.floor();
    let mixed = gone - turns;
    let turns = turns as u32;
    let frame = |turn: u32| match book.play {
        Play::Loop => (first + turn) % count,
        Play::OneShot => (first + turn).min(count - 1),
        Play::PingPong => {
            let round = (count - 1).max(1) * 2;
            let at = (first + turn) % round;
            at.min(round - at).min(count - 1)
        }
        Play::Random if turn == 0 => first,
        Play::Random => (hashed(particle.seed, turn) * count as f32) as u32 % count,
    };
    (frame(turns), frame(turns + 1), mixed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn still(size: Vector) -> Source {
        Source {
            transform: Transform::at([0.0, 10.0, 0.0]),
            size,
            velocity: [0.0; 3],
        }
    }

    const WORLD: World = World {
        wind: [0.0; 3],
        rate: 1.0,
        room: 10_000,
    };

    fn eye() -> Eye {
        Eye {
            transform: Transform::at([0.0, 10.0, 30.0]),
        }
    }

    /// Runs `seconds` in frames of a sixtieth.
    fn run(settings: &Settings, source: &Source, seconds: f32, world: &World) -> System {
        let mut system = System::default();
        let mut random = Random::new(7);
        for _ in 0..(seconds * 60.0).round() as u32 {
            system.step(settings, source, 1.0 / 60.0, world, &mut random);
        }
        system
    }

    fn shown(system: &System, settings: &Settings, source: &Source) -> Vec<Sprite> {
        let mut out = Vec::new();
        system.show(settings, source, &eye(), &mut Vec::new(), &mut out);
        out
    }

    #[test]
    fn a_rate_and_a_lifetime_come_to_a_steady_number() {
        let settings = Settings {
            rate: 30.0,
            lifetime: [2.0, 2.0],
            ..Settings::default()
        };
        let system = run(&settings, &still([0.0; 3]), 5.0, &WORLD);
        assert!((58..=61).contains(&system.count()), "{}", system.count());
        // No more than there is room for, and none with no life.
        let none = World { room: 0, ..WORLD };
        assert_eq!(run(&settings, &still([0.0; 3]), 1.0, &none).count(), 0);
        let brief = Settings {
            lifetime: [0.0, 0.0],
            ..settings
        };
        assert_eq!(run(&brief, &still([0.0; 3]), 1.0, &WORLD).count(), 0);
    }

    #[test]
    fn a_particle_goes_where_its_speed_and_its_pull_take_it() {
        let settings = Settings {
            enabled: false,
            lifetime: [10.0, 10.0],
            speed: [4.0, 4.0],
            acceleration: [1.0, -2.0, 0.0],
            ..Settings::default()
        };
        let source = still([0.0; 3]);
        let mut system = System::default();
        let mut random = Random::new(3);
        system.emit(&settings, &source, 1, 10, &mut random);
        for _ in 0..120 {
            system.step(&settings, &source, 1.0 / 60.0, &WORLD, &mut random);
        }
        // Two seconds: 10 + 4 * 2 - 2 * 2² / 2 up and 2² / 2 across.
        let at = shown(&system, &settings, &source)[0].position;
        assert!(
            (at[1] - 14.0).abs() < 0.01 && (at[0] - 2.0).abs() < 0.01,
            "{at:?}"
        );
    }

    #[test]
    fn drag_halves_the_speed_and_wind_carries_what_drag_slows() {
        let settings = Settings {
            enabled: false,
            lifetime: [20.0, 20.0],
            speed: [8.0, 8.0],
            drag: 1.0,
            ..Settings::default()
        };
        let source = still([0.0; 3]);
        let speed = |settings: &Settings, seconds: u32| {
            let mut system = System::default();
            let mut random = Random::new(3);
            system.emit(settings, &source, 1, 10, &mut random);
            let world = World {
                wind: [6.0, 0.0, 0.0],
                ..WORLD
            };
            for _ in 0..seconds * 60 {
                system.step(settings, &source, 1.0 / 60.0, &world, &mut random);
            }
            system.particles[0].velocity
        };
        assert!((speed(&settings, 1)[1] - 4.0).abs() < 0.01);
        let windy = Settings {
            wind: true,
            ..settings
        };
        let blown = speed(&windy, 10);
        assert!(
            (blown[0] - 6.0).abs() < 0.05 && blown[1].abs() < 0.05,
            "{blown:?}"
        );
    }

    #[test]
    fn a_locked_particle_goes_with_its_part() {
        let settings = Settings {
            enabled: false,
            speed: [0.0, 0.0],
            locked: true,
            ..Settings::default()
        };
        let mut source = still([0.0; 3]);
        let mut system = System::default();
        system.emit(&settings, &source, 1, 10, &mut Random::new(3));
        source.transform.position = [5.0, 5.0, 5.0];
        assert_eq!(shown(&system, &settings, &source)[0].position, [5.0; 3]);
        let free = Settings {
            locked: false,
            ..settings
        };
        let mut system = System::default();
        system.emit(&free, &still([0.0; 3]), 1, 10, &mut Random::new(3));
        assert_eq!(shown(&system, &free, &source)[0].position, [0.0, 10.0, 0.0]);
    }

    #[test]
    fn each_shape_gives_off_within_itself() {
        let size = [4.0, 6.0, 8.0];
        let mut random = Random::new(11);
        let mut starts = |settings: &Settings| -> Vec<(Vector, Vector)> {
            (0..400)
                .map(|_| start(settings, size, &mut random))
                .collect()
        };
        let of = |shape, surface, partial| Settings {
            shape,
            surface,
            partial,
            ..Settings::default()
        };
        for shape in [Shape::Box, Shape::Sphere, Shape::Cylinder, Shape::Disc] {
            for (at, _) in starts(&of(shape, false, 1.0)) {
                assert!(
                    (0..3).all(|i| at[i].abs() <= size[i] / 2.0 + 1e-3),
                    "{shape:?}"
                );
            }
        }
        let round = |at: Vector| [at[0] / 2.0, at[1] / 3.0, at[2] / 4.0];
        for (at, _) in starts(&of(Shape::Sphere, true, 0.5)) {
            assert!((length(round(at)) - 1.0).abs() < 1e-3 && at[1] >= -1e-3);
        }
        for (at, out) in starts(&of(Shape::Sphere, true, 0.0)) {
            assert!((at[1] - 3.0).abs() < 1e-3 && out[1] > 0.999, "one place");
        }
        for (at, _) in starts(&of(Shape::Cylinder, true, 0.0)) {
            let [x, y, z] = round(at);
            assert!(
                ((x * x + z * z).sqrt() - (1.0 - y) / 2.0).abs() < 1e-3,
                "a cone"
            );
        }
        for (at, _) in starts(&of(Shape::Disc, false, 0.5)) {
            let [x, y, z] = round(at);
            assert!(y == 0.0 && (x * x + z * z).sqrt() > 0.499, "a ring");
        }
        for (at, _) in starts(&of(Shape::Box, true, 1.0)) {
            assert_eq!(at[1], 3.0, "the face it gives off from");
        }
    }

    #[test]
    fn a_spread_opens_about_x_and_then_z() {
        let mut random = Random::new(5);
        let mut ways = |spread_by: [f32; 2]| -> Vec<Vector> {
            let settings = Settings {
                spread: spread_by,
                ..Settings::default()
            };
            (0..200)
                .map(|_| spread([0.0, 1.0, 0.0], &settings, &mut random))
                .collect()
        };
        let far =
            |ways: &[Vector], axis: usize| ways.iter().fold(0.0_f32, |m, w| m.max(w[axis].abs()));
        let x = ways([60.0, 0.0]);
        assert!(far(&x, 0) < 1e-3 && far(&x, 2) > 0.7);
        let z = ways([0.0, 60.0]);
        assert!(far(&z, 2) < 1e-3 && far(&z, 0) > 0.7);
        assert!(ways([180.0, 180.0]).iter().any(|way| way[1] < -0.5));
    }

    #[test]
    fn a_flipbook_plays_as_its_mode_says() {
        let book = |play| Flipbook {
            across: 2,
            down: 2,
            play,
            rate: [1.0, 1.0],
            start_random: false,
            blend: true,
        };
        let shows = |play, age: f32| {
            let particle = Particle {
                position: [0.0; 3],
                velocity: [0.0; 3],
                age,
                life: 8.0,
                angle: 0.0,
                spin: 0.0,
                scale: 1.0,
                frames: 1.0,
                seed: 99,
            };
            frames(&book(play), &particle, age / 8.0).0
        };
        let through = |play| [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5].map(|age| shows(play, age));
        assert_eq!(through(Play::Loop), [0, 1, 2, 3, 0, 1, 2]);
        assert_eq!(through(Play::OneShot), [0, 0, 1, 1, 2, 2, 3]);
        assert_eq!(through(Play::PingPong), [0, 1, 2, 3, 2, 1, 0]);
        assert_eq!(shows(Play::OneShot, 7.99), 3);
    }

    #[test]
    fn a_particle_is_turned_counterclockwise_and_squashed_taller() {
        let settings = Settings {
            enabled: false,
            rotation: [90.0, 90.0],
            squash: Curve::flat(1.0),
            size: Curve::flat(2.0),
            ..Settings::default()
        };
        let source = still([0.0; 3]);
        let mut system = System::default();
        system.emit(&settings, &source, 1, 10, &mut Random::new(3));
        let sprite = shown(&system, &settings, &source)[0];
        // Its top points to the left, twice as far as it was.
        assert!((sprite.up[0] + 2.0).abs() < 1e-4 && sprite.up[1].abs() < 1e-4);
        assert!((sprite.right[1] - 0.5).abs() < 1e-4);
    }

    /// As Studio lays the same picture, seen from +Z.
    #[test]
    fn a_particle_lies_by_the_way_it_moves() {
        let lies = |orientation, velocity: Vector| {
            let settings = Settings {
                orientation,
                size: Curve::flat(2.0),
                ..Settings::default()
            };
            let source = still([0.0; 3]);
            let mut eye = eye();
            eye.transform.position = [0.0, 0.0, 9.0];
            let particle = Particle {
                position: [0.0; 3],
                velocity,
                age: 1.0,
                life: 8.0,
                angle: 0.0,
                spin: 0.0,
                scale: 1.0,
                frames: 1.0,
                seed: 9,
            };
            let sprite = Look::new(&settings, &source, &eye).sprite(&particle)?;
            Some([sprite.right, sprite.up].map(|side| side.map(|n| n.round() + 0.0)))
        };
        let (x, y, z) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let less = |v: Vector| v.map(|n| 0.0 - n);
        for (way, up) in [(x, less(y)), (less(x), y), (y, x), (less(y), less(x))] {
            let lay = lies(Orientation::VelocityParallel, scale(way, 3.0));
            assert_eq!(lay, Some([way, up]));
        }
        for (way, right, up) in [
            (x, z, y),
            (less(x), less(z), y),
            (z, less(x), y),
            (less(z), x, y),
            (y, less(x), less(z)),
            (less(y), less(x), z),
        ] {
            let lay = lies(Orientation::VelocityPerpendicular, scale(way, 3.0));
            assert_eq!(lay, Some([right, up]));
        }
        assert_eq!(lies(Orientation::VelocityParallel, [0.0; 3]), None);
        assert_eq!(lies(Orientation::VelocityPerpendicular, [0.0; 3]), None);
        assert!(lies(Orientation::FacingCamera, [0.0; 3]).is_some());
    }
}
