//! What one person prefers, kept on their computer and never in a project: a TOML file in
//! a folder of the editor's own, where the themes folder is too.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{value, Array, DocumentMut, Item, Table};

use crate::theme::{document, line_of, Fault};

/// How many of the places opened lately are remembered.
const MOST_RECENT: usize = 10;

/// The editor's folder in the user's own settings. `None` if the computer does not say
/// where those are.
pub fn of_user() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = if cfg!(windows) {
        PathBuf::from(var("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else {
        match var("XDG_CONFIG_HOME") {
            Some(config) => PathBuf::from(config),
            None => PathBuf::from(var("HOME")?).join(".config"),
        }
    };
    Some(base.join("PlaceWright").join("editor"))
}

/// How a person has a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelPrefers {
    pub shown: bool,
    /// Its width, or its height below the view, in points.
    pub size: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    /// The theme by name, or with `None` the one for the computer's setting.
    pub theme: Option<String>,
    /// The themes that go with that setting.
    pub light_theme: String,
    pub dark_theme: String,
    /// Studs the camera flies in a second.
    pub camera_speed: f32,
    /// Whether things are moved and turned in steps, and how large those are, in studs and
    /// in degrees.
    pub snap: bool,
    pub move_step: f32,
    pub turn_step: f32,
    /// Whether the handles are along the thing's own axes and not the world's.
    pub own_axes: bool,
    /// Whether the place's own interfaces are shown over its world.
    pub interfaces: bool,
    pub every_service: bool,
    /// Whether changes are written to the project's files as they are made.
    pub auto_save: bool,
    /// By the panel's id. One not here is as it is registered.
    pub panels: BTreeMap<String, PanelPrefers>,
    /// The folders of the projects opened lately, the last first.
    pub recent: Vec<PathBuf>,
}

impl Default for Preferences {
    fn default() -> Preferences {
        Preferences {
            theme: None,
            light_theme: "Light".to_owned(),
            dark_theme: "Dark".to_owned(),
            camera_speed: 40.0,
            snap: true,
            move_step: 1.0,
            turn_step: 15.0,
            own_axes: false,
            interfaces: true,
            every_service: false,
            auto_save: true,
            panels: BTreeMap::new(),
            recent: Vec::new(),
        }
    }
}

impl Preferences {
    /// What a file says. A setting that is not there is the usual one.
    fn read(text: &str) -> Result<Preferences, Fault> {
        let document = document(text)?;
        let mut all = Preferences::default();
        let wrong = |item: &Item, name: &str, wanted: &str| Fault {
            line: line_of(text, item.span()),
            words: format!("`{name}` is to be {wanted}"),
        };
        let number = |item: &Item| {
            let whole = item.as_integer().map(|n| n as f64);
            item.as_float().or(whole).map(|n| n as f32)
        };
        for (name, item) in document.as_table() {
            let word = || {
                let word = item.as_str().map(str::to_owned);
                word.ok_or_else(|| wrong(item, name, "words in quotes"))
            };
            let switch = || {
                let on = item.as_bool();
                on.ok_or_else(|| wrong(item, name, "`true` or `false`"))
            };
            match name {
                "theme" => all.theme = Some(word()?).filter(|name| name != SYSTEM),
                "light-theme" => all.light_theme = word()?,
                "dark-theme" => all.dark_theme = word()?,
                "camera-speed" => {
                    let speed = number(item).filter(|n| (0.1..=10_000.0).contains(n));
                    all.camera_speed =
                        speed.ok_or_else(|| wrong(item, name, "a number from 0.1 to 10000"))?;
                }
                "snap" => all.snap = switch()?,
                "own-axes" => all.own_axes = switch()?,
                "move-step" => {
                    let step = number(item).filter(|n| (0.001..=1000.0).contains(n));
                    all.move_step =
                        step.ok_or_else(|| wrong(item, name, "a number from 0.001 to 1000"))?;
                }
                "turn-step" => {
                    let step = number(item).filter(|n| (0.01..=180.0).contains(n));
                    all.turn_step =
                        step.ok_or_else(|| wrong(item, name, "a number from 0.01 to 180"))?;
                }
                "interfaces" => all.interfaces = switch()?,
                "every-service" => all.every_service = switch()?,
                "auto-save" => all.auto_save = switch()?,
                "recent" => {
                    let list = item.as_array().map(|list| {
                        let paths = list.iter().filter_map(|path| path.as_str());
                        // Projects, by their folders.
                        let is_place =
                            |path: &&str| path.ends_with(".rbxl") || path.ends_with(".rbxlx");
                        let paths = paths.filter(|path| !is_place(path));
                        paths.take(MOST_RECENT).map(PathBuf::from).collect()
                    });
                    all.recent = list.ok_or_else(|| wrong(item, name, "a list of paths"))?;
                }
                "panels" => {
                    let wanted = "a table of panels";
                    let panels = item.as_table_like();
                    for (id, panel) in panels.ok_or_else(|| wrong(item, name, wanted))?.iter() {
                        let shown = panel.get("shown").and_then(Item::as_bool);
                        let size = panel.get("size").and_then(number);
                        let both = shown.zip(size.filter(|size| size.is_finite()));
                        let (shown, size) = both
                            .ok_or_else(|| wrong(panel, id, "a panel: `shown` and its `size`"))?;
                        let prefers = PanelPrefers { shown, size };
                        all.panels.insert(id.to_owned(), prefers);
                    }
                }
                _ => {}
            }
        }
        Ok(all)
    }

    /// Writes them into a file's document, which keeps its comments and what is not ours.
    fn write(&self, document: &mut DocumentMut) {
        let mut set = |name: &str, to: toml_edit::Value| match document.get_mut(name) {
            Some(Item::Value(held)) => {
                let around = held.decor().clone();
                *held = to;
                *held.decor_mut() = around;
            }
            _ => document[name] = value(to),
        };
        set("theme", self.theme.as_deref().unwrap_or(SYSTEM).into());
        set("light-theme", self.light_theme.as_str().into());
        set("dark-theme", self.dark_theme.as_str().into());
        set("camera-speed", short(self.camera_speed).into());
        set("snap", self.snap.into());
        set("move-step", short(self.move_step).into());
        set("turn-step", short(self.turn_step).into());
        set("own-axes", self.own_axes.into());
        set("interfaces", self.interfaces.into());
        set("every-service", self.every_service.into());
        set("auto-save", self.auto_save.into());
        let recent = self.recent.iter().map(|path| path.to_string_lossy());
        let mut recent: Array = recent.map(|path| path.into_owned()).collect();
        for path in recent.iter_mut() {
            path.decor_mut().set_prefix("\n  ");
        }
        recent.set_trailing(if self.recent.is_empty() { "" } else { ",\n" });
        set("recent", recent.into());
        let panels = document
            .entry("panels")
            .or_insert(Item::Table(Table::new()));
        for (id, prefers) in &self.panels {
            let mut panel = toml_edit::InlineTable::new();
            panel.insert("shown", prefers.shown.into());
            panel.insert("size", f64::from(prefers.size.round()).into());
            panels[id.as_str()] = value(panel);
        }
    }

    /// A project was opened: it is the first of those opened lately.
    pub fn opened(&mut self, project: &Path) {
        self.recent.retain(|other| other != project);
        self.recent.insert(0, project.to_owned());
        self.recent.truncate(MOST_RECENT);
    }
}

/// The theme's name that stands for the computer's setting.
pub const SYSTEM: &str = "System";

/// A number as the shortest one that is the same to a 32-bit float.
fn short(number: f32) -> f64 {
    number.to_string().parse().unwrap_or(f64::from(number))
}

/// The folder preferences are kept in, and what was last written there.
pub struct Settings {
    folder: Option<PathBuf>,
    written: Preferences,
    /// Whether the file there cannot be read: it is the person's to put right, and is not
    /// written over.
    broken: bool,
}

impl Settings {
    /// Reads the preferences in a folder, with what is wrong with them. With no folder none
    /// are kept.
    pub fn open(folder: Option<PathBuf>) -> (Settings, Preferences, Option<String>) {
        let file = folder.as_deref().map(file_in);
        let read = match file.as_ref().map(fs::read_to_string) {
            None => Ok(Preferences::default()),
            Some(Err(error)) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Preferences::default())
            }
            Some(Err(error)) => Err(Fault {
                line: None,
                words: error.to_string(),
            }),
            Some(Ok(text)) => Preferences::read(&text),
        };
        let fault = read.as_ref().err().map(|fault| {
            let name = file.unwrap_or_default();
            format!(
                "the preferences in {} cannot be read, {fault}. The usual ones are used, and \
                 none are kept until the file is put right or taken away",
                name.display()
            )
        });
        let preferences = read.unwrap_or_default();
        let settings = Settings {
            folder,
            written: preferences.clone(),
            broken: fault.is_some(),
        };
        (settings, preferences, fault)
    }

    /// Where a person puts themes of their own.
    pub fn themes(&self) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join("themes"))
    }

    /// Writes the preferences if they are not those last written.
    pub fn save(&mut self, preferences: &Preferences) -> Result<(), String> {
        let Some(folder) = self.folder.as_ref().filter(|_| !self.broken) else {
            return Ok(());
        };
        if self.written == *preferences {
            return Ok(());
        }
        // Once, whether or not it can be: a full disk is not told of every second.
        self.written = preferences.clone();
        let file = file_in(folder);
        let held = fs::read_to_string(&file).ok();
        let held = held.and_then(|text| text.parse::<DocumentMut>().ok());
        let mut document = held.unwrap_or_default();
        preferences.write(&mut document);
        // Written beside the old one and put in its place, so that a crash leaves one of them
        // whole.
        let beside = file.with_extension("toml.new");
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(&beside, document.to_string()))
            .and_then(|()| fs::rename(&beside, &file))
            .map_err(|error| format!("cannot keep the preferences in {}: {error}", file.display()))
    }
}

fn file_in(folder: &Path) -> PathBuf {
    folder.join("preferences.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_are_read_as_they_were_written() {
        let mut all = Preferences {
            theme: Some("Mine".to_owned()),
            camera_speed: 12.3,
            move_step: 0.2,
            own_axes: true,
            interfaces: false,
            ..Preferences::default()
        };
        let prefers = PanelPrefers {
            shown: false,
            size: 240.0,
        };
        all.panels.insert("explorer".to_owned(), prefers);
        for n in 0..12 {
            all.opened(Path::new(&format!("place {n}")));
        }
        all.opened(Path::new("place 5"));
        assert_eq!(all.recent.len(), MOST_RECENT);
        assert_eq!(all.recent[0], Path::new("place 5"));
        let mut document: DocumentMut = "# mine\nodd = 3\ncamera-speed = 9 # slow\n"
            .parse()
            .unwrap();
        all.write(&mut document);
        let text = document.to_string();
        assert!(text.contains("# mine\nodd = 3\n"), "{text}");
        assert!(text.contains("camera-speed = 12.3 # slow"), "{text}");
        assert_eq!(Preferences::read(&text).unwrap(), all, "{text}");
        // Written again, it is the same.
        let mut again: DocumentMut = text.parse().unwrap();
        all.write(&mut again);
        assert_eq!(again.to_string(), text);
    }

    #[test]
    fn what_is_wrong_is_named_with_its_line() {
        let fault = |text: &str| Preferences::read(text).unwrap_err().to_string();
        let wrong = fault("theme = \"System\"\ncamera-speed = \"fast\"\n");
        assert_eq!(
            wrong,
            "line 2: `camera-speed` is to be a number from 0.1 to 10000"
        );
        assert!(fault("theme = \n").starts_with("line 1: "));
        let wrong = fault("[panels]\nexplorer = { shown = 1, size = 3 }\n");
        assert!(wrong.starts_with("line 2: `explorer`"), "{wrong}");
    }
}
