//! `Secret`: a text of the developer's that a script may send and not read.

use placewright_core::value::OtherValue;
use placewright_core::Value;
use placewright_roles::WebSecret;

use crate::values::value_methods::{Call, Out};

const TYPE: &str = "Secret";

/// A secret and what a script put around it.
#[derive(PartialEq)]
pub(crate) struct Secret {
    prefix: String,
    held: WebSecret,
    suffix: String,
}

impl Secret {
    /// The whole text, to be sent and never shown.
    pub(super) fn text(&self) -> String {
        [&*self.prefix, &*self.held.value, &*self.suffix].concat()
    }

    /// The host it may be sent to.
    pub(super) fn domain(&self) -> &str {
        &self.held.domain
    }
}

/// A secret as a script holds it.
pub(super) fn value(held: &WebSecret) -> Value {
    made(Secret {
        prefix: String::new(),
        held: held.clone(),
        suffix: String::new(),
    })
}

fn made(secret: Secret) -> Value {
    Value::Other(OtherValue::new(TYPE, secret))
}

pub(crate) fn of(value: &Value) -> Option<&Secret> {
    match value {
        Value::Other(other) => other.payload::<Secret>(),
        _ => None,
    }
}

/// What `tostring` gives: the secret's name in place of what it holds.
pub(crate) fn text(value: &Value) -> Option<String> {
    let secret = of(value)?;
    let (before, after) = (&secret.prefix, &secret.suffix);
    Some(format!("{before}Secret({}){after}", secret.held.name))
}

pub(crate) fn has_method(value: &Value, name: &str) -> bool {
    let names = ["AddPrefix", "AddSuffix", "addPrefix", "addSuffix"];
    of(value).is_some() && names.contains(&name)
}

/// Calls a method. `None` if the value has no such method.
pub(crate) fn call(call: &Call, value: &Value) -> mlua::Result<Option<Out>> {
    let Some(secret) = of(value).filter(|_| has_method(value, call.name)) else {
        return Ok(None);
    };
    let more = call.string(1)?;
    let is_prefix = call.name.ends_with("Prefix");
    let (prefix, suffix) = match is_prefix {
        true => (more + &secret.prefix, secret.suffix.clone()),
        false => (secret.prefix.clone(), secret.suffix.clone() + &more),
    };
    Ok(Some(Out::Value(made(Secret {
        prefix,
        held: secret.held.clone(),
        suffix,
    }))))
}
