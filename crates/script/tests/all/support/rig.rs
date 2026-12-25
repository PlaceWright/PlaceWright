//! The default rig in a world, and what the animation tests do with it.

use std::ops::Deref;

use placewright_script::OutputLevel;

/// A world of the real class data with the default rig in it.
pub struct World(super::World);

impl Deref for World {
    type Target = super::World;

    fn deref(&self) -> &super::World {
        &self.0
    }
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
        let world = World(super::World::real_with(behavior));
        world.runtime.run_source("setup", SETUP);
        world
    }

    /// Runs a chunk that sees the setup's names.
    pub fn run(&self, source: &str) {
        let chunk = format!("{PRELUDE}{source}");
        self.runtime.run_source("test", &chunk);
    }

    /// What scripts printed so far.
    pub fn prints(&self) -> Vec<String> {
        self.of(OutputLevel::Print)
    }
}
