//! A tree read into words. It takes the tree by a shared reference, so it cannot change it.

use std::collections::{BTreeMap, HashSet};

use placewright_classdata::api::{declared, withheld, Declared};
use placewright_core::value::{CFrame, UDim};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::NetId;

use crate::say::{About, Answer, Kind, Property, Row, What, Which};

/// The most rows an answer has.
const MOST_ROWS: usize = 2000;

/// How much of a value is told, in characters.
const LONGEST: usize = 2000;

/// The services in the order Studio has them; the others come after by name.
const FIRST: [&str; 14] = [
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

/// A side's tree, and how the other side calls what is in it.
pub struct Look<'a> {
    pub model: &'a DataModel,
    pub net: &'a dyn Fn(InstanceId) -> Option<NetId>,
    pub named: &'a dyn Fn(NetId) -> Option<InstanceId>,
}

/// The number an instance has in what is said of it.
pub fn number(id: InstanceId) -> u64 {
    id.number() as u64
}

impl Look<'_> {
    /// Answers what is asked of a tree alone.
    pub fn answer(&self, what: &What) -> Answer {
        match what {
            What::Rows { open, search } if search.trim().is_empty() => {
                self.rows(&open.iter().copied().collect())
            }
            What::Rows { search, .. } => self.found(search.trim()),
            What::About(which) => {
                let about = self.find(which).and_then(|id| self.about(id));
                Answer::About(about.map(Box::new))
            }
            What::Remotes { .. } => Answer::Remotes(Vec::new()),
        }
    }

    pub fn find(&self, which: &Which) -> Option<InstanceId> {
        let id = match which {
            Which::Own(number) => InstanceId::of_number(*number as f64)?,
            Which::Net(name) => (self.named)(NetId(*name))?,
            Which::Service(class) => self.model.service(class)?,
            Which::Copy(_) => return None,
        };
        self.model.contains(id).then_some(id)
    }

    fn row(&self, id: InstanceId, depth: u16) -> Option<Row> {
        Some(Row {
            own: number(id),
            net: (self.net)(id).map(|name| name.0),
            depth,
            name: self.model.name(id).ok()?.to_string(),
            class: self.model.class_name(id).ok()?.to_string(),
            has_children: !self.model.children(id).ok()?.is_empty(),
            within: String::new(),
        })
    }

    fn rows(&self, open: &HashSet<u64>) -> Answer {
        let services = self.model.children(self.model.root()).unwrap_or_default();
        let place = |id: &InstanceId| {
            let class = self.model.class_name(*id).unwrap_or_else(|_| "".into());
            let first = FIRST.iter().position(|name| **name == *class);
            (first.unwrap_or(FIRST.len()), class)
        };
        let mut services = services.to_vec();
        services.sort_by_key(place);
        let mut left: Vec<(InstanceId, u16)> =
            services.into_iter().rev().map(|id| (id, 0)).collect();
        let mut rows = Vec::new();
        while let Some((id, depth)) = left.pop() {
            if rows.len() == MOST_ROWS {
                return Answer::Rows { rows, more: true };
            }
            let Some(row) = self.row(id, depth) else {
                continue;
            };
            if row.has_children && open.contains(&row.own) {
                let children = self.model.children(id).unwrap_or_default();
                left.extend(children.iter().rev().map(|child| (*child, depth + 1)));
            }
            rows.push(row);
        }
        Answer::Rows { rows, more: false }
    }

    /// Those with `words` in their name or class, whatever the letters' size, in the tree's
    /// order.
    fn found(&self, words: &str) -> Answer {
        let words = words.to_lowercase();
        let has = |text: &str| text.to_lowercase().contains(&words);
        let services = self.model.children(self.model.root()).unwrap_or_default();
        let mut left: Vec<InstanceId> = services.iter().rev().copied().collect();
        let mut rows = Vec::new();
        while let Some(id) = left.pop() {
            left.extend(
                self.model
                    .children(id)
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .copied(),
            );
            let name = self.model.name(id).unwrap_or_else(|_| "".into());
            let class = self.model.class_name(id).unwrap_or_else(|_| "".into());
            if !has(&name) && !has(&class) {
                continue;
            }
            if rows.len() == MOST_ROWS {
                return Answer::Rows { rows, more: true };
            }
            if let Some(mut row) = self.row(id, 0) {
                let path = self.path(id);
                row.within = path[..path.len().saturating_sub(1)].join(".");
                rows.push(row);
            }
        }
        Answer::Rows { rows, more: false }
    }

    /// Itself and what it is under, from the top, without the root.
    fn line(&self, id: InstanceId) -> Vec<InstanceId> {
        let mut line = vec![id];
        let mut at = id;
        while let Ok(Some(above)) = self.model.parent(at) {
            if above == self.model.root() {
                break;
            }
            line.push(above);
            at = above;
        }
        line.reverse();
        line
    }

    /// Its name after those of what it is under.
    pub fn path(&self, id: InstanceId) -> Vec<String> {
        let name = |id: InstanceId| self.model.name(id).map(|name| name.to_string());
        let line = self.line(id).into_iter();
        line.map(|id| name(id).unwrap_or_default()).collect()
    }

    pub fn about(&self, id: InstanceId) -> Option<About> {
        let mut above: Vec<u64> = self.line(id).into_iter().map(number).collect();
        above.pop();
        let class = self.model.class_name(id).ok()?.to_string();
        Some(About {
            own: number(id),
            net: (self.net)(id).map(|name| name.0),
            name: self.model.name(id).ok()?.to_string(),
            path: self.path(id),
            above,
            properties: self.properties(id, &class),
            class,
            file: None,
        })
    }

    fn properties(&self, id: InstanceId, class: &str) -> Vec<Property> {
        let mut all = vec![Property {
            kind: Kind::Property,
            name: "ClassName".to_owned(),
            words: class.to_owned(),
        }];
        for name in listed(self.model, class) {
            // One the engine knows nothing of reads as nothing.
            let Ok(value) = self.model.get(id, &name) else {
                continue;
            };
            if value != Value::Nil {
                let words = self.words(&value);
                all.push(Property {
                    kind: Kind::Property,
                    name,
                    words,
                });
            }
        }
        for (name, value) in placewright_classdata::attributes(self.model, id) {
            all.push(Property {
                kind: Kind::Attribute,
                words: self.words(&value),
                name,
            });
        }
        let tags = self.model.tags(id).map(|tags| {
            let mut tags: Vec<String> = tags.iter().map(|tag| tag.to_string()).collect();
            tags.sort_unstable();
            tags
        });
        all.extend(tags.unwrap_or_default().into_iter().map(|name| Property {
            kind: Kind::Tag,
            name,
            words: "yes".to_owned(),
        }));
        all
    }

    /// A value in words, on one line. An instance is told by where it is, which is the same on
    /// both sides.
    pub fn words(&self, value: &Value) -> String {
        let words = match value {
            Value::Instance(Some(id)) => match self.model.contains(*id) {
                true => self.path(*id).join("."),
                false => "gone".to_owned(),
            },
            value => words(self.model, value),
        };
        shortened(words, LONGEST)
    }
}

/// The start of a text, where that is longer than `most` characters.
pub fn shortened(mut text: String, most: usize) -> String {
    if let Some((end, _)) = text.char_indices().nth(most) {
        text.truncate(end);
        text.push('…');
    }
    text
}

/// The properties of a class that are shown.
fn listed(model: &DataModel, class: &str) -> Vec<String> {
    let classes = model.class_db();
    let mut all = BTreeMap::new();
    let mut at = classes.class(class);
    while let Some(info) = at {
        for property in info.own_properties() {
            let tags = property.tags;
            if tags.hidden || tags.deprecated || tags.not_scriptable {
                continue;
            }
            let Some((_, Declared::Property(known))) = declared(class, &property.name) else {
                continue;
            };
            if withheld(known.read).is_none() && &*property.name != "ClassName" {
                all.insert(property.name.to_string(), ());
            }
        }
        at = info.superclass().and_then(|class| classes.class(class));
    }
    all.into_keys().collect()
}

/// A number as it is shown: to three places, which is enough to tell a stud by.
fn decimal(n: f64) -> String {
    if n != 0.0 && (n.abs() < 0.001 || n.abs() >= 1e9) {
        return format!("{n:.3e}");
    }
    let text = format!("{n:.3}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if short == "-0" { "0" } else { short }.to_owned()
}

fn decimals(all: &[f32]) -> String {
    let all: Vec<String> = all.iter().map(|n| decimal(f64::from(*n))).collect();
    all.join(", ")
}

fn colour(c: [f32; 3]) -> String {
    let [r, g, b] = c.map(|channel| (channel * 255.0).round());
    format!("{r}, {g}, {b}")
}

fn words(model: &DataModel, value: &Value) -> String {
    let udim = |u: &UDim| format!("{{{}, {}}}", decimal(f64::from(u.scale)), u.offset);
    match value {
        Value::Nil => "nil".to_owned(),
        Value::Bool(on) => on.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Number(n) => decimal(*n),
        Value::String(text) => text.replace('\n', "\u{23ce} "),
        Value::Bytes(bytes) => format!("{} bytes", bytes.len()),
        Value::Vector2(v) => decimals(v),
        Value::Vector3(v) => decimals(v),
        Value::CFrame(at) => {
            let place = decimals(&at.position);
            if at.rotation == CFrame::IDENTITY.rotation {
                return place;
            }
            let angles = at.to_euler_yxz_radians();
            let [x, y, z] = angles.map(|angle| decimal(angle.to_degrees()));
            format!("{place}; turned {x}, {y}, {z}")
        }
        Value::Color3(c) => colour(*c),
        Value::Enum(item) => {
            let known = model.class_db().enum_item(&item.enum_name, item.value);
            known.map_or_else(|| item.value.to_string(), |known| known.name.to_string())
        }
        Value::Instance(_) => String::new(),
        Value::UDim(u) => udim(u),
        Value::UDim2(u) => format!("{}, {}", udim(&u.x), udim(&u.y)),
        Value::NumberRange(range) => decimals(&[range.min, range.max]),
        Value::Rect(rect) => decimals(&[rect.min, rect.max].concat()),
        Value::NumberSequence(points) => {
            let point =
                |at: f32, value: f32| format!("{}: {}", decimal(at.into()), decimal(value.into()));
            let points = points.iter().map(|it| point(it.time, it.value));
            points.collect::<Vec<_>>().join("; ")
        }
        Value::ColorSequence(points) => {
            let points = points
                .iter()
                .map(|it| format!("{}: {}", decimal(it.time.into()), colour(it.color)));
            points.collect::<Vec<_>>().join("; ")
        }
        Value::Content(uri) => uri.as_deref().unwrap_or_default().to_owned(),
        Value::Font(font) => format!("{}, {}, {:?}", font.family, font.weight, font.style),
        Value::PhysicalProperties(None) => "Default".to_owned(),
        Value::PhysicalProperties(Some(p)) => format!(
            "density {}, friction {}, elasticity {}",
            decimal(p.density.into()),
            decimal(p.friction.into()),
            decimal(p.elasticity.into())
        ),
        other => placewright_classdata::brick_name(other)
            .unwrap_or_else(|| format!("a {}", other.type_name())),
    }
}
