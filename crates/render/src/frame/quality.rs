//! How much detail the picture is drawn with: ten levels, and what picks one by how
//! long frames take.
//!
//! A level is only a name for a [`Detail`], the numbers the renderer and the scene are
//! given; neither knows of levels. [`Automatic`] keeps no clock: whoever runs the
//! frames tells it how long each took.

/// How much detail is drawn, as the numbers that set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /// How wide and high the picture is drawn, as a share of what it is shown at.
    pub resolution: f32,
    /// How far from the eye each of the sun's shadow maps reaches, in studs. Past the
    /// last there are no shadows.
    pub shadow_reach: [f32; 3],
    /// Whether a point near a shadow's edge is looked up with all 48 taps, or only the
    /// nine that find the edge, which leaves its fade in steps.
    pub shadow_edges: bool,
    /// Between which distances, in studs, the ground's relief and roughness maps fade
    /// out. They are not read past the second.
    pub relief: [f32; 2],
    /// Within how many studs every blade of grass is drawn; past it the share drawn
    /// falls as the distance grows.
    pub grass_full: f32,
    /// How far off the farthest blades are drawn, in studs, or 0 for none.
    pub grass_reach: f32,
    /// How many steps a ray the water mirrors takes through the picture. With 0 the
    /// water mirrors the sky alone, and what is under it is seen unbent.
    pub mirror_steps: u32,
    /// Whether water has waves, a mirror and the sun's glints, or is a flat colour.
    pub waves: bool,
    /// How far off terrain is meshed from voxels twice, four times and eight times as
    /// wide, in studs.
    pub coarse_terrain: [f32; 3],
    /// The most particles that live at once.
    pub particles: usize,
    /// What share of the particles an emitter asks for are given off by its `Rate`.
    pub particle_rate: f32,
    /// How far off effects are drawn, in studs.
    pub effects_reach: f32,
    /// How many of the lights in the world light the picture, the nearest first.
    pub lights: usize,
    /// How many shadow maps they have: a point takes six, any other light one.
    pub light_shadows: usize,
    /// Whether bloom, depth of field and the sun's rays are drawn.
    pub post: bool,
    /// How many steps a ray takes through the clouds.
    pub cloud_steps: u32,
}

impl Detail {
    /// All there is: the highest level's.
    pub const FULL: Detail = Detail {
        resolution: 1.0,
        shadow_reach: [28.0, 120.0, 520.0],
        shadow_edges: true,
        relief: [30.0, 110.0],
        grass_full: 26.0,
        grass_reach: 360.0,
        mirror_steps: 20,
        waves: true,
        coarse_terrain: [384.0, 768.0, 1536.0],
        particles: 60_000,
        particle_rate: 1.0,
        effects_reach: 1000.0,
        lights: 64,
        light_shadows: 24,
        post: true,
        cloud_steps: 12,
    };
}

impl Default for Detail {
    fn default() -> Self {
        Detail::FULL
    }
}

/// A quality level, from 1, the fastest, to 10, all there is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Level(u8);

impl Level {
    pub const LOWEST: Level = Level(1);
    pub const HIGHEST: Level = Level(10);

    /// The level of a number, if there is one.
    pub fn new(number: u8) -> Option<Level> {
        (Level::LOWEST.0..=Level::HIGHEST.0)
            .contains(&number)
            .then_some(Level(number))
    }

    pub fn number(self) -> u8 {
        self.0
    }

    /// This many levels lower, or the lowest.
    fn lower(self, by: u8) -> Level {
        Level(self.0.saturating_sub(by).max(Level::LOWEST.0))
    }

    /// One level higher, or the highest.
    fn higher(self) -> Level {
        Level((self.0 + 1).min(Level::HIGHEST.0))
    }

    /// The detail drawn at this level. Each step down draws faster, and what is lost
    /// first is what shows least: far shapes, far grass and far shadows go before
    /// anything near, and the picture is drawn at its full size down to level 6.
    pub fn detail(self) -> Detail {
        let coarse = |from: f32| [from, from * 2.0, from * 4.0];
        match self.0 {
            1 => Detail {
                resolution: 0.5,
                shadow_reach: [20.0, 45.0, 80.0],
                shadow_edges: false,
                relief: [0.0, 0.0],
                grass_full: 7.0,
                grass_reach: 0.0,
                mirror_steps: 0,
                waves: false,
                coarse_terrain: coarse(128.0),
                particles: 6_000,
                particle_rate: 0.3,
                effects_reach: 150.0,
                lights: 8,
                light_shadows: 0,
                post: false,
                cloud_steps: 3,
            },
            2 => Detail {
                resolution: 0.6,
                particles: 8_000,
                particle_rate: 0.4,
                effects_reach: 200.0,
                shadow_reach: [20.0, 50.0, 100.0],
                grass_reach: 60.0,
                waves: true,
                ..Level(1).detail()
            },
            3 => Detail {
                resolution: 0.7,
                particles: 12_000,
                particle_rate: 0.5,
                effects_reach: 260.0,
                lights: 16,
                light_shadows: 1,
                shadow_reach: [24.0, 60.0, 120.0],
                grass_full: 9.0,
                grass_reach: 80.0,
                ..Level(2).detail()
            },
            4 => Detail {
                resolution: 0.8,
                post: true,
                cloud_steps: 5,
                particles: 16_000,
                particle_rate: 0.6,
                effects_reach: 320.0,
                shadow_reach: [24.0, 70.0, 150.0],
                relief: [15.0, 40.0],
                grass_full: 11.0,
                grass_reach: 100.0,
                ..Level(3).detail()
            },
            5 => Detail {
                resolution: 0.9,
                particles: 24_000,
                particle_rate: 0.7,
                effects_reach: 400.0,
                lights: 24,
                light_shadows: 6,
                shadow_reach: [24.0, 80.0, 180.0],
                relief: [20.0, 60.0],
                grass_full: 14.0,
                grass_reach: 120.0,
                mirror_steps: 8,
                ..Level(4).detail()
            },
            6 => Detail {
                resolution: 1.0,
                shadow_reach: [26.0, 90.0, 210.0],
                shadow_edges: false,
                relief: [20.0, 80.0],
                grass_full: 18.0,
                grass_reach: 150.0,
                mirror_steps: 12,
                waves: true,
                coarse_terrain: coarse(160.0),
                particles: 30_000,
                particle_rate: 0.8,
                effects_reach: 500.0,
                lights: 32,
                light_shadows: 12,
                post: true,
                cloud_steps: 8,
            },
            7 => Detail {
                shadow_reach: [28.0, 110.0, 260.0],
                shadow_edges: true,
                relief: Detail::FULL.relief,
                grass_full: 22.0,
                grass_reach: 190.0,
                mirror_steps: 16,
                coarse_terrain: coarse(192.0),
                ..Level(6).detail()
            },
            8 => Detail {
                shadow_reach: [28.0, 120.0, 330.0],
                grass_reach: 240.0,
                coarse_terrain: coarse(224.0),
                ..Detail::FULL
            },
            9 => Detail {
                shadow_reach: [28.0, 120.0, 420.0],
                grass_reach: 300.0,
                coarse_terrain: coarse(288.0),
                ..Detail::FULL
            },
            _ => Detail::FULL,
        }
    }
}

/// What a player asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// The level is picked by how long frames take.
    #[default]
    Automatic,
    Fixed(Level),
}

impl Quality {
    /// The number of the level, or none where it is picked.
    pub fn number(self) -> Option<u8> {
        match self {
            Quality::Automatic => None,
            Quality::Fixed(level) => Some(level.number()),
        }
    }

    /// The next choice up or down from this one: automatic comes before level 1, and there
    /// is none past either end.
    pub fn beside(self, up: bool) -> Quality {
        let number = self.number().unwrap_or(0);
        let next = if up {
            (number + 1).min(Level::HIGHEST.0)
        } else {
            number.saturating_sub(1)
        };
        Level::new(next).map_or(Quality::Automatic, Quality::Fixed)
    }
}

impl std::str::FromStr for Quality {
    type Err = String;

    /// `auto`, or a level's number.
    fn from_str(text: &str) -> Result<Quality, String> {
        if text == "auto" {
            return Ok(Quality::Automatic);
        }
        text.parse()
            .ok()
            .and_then(Level::new)
            .map(Quality::Fixed)
            .ok_or_else(|| format!("a quality is `auto` or a level from 1 to 10, not `{text}`"))
    }
}

/// How long a frame has at 60 a second.
pub const BUDGET: f64 = 1.0 / 60.0;

/// What a frame took, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTimes {
    /// From the last frame to this, the wait for the display and all.
    pub interval: f64,
    /// What the host did for it, any wait for the display left out.
    pub work: f64,
    /// What the graphics device did for the last frame it has told of, where it can:
    /// [`Renderer::device_time`](crate::Renderer::device_time).
    pub device: Option<f64>,
}

/// How long frames are watched before each decision, in seconds, and how many there
/// must be at the least.
const WINDOW: f64 = 1.0;
const WINDOW_FRAMES: usize = 8;
/// Frames come late when they are this many budgets apart.
const LATE: f64 = 1.05;
/// Late frames are the device's doing when it is at work for more than this share of
/// the budget, and for longer than the host.
const SLOW: f64 = 0.9;
/// The level is lowered by two at once when the middle frame took more than this share,
/// unless the level was found too slow before.
const VERY_SLOW: f64 = 1.5;
/// There is clear room for a level more when the middle frame took less than this share,
/// in so many windows in turn.
const FAST: f64 = 0.55;
const FAST_WINDOWS: u32 = 3;
/// A level more is tried once frames have come in time for this many windows in turn,
/// whatever the device says it took: an integrated one slows its own clock when it has
/// time to spare, and then takes most of the budget whatever it draws.
const IN_TIME_WINDOWS: u32 = 30;
/// How long frames are not watched after a change, in seconds: the terrain is meshed
/// and grass grown anew meanwhile, which is not what the level costs.
const SETTLE: f64 = 1.0;
/// How long, in seconds, a level found too slow is not tried again: this at first, then
/// twice as long each time it is found so again, up to the most.
const HOLD: f64 = 30.0;
const HOLD_MOST: f64 = 480.0;

/// A change of level, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub from: Level,
    pub to: Level,
    /// How long the last window's frames took to draw, in seconds: the middle one on
    /// the device, or where that does not tell, the time between frames.
    pub took: f64,
}

/// A level found too slow.
#[derive(Clone, Copy, Debug)]
struct TooSlow {
    level: Level,
    /// How long it is still not tried, of how long from when it was found so.
    left: f64,
    hold: f64,
}

/// Picks the level by how long frames take, so that 60 are drawn a second: lower soon
/// when they come late for the drawing, higher only once there has been room for a
/// while. Given the same times it always picks the same.
#[derive(Clone, Debug)]
pub struct Automatic {
    /// How long a frame has: a sixtieth of a second, or what the display takes to show
    /// one if that is longer.
    budget: f64,
    level: Level,
    /// Whether the player fixed the level, which nothing changes then.
    fixed: bool,
    /// The frames of the window, and how long it has lasted.
    window: Vec<FrameTimes>,
    lasted: f64,
    /// How long frames are still not watched.
    settling: f64,
    /// How many windows in turn were fast, and how many had frames in time.
    fast: u32,
    in_time: u32,
    too_slow: Option<TooSlow>,
}

impl Default for Automatic {
    fn default() -> Self {
        Automatic::new()
    }
}

/// The value below which `share` of the frames' values lie.
fn rank(window: &[FrameTimes], share: f64, of: impl Fn(&FrameTimes) -> f64) -> f64 {
    let mut all: Vec<f64> = window.iter().map(of).collect();
    all.sort_by(f64::total_cmp);
    let at = (all.len() as f64 * share) as usize;
    all.get(at.min(all.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0)
}

impl Automatic {
    /// Starts at the highest level, so a machine that can draw it never shows less.
    pub fn new() -> Automatic {
        Automatic {
            budget: BUDGET,
            level: Level::HIGHEST,
            fixed: false,
            window: Vec::new(),
            lasted: 0.0,
            settling: SETTLE,
            fast: 0,
            in_time: 0,
            too_slow: None,
        }
    }

    /// What draws as the player asks: at one level, or at the one that is picked.
    pub fn of(quality: Quality) -> Automatic {
        let mut automatic = Automatic::new();
        automatic.choose(quality);
        automatic
    }

    pub fn level(&self) -> Level {
        self.level
    }

    /// What the player asks for.
    pub fn chosen(&self) -> Quality {
        if self.fixed {
            Quality::Fixed(self.level)
        } else {
            Quality::Automatic
        }
    }

    /// The player asks for something else. A level that is picked again is picked from the
    /// one there was.
    pub fn choose(&mut self, quality: Quality) {
        *self = Automatic {
            budget: self.budget,
            level: match quality {
                Quality::Fixed(level) => level,
                Quality::Automatic => self.level,
            },
            fixed: quality != Quality::Automatic,
            ..Automatic::new()
        };
    }

    /// The display shows a picture only so often, in seconds. One slower than 60 a
    /// second gives each frame that long, or its frames would all seem late.
    pub fn set_display(&mut self, period: f64) {
        self.budget = if period.is_finite() {
            period.max(BUDGET)
        } else {
            BUDGET
        };
    }

    /// Takes in a frame that was shown, and says whether the level changes.
    pub fn frame(&mut self, times: FrameTimes) -> Option<Change> {
        if self.fixed {
            return None;
        }
        let passed = times.interval.max(0.0);
        if let Some(slow) = &mut self.too_slow {
            slow.left = (slow.left - passed).max(0.0);
        }
        if self.settling > 0.0 {
            self.settling -= passed;
            return None;
        }
        self.window.push(times);
        self.lasted += passed;
        if self.lasted < WINDOW || self.window.len() < WINDOW_FRAMES {
            return None;
        }
        let window = std::mem::take(&mut self.window);
        let apart = std::mem::take(&mut self.lasted) / window.len() as f64;
        // Middle ones, which a stall or two does not move.
        let work = rank(&window, 0.5, |frame| frame.work);
        let (took, slow) = if window.iter().all(|frame| frame.device.is_some()) {
            // Less detail helps only where it is the device that is behind, not where
            // scripts or physics hold frames up.
            let device = rank(&window, 0.5, |frame| frame.device.unwrap_or_default());
            let behind = device > SLOW * self.budget && device > work;
            (device, behind && apart > LATE * self.budget)
        } else {
            // Nothing says what the device took, only that frames came late, a quarter
            // of them or more, though the host was done in time.
            let apart = rank(&window, 0.75, |frame| frame.interval);
            let late = apart > LATE * self.budget;
            let took = if late { apart } else { work };
            (took, late && work < SLOW * self.budget)
        };
        let in_time = apart <= LATE * self.budget;
        self.fast = if in_time && took < FAST * self.budget {
            self.fast + 1
        } else {
            0
        };
        self.in_time = if in_time { self.in_time + 1 } else { 0 };

        let from = self.level;
        if slow {
            // A level found too slow before was tried from the one below, which was not.
            let (by, hold) = match self.too_slow {
                Some(slow) if slow.level == from => (1, (slow.hold * 2.0).min(HOLD_MOST)),
                _ if took > VERY_SLOW * self.budget => (2, HOLD),
                _ => (1, HOLD),
            };
            self.level = from.lower(by);
            if self.level != from {
                self.too_slow = Some(TooSlow {
                    level: from,
                    left: hold,
                    hold,
                });
            }
        } else if self.fast >= FAST_WINDOWS || self.in_time >= IN_TIME_WINDOWS {
            let to = from.higher();
            if !matches!(self.too_slow, Some(slow) if to >= slow.level && slow.left > 0.0) {
                self.level = to;
            }
        }
        if self.level == from {
            return None;
        }
        self.fast = 0;
        self.in_time = 0;
        self.settling = SETTLE;
        Some(Change {
            from,
            to: self.level,
            took,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: f64 = 0.001;

    /// Frames at 60 a second, each drawn by the device in `device` seconds.
    fn paced(device: f64) -> FrameTimes {
        FrameTimes {
            interval: BUDGET.max(device),
            work: 2.0 * MS,
            device: Some(device),
        }
    }

    /// Runs `auto` for `seconds` on a machine that draws the level it is at in `cost`,
    /// and gives each level it changed to.
    fn run(auto: &mut Automatic, seconds: f64, cost: impl Fn(Level) -> FrameTimes) -> Vec<u8> {
        let mut at = 0.0;
        let mut changes = Vec::new();
        while at < seconds {
            let times = cost(auto.level());
            at += times.interval;
            if let Some(change) = auto.frame(times) {
                assert_eq!(change.to, auto.level());
                assert_ne!(change.from, change.to);
                changes.push(change.to.number());
            }
        }
        changes
    }

    #[test]
    fn the_highest_level_is_all_there_is_and_each_below_draws_less() {
        assert_eq!(Level::HIGHEST.detail(), Detail::FULL);
        assert_eq!(Detail::default(), Detail::FULL);
        for number in 1..10 {
            let (low, high) = (Level(number).detail(), Level(number + 1).detail());
            assert_ne!(low, high, "{number}");
            assert!(low.resolution <= high.resolution, "{number}");
            assert!(low.shadow_edges <= high.shadow_edges, "{number}");
            assert!(low.relief[1] <= high.relief[1], "{number}");
            assert!(low.grass_full <= high.grass_full, "{number}");
            assert!(low.grass_reach <= high.grass_reach, "{number}");
            assert!(low.mirror_steps <= high.mirror_steps, "{number}");
            assert!(low.waves <= high.waves, "{number}");
            assert!(low.particles <= high.particles, "{number}");
            assert!(low.particle_rate <= high.particle_rate, "{number}");
            assert!(low.effects_reach <= high.effects_reach, "{number}");
            assert!(low.lights <= high.lights, "{number}");
            assert!(low.light_shadows <= high.light_shadows, "{number}");
            assert!(low.post <= high.post, "{number}");
            assert!(low.cloud_steps <= high.cloud_steps, "{number}");
            for part in 0..3 {
                assert!(low.shadow_reach[part] <= high.shadow_reach[part]);
                assert!(low.coarse_terrain[part] <= high.coarse_terrain[part]);
            }
            assert!(low.shadow_reach[2] < high.shadow_reach[2], "{number}");
        }
        for number in 1..=10 {
            let detail = Level(number).detail();
            assert!(detail.shadow_reach.is_sorted() && detail.coarse_terrain.is_sorted());
            assert!((0.5..=1.0).contains(&detail.resolution));
            // From here up the picture is drawn at its full size.
            assert_eq!(detail.resolution == 1.0, number >= 6, "{number}");
            assert_eq!(detail.grass_reach > 0.0, number >= 2, "{number}");
        }
    }

    #[test]
    fn a_quality_is_auto_or_a_level() {
        assert_eq!("auto".parse(), Ok(Quality::Automatic));
        assert_eq!("1".parse(), Ok(Quality::Fixed(Level::LOWEST)));
        assert_eq!("10".parse(), Ok(Quality::Fixed(Level::HIGHEST)));
        for wrong in ["0", "11", "-1", "", "high", "1.5"] {
            assert!(wrong.parse::<Quality>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn slow_frames_step_the_level_down_to_the_lowest_and_no_further() {
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 60.0, |_| paced(18.0 * MS));
        assert_eq!(steps, [9, 8, 7, 6, 5, 4, 3, 2, 1]);
        // Very slow ones two at a time.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 60.0, |_| paced(40.0 * MS));
        assert_eq!(steps, [8, 6, 4, 2, 1]);
    }

    #[test]
    fn fast_frames_step_the_level_up_one_at_a_time_and_no_further() {
        let mut auto = Automatic::new();
        run(&mut auto, 60.0, |_| paced(40.0 * MS));
        assert_eq!(auto.level(), Level::LOWEST);
        let steps = run(&mut auto, 600.0, |_| paced(3.0 * MS));
        assert_eq!(steps, [2, 3, 4, 5, 6, 7, 8, 9, 10]);
        // At the highest it stays, and a machine that is fast from the start never
        // leaves it.
        assert_eq!(run(&mut auto, 60.0, |_| paced(3.0 * MS)), []);
        assert_eq!(run(&mut Automatic::new(), 60.0, |_| paced(3.0 * MS)), []);
    }

    #[test]
    fn frames_neither_slow_nor_fast_hold_the_level() {
        for device in [9.5 * MS, 12.0 * MS, 16.0 * MS] {
            let mut auto = Automatic::new();
            assert_eq!(run(&mut auto, 300.0, |_| paced(device)), [], "{device}");
            run(&mut auto, 5.0, |_| paced(20.0 * MS));
            assert!(auto.level() < Level::HIGHEST);
            assert_eq!(run(&mut auto, 25.0, |_| paced(device)), [], "{device}");
        }
    }

    #[test]
    fn a_device_that_slows_its_clock_gets_its_level_back() {
        // One that takes three quarters of the budget whatever it draws while it has
        // time to spare, after a while when it was busy with something else.
        let mut auto = Automatic::new();
        run(&mut auto, 6.0, |_| paced(20.0 * MS));
        assert!(auto.level() < Level::HIGHEST);
        run(&mut auto, 600.0, |_| paced(0.75 * BUDGET));
        assert_eq!(auto.level(), Level::HIGHEST);
    }

    #[test]
    fn a_display_slower_than_60_a_second_does_not_make_frames_late() {
        let shown = FrameTimes {
            interval: 0.02,
            work: 2.0 * MS,
            device: Some(18.5 * MS),
        };
        let mut auto = Automatic::new();
        auto.set_display(1.0 / 50.0);
        assert_eq!(run(&mut auto, 60.0, |_| shown), []);
    }

    #[test]
    fn it_settles_where_the_machine_keeps_up() {
        // A machine that takes 3.2 ms for each level: 32 ms at the highest.
        let cost = |level: Level| paced(3.2 * MS * f64::from(level.number()));
        let mut auto = Automatic::new();
        run(&mut auto, 30.0, cost);
        assert_eq!(auto.level().number(), 5);
        // It tries a level more now and then, ever more seldom, and comes back at once.
        let changes = run(&mut auto, 1200.0, cost);
        assert!(changes.iter().all(|&level| level == 5 || level == 6));
        assert!(changes.len() <= 12, "{changes:?}");
        assert_eq!(auto.level().number(), 5);
    }

    #[test]
    fn a_level_found_too_slow_is_tried_again_ever_more_seldom() {
        // Level 6 and up cannot be drawn in time, and 5 leaves room: without a wait
        // the level would go up and down for ever.
        let cost = |level: Level| paced(if level.number() > 5 { 20.0 } else { 5.0 } * MS);
        let mut auto = Automatic::new();
        run(&mut auto, 20.0, cost);
        let changes = run(&mut auto, 600.0, cost).len();
        assert!((2..=10).contains(&changes), "{changes}");
        assert!(run(&mut auto, 400.0, cost).len() <= 2);
    }

    #[test]
    fn a_level_the_player_chose_stays_until_another_is_chosen() {
        let slow = |_: Level| paced(40.0 * MS);
        let three = Quality::Fixed(Level(3));
        let mut auto = Automatic::of(three);
        assert_eq!(auto.chosen(), three);
        assert_eq!(run(&mut auto, 60.0, slow), []);
        assert_eq!(auto.level(), Level(3));
        // Picked again, it goes on from the level there was.
        auto.choose(Quality::Automatic);
        assert_eq!(
            (auto.chosen(), auto.level()),
            (Quality::Automatic, Level(3))
        );
        assert_eq!(run(&mut auto, 60.0, slow).last(), Some(&1));
        // Stepped through, there is nothing past either end.
        let mut quality = Quality::Automatic;
        assert_eq!(quality.beside(false), quality);
        for n in 1..=10 {
            quality = quality.beside(true);
            assert_eq!(quality.number(), Some(n));
        }
        assert_eq!(quality.beside(true), quality);
        assert_eq!(quality.beside(false).number(), Some(9));
    }

    #[test]
    fn a_stall_changes_nothing() {
        let (mut auto, mut untold) = (Automatic::new(), Automatic::new());
        for n in 0..3000 {
            let device = if n % 60 == 0 { 200.0 } else { 6.0 };
            assert_eq!(auto.frame(paced(device * MS)), None);
            let unmeasured = FrameTimes {
                device: None,
                ..paced(device * MS)
            };
            assert_eq!(untold.frame(unmeasured), None);
        }
    }

    #[test]
    fn where_the_device_does_not_tell_late_frames_count_as_slow() {
        let shown = |interval: f64, work: f64| FrameTimes {
            interval: interval * MS,
            work: work * MS,
            device: None,
        };
        // Every other picture of the display missed.
        let mut auto = Automatic::new();
        let steps = run(&mut auto, 5.0, |_| shown(33.3, 4.0));
        assert_eq!(steps[..2], [8, 6]);
        // In time: nothing says it is slow, whatever the wait for the display.
        let mut auto = Automatic::new();
        assert_eq!(run(&mut auto, 60.0, |_| shown(16.7, 12.0)), []);
        // A machine that misses at 8 and up settles below, trying 8 ever more seldom.
        let cost = |level: Level| shown(if level.number() > 7 { 33.3 } else { 16.7 }, 3.0);
        run(&mut auto, 60.0, cost);
        assert!(run(&mut auto, 1000.0, cost).len() <= 10);
        assert!(auto.level().number() <= 8);
    }

    #[test]
    fn scripts_that_hold_frames_up_do_not_lower_the_level() {
        let mut auto = Automatic::new();
        let busy = FrameTimes {
            interval: 40.0 * MS,
            work: 38.0 * MS,
            device: Some(20.0 * MS),
        };
        assert_eq!(run(&mut auto, 60.0, |_| busy), []);
        let untold = FrameTimes {
            device: None,
            ..busy
        };
        assert_eq!(run(&mut auto, 60.0, |_| untold), []);
    }
}
