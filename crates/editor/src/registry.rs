//! The lists that every tool of the editor is in. The editor's own tools are put there as
//! anyone else's are, through [`Adding`], and the editor draws and does what the lists say
//! and nothing else.

use std::collections::HashSet;
use std::rc::Rc;

use egui::{KeyboardShortcut, Ui};

use crate::icons::Icon;
use crate::properties::Property;
use crate::state::State;
use crate::view::ViewInput;

/// Does something to the editor.
pub type Act = Rc<dyn Fn(&mut State)>;
/// Tells something of the editor.
pub type Tell = Rc<dyn Fn(&State) -> bool>;
/// Names something by what the editor is doing.
pub type Name = Rc<dyn Fn(&State) -> Option<String>>;
/// Draws something, and does what is done in it. It may look at the lists.
pub type Draw = Rc<dyn Fn(&mut Ui, &mut State, &Registry)>;

/// Works in the view, and draws over the world.
pub type Work = Rc<dyn Fn(&ViewInput, &mut State)>;
/// Draws a property's value.
pub type DrawField = Rc<dyn Fn(&mut Ui, &mut State, &Property)>;

/// Something a person can have done: by a button, a menu, a shortcut, or another tool.
#[derive(Clone)]
pub struct Action {
    pub id: String,
    /// What it is called in a menu.
    pub name: String,
    /// What it is called in a menu while the name does not say what it would do now.
    pub named: Option<Name>,
    /// What it does, where the name does not say enough.
    pub about: String,
    pub run: Act,
    /// Whether it can be done now.
    pub can: Tell,
    /// For one that turns something on and off: whether it is on.
    pub on: Option<Tell>,
    /// The property it switches, whose row in the properties tells of it.
    pub switches: Option<String>,
}

impl Action {
    pub fn new(id: &str, name: &str, run: impl Fn(&mut State) + 'static) -> Action {
        Action {
            id: id.to_owned(),
            name: name.to_owned(),
            named: None,
            about: String::new(),
            run: Rc::new(run),
            can: Rc::new(|_| true),
            on: None,
            switches: None,
        }
    }

    /// Calls it something else in a menu, when `named` says so.
    pub fn named(mut self, named: impl Fn(&State) -> Option<String> + 'static) -> Action {
        self.named = Some(Rc::new(named));
        self
    }

    /// What it is called now.
    pub fn called(&self, state: &State) -> String {
        let now = self.named.as_ref().and_then(|named| named(state));
        now.unwrap_or_else(|| self.name.clone())
    }

    pub fn about(mut self, about: &str) -> Action {
        self.about = about.to_owned();
        self
    }

    pub fn can(mut self, can: impl Fn(&State) -> bool + 'static) -> Action {
        self.can = Rc::new(can);
        self
    }

    pub fn on(mut self, on: impl Fn(&State) -> bool + 'static) -> Action {
        self.on = Some(Rc::new(on));
        self
    }

    pub fn switches(mut self, property: &str) -> Action {
        self.switches = Some(property.to_owned());
        self
    }
}

/// Which side of the view a panel is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
    Below,
}

/// Something to look at beside the view. Several on one side are tabs of one another.
#[derive(Clone)]
pub struct Panel {
    pub id: String,
    pub name: String,
    pub side: Side,
    /// How wide it is, or how high below the view, until the person changes it, in points.
    pub size: f32,
    pub draw: Draw,
}

/// A button on the bar. What it does, and what is said of it, is its action's.
#[derive(Clone)]
pub struct Button {
    pub id: String,
    pub action: String,
    pub icon: Icon,
}

/// What an entry of a menu is.
#[derive(Clone)]
pub enum MenuItem {
    /// An action, by its id.
    Action(String),
    /// Whatever it draws, such as a menu within the menu.
    Drawn(Draw),
}

#[derive(Clone)]
pub struct MenuEntry {
    pub id: String,
    /// The menu it is in, by its name on the bar. A name no other entry has makes another.
    pub menu: String,
    /// Entries of another group than the one before stand apart from it.
    pub group: String,
    pub item: MenuItem,
}

#[derive(Clone)]
pub struct Shortcut {
    pub keys: KeyboardShortcut,
    /// The action, by its id.
    pub action: String,
}

/// What the pointer does in the view while it is the tool in use.
#[derive(Clone)]
pub struct ViewTool {
    pub id: String,
    pub name: String,
    pub about: String,
    pub icon: Icon,
    /// Takes the pointer, and draws over the world.
    pub run: Work,
}

/// Preferences that belong together: a tab of their window.
#[derive(Clone)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub draw: Draw,
}

/// How a property's value is shown, for those it says it is for.
#[derive(Clone)]
pub struct Field {
    pub id: String,
    pub of: Rc<dyn Fn(&Property) -> bool>,
    pub draw: DrawField,
}

/// Something that is in a list.
pub trait Entry {
    /// What tells it from the others.
    fn key(&self) -> String;
}

macro_rules! entries {
    ($($kind:ty),*) => {
        $(impl Entry for $kind {
            fn key(&self) -> String {
                self.id.clone()
            }
        })*
    };
}
entries!(Action, Panel, Button, MenuEntry, ViewTool, Field, Group);

impl Entry for Shortcut {
    fn key(&self) -> String {
        let KeyboardShortcut {
            modifiers,
            logical_key,
        } = self.keys;
        format!("{modifiers:?} {}", logical_key.name())
    }
}

/// Entries in the order they were put there, each with who put it there.
pub struct List<T>(Vec<(String, T)>);

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List(Vec::new())
    }
}

impl<T: Entry> List<T> {
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> {
        self.0.iter().map(|(_, entry)| entry)
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.iter().find(|entry| entry.key() == key)
    }

    /// Who put an entry there.
    pub fn owner(&self, key: &str) -> Option<&str> {
        let found = self.0.iter().find(|(_, entry)| entry.key() == key);
        found.map(|(owner, _)| owner.as_str())
    }

    fn add(&mut self, owner: &str, entry: T) -> Result<(), String> {
        let key = entry.key();
        if let Some(other) = self.owner(&key) {
            return Err(format!("`{key}` is taken by {other}"));
        }
        self.0.push((owner.to_owned(), entry));
        Ok(())
    }
}

#[derive(Default)]
pub struct Registry {
    pub actions: List<Action>,
    pub panels: List<Panel>,
    pub buttons: List<Button>,
    pub menus: List<MenuEntry>,
    pub shortcuts: List<Shortcut>,
    pub tools: List<ViewTool>,
    pub preferences: List<Group>,
    /// The last one that is for a property shows it, so that one added later can take over
    /// from the editor's own.
    pub fields: List<Field>,
}

impl Registry {
    /// Puts entries there in someone's name.
    pub fn adding<'a>(&'a mut self, owner: &'a str) -> Adding<'a> {
        Adding {
            registry: self,
            owner,
        }
    }

    /// Takes away all that someone put there.
    pub fn remove(&mut self, owner: &str) {
        fn without<T>(list: &mut List<T>, owner: &str) {
            list.0.retain(|(of, _)| of != owner);
        }
        without(&mut self.actions, owner);
        without(&mut self.panels, owner);
        without(&mut self.buttons, owner);
        without(&mut self.menus, owner);
        without(&mut self.shortcuts, owner);
        without(&mut self.tools, owner);
        without(&mut self.preferences, owner);
        without(&mut self.fields, owner);
    }

    /// The names of the menus on the bar, in the order they first came.
    pub fn menu_names(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let names = self.menus.iter().map(|entry| entry.menu.as_str());
        names.filter(|name| seen.insert(*name)).collect()
    }

    /// The field that shows a property.
    pub fn field(&self, property: &Property) -> Option<&Field> {
        self.fields.iter().rev().find(|field| (field.of)(property))
    }
}

/// The way in to the lists. An entry whose id another has is refused, in words.
pub struct Adding<'a> {
    registry: &'a mut Registry,
    owner: &'a str,
}

impl Adding<'_> {
    pub fn action(&mut self, action: Action) -> Result<(), String> {
        self.registry.actions.add(self.owner, action)
    }

    pub fn panel(&mut self, panel: Panel) -> Result<(), String> {
        self.registry.panels.add(self.owner, panel)
    }

    pub fn button(&mut self, button: Button) -> Result<(), String> {
        self.registry.buttons.add(self.owner, button)
    }

    pub fn menu(&mut self, entry: MenuEntry) -> Result<(), String> {
        self.registry.menus.add(self.owner, entry)
    }

    pub fn shortcut(&mut self, shortcut: Shortcut) -> Result<(), String> {
        self.registry.shortcuts.add(self.owner, shortcut)
    }

    pub fn tool(&mut self, tool: ViewTool) -> Result<(), String> {
        self.registry.tools.add(self.owner, tool)
    }

    pub fn preferences(&mut self, group: Group) -> Result<(), String> {
        self.registry.preferences.add(self.owner, group)
    }

    pub fn field(&mut self, field: Field) -> Result<(), String> {
        self.registry.fields.add(self.owner, field)
    }
}
