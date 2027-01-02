//! The state the runtime and every host function share, and how instances and values are
//! given to scripts.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Function, Lua, Table, Value as LuaValue, WeakLua};
use placewright_core::scheduler::{Scheduler, TaskHandle};
use placewright_core::{DataModel, InstanceId, Value};

use crate::interface::input::InputState;
use crate::runtime::native::Native;
use crate::runtime::output::OutputSink;
use crate::runtime::running::{RunId, Running};
use crate::runtime::task::Task;
use crate::runtime::watchdog::Watchdog;
use crate::runtime::{clock, closing, log, require, settings, starting};
use crate::values;

/// State shared by the runtime and every host function.
pub(crate) struct Shared {
    pub(crate) model: Rc<RefCell<DataModel>>,
    pub(crate) scheduler: RefCell<Scheduler<Task>>,
    pub(crate) sink: Box<dyn OutputSink>,
    pub(crate) lua: WeakLua,
    /// The global table scripts read through. Read-only once the state is sealed.
    pub(crate) base_env: Table,
    pub(crate) tostring: Function,
    pub(crate) close: Function,
    /// Luau's own `os` library, which scripts do not get.
    pub(super) machine_os: Table,
    /// The instance methods made by the glue.
    pub(crate) methods: OnceCell<Table>,
    /// Instance userdata by [`InstanceId::number`], held weakly.
    pub(crate) instance_cache: Table,
    /// What each name reads of the instances of each class, as it is found out.
    pub(crate) routes: crate::direct::Routes,
    /// The enum items scripts have named, by enum and number.
    pub(crate) enum_cache: Table,
    /// What lets go of destroyed instances.
    pub(crate) collecting: crate::runtime::collecting::Collecting,
    pub(crate) modules: require::Modules,
    /// Scheduled threads by address, for `task.cancel`, each with the run it is of.
    pub(super) scheduled: RefCell<HashMap<usize, (TaskHandle, Option<RunId>)>>,
    /// Which script each thread and function belongs to.
    pub(crate) running: Running,
    /// The phases of a frame in which scripts run in parallel, and what waits for one.
    pub(crate) parallel: crate::runtime::parallel::ParallelState,
    /// The globals of each `Actor`'s scripts, and the messages sent to them.
    pub(crate) actors: crate::runtime::actors::ActorState,
    pub(crate) shared_tables: crate::values::shared_table::SharedTables,
    pub(crate) flush_depth: Cell<u32>,
    pub(super) native_depth: Cell<u32>,
    pub(crate) turns: super::turns::Turns,
    /// Set while events are dropped at the re-entrancy limit: a listener that is a
    /// script function then reports the drop instead of running.
    pub(crate) refusing: Cell<bool>,
    pub(super) watchdog: Watchdog,
    pub(super) native: Native,
    /// Who is told of each script, for a game whose scripts are stopped and looked into.
    pub(super) debugs: OnceCell<Rc<dyn super::debugged::Debugs>>,
    /// The keyboard and the mouse, and the functions bound to the render step.
    pub(crate) input: InputState,
    /// What the player has to play with.
    pub(crate) devices: crate::interface::devices::DeviceState,
    pub(crate) touch: crate::interface::touch::TouchState,
    /// The functions of `ContextActionService`, and the input action system.
    pub(crate) actions: crate::interface::actions::ActionState,
    pub(crate) bindings: crate::interface::bindings::BindingState,
    pub(crate) mouse: crate::interface::mouse::MouseState,
    /// The handles in the world, as they were last drawn.
    pub(crate) handles: crate::interface::handles::HandleState,
    /// What scripts say of dragging, of the order of layouts and of styles.
    pub(crate) drags: crate::interface::drags::DragState,
    pub(crate) chat: crate::chat::ChatState,
    pub(crate) layouts: crate::interface::layouts::LayoutState,
    pub(crate) styles: crate::interface::styles::StyleState,
    /// What is selected in the interface.
    pub(crate) ads: crate::interface::ads::AdState,
    pub(crate) cursor: crate::interface::cursor::CursorState,
    pub(crate) navigation: crate::interface::navigation::NavigationState,
    pub(crate) localization: crate::localization::LocalizationState,
    /// What is called at a fixed rate.
    pub(crate) fixed: crate::runtime::simulating::Bindings,
    pub(crate) core_gui: crate::interface::core_gui::CoreState,
    pub(crate) haptics: crate::interface::haptics::HapticState,
    pub(crate) camera: crate::camera::CameraState,
    /// The clips scripts can load and the tracks that play them.
    pub(crate) animation: crate::playback::animation::AnimationState,
    /// The host's simulation, run in each step between `Stepped` and
    /// `PostSimulation`.
    pub(super) simulation: RefCell<Option<Simulation>>,
    /// The server's side of the players: joining, spawning, health and respawning.
    pub(crate) players: RefCell<placewright_players::Server>,
    /// The host's simulated world, behind what scripts ask of parts.
    pub(crate) world: crate::world::host::WorldState,
    /// Which scripts run here.
    pub(crate) scripts: starting::ScriptState,
    /// What the output holds and who listens to it.
    pub(crate) log: log::LogState,
    /// The player's settings.
    pub(crate) settings: settings::SettingsState,
    /// The glue's function that calls what `coroutine.finally` registered on a thread,
    /// and whether anything ever was.
    pub(super) finish: OnceCell<Function>,
    pub(super) has_finalizers: Cell<bool>,
    /// Whether each instance remembers the script that made it.
    pub(crate) notes_makers: Cell<bool>,
    /// The classes that have each method of the services, and what they gave scripts.
    pub(crate) service_methods: super::services::ServiceMethods,
    pub(crate) loose: super::services::Loose,
    /// What scripts asked for and is not built.
    pub(crate) unbuilt: crate::instance::unbuilt::Unbuilt,
    /// The glue's function that makes one which raises a message where it is called.
    pub(crate) refuse: OnceCell<Function>,
    /// The data store, the memory store and messaging, if the host gave them.
    pub(crate) stores: crate::stores::StoreState,
    /// What scripts reach outside the game, and the other utility services.
    pub(crate) services: crate::services::ServiceState,
    /// The game's own models, and what its pack says of its assets.
    pub(crate) assets: crate::assets::AssetState,
    /// The teleports asked for and what players brought here.
    pub(crate) teleport: crate::teleport::TeleportState,
    /// What players are asked to buy, and what they have ordered.
    pub(crate) market: crate::market::MarketState,
    /// Every `Sound` in the game and what the host's output was told of it.
    pub(crate) sound: crate::playback::sound::SoundState,
    pub(crate) video: crate::playback::video::VideoState,
    /// What was asked of effects, and the explosions to set off.
    pub(crate) effects: crate::playback::effects::EffectState,
    pub(crate) lighting: crate::lighting::LightingState,
    /// The paths scripts hold and the searches under way.
    pub(crate) paths: crate::world::paths::PathState,
    /// What is drawn into each `WireframeHandleAdornment`.
    pub(crate) wires: crate::world::wires::WireState,
    /// Every tween and which of them move.
    pub(crate) tweens: crate::playback::tween::TweenState,
    /// The attributes, as last told, of the instances scripts listen to.
    pub(crate) attributes: crate::instance::attributes::AttributeState,
    /// The local player's interface.
    pub(crate) gui: crate::interface::gui::GuiState,
    /// The remotes and bindables: what waits to be sent, heard or answered.
    pub(crate) remote: crate::remote::RemoteState,
    /// The groups of instances that follow a selector.
    pub(crate) collections: crate::instance::collections::CollectionState,
    /// Who waits for a place to be streamed.
    pub(crate) streaming: crate::world::streaming::StreamState,
    /// The models a script gave a `PrimaryPart` since the last step.
    pub(crate) given_primary: RefCell<Vec<InstanceId>>,
    /// What runs when the game closes.
    pub(crate) closing: closing::ClosingState,
    /// How many frames were prepared.
    pub(crate) frames: Cell<i64>,
    /// The host's clock and time zone, if it gave them.
    pub(crate) clock: clock::Clock,
    /// What is drawn from when a script gives no seed.
    pub(crate) random: Cell<crate::values::random::Generator>,
}

/// What the host runs to simulate one step: the tree and the step's length.
pub(super) type Simulation = Box<dyn FnMut(&Rc<RefCell<DataModel>>, f64)>;

impl Shared {
    /// The userdata for an instance. One instance always gives the same userdata, so
    /// references compare equal and work as table keys.
    pub(crate) fn instance(&self, lua: &Lua, id: InstanceId) -> mlua::Result<LuaValue> {
        let key = id.number();
        if let LuaValue::UserData(data) = self.instance_cache.raw_get(key)? {
            return Ok(LuaValue::UserData(data));
        }
        // One that was let go is there no more, and what still names it names nothing.
        if self.is_gone(id) {
            return Ok(LuaValue::Nil);
        }
        let data = crate::direct::new_instance(lua, id)?;
        self.instance_cache.raw_set(key, &data)?;
        Ok(LuaValue::UserData(data))
    }

    /// Gives a script an instance that was made for it, which goes once no script can come
    /// to it, unless it was put somewhere.
    pub(crate) fn give(&self, lua: &Lua, id: InstanceId) -> mlua::Result<LuaValue> {
        let given = self.instance(lua, id);
        self.model.borrow_mut().leave_to_scripts(id);
        given
    }

    /// Whether the tree has let go of the instance.
    pub(crate) fn is_gone(&self, id: InstanceId) -> bool {
        self.model
            .try_borrow()
            .is_ok_and(|model| !model.contains(id))
    }

    /// Whether a script may still hold a reference to the instance. One that no script
    /// holds may be reported as held until Luau has collected it.
    pub(crate) fn is_held(&self, id: InstanceId) -> bool {
        let held = self.instance_cache.raw_get::<LuaValue>(id.number());
        held.is_ok_and(|held| !held.is_nil())
    }

    /// How many players this server has.
    pub(crate) fn player_count(&self) -> usize {
        self.players.borrow().players().len()
    }

    /// A tree value as a script value.
    pub(crate) fn to_lua(&self, lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
        values::to_lua(self, lua, value)
    }

    /// A text as a script value; nil if memory has run out.
    pub(crate) fn text(&self, text: &str) -> LuaValue {
        let made = self.lua.try_upgrade().map(|lua| lua.create_string(text));
        match made {
            Some(Ok(text)) => LuaValue::String(text),
            _ => LuaValue::Nil,
        }
    }
}
