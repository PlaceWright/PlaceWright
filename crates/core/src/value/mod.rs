//! The one value type for properties, signal arguments and method arguments.

pub mod asset;
mod cframe;
pub mod vector;

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use crate::motion::tween::TweenInfo;
use crate::tree::datamodel::InstanceId;

pub use cframe::{slerp, RotationOrder};

/// A position and a row-major 3 by 3 rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CFrame {
    /// The translation.
    pub position: [f32; 3],
    /// The rotation matrix, row-major.
    pub rotation: [[f32; 3]; 3],
}

impl CFrame {
    /// No translation and no rotation.
    pub const IDENTITY: CFrame = CFrame {
        position: [0.0; 3],
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    /// A translation with no rotation.
    pub fn from_position(position: [f32; 3]) -> Self {
        CFrame {
            position,
            ..Self::IDENTITY
        }
    }

    /// The same rotation at another position.
    pub fn with_position(self, position: [f32; 3]) -> Self {
        CFrame { position, ..self }
    }

    /// The same position with the rotation of `other`.
    pub fn with_rotation_of(self, other: CFrame) -> Self {
        CFrame {
            rotation: other.rotation,
            ..self
        }
    }

    /// A rotation from angles in degrees, turned about Z first, then X, then Y: the
    /// angles an `Orientation` property holds. No translation.
    pub fn from_orientation(degrees: [f32; 3]) -> Self {
        let [(sx, cx), (sy, cy), (sz, cz)] = sin_cos(degrees);
        Self::from_rotation([
            [cy * cz + sy * sx * sz, sy * sx * cz - cy * sz, sy * cx],
            [cx * sz, cx * cz, -sx],
            [cy * sx * sz - sy * cz, sy * sz + cy * sx * cz, cy * cx],
        ])
    }

    /// The angles in degrees that [`from_orientation`](Self::from_orientation) takes
    /// to give this rotation. When X is a quarter turn, Y and Z turn about the same
    /// axis; the whole turn is then given to Y.
    pub fn to_orientation(&self) -> [f32; 3] {
        let m = self.rotation_f64();
        let x = (-m[1][2]).clamp(-1.0, 1.0).asin();
        let (y, z) = if m[1][2].abs() < GIMBAL_LOCK {
            (m[0][2].atan2(m[2][2]), m[1][0].atan2(m[1][1]))
        } else {
            ((-m[2][0]).atan2(m[0][0]), 0.0)
        };
        degrees([x, y, z])
    }

    /// A rotation from angles in degrees, turned about Z first, then Y, then X: the
    /// angles a `Rotation` property holds. No translation.
    pub fn from_euler_xyz(degrees: [f32; 3]) -> Self {
        let [(sx, cx), (sy, cy), (sz, cz)] = sin_cos(degrees);
        Self::from_rotation([
            [cy * cz, -cy * sz, sy],
            [cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy],
            [sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy],
        ])
    }

    /// The angles in degrees that [`from_euler_xyz`](Self::from_euler_xyz) takes to
    /// give this rotation. When Y is a quarter turn, X and Z turn about the same axis;
    /// the whole turn is then given to X.
    pub fn to_euler_xyz(&self) -> [f32; 3] {
        let m = self.rotation_f64();
        let y = m[0][2].clamp(-1.0, 1.0).asin();
        let (x, z) = if m[0][2].abs() < GIMBAL_LOCK {
            ((-m[1][2]).atan2(m[2][2]), (-m[0][1]).atan2(m[0][0]))
        } else {
            (m[2][1].atan2(m[1][1]), 0.0)
        };
        degrees([x, y, z])
    }

    fn from_rotation(rotation: [[f64; 3]; 3]) -> Self {
        CFrame {
            position: [0.0; 3],
            rotation: rotation.map(|row| row.map(|n| n as f32)),
        }
    }

    fn rotation_f64(&self) -> [[f64; 3]; 3] {
        self.rotation.map(|row| row.map(f64::from))
    }
}

/// Past this sine, an angle counts as a quarter turn and the other two share an axis.
const GIMBAL_LOCK: f64 = 0.999_999;

/// The sine and cosine of each angle, given in degrees.
fn sin_cos(degrees: [f32; 3]) -> [(f64, f64); 3] {
    degrees.map(|angle| f64::from(angle).to_radians().sin_cos())
}

/// Angles in radians as degrees.
fn degrees(radians: [f64; 3]) -> [f32; 3] {
    radians.map(|angle| angle.to_degrees() as f32)
}

/// An item of a named enum, held by number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EnumValue {
    /// The enum's name, such as `Material`.
    pub enum_name: Rc<str>,
    /// The item's number.
    pub value: u32,
}

/// One axis of a `UDim2`: a share of the parent plus a pixel offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UDim {
    /// The share of the parent's size.
    pub scale: f32,
    /// The offset in pixels.
    pub offset: i32,
}

impl UDim {
    /// How long it is in a parent `whole` pixels long, with each of its own pixels drawn
    /// `scale` pixels long.
    pub fn length(self, whole: f32, scale: f32) -> f32 {
        self.scale * whole + self.offset as f32 * scale
    }
}

/// A two-axis `UDim`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UDim2 {
    /// The horizontal axis.
    pub x: UDim,
    /// The vertical axis.
    pub y: UDim,
}

/// A range between two numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NumberRange {
    /// The lower bound.
    pub min: f32,
    /// The upper bound.
    pub max: f32,
}

/// A rectangle given by two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// The corner with the smaller coordinates.
    pub min: [f32; 2],
    /// The corner with the larger coordinates.
    pub max: [f32; 2],
}

/// One point of a `NumberSequence`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NumberSequenceKeypoint {
    /// Where the point lies, 0 to 1.
    pub time: f32,
    /// The value at that point.
    pub value: f32,
    /// The random spread around the value.
    pub envelope: f32,
}

/// One point of a `ColorSequence`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorSequenceKeypoint {
    /// Where the point lies, 0 to 1.
    pub time: f32,
    /// The colour at that point, each channel 0 to 1.
    pub color: [f32; 3],
}

/// Whether a font is upright or italic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontStyle {
    /// Upright.
    #[default]
    Normal,
    /// Italic.
    Italic,
}

/// A font face.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    /// The family, as a URI string.
    pub family: Rc<str>,
    /// The weight, 100 to 900.
    pub weight: u16,
    /// Upright or italic.
    pub style: FontStyle,
}

/// The numbers of a custom physical material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomPhysicalProperties {
    /// Mass per unit volume.
    pub density: f32,
    /// Friction coefficient.
    pub friction: f32,
    /// Bounciness.
    pub elasticity: f32,
    /// How much this part's friction counts against the other part's.
    pub friction_weight: f32,
    /// How much this part's elasticity counts against the other part's.
    pub elasticity_weight: f32,
    /// How much sound the surface takes in, 0 to 1.
    pub acoustic_absorption: f32,
}

/// Whether two payloads are equal; see [`OtherValue`].
type Compare = fn(&dyn Any, &dyn Any) -> bool;

/// A value of a type the core does not decode. It is kept so it can round-trip.
///
/// Two of these are equal if they have the same type name and their payloads are of one
/// type and equal.
#[derive(Clone)]
pub struct OtherValue {
    type_name: Rc<str>,
    payload: Rc<dyn Any>,
    equal: Compare,
}

impl OtherValue {
    /// A value of the type named that keeps `payload`.
    pub fn new<T: PartialEq + 'static>(type_name: impl Into<Rc<str>>, payload: T) -> Self {
        OtherValue {
            type_name: type_name.into(),
            payload: Rc::new(payload),
            equal: |a, b| match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }

    /// The type's name.
    pub fn type_name(&self) -> &Rc<str> {
        &self.type_name
    }

    /// What the value keeps, if that is a `T`.
    pub fn payload<T: 'static>(&self) -> Option<&T> {
        self.payload.downcast_ref::<T>()
    }
}

impl PartialEq for OtherValue {
    fn eq(&self, other: &Self) -> bool {
        self.type_name == other.type_name
            && (Rc::ptr_eq(&self.payload, &other.payload)
                || (self.equal)(&*self.payload, &*other.payload))
    }
}

impl fmt::Debug for OtherValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OtherValue({})", self.type_name)
    }
}

/// Every property value, signal argument and method argument.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Nothing.
    Nil,
    /// A boolean.
    Bool(bool),
    /// An integer; covers the 32-bit and 64-bit integer properties.
    Int(i64),
    /// A float; covers the 32-bit and 64-bit float properties.
    Number(f64),
    /// Text.
    String(Rc<str>),
    /// A binary string or a blob the core does not decode.
    Bytes(Rc<[u8]>),
    /// A 2D vector.
    Vector2([f32; 2]),
    /// A 3D vector.
    Vector3([f32; 3]),
    /// A position and rotation.
    CFrame(CFrame),
    /// A colour, each channel 0 to 1.
    Color3([f32; 3]),
    /// An enum item.
    Enum(EnumValue),
    /// A reference to an instance, or to none.
    Instance(Option<InstanceId>),
    /// A scale and offset.
    UDim(UDim),
    /// A two-axis scale and offset.
    UDim2(UDim2),
    /// A range between two numbers.
    NumberRange(NumberRange),
    /// A rectangle.
    Rect(Rect),
    /// A list of number keypoints.
    NumberSequence(Rc<[NumberSequenceKeypoint]>),
    /// A list of colour keypoints.
    ColorSequence(Rc<[ColorSequenceKeypoint]>),
    /// A URI string, or none.
    Content(Option<Rc<str>>),
    /// A font face.
    Font(Font),
    /// The default physical material (`None`), or custom numbers.
    PhysicalProperties(Option<CustomPhysicalProperties>),
    /// One point of a `NumberSequence`. No property holds one.
    NumberSequenceKeypoint(NumberSequenceKeypoint),
    /// One point of a `ColorSequence`. No property holds one.
    ColorSequenceKeypoint(ColorSequenceKeypoint),
    /// How a tween runs. Only a `Tween` holds one.
    TweenInfo(TweenInfo),
    /// A value of any type not listed above.
    Other(OtherValue),
}

impl Value {
    /// A string value.
    pub fn string(text: impl Into<Rc<str>>) -> Value {
        Value::String(text.into())
    }

    /// An enum item value.
    pub fn enum_item(enum_name: impl Into<Rc<str>>, value: u32) -> Value {
        Value::Enum(EnumValue {
            enum_name: enum_name.into(),
            value,
        })
    }

    /// The type name a script sees for this value.
    pub fn type_name(&self) -> &str {
        match self {
            Value::Nil => "nil",
            Value::Bool(_) => "boolean",
            Value::Int(_) | Value::Number(_) => "number",
            Value::String(_) | Value::Bytes(_) => "string",
            Value::Vector2(_) => "Vector2",
            Value::Vector3(_) => "Vector3",
            Value::CFrame(_) => "CFrame",
            Value::Color3(_) => "Color3",
            Value::Enum(_) => "EnumItem",
            Value::Instance(_) => "Instance",
            Value::UDim(_) => "UDim",
            Value::UDim2(_) => "UDim2",
            Value::NumberRange(_) => "NumberRange",
            Value::Rect(_) => "Rect",
            Value::NumberSequence(_) => "NumberSequence",
            Value::ColorSequence(_) => "ColorSequence",
            Value::Content(_) => "Content",
            Value::Font(_) => "Font",
            Value::PhysicalProperties(_) => "PhysicalProperties",
            Value::NumberSequenceKeypoint(_) => "NumberSequenceKeypoint",
            Value::ColorSequenceKeypoint(_) => "ColorSequenceKeypoint",
            Value::TweenInfo(_) => "TweenInfo",
            Value::Other(other) => &other.type_name,
        }
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Int(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Number(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::String(value.into())
    }
}

impl From<InstanceId> for Value {
    fn from(value: InstanceId) -> Self {
        Value::Instance(Some(value))
    }
}

/// The type a property holds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// `Value::Bool`.
    Bool,
    /// `Value::Int`.
    Int,
    /// `Value::Number`.
    Number,
    /// `Value::String`.
    String,
    /// `Value::Bytes`.
    Bytes,
    /// `Value::Vector2`.
    Vector2,
    /// `Value::Vector3`.
    Vector3,
    /// `Value::CFrame`.
    CFrame,
    /// `Value::Color3`.
    Color3,
    /// `Value::Enum` of the named enum.
    Enum(Rc<str>),
    /// `Value::Instance`.
    Instance,
    /// `Value::UDim`.
    UDim,
    /// `Value::UDim2`.
    UDim2,
    /// `Value::NumberRange`.
    NumberRange,
    /// `Value::Rect`.
    Rect,
    /// `Value::NumberSequence`.
    NumberSequence,
    /// `Value::ColorSequence`.
    ColorSequence,
    /// `Value::Content`.
    Content,
    /// `Value::Font`.
    Font,
    /// `Value::PhysicalProperties`.
    PhysicalProperties,
    /// `Value::Other` with this type name.
    Other(Rc<str>),
}

impl ValueType {
    /// The type name a script sees for values of this type.
    pub fn type_name(&self) -> &str {
        match self {
            ValueType::Bool => "boolean",
            ValueType::Int | ValueType::Number => "number",
            ValueType::String | ValueType::Bytes => "string",
            ValueType::Vector2 => "Vector2",
            ValueType::Vector3 => "Vector3",
            ValueType::CFrame => "CFrame",
            ValueType::Color3 => "Color3",
            ValueType::Enum(_) => "EnumItem",
            ValueType::Instance => "Instance",
            ValueType::UDim => "UDim",
            ValueType::UDim2 => "UDim2",
            ValueType::NumberRange => "NumberRange",
            ValueType::Rect => "Rect",
            ValueType::NumberSequence => "NumberSequence",
            ValueType::ColorSequence => "ColorSequence",
            ValueType::Content => "Content",
            ValueType::Font => "Font",
            ValueType::PhysicalProperties => "PhysicalProperties",
            ValueType::Other(name) => name,
        }
    }

    /// Whether `value` is of exactly this type, with no conversion.
    pub fn matches(&self, value: &Value) -> bool {
        match (self, value) {
            (ValueType::Bool, Value::Bool(_))
            | (ValueType::Int, Value::Int(_))
            | (ValueType::Number, Value::Number(_))
            | (ValueType::String, Value::String(_))
            | (ValueType::Bytes, Value::Bytes(_))
            | (ValueType::Vector2, Value::Vector2(_))
            | (ValueType::Vector3, Value::Vector3(_))
            | (ValueType::CFrame, Value::CFrame(_))
            | (ValueType::Color3, Value::Color3(_))
            | (ValueType::Instance, Value::Instance(_))
            | (ValueType::UDim, Value::UDim(_))
            | (ValueType::UDim2, Value::UDim2(_))
            | (ValueType::NumberRange, Value::NumberRange(_))
            | (ValueType::Rect, Value::Rect(_))
            | (ValueType::NumberSequence, Value::NumberSequence(_))
            | (ValueType::ColorSequence, Value::ColorSequence(_))
            | (ValueType::Content, Value::Content(_))
            | (ValueType::Font, Value::Font(_))
            | (ValueType::PhysicalProperties, Value::PhysicalProperties(_)) => true,
            (ValueType::Enum(name), Value::Enum(item)) => *name == item.enum_name,
            (ValueType::Other(name), Value::Other(other)) => *name == other.type_name,
            _ => false,
        }
    }

    /// Converts `value` to this type the way a property set does.
    ///
    /// Beyond an exact match it accepts an integer for a number, a whole or fractional
    /// number for an integer (truncated), a number for a string, nil for an instance
    /// reference and a string for content. Anything else comes back unchanged as the error.
    pub fn coerce(&self, value: Value) -> Result<Value, Value> {
        if self.matches(&value) {
            return Ok(value);
        }
        match (self, &value) {
            (ValueType::Number, Value::Int(n)) => Ok(Value::Number(*n as f64)),
            (ValueType::Int, Value::Number(n)) if n.is_finite() => Ok(Value::Int(*n as i64)),
            (ValueType::String, Value::Int(n)) => Ok(Value::String(n.to_string().into())),
            (ValueType::String, Value::Number(n)) => Ok(Value::String(number_text(*n).into())),
            (ValueType::Instance, Value::Nil) => Ok(Value::Instance(None)),
            (ValueType::PhysicalProperties, Value::Nil) => Ok(Value::PhysicalProperties(None)),
            (ValueType::Content, Value::String(uri)) => Ok(Value::Content(if uri.is_empty() {
                None
            } else {
                Some(uri.clone())
            })),
            _ => Err(value),
        }
    }
}

/// A number as a script would print it, for the common cases.
fn number_text(n: f64) -> String {
    if n.is_nan() {
        "nan".to_owned()
    } else if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}
