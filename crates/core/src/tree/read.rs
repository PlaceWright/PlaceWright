//! Reads one instance's properties, each as the kind of value it is wanted as.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::tree::datamodel::{DataModel, InstanceId};
use crate::value::{CFrame, UDim, UDim2, Value};

/// One instance's properties. A property the class does not have, or that holds
/// another kind of value than asked for, reads as `otherwise`, or as `None` where the
/// call takes none.
///
/// A number is read by [`number`](Self::number) unless infinity means something for
/// the property.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    /// The tree it is in.
    pub model: &'a DataModel,
    /// The instance read.
    pub id: InstanceId,
    /// What a style says of it, if one does.
    style: Option<&'a Styled>,
}

/// What a style sheet says of an instance, or of one that is there only in the style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Styled {
    /// The class of one that is there only in the style: nothing of it is in the tree.
    pub class: Option<Rc<str>>,
    /// The values, by the names of stored properties.
    pub values: BTreeMap<Rc<str>, Value>,
}

impl DataModel {
    /// Reads the instance's properties by kind.
    pub fn read(&self, id: InstanceId) -> Reader<'_> {
        Reader {
            model: self,
            id,
            style: None,
        }
    }

    /// Reads them as a style has them: a property the instance leaves at its class's
    /// default is what the style says.
    pub fn read_styled<'a>(&'a self, id: InstanceId, style: &'a Styled) -> Reader<'a> {
        Reader {
            model: self,
            id,
            style: Some(style),
        }
    }
}

impl Reader<'_> {
    /// Whether the instance is of the class or one derived from it.
    pub fn is(&self, class: &str) -> bool {
        match self.style.and_then(|style| style.class.as_ref()) {
            Some(own) => self.model.class_db().is_a(own, class),
            None => self.model.is_a(self.id, class) == Ok(true),
        }
    }

    /// The name of its class.
    pub fn class(&self) -> Option<Rc<str>> {
        let styled = self.style.and_then(|style| style.class.clone());
        styled.or_else(|| self.model.class_name(self.id).ok())
    }

    /// The property, whatever kind of value it holds.
    pub fn value(&self, name: &str) -> Option<Value> {
        let Some(style) = self.style else {
            return self.model.get(self.id, name).ok();
        };
        let said = style.values.get(name);
        if let Some(class) = &style.class {
            let usual = || self.model.class_db().default(class, name);
            return said.or_else(usual).cloned();
        }
        let own = self.model.get(self.id, name).ok();
        match said {
            Some(said) if self.is_usual(name) => Some(said.clone()),
            _ => own,
        }
    }

    /// Whether the property is as the class has it by default.
    fn is_usual(&self, name: &str) -> bool {
        let Ok(Some(set)) = self.model.set_value(self.id, name) else {
            return true;
        };
        let class = self.model.class_name(self.id).ok();
        let usual = class.and_then(|class| self.model.class_db().default(&class, name));
        usual == Some(set)
    }

    /// The property as the file or a script set it, whether or not the class data knows
    /// it. `None` for one left at its default.
    pub fn stored(&self, name: &str) -> Option<Value> {
        let mut set = self.model.properties(self.id).ok()?;
        set.find_map(|(key, value)| (key == name).then(|| value.clone()))
    }

    /// A number as it is, which may be infinite or not a number at all.
    pub fn any_number(&self, name: &str) -> Option<f64> {
        match self.value(name)? {
            Value::Number(n) => Some(n),
            Value::Int(n) => Some(n as f64),
            _ => None,
        }
    }

    /// A finite number.
    pub fn number(&self, name: &str, otherwise: f32) -> f32 {
        self.any_number(name)
            .map(|n| n as f32)
            .filter(|n| n.is_finite())
            .unwrap_or(otherwise)
    }

    /// A finite number at its full precision.
    pub fn wide_number(&self, name: &str, otherwise: f64) -> f64 {
        self.any_number(name)
            .filter(|n| n.is_finite())
            .unwrap_or(otherwise)
    }

    /// A number that may be infinite, as a limit that holds nothing back is.
    pub fn number_or_infinite(&self, name: &str, otherwise: f32) -> f32 {
        self.any_number(name)
            .filter(|n| !n.is_nan())
            .map_or(otherwise, |n| n as f32)
    }

    /// A whole number. One with a fraction loses it.
    pub fn whole(&self, name: &str, otherwise: i64) -> i64 {
        match self.value(name) {
            Some(Value::Int(n)) => n,
            Some(Value::Number(n)) => n as i64,
            _ => otherwise,
        }
    }

    pub fn flag(&self, name: &str, otherwise: bool) -> bool {
        match self.value(name) {
            Some(Value::Bool(flag)) => flag,
            _ => otherwise,
        }
    }

    /// The number of an enum's item.
    pub fn item(&self, name: &str, otherwise: u32) -> u32 {
        match self.value(name) {
            Some(Value::Enum(item)) => item.value,
            _ => otherwise,
        }
    }

    /// The name of an enum's item, if the class data knows the item.
    pub fn item_name(&self, name: &str) -> Option<Rc<str>> {
        match self.value(name)? {
            Value::Enum(item) => {
                let found = self.model.class_db().enum_item(&item.enum_name, item.value);
                found.map(|found| found.name.clone())
            }
            _ => None,
        }
    }

    pub fn color(&self, name: &str, otherwise: [f32; 3]) -> [f32; 3] {
        match self.value(name) {
            Some(Value::Color3(color)) => color,
            _ => otherwise,
        }
    }

    /// A number range's least and most.
    pub fn range(&self, name: &str, otherwise: [f32; 2]) -> [f32; 2] {
        match self.value(name) {
            Some(Value::NumberRange(range)) => [range.min, range.max],
            _ => otherwise,
        }
    }

    /// A `Vector2`.
    pub fn pair(&self, name: &str) -> Option<[f32; 2]> {
        match self.value(name)? {
            Value::Vector2(pair) => Some(pair),
            _ => None,
        }
    }

    /// A `Vector3`.
    pub fn vector(&self, name: &str) -> Option<[f32; 3]> {
        match self.value(name)? {
            Value::Vector3(vector) => Some(vector),
            _ => None,
        }
    }

    /// A `Vector3` whose every component is finite.
    pub fn finite_vector(&self, name: &str) -> Option<[f32; 3]> {
        self.vector(name)
            .filter(|vector| vector.iter().all(|n| n.is_finite()))
    }

    pub fn cframe(&self, name: &str) -> Option<CFrame> {
        match self.value(name)? {
            Value::CFrame(frame) => Some(frame),
            _ => None,
        }
    }

    pub fn udim(&self, name: &str) -> Option<UDim> {
        match self.value(name)? {
            Value::UDim(udim) => Some(udim),
            _ => None,
        }
    }

    pub fn udim2(&self, name: &str) -> Option<UDim2> {
        match self.value(name)? {
            Value::UDim2(udim) => Some(udim),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<Rc<str>> {
        match self.value(name)? {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// The asset a content property names, if it names any.
    pub fn content(&self, name: &str) -> Option<Rc<str>> {
        match self.value(name)? {
            Value::Content(uri) => uri.filter(|uri| !uri.is_empty()),
            _ => None,
        }
    }

    /// What a property that names an asset by its content id says, whether the class
    /// holds it as text or as content. Empty where it says nothing.
    pub fn content_id(&self, name: &str) -> Rc<str> {
        match self.value(name) {
            Some(Value::String(text) | Value::Content(Some(text))) => text,
            _ => Rc::default(),
        }
    }

    pub fn bytes(&self, name: &str) -> Option<Rc<[u8]>> {
        match self.value(name)? {
            Value::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    /// The instance a property names, if it names one.
    pub fn instance(&self, name: &str) -> Option<InstanceId> {
        match self.value(name)? {
            Value::Instance(id) => id,
            _ => None,
        }
    }

    /// The instance a property names, if it is there and of the class.
    pub fn instance_of(&self, name: &str, class: &str) -> Option<InstanceId> {
        self.instance(name)
            .filter(|id| self.model.is_a(*id, class) == Ok(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClassDb, ClassTags, PropertyInfo, ValueType};

    #[test]
    fn a_number_is_finite_unless_asked_for_otherwise() {
        let mut classes = ClassDb::builder();
        classes
            .add_class("Thing", None, ClassTags::default())
            .add_property("Thing", PropertyInfo::new("Speed", ValueType::Number))
            .add_property("Thing", PropertyInfo::new("Count", ValueType::Int));
        let mut model = DataModel::new(Rc::new(classes.build()));
        let id = model.create("Thing").unwrap();
        let mut read = |speed: f64| {
            model.set(id, "Speed", Value::Number(speed)).unwrap();
            let of = model.read(id);
            (
                of.number("Speed", 7.0),
                of.wide_number("Speed", 7.0),
                of.number_or_infinite("Speed", 7.0),
            )
        };
        assert_eq!(read(2.5), (2.5, 2.5, 2.5));
        assert_eq!(read(f64::INFINITY), (7.0, 7.0, f32::INFINITY));
        assert_eq!(read(f64::NAN), (7.0, 7.0, 7.0));
        // Finite, but not as the narrower number.
        assert_eq!(read(1e300), (7.0, 1e300, f32::INFINITY));

        model.set(id, "Count", Value::Int(3)).unwrap();
        let of = model.read(id);
        assert_eq!((of.number("Count", 7.0), of.whole("Count", 7)), (3.0, 3));
        // Another kind of value, and no such property.
        assert_eq!((of.flag("Count", true), of.vector("Count")), (true, None));
        assert_eq!((of.number("Gone", 7.0), of.any_number("Gone")), (7.0, None));
    }
}
