//! What a script asks of an effect by a method, on its way to whatever shows it, and
//! the values of an effect that are not kept as they are given.

use crate::{DataModel, InstanceId, Value};

/// The older name of a [`SPREAD`] that is the same both ways.
const OLDER_SPREAD: &str = "VelocitySpread";
const SPREAD: &str = "SpreadAngle";
const EMITTER: &str = "ParticleEmitter";
const FADE: &str = "LocalTransparencyModifier";
/// What has a [`FADE`] that is held to 0 and 1.
const FADES: [&str; 7] = [
    EMITTER,
    "Beam",
    "Trail",
    "Fire",
    "Smoke",
    "Sparkles",
    "Explosion",
];

/// What `ParticleEmitter.VelocitySpread` reads as: how far it spreads one of the ways.
pub fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    if property != OLDER_SPREAD || model.is_a(id, EMITTER) != Ok(true) {
        return None;
    }
    let spread = model.read(id).pair(SPREAD).unwrap_or_default();
    Some(Value::Number(f64::from(spread[0])))
}

/// What setting `ParticleEmitter.VelocitySpread` sets instead.
pub fn spread_set(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<(&'static str, Value)> {
    let Value::Number(spread) = value else {
        return None;
    };
    (property == OLDER_SPREAD && model.is_a(id, EMITTER) == Ok(true))
        .then(|| (SPREAD, Value::Vector2([*spread as f32; 2])))
}

/// The value an effect keeps of one it is given, if that is another.
pub fn constrained(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<Value> {
    let Value::Number(given) = value else {
        return None;
    };
    let is = |class: &&str| model.is_a(id, class) == Ok(true);
    (property == FADE && FADES.iter().any(is)).then(|| Value::Number(given.clamp(0.0, 1.0)))
}

/// One thing asked of an effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectCommand {
    /// `ParticleEmitter:Emit`: gives off this many particles at once.
    Emit { emitter: InstanceId, count: u32 },
    /// `Clear` of a `ParticleEmitter` or a `Trail`: lets go of all there is of it.
    Clear { effect: InstanceId },
    /// `Beam:SetTextureOffset`: puts the texture this share of a cycle along.
    TextureOffset { beam: InstanceId, offset: f32 },
}
