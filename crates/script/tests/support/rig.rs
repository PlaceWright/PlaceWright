//! The default rig in a world, and what the animation tests do with it.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_script::{OutputLevel, Runtime};

use super::STEP;

/// A tree with the real class data, a runtime over it and what it printed.
pub struct World {
    pub runtime: Runtime,
    pub output: Rc<RefCell<Vec<(OutputLevel, String)>>>,
}

/// Puts the default rig in the workspace with its root part held still, and shares
/// the things the tests use through `_G`.
const SETUP: &str = r#"
    local rig = PlaceWrightDev.DefaultRig()
    rig.HumanoidRootPart.Anchored = true
    rig.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, 0)
    rig.Parent = workspace
    local animator = rig.Humanoid.Animator
    _G.rig, _G.animator = rig, animator
    function _G.load(name)
        local animation = Instance.new("Animation")
        animation.AnimationId = "placewright://animations/" .. name
        return animator:LoadAnimation(animation), animation
    end
    -- Waits until a step has posed the joints and placed the parts.
    function _G.frame()
        game:GetService("RunService").Heartbeat:Wait()
    end
    function _G.at(part)
        local p = rig[part].Position
        return string.format("%.3f %.3f %.3f", p.X, p.Y, p.Z)
    end
"#;

/// What every test chunk starts with: the setup's names as locals, on one line so
/// line numbers in errors stay the chunk's own.
pub const PRELUDE: &str =
    "local rig, animator, load, at, frame = _G.rig, _G.animator, _G.load, _G.at, _G.frame; ";

impl World {
    /// A world in deferred mode, as the Baseplate is.
    pub fn new() -> World {
        Self::with_behavior("Deferred")
    }

    pub fn with_behavior(behavior: &str) -> World {
        let super::World {
            runtime, output, ..
        } = super::World::real_with(behavior);
        let world = World { runtime, output };
        world.runtime.run_source("setup", SETUP);
        world
    }

    /// Runs a chunk that sees the setup's names.
    pub fn run(&self, source: &str) {
        let chunk = format!("{PRELUDE}{source}");
        self.runtime.run_source("test", &chunk);
    }

    pub fn steps(&self, count: usize) {
        for _ in 0..count {
            self.runtime.step(STEP);
        }
    }

    pub fn of(&self, level: OutputLevel) -> Vec<String> {
        let output = self.output.borrow();
        let of_level = output.iter().filter(|(l, _)| *l == level);
        of_level.map(|(_, text)| text.clone()).collect()
    }

    pub fn prints(&self) -> Vec<String> {
        self.of(OutputLevel::Print)
    }

    pub fn assert_no_errors(&self) {
        assert_eq!(self.of(OutputLevel::Error), Vec::<String>::new());
    }
}
