//! Value type names, equality and conversions.

use std::any::Any;
use std::rc::Rc;

use placewright_core::value::OtherValue;
use placewright_core::{Value, ValueType};

fn other(payload: Rc<dyn Any>) -> Value {
    Value::Other(OtherValue {
        type_name: "Ray".into(),
        payload,
    })
}

#[test]
fn type_names_are_the_script_facing_ones() {
    assert_eq!(Value::Nil.type_name(), "nil");
    assert_eq!(Value::Bool(true).type_name(), "boolean");
    assert_eq!(Value::Int(1).type_name(), "number");
    assert_eq!(Value::Number(1.0).type_name(), "number");
    assert_eq!(Value::string("a").type_name(), "string");
    assert_eq!(Value::Vector3([0.0; 3]).type_name(), "Vector3");
    assert_eq!(Value::Instance(None).type_name(), "Instance");
    assert_eq!(Value::enum_item("Material", 256).type_name(), "EnumItem");
    assert_eq!(other(Rc::new(1u8)).type_name(), "Ray");
}

#[test]
fn values_compare_with_eq() {
    assert_eq!(Value::string("a"), Value::string("a"));
    assert_ne!(Value::Int(1), Value::Number(1.0));
    assert_eq!(
        Value::enum_item("Material", 1),
        Value::enum_item("Material", 1)
    );
    assert_ne!(
        Value::enum_item("Material", 1),
        Value::enum_item("Shape", 1)
    );
    let payload: Rc<dyn Any> = Rc::new(5u32);
    assert_eq!(other(payload.clone()), other(payload.clone()));
    assert_ne!(other(payload), other(Rc::new(5u32)));
}

#[test]
fn coercions() {
    assert_eq!(
        ValueType::Number.coerce(Value::Int(2)),
        Ok(Value::Number(2.0))
    );
    assert_eq!(ValueType::Int.coerce(Value::Number(2.9)), Ok(Value::Int(2)));
    assert!(ValueType::Int.coerce(Value::Number(f64::INFINITY)).is_err());
    assert_eq!(
        ValueType::String.coerce(Value::Number(-3.0)),
        Ok(Value::string("-3"))
    );
    assert_eq!(
        ValueType::String.coerce(Value::Number(1.5)),
        Ok(Value::string("1.5"))
    );
    assert_eq!(
        ValueType::String.coerce(Value::Number(f64::NAN)),
        Ok(Value::string("nan"))
    );
    assert_eq!(
        ValueType::Instance.coerce(Value::Nil),
        Ok(Value::Instance(None))
    );
    assert_eq!(
        ValueType::Content.coerce(Value::string("rbxassetid://1")),
        Ok(Value::Content(Some("rbxassetid://1".into())))
    );
    assert_eq!(
        ValueType::Content.coerce(Value::string("")),
        Ok(Value::Content(None))
    );
    assert_eq!(
        ValueType::Number.coerce(Value::string("1")),
        Err(Value::string("1"))
    );
    assert_eq!(ValueType::Bool.coerce(Value::Nil), Err(Value::Nil));
    let shape = ValueType::Enum("Shape".into());
    assert!(shape.coerce(Value::enum_item("Material", 1)).is_err());
    assert!(shape.coerce(Value::enum_item("Shape", 1)).is_ok());
}
