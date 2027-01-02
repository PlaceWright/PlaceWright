//! What a file is, by its name: the endings Rojo knows, a project's own rules before them,
//! and the files a project leaves out.

use std::path::{Component, Path, PathBuf};

use globset::{GlobBuilder, GlobMatcher};

/// What a script file is made into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Script {
    Module,
    /// A `Script`, by the item of `RunContext` it has.
    Run(&'static str),
    Local,
    /// By whether the project asks for the older kinds of script.
    Server,
    Client,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Script(Script),
    Project,
    JsonModel,
    Json,
    Toml,
    Csv,
    Text,
    /// A model file, binary or XML.
    Model,
    /// YAML, which Rojo reads and we do not.
    Yaml,
    Ignore,
}

/// The endings of file names, the longer before the shorter that they end in.
const ENDINGS: [(&str, Kind); 23] = [
    (".server.lua", Kind::Script(Script::Server)),
    (".server.luau", Kind::Script(Script::Server)),
    (".client.lua", Kind::Script(Script::Client)),
    (".client.luau", Kind::Script(Script::Client)),
    (".plugin.lua", Kind::Script(Script::Run("Plugin"))),
    (".plugin.luau", Kind::Script(Script::Run("Plugin"))),
    (".lua", Kind::Script(Script::Module)),
    (".luau", Kind::Script(Script::Module)),
    (".project.json", Kind::Project),
    (".project.jsonc", Kind::Project),
    (".model.json", Kind::JsonModel),
    (".model.jsonc", Kind::JsonModel),
    // A meta file says things of the file beside it, and is none itself.
    (".meta.json", Kind::Ignore),
    (".meta.jsonc", Kind::Ignore),
    (".json", Kind::Json),
    (".jsonc", Kind::Json),
    (".toml", Kind::Toml),
    (".csv", Kind::Csv),
    (".txt", Kind::Text),
    (".rbxm", Kind::Model),
    (".rbxmx", Kind::Model),
    (".yaml", Kind::Yaml),
    (".yml", Kind::Yaml),
];

/// The files that make their folder something else than a folder, the first that is there
/// before the others.
pub(crate) const INITS: [&str; 9] = [
    "init.luau",
    "init.lua",
    "init.server.luau",
    "init.server.lua",
    "init.client.luau",
    "init.client.lua",
    "init.plugin.lua",
    "init.plugin.luau",
    "init.csv",
];

/// What a file is by its ending, and its name without that.
pub(crate) fn by_ending(name: &str) -> Option<(Kind, &str)> {
    ENDINGS
        .iter()
        .find_map(|(ending, kind)| Some((*kind, name.strip_suffix(ending)?)))
}

/// A `use` of a sync rule.
pub(crate) fn by_use(named: &str) -> Option<Kind> {
    Some(match named {
        "serverScript" => Kind::Script(Script::Server),
        "clientScript" => Kind::Script(Script::Client),
        "moduleScript" => Kind::Script(Script::Module),
        "legacyServerScript" => Kind::Script(Script::Run("Legacy")),
        "legacyClientScript" => Kind::Script(Script::Local),
        "runContextServerScript" => Kind::Script(Script::Run("Server")),
        "runContextClientScript" => Kind::Script(Script::Run("Client")),
        "pluginScript" => Kind::Script(Script::Run("Plugin")),
        "json" => Kind::Json,
        "toml" => Kind::Toml,
        "yaml" => Kind::Yaml,
        "csv" => Kind::Csv,
        "text" => Kind::Text,
        "jsonModel" => Kind::JsonModel,
        "rbxm" | "rbxmx" => Kind::Model,
        "project" => Kind::Project,
        "ignore" => Kind::Ignore,
        _ => return None,
    })
}

/// A pattern for paths from a project file's folder. `*` takes in `/` as `**` does.
#[derive(Clone, Debug)]
pub(crate) struct Glob(GlobMatcher);

impl Glob {
    pub fn new(pattern: &str) -> Result<Glob, String> {
        // `\` is taken for `/` on every system, so that one project is one place on all.
        let pattern = pattern.replace('\\', "/");
        let glob = GlobBuilder::new(&pattern).backslash_escape(false).build();
        match glob {
            Ok(glob) => Ok(Glob(glob.compile_matcher())),
            Err(why) => Err(why.kind().to_string()),
        }
    }

    fn is_match(&self, path: &str) -> bool {
        self.0.is_match(path)
    }
}

/// A sync rule.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    pub pattern: Glob,
    pub exclude: Option<Glob>,
    pub kind: Kind,
    pub suffix: Option<String>,
}

/// A pattern of `globIgnorePaths`.
#[derive(Clone, Debug)]
pub(crate) struct Ignore {
    /// The folder of the project file that states it.
    pub base: PathBuf,
    pub pattern: Glob,
    /// Written with a `!`: what it matches is taken in again.
    pub keep: bool,
}

/// The path from a folder, with `/` on every system. A path that is not in the folder
/// stays whole.
fn relative(path: &Path, base: &Path) -> String {
    let path = path.strip_prefix(base).unwrap_or(path);
    let parts = path.components().filter(|part| *part != Component::CurDir);
    let parts: Vec<_> = parts
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

/// Whether the last pattern that matches the path leaves it out.
pub(crate) fn is_ignored(path: &Path, ignores: &[Ignore]) -> bool {
    let last = ignores
        .iter()
        .rev()
        .find(|ignore| ignore.pattern.is_match(&relative(path, &ignore.base)));
    last.is_some_and(|ignore| !ignore.keep)
}

/// What a file is, and the name of its instance. None for a file that is nothing.
pub(crate) fn kind_of(
    path: &Path,
    name: &str,
    base: &Path,
    rules: &[Rule],
) -> Option<(Kind, String)> {
    if !rules.is_empty() {
        let path = relative(path, base);
        let rule = rules.iter().find(|rule| {
            let excluded = rule
                .exclude
                .as_ref()
                .is_some_and(|glob| glob.is_match(&path));
            rule.pattern.is_match(&path) && !excluded
        });
        if let Some(rule) = rule {
            let short = match &rule.suffix {
                Some(suffix) => name.strip_suffix(suffix.as_str()),
                // What follows the last dot, unless the dot begins the name.
                None => name.rfind('.').filter(|at| *at > 0).map(|at| &name[..at]),
            };
            return Some((rule.kind, short.unwrap_or(name).to_owned()));
        }
    }
    by_ending(name).map(|(kind, short)| (kind, short.to_owned()))
}
