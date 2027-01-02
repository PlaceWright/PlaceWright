//! The tree as the explorer lists it: which services come first, what is folded open, and
//! what a search leaves.

use std::collections::HashSet;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId};

use crate::document::Document;
use crate::icons::{of_class, Icon};

/// The services listed, in the order Studio lists them. The others a place holds are the
/// engine's own business, and are listed when asked for.
const SERVICES: &[&str] = &[
    "Workspace",
    "Players",
    "Lighting",
    "MaterialService",
    "ReplicatedFirst",
    "ReplicatedStorage",
    "ServerScriptService",
    "ServerStorage",
    "StarterGui",
    "StarterPack",
    "StarterPlayer",
    "Teams",
    "SoundService",
    "TextChatService",
];

/// A line of the explorer.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: InstanceId,
    pub name: Rc<str>,
    pub class: Rc<str>,
    pub icon: Icon,
    pub depth: usize,
    /// Whether there is anything in it to fold open.
    pub holds: bool,
    pub open: bool,
    /// Whether it is what was searched for, and not only on the way to it.
    pub found: bool,
}

/// What the rows were made from, to tell when they are to be made again.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    place: u64,
    moves: u64,
    names: u64,
    folded: u64,
    search: String,
    every_service: bool,
}

#[derive(Debug, Default)]
pub struct Explorer {
    /// What is searched for, as it is typed.
    pub search: String,
    open: HashSet<InstanceId>,
    /// Another whenever something is folded open or shut.
    folded: u64,
    /// What is being given another name, in its row.
    pub naming: Option<InstanceId>,
    /// What the pointer carries to another parent.
    pub carried: Vec<InstanceId>,
    /// What is to be scrolled to.
    reveal: Option<InstanceId>,
    made: Option<(Made, Rc<[Row]>)>,
}

impl Explorer {
    /// Starts over on another place, with what is in the world to be seen.
    pub fn start(&mut self, document: &Document) {
        *self = Explorer::default();
        self.open.extend(document.model().service("Workspace"));
    }

    pub fn fold(&mut self, id: InstanceId, open: bool) {
        let changed = match open {
            true => self.open.insert(id),
            false => self.open.remove(&id),
        };
        self.folded += u64::from(changed);
    }

    /// Folds open all that an instance is in, and has the explorer scroll to it.
    pub fn reveal(&mut self, model: &DataModel, id: InstanceId) {
        let mut at = id;
        while let Ok(Some(parent)) = model.parent(at) {
            self.fold(parent, true);
            at = parent;
        }
        self.reveal = Some(id);
    }

    /// The explorer of another tree, with the same open where that has it, and the same
    /// searched for.
    pub(crate) fn of_other(&self, same: impl Fn(InstanceId) -> Option<InstanceId>) -> Explorer {
        Explorer {
            search: self.search.clone(),
            open: self.open.iter().copied().filter_map(same).collect(),
            ..Explorer::default()
        }
    }

    /// What was to be scrolled to, told once.
    pub fn take_reveal(&mut self) -> Option<InstanceId> {
        self.reveal.take()
    }

    pub fn rows(&mut self, document: &Document, every_service: bool) -> Rc<[Row]> {
        let from = Made {
            place: document.serial(),
            moves: document.model().moves(),
            names: document.names(),
            folded: self.folded,
            search: self.search.trim().to_owned(),
            every_service,
        };
        if let Some((made, rows)) = &self.made {
            if *made == from {
                return Rc::clone(rows);
            }
        }
        let rows = self.list(document.model(), &from);
        self.made = Some((from, Rc::clone(&rows)));
        rows
    }

    fn list(&self, model: &DataModel, from: &Made) -> Rc<[Row]> {
        let search = Search::new(&from.search);
        let tops = services(model, from.every_service);
        let (mut found, mut shown) = (HashSet::new(), HashSet::new());
        if let Some(search) = &search {
            for top in &tops {
                let below = model.descendants(*top).unwrap_or_default();
                for id in std::iter::once(*top).chain(below) {
                    if !search.finds(model, id) {
                        continue;
                    }
                    found.insert(id);
                    let mut at = Some(id);
                    while let Some(id) = at.filter(|id| shown.insert(*id)) {
                        at = model.parent(id).ok().flatten();
                    }
                }
            }
        }
        let searching = search.is_some();
        let mut rows = Vec::new();
        let mut waiting: Vec<(InstanceId, usize)> =
            tops.into_iter().rev().map(|top| (top, 0)).collect();
        while let Some((id, depth)) = waiting.pop() {
            let (Ok(name), Ok(class)) = (model.name(id), model.class_name(id)) else {
                continue;
            };
            if searching && !shown.contains(&id) {
                continue;
            }
            let under = model.children(id).unwrap_or_default();
            let holds = match searching {
                true => under.iter().any(|child| shown.contains(child)),
                false => !under.is_empty(),
            };
            let open = holds && (searching || self.open.contains(&id));
            if open {
                waiting.extend(under.into_iter().rev().map(|child| (child, depth + 1)));
            }
            rows.push(Row {
                id,
                icon: of_class(model.class_db(), &class),
                name,
                class,
                depth,
                holds,
                open,
                found: !searching || found.contains(&id),
            });
        }
        rows.into()
    }
}

/// The services of a place as they are listed.
fn services(model: &DataModel, every: bool) -> Vec<InstanceId> {
    let first = SERVICES.iter().filter_map(|class| model.service(class));
    let mut listed: Vec<InstanceId> = first.collect();
    if every {
        let all = model.children(model.root()).unwrap_or_default();
        let mut rest: Vec<_> = all.into_iter().filter(|id| !listed.contains(id)).collect();
        rest.sort_by_key(|id| model.name(*id).ok());
        listed.extend(rest);
    }
    listed
}

/// What is searched for: words that are all in the name, in any case, and classes named with
/// `is:`, one of which it is to be.
struct Search {
    words: Vec<String>,
    classes: Vec<String>,
}

impl Search {
    /// `None` for nothing typed.
    fn new(typed: &str) -> Option<Search> {
        let (classes, words): (Vec<&str>, Vec<&str>) = typed
            .split_whitespace()
            .partition(|word| word.starts_with("is:"));
        let classes: Vec<String> = classes
            .iter()
            .map(|class| class[3..].to_lowercase())
            .filter(|class| !class.is_empty())
            .collect();
        let words: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
        (!words.is_empty() || !classes.is_empty()).then_some(Search { words, classes })
    }

    fn finds(&self, model: &DataModel, id: InstanceId) -> bool {
        let Ok(name) = model.name(id) else {
            return false;
        };
        let name = name.to_lowercase();
        self.words.iter().all(|word| name.contains(word)) && self.is_of(model, id)
    }

    fn is_of(&self, model: &DataModel, id: InstanceId) -> bool {
        if self.classes.is_empty() {
            return true;
        }
        let mut at = model.class_name(id).ok();
        while let Some(class) = at {
            if self
                .classes
                .iter()
                .any(|wanted| class.to_lowercase() == *wanted)
            {
                return true;
            }
            let info = model.class_db().class(&class);
            at = info.and_then(|info| info.superclass().cloned());
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn place() -> Document {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        // In another order than they are listed in.
        for service in ["RunService", "StarterGui", "Lighting", "Workspace"] {
            model.create_service(service).unwrap();
        }
        let workspace = model.service("Workspace").unwrap();
        let mut put = |class: &str, name: &str, parent: InstanceId| {
            let id = model.create(class).unwrap();
            model.set(id, "Name", name.into()).unwrap();
            model.set_parent(id, Some(parent)).unwrap();
            id
        };
        let house = put("Model", "House", workspace);
        put("Part", "Front Door", house);
        put("WedgePart", "Roof", house);
        put("Script", "Door opener", house);
        Document::new(PathBuf::from("a.rbxlx"), model)
    }

    fn names(rows: &[Row]) -> Vec<String> {
        let line = |row: &Row| format!("{}{}", "-".repeat(row.depth), row.name);
        rows.iter().map(line).collect()
    }

    #[test]
    fn services_are_in_studios_order_and_the_world_is_open() {
        let place = place();
        let mut explorer = Explorer::default();
        explorer.start(&place);
        let rows = explorer.rows(&place, false);
        assert_eq!(
            names(&rows),
            ["Workspace", "-House", "Lighting", "StarterGui"]
        );
        let rows = explorer.rows(&place, true);
        assert_eq!(names(&rows).last().unwrap(), "RunService");
        let door = place.model().instances_of("Part").next().unwrap();
        explorer.reveal(place.model(), door);
        assert_eq!(explorer.take_reveal(), Some(door));
        assert_eq!(explorer.take_reveal(), None);
        let rows = explorer.rows(&place, false);
        assert_eq!(names(&rows)[2], "--Front Door");
    }

    #[test]
    fn a_search_finds_names_and_classes_and_the_way_to_them() {
        let place = place();
        let mut explorer = Explorer::default();
        let mut find = |typed: &str| {
            explorer.search = typed.to_owned();
            names(&explorer.rows(&place, false))
        };
        let way = ["Workspace", "-House"];
        assert_eq!(
            find("DOOR"),
            [&way[..], &["--Front Door", "--Door opener"]].concat()
        );
        assert_eq!(find("door fr"), [&way[..], &["--Front Door"]].concat());
        assert_eq!(
            find("is:basepart"),
            [&way[..], &["--Front Door", "--Roof"]].concat()
        );
        assert_eq!(
            find("door is:Script"),
            [&way[..], &["--Door opener"]].concat()
        );
        assert_eq!(find("window"), Vec::<String>::new());
        assert_eq!(find(" is: ").len(), 3);
    }
}
