//! Making a runtime: a new Luau state bound to a tree, with everything scripts can reach
//! registered in it.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::{Function, Table, Value as LuaValue, VmState};
use placewright_core::scheduler::Scheduler;
use placewright_core::DataModel;

use crate::instance;
use crate::interface::input::{self, InputState};
use crate::runtime::output::{output_function, OutputLevel, OutputSink};
use crate::runtime::running::Running;
use crate::runtime::watchdog::{Watchdog, TIMEOUT_MESSAGE};
use crate::runtime::{clock, closing, log, require, sandbox, settings, signal, starting, task};
use crate::runtime::{unicode, Runtime, Shared, GLUE_NAME};
use crate::values::{self, EnumRef};

/// The runtime could not be set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the script runtime could not start: {}", self.0)
    }
}

impl std::error::Error for Error {}

impl Runtime {
    /// Binds a new Luau state to the tree. Output of scripts goes to `sink`. Creates
    /// the `Workspace` service if the class data knows it and the tree has none.
    pub fn new(
        model: Rc<RefCell<DataModel>>,
        sink: impl OutputSink + 'static,
    ) -> Result<Self, Error> {
        Self::build(model, Box::new(sink)).map_err(|error| Error(error.to_string()))
    }

    fn build(model: Rc<RefCell<DataModel>>, sink: Box<dyn OutputSink>) -> mlua::Result<Self> {
        let lua = sandbox::new_state()?;
        let globals = lua.globals();
        let cache = lua.create_table()?;
        let cache_meta = lua.create_table()?;
        cache_meta.raw_set("__mode", "v")?;
        cache.set_metatable(Some(cache_meta))?;
        let coroutine: Table = globals.raw_get("coroutine")?;

        let shared = Rc::new(Shared {
            model,
            scheduler: RefCell::new(Scheduler::new()),
            sink,
            lua: lua.weak(),
            base_env: globals.clone(),
            tostring: globals.raw_get("tostring")?,
            close: coroutine.raw_get("close")?,
            machine_os: globals.raw_get("os")?,
            methods: OnceCell::new(),
            instance_cache: cache,
            enum_cache: lua.create_table()?,
            instance_keys: RefCell::new(HashMap::new()),
            modules: require::Modules::default(),
            running: Running::new(&lua)?,
            scheduled: RefCell::new(HashMap::new()),
            flush_depth: Cell::new(0),
            native_depth: Cell::new(0),
            refusing: Cell::new(false),
            watchdog: Watchdog::new(),
            input: InputState::default(),
            devices: Default::default(),
            touch: Default::default(),
            actions: Default::default(),
            bindings: Default::default(),
            mouse: Default::default(),
            drags: Default::default(),
            chat: Default::default(),
            layouts: Default::default(),
            styles: Default::default(),
            ads: Default::default(),
            cursor: Default::default(),
            navigation: Default::default(),
            core_gui: Default::default(),
            fixed: Default::default(),
            localization: Default::default(),
            haptics: Default::default(),
            camera: Default::default(),
            animation: crate::playback::animation::AnimationState::new()?,
            simulation: RefCell::new(None),
            players: RefCell::new(placewright_players::Server::new()),
            world: crate::world::host::WorldState::default(),
            scripts: starting::ScriptState::default(),
            log: log::LogState::default(),
            settings: settings::SettingsState::default(),
            finish: OnceCell::new(),
            has_finalizers: Cell::new(false),
            service_methods: Default::default(),
            loose: Default::default(),
            stores: crate::stores::StoreState::default(),
            services: Default::default(),
            assets: Default::default(),
            teleport: Default::default(),
            sound: crate::playback::sound::SoundState::default(),
            effects: crate::playback::effects::EffectState::default(),
            lighting: crate::lighting::LightingState::default(),
            paths: crate::world::paths::PathState::default(),
            wires: crate::world::wires::WireState::default(),
            tweens: crate::playback::tween::TweenState::default(),
            attributes: crate::instance::attributes::AttributeState::default(),
            collections: crate::instance::collections::CollectionState::default(),
            streaming: crate::world::streaming::StreamState::default(),
            given_primary: RefCell::default(),
            closing: closing::ClosingState::default(),
            frames: Cell::new(0),
            gui: crate::interface::gui::GuiState::default(),
            handles: crate::interface::handles::HandleState::default(),
            remote: crate::remote::RemoteState::default(),
            clock: clock::Clock::default(),
            random: Cell::new(crate::values::random::Generator::new(0)),
        });
        lua.set_app_data(shared.clone());
        let s = shared.clone();
        lua.set_interrupt(move |lua| {
            if s.watchdog.is_over() {
                // The error itself is the bare message; the report adds where it hit.
                let trace = lua.traceback(Some(TIMEOUT_MESSAGE), 0);
                *s.watchdog.trace.borrow_mut() = trace.ok().map(|t| t.to_string_lossy());
                Err(mlua::Error::RuntimeError(TIMEOUT_MESSAGE.to_owned()))
            } else {
                Ok(VmState::Continue)
            }
        });

        // The host functions, for the glue to wrap.
        let raw = lua.create_table()?;
        raw.raw_set("yielding", lua.create_table()?)?;
        let libraries = lua.create_table()?;
        instance::register(&lua, &shared, &raw, &libraries)?;
        input::register(&lua, &shared, &raw)?;
        crate::playback::animation::register(&lua, &shared, &raw, &libraries)?;
        crate::playback::sound::register(&lua, &shared, &raw)?;
        crate::playback::tween::register(&lua, &shared, &raw)?;
        crate::interface::gui::register(&lua, &shared, &raw)?;
        crate::instance::instance_methods::register(&lua, &shared, &raw)?;
        crate::instance::attributes::register(&lua, &shared, &raw)?;
        crate::world::params::register(&lua, &shared, &raw, &libraries)?;
        crate::world::terrain::register(&lua, &shared, &raw)?;
        crate::world::cells::register(&lua, &shared, &raw)?;
        crate::playback::effects::register(&lua, &shared, &raw)?;
        crate::world::materials::register(&lua, &shared, &raw)?;
        crate::lighting::register(&lua, &shared, &raw)?;
        crate::world::wires::register(&lua, &shared, &raw)?;
        crate::instance::collections::register(&lua, &shared, &raw)?;
        closing::register(&lua, &shared, &raw)?;
        crate::values::region::register(&lua, &shared, &libraries)?;
        crate::values::small_types::register(&lua, &shared, &libraries)?;
        crate::values::records::register(&lua, &shared, &libraries)?;
        crate::values::date_time::register(&lua, &shared, &libraries)?;
        crate::values::random::register(&lua, &shared, &raw, &libraries)?;
        crate::values::value_methods::register(&lua, &shared, &raw)?;
        signal::register(&lua, &shared, &raw)?;
        task::register(&lua, &shared, &raw)?;
        values::register(&lua, &shared, &raw, &libraries)?;
        crate::values::value_types::register(&lua, &shared, &libraries)?;
        crate::values::brick_color::register(&lua, &shared, &libraries)?;
        sandbox::register_os(&lua, &shared, &libraries)?;
        require::register(&lua, &shared, &raw)?;
        log::register(&lua, &shared, &raw)?;
        settings::register(&lua, &shared, &raw)?;
        unicode::register(&lua, &raw)?;
        sandbox::register_globals(&lua, &shared, &raw)?;
        crate::playback::animation::register_yielding(&lua, &shared, &raw)?;
        crate::playback::sound::register_yielding(&lua, &shared, &raw)?;
        crate::solid::register(&lua, &shared, &raw)?;
        crate::teleport::register(&lua, &shared, &raw)?;
        crate::remote::register(&lua, &shared, &raw)?;
        crate::world::queries::register(&lua, &shared, &raw)?;
        crate::world::groups::register(&lua, &shared, &raw)?;
        crate::world::parts::register(&lua, &shared, &raw)?;
        crate::world::paths::register(&lua, &shared, &raw)?;
        crate::world::joining::register(&lua, &shared, &raw)?;
        crate::world::movers::register(&lua, &shared, &raw)?;
        crate::world::contacts::register(&lua, &shared, &raw)?;
        crate::instance::tree_methods::register(&lua, &shared, &raw, &libraries)?;
        let collections = lua
            .load(include_str!("collection.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .into_function()?;
        raw.raw_set("collections", collections)?;
        // After the rest: a method of theirs stays for their classes.
        crate::characters::register(&lua, &shared, &raw)?;
        crate::interface::register(&lua, &shared, &raw)?;
        crate::camera::register(&lua, &shared, &raw)?;
        let mut lists = [&crate::stores::METHODS[..], &crate::services::METHODS].concat();
        lists.extend(crate::assets::METHODS);
        lists.push(crate::characters::dressing::METHODS);
        lists.push(&crate::runtime::simulating::METHODS);
        lists.push(crate::localization::METHODS);
        lists.push(crate::world::streaming::METHODS);
        lists.push(crate::interface::reaching::METHODS);
        lists.push(crate::interface::videos::METHODS);
        lists.push(crate::chat::METHODS);
        lists.push(crate::chat::OLDER_METHODS);
        lists.push(crate::instance::refused::METHODS);
        crate::runtime::services::register(&lua, &shared, &raw, &lists)?;
        raw.raw_set(
            "print",
            output_function(&lua, &shared, "print", OutputLevel::Print)?,
        )?;
        raw.raw_set(
            "warn",
            output_function(&lua, &shared, "warn", OutputLevel::Warn)?,
        )?;
        raw.raw_set("libraries", libraries)?;

        let glue: Table = lua
            .load(include_str!("glue.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .call(&raw)?;
        lua.set_named_registry_value(crate::META_KEY, glue.raw_get::<Table>("meta")?)?;
        let vector: Table = glue.raw_get::<Table>("meta")?.raw_get("vector")?;
        lua.set_type_metatable::<mlua::Vector>(Some(vector));
        let _ = shared.methods.set(glue.raw_get("methods")?);
        crate::instance::collections::set_update(&shared, glue.raw_get("update_collections")?);
        for pair in glue
            .raw_get::<Table>("globals")?
            .pairs::<LuaValue, LuaValue>()
        {
            let (name, value) = pair?;
            globals.raw_set(name, value)?;
        }
        values::add_constants(&lua, &globals)?;
        let finish: Function = lua
            .load(include_str!("library.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .call((raw, glue.raw_get::<Function>("wrap_all")?))?;
        let _ = shared.finish.set(finish);

        let (root, workspace) = {
            let mut model = shared.model.borrow_mut();
            (model.root(), model.create_service("Workspace").ok())
        };
        glue.raw_get::<Function>("set_game")?
            .call::<()>(shared.instance(&lua, root)?)?;
        // Each has an older name with a capital too.
        for name in ["game", "Game"] {
            globals.raw_set(name, shared.instance(&lua, root)?)?;
        }
        if let Some(workspace) = workspace {
            for name in ["workspace", "Workspace"] {
                globals.raw_set(name, shared.instance(&lua, workspace)?)?;
            }
        }
        globals.raw_set("Enum", lua.create_userdata(EnumRef(None))?)?;
        crate::playback::sound::watch(&shared);
        crate::playback::effects::watch(&shared);
        crate::interface::ads::watch(&shared);
        crate::lighting::watch(&shared);

        sandbox::seal(&lua)?;
        Ok(Runtime { lua, shared })
    }
}
