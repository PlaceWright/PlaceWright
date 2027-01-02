//! One version of a file, as instances with what is stated of each.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use placewright_classdata::names::data_type;
use placewright_place::{read_dom, Format};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Attributes, Ref, Variant};

use crate::json::{parse, Json, Node};
use crate::reader::{inferred, ID, TARGET};
use crate::source::{Place, Step};
use crate::values;
use crate::views::called;
use crate::writer::edit;
use crate::writer::values::{is_nothing, plain, plain_attribute, Defaults};

/// What holds the instances at the top of a file. It is the same one in every version.
pub(super) const ROOT: usize = 0;

/// What each saving of a file in Studio may give anew. It is of no use to a join.
const LEFT: [&str; 2] = ["UniqueId", "HistoryId"];

/// What the file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Model,
    Meta,
    Project,
    Dom(Format),
}

impl Kind {
    pub fn is_json(self) -> bool {
        !matches!(self, Kind::Dom(_))
    }
}

/// Something that is stated of an instance.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Key {
    Name,
    Class,
    /// Another field of a JSON file, by the name it has there.
    Field(String),
    /// By its name for scripts.
    Property(String),
    Attribute(String),
}

#[derive(Clone, Debug)]
pub(super) enum Val {
    /// As a JSON file has it.
    Text(Node),
    Value(Variant),
    /// A reference to another instance of the file, and how a JSON file states it.
    Link(usize, Option<Node>),
}

impl Val {
    pub fn node(&self) -> Option<&Node> {
        match self {
            Val::Text(node) | Val::Link(_, Some(node)) => Some(node),
            _ => None,
        }
    }
}

/// A field or an item of a list, in the text.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub name: String,
    pub from: usize,
    pub span: Range<usize>,
}

impl Part {
    fn of(name: &str, node: &Node) -> Part {
        Part {
            name: name.to_owned(),
            from: node.from,
            span: node.span.clone(),
        }
    }
}

/// An object or a list, in the text.
#[derive(Clone, Debug)]
pub(super) struct Group {
    /// What the field that it is the value of is called.
    pub name: String,
    pub span: Range<usize>,
    pub parts: Vec<Part>,
}

/// Where an instance is in the text of a JSON file.
#[derive(Clone, Debug)]
pub(super) struct Spot {
    pub object: Group,
    pub properties: Option<Group>,
    pub attributes: Option<Group>,
    /// The list its children are in. In a project file they are fields of the object.
    pub children: Option<Group>,
}

pub(super) struct Item {
    pub parent: usize,
    pub children: Vec<usize>,
    pub name: String,
    /// None is known in a meta file that does not state it.
    pub class: String,
    pub values: BTreeMap<Key, Val>,
    /// The keys whose values are [`Val::Link`]s.
    pub links: Vec<Key>,
    /// The id that references are made by, and the one Studio saved.
    pub ids: [Option<String>; 2],
    /// The way to it from its parent.
    step: Vec<Step>,
    pub spot: Option<Spot>,
    pub dom: Ref,
    /// A hash of what is stated of it but its name, of that and all that is under it, and
    /// of all of it with its name.
    pub own: u64,
    pub nameless: u64,
    pub full: u64,
}

impl Item {
    fn new(parent: usize, name: &str, class: &str) -> Item {
        Item {
            parent,
            children: Vec::new(),
            name: name.to_owned(),
            class: class.to_owned(),
            values: BTreeMap::new(),
            links: Vec::new(),
            ids: [None, None],
            step: Vec::new(),
            spot: None,
            dom: Ref::none(),
            own: 0,
            nameless: 0,
            full: 0,
        }
    }
}

pub(super) struct Version {
    pub kind: Kind,
    /// Each after its parent, and all that is under one before the next beside it.
    pub items: Vec<Item>,
    pub bytes: Vec<u8>,
    /// Without the byte order mark.
    pub text: String,
    pub has_mark: bool,
    /// The comments in it, sorted.
    pub comments: Vec<String>,
    pub dom: WeakDom,
}

/// What is wrong with a version, and on which line.
pub(super) type Fault = (Option<usize>, String);

const MARK: &str = "\u{feff}";

impl Version {
    /// `name` is what the file calls the instance at its top.
    pub fn read(
        kind: Kind,
        bytes: &[u8],
        name: &str,
        defaults: &mut Defaults<'_>,
    ) -> Result<Version, Fault> {
        let mut version = Version {
            kind,
            items: vec![Item::new(ROOT, "", "")],
            bytes: bytes.to_vec(),
            text: String::new(),
            has_mark: false,
            comments: Vec::new(),
            dom: WeakDom::default(),
        };
        if kind.is_json() {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| (None, "it is not UTF-8 text".to_owned()))?;
            version.has_mark = text.starts_with(MARK);
            version.text = text.strip_prefix(MARK).unwrap_or(&text).to_owned();
            version.comments = comments(&version.text);
            let top = parse(&version.text)
                .map_err(|(line, what)| (Some(line), format!("it is not JSON: {what}")))?;
            if let Some(top) = top {
                match kind {
                    Kind::Project => version.project(top, name)?,
                    _ => {
                        version.object(ROOT, top, Some(name), Vec::new())?;
                    }
                }
            }
        } else if !bytes.is_empty() {
            version.dom = read_dom(bytes).map_err(|why| match why {
                placewright_place::Error::Malformed { message, .. } => {
                    (None, format!("the model in it is damaged: {message}"))
                }
                _ => (
                    None,
                    "it is neither a binary model file nor an XML one".to_owned(),
                ),
            })?;
            version.instances(defaults);
        }
        version.link();
        version.hash();
        Ok(version)
    }

    fn add(&mut self, item: Item) -> usize {
        let id = self.items.len();
        let parent = item.parent;
        self.items.push(item);
        self.items[parent].children.push(id);
        id
    }

    /// Where an item is in the file, as the reader tells it in a [`crate::Source`].
    pub fn place(&self, item: usize) -> Place {
        let mut steps = Vec::new();
        let mut at = item;
        while at != ROOT {
            steps.push(self.items[at].step.clone());
            at = self.items[at].parent;
        }
        steps.reverse();
        if self.kind.is_json() {
            return Place::Json(steps.concat());
        }
        let index = |step: Step| match step {
            Step::Item(index) => index,
            Step::Field(_) => 0,
        };
        let way: Vec<usize> = steps.concat().into_iter().map(index).collect();
        // From the one at the top, where there is one.
        let skip = usize::from(self.items[ROOT].children.len() == 1);
        Place::Model(way[skip..].to_vec())
    }

    // JSON.

    fn project(&mut self, top: Node, name: &str) -> Result<(), Fault> {
        let line = top.line;
        let span = top.span.clone();
        let Json::Object(fields) = top.value else {
            return Err((Some(line), "the project file is not an object".to_owned()));
        };
        let mut item = Item::new(ROOT, name, "");
        item.spot = Some(Spot {
            object: Group {
                name: String::new(),
                span,
                parts: fields.iter().map(|(name, of)| Part::of(name, of)).collect(),
            },
            properties: None,
            attributes: None,
            children: None,
        });
        let mut trees = Vec::new();
        for (field, node) in fields {
            if field == "tree" {
                trees.push(node);
            } else {
                item.values.insert(Key::Field(field), Val::Text(node));
            }
        }
        let id = self.add(item);
        if let Some(tree) = trees.pop() {
            self.object(id, tree, Some("tree"), vec!["tree".into()])?;
        }
        Ok(())
    }

    /// Takes in the object of an instance. `name` is for one whose own fields do not say it.
    fn object(
        &mut self,
        parent: usize,
        node: Node,
        name: Option<&str>,
        step: Vec<Step>,
    ) -> Result<(), Fault> {
        let (line, span, kind) = (node.line, node.span.clone(), node.kind());
        let Json::Object(fields) = node.value else {
            let what = format!("an instance is {kind}, and should be an object");
            return Err((Some(line), what));
        };
        let is_project = self.kind == Kind::Project;
        let by_name = |wanted: &str| {
            let mut fields = fields.iter().rev();
            let found = fields.find(|(field, _)| self.field(field) == wanted);
            found.and_then(|(_, node)| node.text())
        };
        let class = match by_name(if is_project {
            "$className"
        } else {
            "className"
        }) {
            Some(class) => class.to_owned(),
            None if is_project => {
                let parent = self.items[parent].class.as_str();
                let parent = Some(parent).filter(|parent| !parent.is_empty());
                let guess = inferred(name.unwrap_or_default(), parent);
                guess.unwrap_or_default().to_owned()
            }
            None => String::new(),
        };
        let stated = by_name("name").filter(|_| !is_project);
        let name = name.or(stated).unwrap_or(&class).to_owned();
        let is_top = parent == ROOT;
        let mut item = Item::new(parent, &name, &class);
        item.step = step;
        let mut spot = Spot {
            object: Group {
                name: String::new(),
                span,
                parts: fields.iter().map(|(name, of)| Part::of(name, of)).collect(),
            },
            properties: None,
            attributes: None,
            children: None,
        };
        // The children after the rest, so that what is under one comes before the next.
        let mut children: Vec<(Node, Option<String>, Vec<Step>)> = Vec::new();
        for (field, node) in fields {
            let named = self.field(&field).to_owned();
            let group = |node: &Node, parts| {
                Some(Group {
                    name: field.clone(),
                    span: node.span.clone(),
                    parts,
                })
            };
            let parts = |node: &Node| {
                let fields = edit::fields(node).iter();
                fields.map(|(name, of)| Part::of(name, of)).collect()
            };
            let is_object = matches!(node.value, Json::Object(_));
            let is_list = matches!(node.value, Json::Array(_));
            match named.trim_start_matches('$') {
                "properties" if is_object && is_own(is_project, &named) => {
                    spot.properties = group(&node, parts(&node));
                    for (name, node) in into_fields(node) {
                        let mut key = Key::Property(called(&class, &name).to_owned());
                        if item.values.contains_key(&key) {
                            // One property under two names.
                            key = Key::Property(name);
                        }
                        item.values.insert(key, Val::Text(node));
                    }
                }
                "attributes" if is_object && is_own(is_project, &named) => {
                    spot.attributes = group(&node, parts(&node));
                    for (name, node) in into_fields(node) {
                        item.values.insert(Key::Attribute(name), Val::Text(node));
                    }
                }
                "children" if is_list && self.kind == Kind::Model => {
                    let Json::Array(items) = &node.value else {
                        continue;
                    };
                    let parts = items.iter().map(|of| Part::of("", of)).collect();
                    spot.children = group(&node, parts);
                    let Json::Array(items) = node.value else {
                        continue;
                    };
                    for (index, child) in items.into_iter().enumerate() {
                        let step = vec![field.as_str().into(), Step::Item(index)];
                        children.push((child, None, step));
                    }
                }
                _ if is_project && !named.starts_with('$') => {
                    let step = vec![field.as_str().into()];
                    // Of two with one name only the last counts, and the other is left.
                    children.retain(|(_, name, _)| name.as_deref() != Some(&field));
                    children.push((node, Some(field), step));
                }
                "className" => {
                    item.values.insert(Key::Class, Val::Text(node));
                }
                "name" if self.kind == Kind::Model && !is_top => {
                    item.values.insert(Key::Name, Val::Text(node));
                }
                _ => {
                    item.values.insert(Key::Field(named), Val::Text(node));
                }
            }
        }
        // A model reads an `id` only at its top.
        let text = |key: Key| item.values.get(&key)?.node()?.text().map(str::to_owned);
        let field = if is_project { "$id" } else { "id" };
        let by_field = text(Key::Field(field.to_owned())).filter(|_| is_project || is_top);
        item.ids[0] = text(Key::Attribute(ID.to_owned())).or(by_field);
        item.spot = Some(spot);
        let id = self.add(item);
        for (node, name, step) in children {
            self.object(id, node, name.as_deref(), step)?;
        }
        Ok(())
    }

    /// A field by the one name of the two it may be written by.
    pub fn field<'f>(&self, field: &'f str) -> &'f str {
        match field {
            "Name" if self.kind == Kind::Model => "name",
            "ClassName" if self.kind == Kind::Model => "className",
            "Properties" if self.kind == Kind::Model => "properties",
            "Children" if self.kind == Kind::Model => "children",
            same => same,
        }
    }

    // Model files.

    fn instances(&mut self, defaults: &mut Defaults<'_>) {
        let dom = std::mem::take(&mut self.dom);
        self.items[ROOT].dom = dom.root_ref();
        let of = |id: Ref, parent: usize| {
            let children = dom.get_by_ref(id).map(Instance::children);
            let children = children.unwrap_or_default().iter().copied().enumerate();
            children.rev().map(move |(index, id)| (id, parent, index))
        };
        let mut left: Vec<(Ref, usize, usize)> = of(dom.root_ref(), ROOT).collect();
        while let Some((id, parent, index)) = left.pop() {
            let Some(instance) = dom.get_by_ref(id) else {
                continue;
            };
            let mut item = item_of(instance, parent, defaults);
            item.step = vec![Step::Item(index)];
            let at = self.add(item);
            left.extend(of(id, at));
        }
        self.dom = dom;
    }

    // All of it.

    /// Finds what the references lead to.
    fn link(&mut self) {
        let mut owners: HashMap<&str, Option<usize>> = HashMap::new();
        let mut instances: HashMap<Ref, usize> = HashMap::new();
        for (at, item) in self.items.iter().enumerate() {
            if let Some(id) = &item.ids[0] {
                // An id that two have is nobody's.
                let owner = owners.entry(id).or_insert(Some(at));
                *owner = owner.filter(|owner| *owner == at);
            }
            if item.dom.is_some() {
                instances.insert(item.dom, at);
            }
        }
        let mut found: Vec<(usize, Key, Option<usize>)> = Vec::new();
        for (at, item) in self.items.iter().enumerate() {
            for (key, val) in &item.values {
                match (key, val) {
                    (Key::Attribute(name), val) if name.starts_with(TARGET) => {
                        let id = match val {
                            Val::Text(node) => node.text(),
                            Val::Value(Variant::String(text)) => Some(text.as_str()),
                            _ => None,
                        };
                        let to = id.and_then(|id| owners.get(id).copied().flatten());
                        if to.is_some() {
                            found.push((at, key.clone(), to));
                        }
                    }
                    (_, Val::Value(Variant::Ref(to))) => {
                        found.push((at, key.clone(), instances.get(to).copied()));
                    }
                    _ => {}
                }
            }
        }
        let shared: Vec<usize> = (0..self.items.len())
            .filter(|at| {
                let id = self.items[*at].ids[0].as_deref();
                id.is_some_and(|id| owners[id].is_none())
            })
            .collect();
        for at in shared {
            self.items[at].ids[0] = None;
        }
        for (at, key, to) in found {
            let item = &mut self.items[at];
            let old = item.values.remove(&key);
            // One to nothing is as none.
            if let Some(to) = to {
                let node = match old {
                    Some(Val::Text(node)) => Some(node),
                    _ => None,
                };
                item.values.insert(key.clone(), Val::Link(to, node));
                item.links.push(key);
            }
        }
    }

    fn hash(&mut self) {
        for at in (0..self.items.len()).rev() {
            let item = &self.items[at];
            let mut own = DefaultHasher::new();
            item.class.hash(&mut own);
            for (key, val) in &item.values {
                if matches!(key, Key::Name | Key::Class) {
                    continue;
                }
                key.hash(&mut own);
                match val {
                    Val::Link(to, None) => self.items[*to].name.hash(&mut own),
                    other => hash_val(other, &mut own),
                }
            }
            let own = own.finish();
            let mut nameless = DefaultHasher::new();
            own.hash(&mut nameless);
            for child in &item.children {
                self.items[*child].full.hash(&mut nameless);
            }
            let nameless = nameless.finish();
            let mut full = DefaultHasher::new();
            (&item.name, nameless).hash(&mut full);
            let item = &mut self.items[at];
            (item.own, item.nameless, item.full) = (own, nameless, full.finish());
        }
    }
}

/// Whether a field is an instance's own, and not a child of that name in a project file.
fn is_own(is_project: bool, field: &str) -> bool {
    is_project == field.starts_with('$')
}

fn into_fields(node: Node) -> Vec<(String, Node)> {
    match node.value {
        Json::Object(fields) => fields,
        _ => Vec::new(),
    }
}

/// What a model file states of an instance. What is at its default is as not stated: a
/// binary file states for every instance of a class what it states for one.
fn item_of(instance: &Instance, parent: usize, defaults: &mut Defaults<'_>) -> Item {
    let class = instance.class.as_str();
    let mut item = Item::new(parent, &instance.name, class);
    item.dom = instance.referent();
    let text = |text: &str| Val::Value(text.into());
    item.values.insert(Key::Name, text(&instance.name));
    item.values.insert(Key::Class, text(class));
    for (stored, value) in &instance.properties {
        let name = called(class, stored);
        if let Variant::UniqueId(unique) = value {
            if name == "UniqueId" && !unique.is_nil() {
                item.ids[1] = Some(unique.to_string());
            }
        }
        if LEFT.contains(&name) || matches!(value, Variant::Ref(to) if to.is_none()) {
            continue;
        }
        if let Variant::Attributes(attributes) = value {
            for (name, value) in attributes.iter() {
                let value = plain_attribute(value);
                if let (ID, Variant::String(id)) = (name.as_str(), &value) {
                    item.ids[0] = Some(id.clone());
                }
                let key = Key::Attribute(name.clone());
                item.values.insert(key, Val::Value(value));
            }
            continue;
        }
        let value = plain(class, name, value);
        let is_default = is_nothing(name, &value)
            || defaults.has(class, name, &value)
            || (data_type(class, name).is_none() && is_zero(&value));
        if is_default {
            continue;
        }
        let mut key = Key::Property(name.to_owned());
        if item.values.contains_key(&key) {
            key = Key::Property(stored.to_string());
        }
        item.values.insert(key, Val::Value(value));
    }
    item
}

/// Whether it is what a binary file has for an instance that does not state a property that
/// nobody knows the default of.
fn is_zero(value: &Variant) -> bool {
    match value {
        Variant::Bool(is) => !is,
        Variant::Int32(number) => *number == 0,
        Variant::Int64(number) => *number == 0,
        Variant::Float32(number) => *number == 0.0,
        Variant::Float64(number) => *number == 0.0,
        Variant::String(text) => text.is_empty(),
        Variant::BinaryString(bytes) => AsRef::<[u8]>::as_ref(bytes).is_empty(),
        Variant::SharedString(shared) => shared.data().is_empty(),
        Variant::Enum(item) => item.to_u32() == 0,
        _ => false,
    }
}

/// Whether two values of one property or attribute are the same, however each is written.
/// Those of a link are told apart elsewhere.
pub(super) fn is_same(key: &Key, a: (&str, &Val), b: (&str, &Val)) -> bool {
    if digest(a.1) == digest(b.1) {
        return true;
    }
    match (a.1, b.1) {
        (Val::Value(a), Val::Value(b)) => a == b,
        _ => match (variant(key, a.0, a.1), variant(key, b.0, b.1)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        },
    }
}

/// A value of a property or an attribute as `rbx-dom` has it, where it can be read.
pub(super) fn variant(key: &Key, class: &str, val: &Val) -> Option<Variant> {
    match (key, val) {
        (_, Val::Value(value)) => Some(value.clone()),
        (Key::Property(name), Val::Text(node)) => {
            let value = values::property(class, name, node).ok()?;
            Some(plain(class, name, &value))
        }
        (Key::Attribute(name), Val::Text(node)) => {
            let value = values::attribute(name, node).ok()?;
            Some(plain_attribute(&value))
        }
        (Key::Name | Key::Class, Val::Text(node)) => Some(node.text()?.into()),
        _ => None,
    }
}

fn digest(val: &Val) -> u64 {
    let mut hasher = DefaultHasher::new();
    hash_val(val, &mut hasher);
    hasher.finish()
}

fn hash_val(val: &Val, to: &mut DefaultHasher) {
    match val {
        Val::Text(node) | Val::Link(_, Some(node)) => hash_node(node, to),
        Val::Value(value) => hash_variant(value, to),
        Val::Link(at, None) => at.hash(to),
    }
}

fn hash_node(node: &Node, to: &mut DefaultHasher) {
    match &node.value {
        Json::Null => 0u8.hash(to),
        Json::Bool(is) => is.hash(to),
        Json::Number(text) => match text.parse::<f64>() {
            Ok(number) => (number + 0.0).to_bits().hash(to),
            Err(_) => text.hash(to),
        },
        Json::String(text) => text.hash(to),
        Json::Array(items) => {
            (1u8, items.len()).hash(to);
            items.iter().for_each(|item| hash_node(item, to));
        }
        Json::Object(fields) => {
            (2u8, fields.len()).hash(to);
            let mut fields: Vec<&(String, Node)> = fields.iter().collect();
            fields.sort_by(|(a, _), (b, _)| a.cmp(b));
            for (name, node) in fields {
                name.hash(to);
                hash_node(node, to);
            }
        }
    }
}

fn hash_variant(value: &Variant, to: &mut DefaultHasher) {
    let mut number = |number: f32| (number + 0.0).to_bits().hash(to);
    match value {
        Variant::Float32(one) => number(*one),
        Variant::Vector3(v) => [v.x, v.y, v.z].into_iter().for_each(number),
        Variant::Color3(c) => [c.r, c.g, c.b].into_iter().for_each(number),
        Variant::CFrame(frame) => {
            let turn = &frame.orientation;
            for row in [&frame.position, &turn.x, &turn.y, &turn.z] {
                [row.x, row.y, row.z].into_iter().for_each(&mut number);
            }
        }
        Variant::String(text) => text.hash(to),
        Variant::BinaryString(bytes) => AsRef::<[u8]>::as_ref(bytes).hash(to),
        Variant::SharedString(shared) => shared.data().hash(to),
        other => format!("{other:?}").hash(to),
    }
}

/// The attributes as one value, in the one form each kind is written in.
pub(super) fn all_attributes(of: impl Iterator<Item = (String, Variant)>) -> Variant {
    of.collect::<Attributes>().into()
}

/// The comments in a JSON text, sorted.
fn comments(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(next) = text[at..].find(['"', '/']) {
        at += next;
        let rest = &text[at..];
        let length = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            rest.find("*/").map_or(rest.len(), |end| end + 2)
        } else if let Some(text) = rest.strip_prefix('"') {
            let mut escaped = false;
            let end = text.find(|letter| {
                let is_end = letter == '"' && !escaped;
                escaped = letter == '\\' && !escaped;
                is_end
            });
            at += end.map_or(rest.len(), |end| end + 2);
            continue;
        } else {
            at += 1;
            continue;
        };
        found.push(rest[..length].trim().to_owned());
        at += length;
    }
    found.sort_unstable();
    found
}
