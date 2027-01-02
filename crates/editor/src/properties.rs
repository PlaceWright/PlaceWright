//! The properties of what is selected, gathered into groups as Studio's are, with the
//! attributes and the tags. Where several instances are selected only what all of them have
//! is listed, and a value only where it is the same for each.

use std::collections::HashSet;

use placewright_classdata::api::{declared, withheld, Declared};
use placewright_core::value::{CFrame, UDim};
use placewright_core::{DataModel, InstanceId, Value, ValueType};

/// The groups that come first, in the order Studio has them.
const FIRST: &[&str] = &[
    "Appearance",
    "Data",
    "Transform",
    "Pivot",
    "Behavior",
    "Collision",
    "Part",
    "Assembly",
];

/// The groups of what is no property.
pub const ATTRIBUTES: &str = "Attributes";
pub const TAGS: &str = "Tags";

/// What a row of the properties is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Property,
    Attribute,
    Tags,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: String,
    pub kind: Kind,
    /// Its class as scripts see it, as for a field that is for one property alone. Of several
    /// instances, the last one's.
    pub class: String,
    /// `None` where what is selected has different ones.
    pub value: Option<Value>,
    /// What the last one selected has, whatever the others do.
    pub last: Value,
    /// What it can be given. `None` for what is no value, such as a tag.
    pub value_type: Option<ValueType>,
    /// The class an instance it names has to be of.
    pub wants: Option<String>,
    /// Whether anyone can give it another value.
    pub can_change: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub properties: Vec<Property>,
}

/// The most instances whose values are compared.
const MOST_COMPARED: usize = 500;

/// The groups of what is selected.
pub fn of(model: &DataModel, ids: &[InstanceId]) -> Vec<Group> {
    let ids: Vec<InstanceId> = ids
        .iter()
        .copied()
        .filter(|id| model.contains(*id))
        .collect();
    let Some((&last, rest)) = ids.split_last() else {
        return Vec::new();
    };
    let rest = &rest[..rest.len().min(MOST_COMPARED)];
    let class = model.class_name(last).map(|class| class.to_string());
    let class = class.unwrap_or_default();
    let mut groups: Vec<Group> = FIRST.iter().map(|name| group(name)).collect();
    let mut put = |into: &str, mut property: Property| {
        property.class.clone_from(&class);
        match groups.iter_mut().find(|group| group.name == into) {
            Some(group) => group.properties.push(property),
            None => {
                let mut new = group(into);
                new.properties.push(property);
                groups.push(new);
            }
        }
    };
    let same = rest
        .iter()
        .all(|id| model.class_name(*id).is_ok_and(|other| *other == *class));
    let name = Value::string(class.as_str());
    let name = Property::new(Kind::Property, "ClassName".to_owned(), name, same);
    put("Data", name);
    for (name, listed) in listed(model, &class) {
        // No instance is a value too, which can be made one.
        let no_instance = listed.value_type == ValueType::Instance;
        let held = |id: InstanceId| {
            let value = model.get(id, &name);
            value.map(|value| match value {
                Value::Nil if no_instance => Value::Instance(None),
                value => value,
            })
        };
        // One the engine knows nothing of reads as nothing.
        let Some(value) = held(last).ok().filter(|v| *v != Value::Nil) else {
            continue;
        };
        let others: Result<Vec<Value>, _> = rest.iter().map(|id| held(*id)).collect();
        // One that some have not is not theirs together.
        let Ok(others) = others else { continue };
        let same = others.iter().all(|other| *other == value);
        let property = Property {
            value_type: Some(listed.value_type),
            wants: listed.wants,
            can_change: listed.can_change,
            ..Property::new(Kind::Property, name, value, same)
        };
        put(listed.group, property);
    }
    let of_rest: Vec<_> = rest
        .iter()
        .map(|id| placewright_classdata::attributes(model, *id))
        .collect();
    for (name, value) in placewright_classdata::attributes(model, last) {
        let others = of_rest.iter();
        let others: Option<Vec<&Value>> = others
            .map(|all| all.iter().find(|(other, _)| *other == name).map(|(_, v)| v))
            .collect();
        let Some(others) = others else { continue };
        let same = others.iter().all(|other| **other == value);
        let property = Property {
            value_type: type_of(&value),
            can_change: true,
            ..Property::new(Kind::Attribute, name, value, same)
        };
        put(ATTRIBUTES, property);
    }
    let tags = |id: InstanceId| -> Vec<String> {
        let tags = model
            .tags(id)
            .map(|tags| tags.iter().map(|tag| tag.to_string()).collect());
        tags.unwrap_or_default()
    };
    let own = tags(last);
    let others: Vec<HashSet<String>> = rest
        .iter()
        .map(|id| tags(*id).into_iter().collect())
        .collect();
    for tag in own
        .iter()
        .filter(|tag| others.iter().all(|other| other.contains(*tag)))
    {
        let property = Property {
            can_change: true,
            ..Property::new(Kind::Tags, tag.clone(), Value::Nil, true)
        };
        put(TAGS, property);
    }
    groups.retain(|group| !group.properties.is_empty());
    groups
}

fn group(name: &str) -> Group {
    Group {
        name: name.to_owned(),
        properties: Vec::new(),
    }
}

impl Property {
    fn new(kind: Kind, name: String, last: Value, same: bool) -> Property {
        Property {
            name,
            kind,
            class: String::new(),
            value: same.then(|| last.clone()),
            last,
            value_type: None,
            wants: None,
            can_change: false,
        }
    }
}

/// The type of an attribute's value. `None` for one that is only shown.
pub fn type_of(value: &Value) -> Option<ValueType> {
    Some(match value {
        Value::Bool(_) => ValueType::Bool,
        Value::Int(_) | Value::Number(_) => ValueType::Number,
        Value::String(_) => ValueType::String,
        Value::Vector2(_) => ValueType::Vector2,
        Value::Vector3(_) => ValueType::Vector3,
        Value::CFrame(_) => ValueType::CFrame,
        Value::Color3(_) => ValueType::Color3,
        Value::Enum(item) => ValueType::Enum(item.enum_name.clone()),
        Value::UDim(_) => ValueType::UDim,
        Value::UDim2(_) => ValueType::UDim2,
        Value::NumberRange(_) => ValueType::NumberRange,
        Value::Rect(_) => ValueType::Rect,
        Value::NumberSequence(_) => ValueType::NumberSequence,
        Value::ColorSequence(_) => ValueType::ColorSequence,
        Value::Font(_) => ValueType::Font,
        other => {
            ValueType::Other(placewright_classdata::brick_name(other).map(|_| "BrickColor".into())?)
        }
    })
}

/// What is known of a property that is shown, whatever its value is.
struct Listed {
    group: &'static str,
    value_type: ValueType,
    wants: Option<String>,
    can_change: bool,
}

/// What a part's `CFrame` is shown as besides itself, as Studio shows it. The class data says
/// of the first that editors hide it.
const OF_THE_FRAME: [&str; 2] = ["Position", "Orientation"];

/// The properties of a class that are shown, by name.
fn listed(model: &DataModel, class: &str) -> Vec<(String, Listed)> {
    let classes = model.class_db();
    let mut all = std::collections::BTreeMap::new();
    let mut at = classes.class(class);
    while let Some(info) = at {
        for property in info.own_properties() {
            let tags = property.tags;
            let of_part = &**info.name() == "BasePart";
            let of_the_frame = of_part && OF_THE_FRAME.contains(&&*property.name);
            let hidden = tags.hidden || of_part && &*property.name == "Rotation";
            if hidden && !of_the_frame || tags.deprecated || tags.not_scriptable {
                continue;
            }
            let Some((_, Declared::Property(known))) = declared(class, &property.name) else {
                continue;
            };
            if withheld(known.read).is_some() || &*property.name == "ClassName" {
                continue;
            }
            let is_instance = property.value_type == ValueType::Instance;
            let wants = known.kind.detail.filter(|_| is_instance);
            let listed = || Listed {
                group: if of_the_frame {
                    "Transform"
                } else {
                    known.category
                },
                value_type: property.value_type.clone(),
                wants: wants.map(str::to_owned),
                can_change: !tags.read_only && withheld(known.write).is_none(),
            };
            all.entry(property.name.to_string()).or_insert_with(listed);
        }
        at = info.superclass().and_then(|class| classes.class(class));
    }
    all.into_iter().collect()
}

/// A number as it is shown: to three places, which is enough to tell a stud by.
pub fn number(n: f64) -> String {
    if n != 0.0 && (n.abs() < 0.001 || n.abs() >= 1e9) {
        // It would be shown as nothing, or as more digits than can be read.
        return format!("{n:.3e}");
    }
    let text = format!("{n:.3}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if short == "-0" { "0" } else { short }.to_owned()
}

fn numbers(all: &[f32]) -> String {
    let all: Vec<String> = all.iter().map(|n| number(f64::from(*n))).collect();
    all.join(", ")
}

/// A colour as whole numbers to 255, as Studio shows one.
pub fn colour(c: [f32; 3]) -> String {
    let [r, g, b] = c.map(|channel| (channel * 255.0).round());
    format!("{r}, {g}, {b}")
}

/// How a turn is shown: degrees about X, Y and Z, as `Orientation` has them.
pub fn turn(at: &CFrame) -> String {
    let angles = at.to_euler_yxz_radians();
    let [x, y, z] = angles.map(|angle| number((angle.to_degrees() * 1000.0).round() / 1000.0));
    format!("{x}, {y}, {z}")
}

/// A value in words, on one line.
pub fn words(model: &DataModel, value: &Value) -> String {
    let udim = |u: &UDim| format!("{{{}, {}}}", number(f64::from(u.scale)), u.offset);
    match value {
        Value::Nil => String::new(),
        Value::Bool(on) => on.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Number(n) => number(*n),
        Value::String(text) => text.replace('\n', "\u{23ce} "),
        Value::Bytes(bytes) => format!("{} bytes", bytes.len()),
        Value::Vector2(v) => numbers(v),
        Value::Vector3(v) => numbers(v),
        Value::CFrame(at) => {
            let place = numbers(&at.position);
            match at.rotation == CFrame::IDENTITY.rotation {
                true => place,
                false => format!("{place}; turned {}", turn(at)),
            }
        }
        Value::Color3(c) => colour(*c),
        Value::Enum(item) => {
            let known = model.class_db().enum_item(&item.enum_name, item.value);
            known.map_or_else(|| item.value.to_string(), |known| known.name.to_string())
        }
        Value::Instance(None) => String::new(),
        Value::Instance(Some(id)) => match model.name(*id) {
            Ok(name) => name.to_string(),
            Err(_) => "gone".to_owned(),
        },
        Value::UDim(u) => udim(u),
        Value::UDim2(u) => format!("{}, {}", udim(&u.x), udim(&u.y)),
        Value::NumberRange(range) => numbers(&[range.min, range.max]),
        Value::Rect(rect) => numbers(&[rect.min, rect.max].concat()),
        Value::NumberSequence(points) => match &points[..] {
            [first, last] if first.value == last.value => number(f64::from(first.value)),
            points => {
                let points = points.iter().map(|point| {
                    format!(
                        "{}: {}",
                        number(point.time.into()),
                        number(point.value.into())
                    )
                });
                points.collect::<Vec<_>>().join("; ")
            }
        },
        Value::ColorSequence(points) => match &points[..] {
            [first, last] if first.color == last.color => colour(first.color),
            points => {
                let points = points
                    .iter()
                    .map(|point| format!("{}: {}", number(point.time.into()), colour(point.color)));
                points.collect::<Vec<_>>().join("; ")
            }
        },
        Value::Content(uri) => uri.as_deref().unwrap_or_default().to_owned(),
        Value::Font(font) => {
            let family = font.family.rsplit('/').next().unwrap_or_default();
            let family = family.trim_end_matches(".json");
            format!("{family}, {}, {:?}", font.weight, font.style)
        }
        Value::PhysicalProperties(None) => "Default".to_owned(),
        Value::PhysicalProperties(Some(p)) => format!(
            "density {}, friction {}, elasticity {}",
            number(p.density.into()),
            number(p.friction.into()),
            number(p.elasticity.into())
        ),
        other => placewright_classdata::brick_name(other)
            .unwrap_or_else(|| format!("a {}", other.type_name())),
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn what_several_have_alike_is_shown_and_the_rest_is_left_open() {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let a = model.create("Part").unwrap();
        let b = model.create("WedgePart").unwrap();
        model.set(a, "Transparency", Value::Number(0.5)).unwrap();
        model
            .set(a, "Size", Value::Vector3([1.0, 2.5, 3.0]))
            .unwrap();
        let find = |groups: &[Group], name: &str| {
            let all = groups.iter().flat_map(|group| &group.properties);
            all.clone().find(|property| property.name == name).cloned()
        };
        let groups = of(&model, &[a]);
        assert_eq!(groups[0].name, "Appearance");
        let size = find(&groups, "Size").unwrap().value.unwrap();
        assert_eq!(words(&model, &size), "1, 2.5, 3");
        let brick = find(&groups, "BrickColor").unwrap().value.unwrap();
        assert_eq!(words(&model, &brick), "Medium stone grey");
        let classes = groups.iter().flat_map(|group| &group.properties);
        let classes = classes.filter(|property| property.name == "ClassName");
        assert_eq!(classes.count(), 1);
        assert!(find(&groups, "Shape").is_some());
        // Written with a small letter, it is an old name of another.
        assert!(find(&groups, "brickColor").is_none());

        let groups = of(&model, &[a, b]);
        assert_eq!(find(&groups, "Shape"), None);
        assert_eq!(find(&groups, "Transparency").unwrap().value, None);
        assert_eq!(find(&groups, "ClassName").unwrap().value, None);
        let anchored = find(&groups, "Anchored").unwrap().value;
        assert_eq!(anchored, Some(Value::Bool(false)));
        assert_eq!(of(&model, &[]), []);
    }

    #[test]
    fn numbers_are_short_and_never_nothing() {
        let all = [196.2_f32.into(), 0.1, -500.0, 1.0 / 3.0, 0.0, -0.0, 0.0001];
        let all: Vec<String> = all.map(number).into();
        assert_eq!(all, ["196.2", "0.1", "-500", "0.333", "0", "0", "1.000e-4"]);
    }
}
