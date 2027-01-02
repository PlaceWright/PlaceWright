//! Class data: classes, their properties and defaults, and enums.
//!
//! This is plain data. Another crate fills it from a reflection database; tests build
//! small ones by hand.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::value::{Value, ValueType};

/// Tags on a class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassTags {
    /// The class is a service: one per `DataModel`, found by class.
    pub service: bool,
    /// Scripts cannot create the class.
    pub not_creatable: bool,
    /// The class is deprecated.
    pub deprecated: bool,
}

/// Tags on a property.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropertyTags {
    /// Scripts cannot set the property.
    pub read_only: bool,
    /// Scripts cannot see the property.
    pub not_scriptable: bool,
    /// The property is hidden in editors.
    pub hidden: bool,
    /// The property is deprecated.
    pub deprecated: bool,
    /// The property is not written to files.
    pub does_not_serialize: bool,
}

/// One property of a class.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyInfo {
    /// The name scripts use.
    pub name: Rc<str>,
    /// The type of its values.
    pub value_type: ValueType,
    /// The default value, if known.
    pub default: Option<Value>,
    /// Its tags.
    pub tags: PropertyTags,
}

impl PropertyInfo {
    /// A property with no default and no tags.
    pub fn new(name: impl Into<Rc<str>>, value_type: ValueType) -> Self {
        PropertyInfo {
            name: name.into(),
            value_type,
            default: None,
            tags: PropertyTags::default(),
        }
    }

    /// Sets the default value.
    pub fn with_default(mut self, default: Value) -> Self {
        self.default = Some(default);
        self
    }

    /// Sets the tags.
    pub fn with_tags(mut self, tags: PropertyTags) -> Self {
        self.tags = tags;
        self
    }

    /// Marks the property read-only.
    pub fn read_only(mut self) -> Self {
        self.tags.read_only = true;
        self
    }
}

/// Reads a view from the value of the stored property it is a view of. Nil if that
/// value is not one the view understands.
pub type ViewGet = fn(&Value) -> Value;

/// Gives the new value of the stored property when a view is set: from the stored
/// value now and the value assigned to the view, already converted to the view's type.
/// `None` leaves the stored value as it is.
pub type ViewSet = fn(&Value, Value) -> Option<Value>;

/// Brings a value assigned to a stored property into the form it is kept in. `None`
/// leaves the stored value as it is.
pub type Normalize = fn(Value) -> Option<Value>;

/// A property that is a view of a stored one: it holds no value of its own.
#[derive(Clone, Debug)]
pub struct PropertyView {
    /// The view's name. The class must also have it as a property.
    pub name: Rc<str>,
    /// Reads the view.
    pub get: ViewGet,
    /// Sets the view.
    pub set: ViewSet,
}

/// A stored property and the properties that are views of it. A change to any of them
/// is one change of the stored value, and fires the same signals whichever was set.
#[derive(Clone, Debug)]
pub struct PropertyLink {
    /// The property that holds the value.
    pub stored: Rc<str>,
    /// The properties whose change signals fire when the value changes, in order.
    pub fires: Vec<Rc<str>>,
    /// The views of the stored property.
    pub views: Vec<PropertyView>,
    /// Applied to a value assigned to the stored property itself, if given.
    pub normalize: Option<Normalize>,
    /// What another property is set to when the stored one takes a value.
    pub pulls: Vec<Pull>,
}

/// One property set by another: when the stored property of a link takes the value
/// `when`, the property `name` is set to `to`, after the signals of the first are queued.
#[derive(Clone, Debug)]
pub struct Pull {
    /// The value the stored property took.
    pub when: Value,
    /// The property that is then set.
    pub name: Rc<str>,
    /// What to.
    pub to: Value,
}

impl PropertyLink {
    /// A link with no views yet, that fires only the stored property's signals.
    pub fn new(stored: impl Into<Rc<str>>) -> Self {
        let stored = stored.into();
        PropertyLink {
            fires: vec![stored.clone()],
            stored,
            views: Vec::new(),
            normalize: None,
            pulls: Vec::new(),
        }
    }

    /// Adds a view.
    pub fn with_view(mut self, name: impl Into<Rc<str>>, get: ViewGet, set: ViewSet) -> Self {
        self.views.push(PropertyView {
            name: name.into(),
            get,
            set,
        });
        self
    }

    /// Sets the properties whose change signals fire, in order.
    pub fn with_fires<N: Into<Rc<str>>>(mut self, names: impl IntoIterator<Item = N>) -> Self {
        self.fires = names.into_iter().map(Into::into).collect();
        self
    }

    /// Sets the function applied to a value assigned to the stored property.
    pub fn with_normalize(mut self, normalize: Normalize) -> Self {
        self.normalize = Some(normalize);
        self
    }

    /// Has the property `name` set to `to` whenever the stored property takes `when`.
    pub fn with_pull(mut self, when: Value, name: impl Into<Rc<str>>, to: Value) -> Self {
        self.pulls.push(Pull {
            when,
            name: name.into(),
            to,
        });
        self
    }

    /// The view of that name.
    pub fn view(&self, name: &str) -> Option<&PropertyView> {
        self.views.iter().find(|view| &*view.name == name)
    }
}

/// A property that stands for several stored ones of its type: setting it sets each of
/// them, and reading it reads the first. It holds no value of its own, and changes when
/// the first does.
#[derive(Clone, Debug)]
pub struct PropertySpread {
    /// The property's name. The class must also have it as a property.
    pub name: Rc<str>,
    /// The stored properties it sets, in the order they are set. The first is read.
    pub over: Vec<Rc<str>>,
}

/// One class.
#[derive(Clone, Debug)]
pub struct ClassInfo {
    name: Rc<str>,
    superclass: Option<Rc<str>>,
    tags: ClassTags,
    properties: FxHashMap<Rc<str>, Rc<PropertyInfo>>,
    /// Defaults this class gives to properties it inherits.
    default_overrides: FxHashMap<Rc<str>, Value>,
    /// The links this class declares, and which one each linked name belongs to.
    links: Vec<Rc<PropertyLink>>,
    linked: FxHashMap<Rc<str>, usize>,
    spreads: Vec<Rc<PropertySpread>>,
    /// What it comes to with all it inherits, worked out when first asked for.
    whole: OnceCell<Whole>,
}

/// A class with all it inherits, so that a question about it is one lookup however deep
/// it is in the tree of classes. Every read and write of a property asks.
#[derive(Clone, Debug, Default)]
struct Whole {
    /// The names of the class and of each of its superclasses, nearest first.
    chain: Vec<Rc<str>>,
    members: FxHashMap<Rc<str>, Member>,
}

/// What a class has under one property's name, its own or inherited.
#[derive(Clone, Debug, Default)]
pub(crate) struct Member {
    pub(crate) info: Option<Rc<PropertyInfo>>,
    pub(crate) default: Option<Value>,
    pub(crate) link: Option<Rc<PropertyLink>>,
    pub(crate) spread: Option<Rc<PropertySpread>>,
    /// The spread that reads it.
    pub(crate) read_by: Option<Rc<PropertySpread>>,
}

impl ClassInfo {
    fn empty(name: Rc<str>) -> Self {
        ClassInfo {
            name,
            superclass: None,
            tags: ClassTags::default(),
            properties: FxHashMap::default(),
            default_overrides: FxHashMap::default(),
            links: Vec::new(),
            linked: FxHashMap::default(),
            spreads: Vec::new(),
            whole: OnceCell::new(),
        }
    }

    /// The class name.
    pub fn name(&self) -> &Rc<str> {
        &self.name
    }

    /// The superclass name, if the class has one.
    pub fn superclass(&self) -> Option<&Rc<str>> {
        self.superclass.as_ref()
    }

    /// The class's tags.
    pub fn tags(&self) -> ClassTags {
        self.tags
    }

    /// The properties this class itself declares, in no particular order.
    pub fn own_properties(&self) -> impl Iterator<Item = &PropertyInfo> {
        self.properties.values().map(|property| &**property)
    }
}

/// One item of an enum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumItem {
    /// The item's name.
    pub name: Rc<str>,
    /// The item's number.
    pub value: u32,
}

/// One enum.
#[derive(Clone, Debug)]
pub struct EnumInfo {
    name: Rc<str>,
    items: Vec<EnumItem>,
    by_name: FxHashMap<Rc<str>, usize>,
    by_value: FxHashMap<u32, usize>,
}

impl EnumInfo {
    /// The enum's name.
    pub fn name(&self) -> &Rc<str> {
        &self.name
    }

    /// The items, in the order they were given.
    pub fn items(&self) -> &[EnumItem] {
        &self.items
    }
}

/// Picks an enum item by name or by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnumKey<'a> {
    /// By item name.
    Name(&'a str),
    /// By item number.
    Number(u32),
}

impl<'a> From<&'a str> for EnumKey<'a> {
    fn from(name: &'a str) -> Self {
        EnumKey::Name(name)
    }
}

impl From<u32> for EnumKey<'_> {
    fn from(number: u32) -> Self {
        EnumKey::Number(number)
    }
}

/// Names of classes, to keep and hand out.
type Names = Rc<[Rc<str>]>;

/// Every class and enum the core knows.
#[derive(Clone, Debug, Default)]
pub struct ClassDb {
    classes: FxHashMap<Rc<str>, Rc<ClassInfo>>,
    enums: FxHashMap<Rc<str>, EnumInfo>,
    /// The classes that are each class asked about or inherit from it.
    derived: RefCell<FxHashMap<Rc<str>, Names>>,
}

impl ClassDb {
    /// Starts an empty database.
    pub fn builder() -> ClassDbBuilder {
        ClassDbBuilder::default()
    }

    /// The class of that name.
    pub fn class(&self, name: &str) -> Option<&ClassInfo> {
        self.classes.get(name).map(|info| &**info)
    }

    /// The same, to keep with each instance of it.
    pub(crate) fn shared(&self, name: &str) -> Option<&Rc<ClassInfo>> {
        self.classes.get(name)
    }

    /// Every class, in no particular order.
    pub fn classes(&self) -> impl Iterator<Item = &ClassInfo> {
        self.classes.values().map(|info| &**info)
    }

    /// The enum of that name.
    pub fn enum_info(&self, name: &str) -> Option<&EnumInfo> {
        self.enums.get(name)
    }

    /// Every enum, in no particular order.
    pub fn enums(&self) -> impl Iterator<Item = &EnumInfo> {
        self.enums.values()
    }

    /// `class` and then each of its superclasses, nearest first.
    fn chain<'a>(&'a self, class: &'a ClassInfo) -> impl Iterator<Item = &'a ClassInfo> {
        let mut next = Some(class);
        // Bounded so that a superclass loop in bad data cannot hang a lookup.
        let mut left = self.classes.len();
        std::iter::from_fn(move || {
            let current = next?;
            if left == 0 {
                return None;
            }
            left -= 1;
            next = current
                .superclass
                .as_ref()
                .and_then(|name| self.class(name));
            Some(current)
        })
    }

    /// The class with all it inherits.
    fn whole<'a>(&self, class: &'a ClassInfo) -> &'a Whole {
        class.whole.get_or_init(|| {
            let mut whole = Whole::default();
            for info in self.chain(class) {
                whole.chain.push(info.name.clone());
                let members = &mut whole.members;
                // The nearest class that says something of a name has the say.
                for (name, value) in &info.default_overrides {
                    let member = members.entry(name.clone()).or_default();
                    if member.info.is_none() && member.default.is_none() {
                        member.default = Some(value.clone());
                    }
                }
                for (name, property) in &info.properties {
                    let member = members.entry(name.clone()).or_default();
                    if member.info.is_none() {
                        member.info = Some(property.clone());
                        if member.default.is_none() {
                            member.default = property.default.clone();
                        }
                    }
                }
                for (name, link) in &info.linked {
                    let member = members.entry(name.clone()).or_default();
                    if member.link.is_none() {
                        member.link = info.links.get(*link).cloned();
                    }
                }
                for spread in &info.spreads {
                    let member = members.entry(spread.name.clone()).or_default();
                    member.spread.get_or_insert_with(|| spread.clone());
                    if let Some(first) = spread.over.first() {
                        let member = members.entry(first.clone()).or_default();
                        member.read_by.get_or_insert_with(|| spread.clone());
                    }
                }
            }
            whole
        })
    }

    /// What the class has under a property's name.
    pub(crate) fn member<'a>(&self, class: &'a ClassInfo, name: &str) -> Option<&'a Member> {
        self.whole(class).members.get(name)
    }

    /// Whether a class is `ancestor` or inherits from it.
    pub(crate) fn derives(&self, class: &ClassInfo, ancestor: &str) -> bool {
        let mut chain = self.whole(class).chain.iter();
        chain.any(|name| **name == *ancestor)
    }

    /// The class of that name and those that inherit from it. A class the database does
    /// not know is itself alone.
    pub(crate) fn derived(&self, name: &str) -> Names {
        if let Some(found) = self.derived.borrow().get(name) {
            return found.clone();
        }
        let mut all: Vec<Rc<str>> = self
            .classes()
            .filter(|class| self.derives(class, name))
            .map(|class| class.name.clone())
            .collect();
        if all.is_empty() {
            all.push(name.into());
        }
        all.sort();
        let all: Names = all.into();
        self.derived.borrow_mut().insert(name.into(), all.clone());
        all
    }

    fn member_of(&self, class: &str, name: &str) -> Option<&Member> {
        self.member(self.class(class)?, name)
    }

    /// Whether `class` is `ancestor` or inherits from it. A name is always itself,
    /// even if the database does not know it.
    pub fn is_a(&self, class: &str, ancestor: &str) -> bool {
        class == ancestor
            || self
                .class(class)
                .is_some_and(|class| self.derives(class, ancestor))
    }

    /// The property `name` of `class`, declared by it or by a superclass.
    pub fn property(&self, class: &str, name: &str) -> Option<&PropertyInfo> {
        self.member_of(class, name)?.info.as_deref()
    }

    /// The default value of the property `name` for `class`: the nearest class in the
    /// chain that gives one wins.
    pub fn default(&self, class: &str, name: &str) -> Option<&Value> {
        self.member_of(class, name)?.default.as_ref()
    }

    /// The link the property `name` of `class` takes part in, as the stored property or
    /// as a view: the one declared by the nearest class in the chain.
    pub fn link(&self, class: &str, name: &str) -> Option<&PropertyLink> {
        self.member_of(class, name)?.link.as_deref()
    }

    /// The spread that is the property `name` of `class`.
    pub fn spread(&self, class: &str, name: &str) -> Option<&PropertySpread> {
        self.member_of(class, name)?.spread.as_deref()
    }

    /// Whether the property `name` of `class` holds no value of its own: it is a view
    /// of a stored property, or a spread over several.
    pub fn is_view(&self, class: &str, name: &str) -> bool {
        let link = self.link(class, name);
        link.is_some_and(|link| link.view(name).is_some()) || self.spread(class, name).is_some()
    }

    /// The item of `enum_name` with that name or number.
    pub fn enum_item<'a>(&self, enum_name: &str, key: impl Into<EnumKey<'a>>) -> Option<&EnumItem> {
        let info = self.enums.get(enum_name)?;
        let index = match key.into() {
            EnumKey::Name(name) => info.by_name.get(name),
            EnumKey::Number(number) => info.by_value.get(&number),
        }?;
        info.items.get(*index)
    }
}

/// Fills a `ClassDb`. Calls may come in any order: a property or default may be added
/// before its class.
#[derive(Debug, Default)]
pub struct ClassDbBuilder {
    db: ClassDb,
}

impl ClassDbBuilder {
    fn class_mut(&mut self, name: Rc<str>) -> &mut ClassInfo {
        let class = self
            .db
            .classes
            .entry(name.clone())
            .or_insert_with(|| Rc::new(ClassInfo::empty(name)));
        Rc::make_mut(class)
    }

    /// Adds a class, or sets the superclass and tags of one already added.
    pub fn add_class(
        &mut self,
        name: impl Into<Rc<str>>,
        superclass: Option<&str>,
        tags: ClassTags,
    ) -> &mut Self {
        let class = self.class_mut(name.into());
        class.superclass = superclass.map(Rc::from);
        class.tags = tags;
        self
    }

    /// Adds a property to a class, replacing one of the same name.
    pub fn add_property(&mut self, class: impl Into<Rc<str>>, property: PropertyInfo) -> &mut Self {
        self.class_mut(class.into())
            .properties
            .insert(property.name.clone(), Rc::new(property));
        self
    }

    /// Sets the default a class gives to a property, its own or an inherited one.
    pub fn add_default(
        &mut self,
        class: impl Into<Rc<str>>,
        property: impl Into<Rc<str>>,
        value: Value,
    ) -> &mut Self {
        self.class_mut(class.into())
            .default_overrides
            .insert(property.into(), value);
        self
    }

    /// Adds a link to a class. Its stored property and its views are then linked for
    /// that class and every class under it; a name already linked on the class moves
    /// to this link.
    pub fn add_link(&mut self, class: impl Into<Rc<str>>, link: PropertyLink) -> &mut Self {
        let class = self.class_mut(class.into());
        let index = class.links.len();
        class.linked.insert(link.stored.clone(), index);
        for view in &link.views {
            class.linked.insert(view.name.clone(), index);
        }
        class.links.push(Rc::new(link));
        self
    }

    /// Adds a property that stands for several stored ones. The class must also have
    /// each as a property.
    pub fn add_spread<N: Into<Rc<str>>>(
        &mut self,
        class: impl Into<Rc<str>>,
        name: impl Into<Rc<str>>,
        over: impl IntoIterator<Item = N>,
    ) -> &mut Self {
        self.class_mut(class.into())
            .spreads
            .push(Rc::new(PropertySpread {
                name: name.into(),
                over: over.into_iter().map(Into::into).collect(),
            }));
        self
    }

    /// Adds an enum, replacing one of the same name. If two items share a name or a
    /// number, lookups find the first.
    pub fn add_enum<N: Into<Rc<str>>>(
        &mut self,
        name: impl Into<Rc<str>>,
        items: impl IntoIterator<Item = (N, u32)>,
    ) -> &mut Self {
        let name = name.into();
        let mut info = EnumInfo {
            name: name.clone(),
            items: Vec::new(),
            by_name: FxHashMap::default(),
            by_value: FxHashMap::default(),
        };
        for (item_name, value) in items {
            let item_name = item_name.into();
            let index = info.items.len();
            info.by_name.entry(item_name.clone()).or_insert(index);
            info.by_value.entry(value).or_insert(index);
            info.items.push(EnumItem {
                name: item_name,
                value,
            });
        }
        self.db.enums.insert(name, info);
        self
    }

    /// Finishes the database, leaving the builder empty.
    pub fn build(&mut self) -> ClassDb {
        std::mem::take(&mut self.db)
    }
}
