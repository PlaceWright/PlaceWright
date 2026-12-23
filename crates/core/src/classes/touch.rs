//! Who listens for touches, as the tree itself says it: a part whose `Touched` or
//! `TouchEnded` something listens to holds a `TouchTransmitter` named `TouchInterest`.
//! Whoever listens puts it there; what finds the touches looks only at the parts that
//! hold one, and takes it away once nobody listens.

use crate::{DataModel, Error, InstanceId, Signal, Value};

/// The class of what a part listened to holds.
pub const TRANSMITTER: &str = "TouchTransmitter";

/// The name one has.
pub const NAME: &str = "TouchInterest";

/// The signals of a part that say what touches it. `StoppedTouching` is an older name
/// of `TouchEnded`, and `LocalSimulationTouched` of `Touched`.
pub const SIGNALS: [&str; 4] = [
    "Touched",
    "TouchEnded",
    "StoppedTouching",
    "LocalSimulationTouched",
];

/// The `TouchTransmitter` a part holds.
pub fn transmitter(model: &DataModel, part: InstanceId) -> Option<InstanceId> {
    model
        .find_first_child_of_class(part, TRANSMITTER)
        .ok()
        .flatten()
}

/// Has what touches a part be told from now on. Called when something starts to
/// listen; a part listened to already stays as it is.
pub fn listen(model: &mut DataModel, part: InstanceId) -> Result<(), Error> {
    let all = model.children(part)?;
    if all.into_iter().any(|one| is_own(model, one)) {
        return Ok(());
    }
    let one = model.create_unchecked(TRANSMITTER)?;
    model.set(one, "Name", Value::string(NAME))?;
    model.attached::<Own>(one)?.0.set(true);
    model.set_parent(one, Some(part))
}

/// Says of a `TouchTransmitter` that this side made it.
#[derive(Default)]
struct Own(std::cell::Cell<bool>);

/// Whether a `TouchTransmitter` is this side's, to take away when nobody listens: a
/// client has its server's too, which say that someone listens there.
pub fn is_own(model: &DataModel, transmitter: InstanceId) -> bool {
    model
        .attached::<Own>(transmitter)
        .is_ok_and(|own| own.0.get())
}

/// Whether anything listens for what touches a part: to the part itself, or to the
/// `Humanoid` of the character it is a limb of.
pub fn is_heard(model: &DataModel, part: InstanceId) -> bool {
    let itself = SIGNALS
        .iter()
        .any(|name| model.is_listened(part, &Signal::named(*name)));
    itself || humanoid_of(model, part).is_some_and(|humanoid| hears(model, humanoid))
}

/// Whether anything listens to a `Humanoid`'s `Touched`.
pub fn hears(model: &DataModel, humanoid: InstanceId) -> bool {
    model.is_listened(humanoid, &Signal::named("Touched"))
}

/// The `Humanoid` whose limb a part is: that of the model the part is right under.
pub fn humanoid_of(model: &DataModel, part: InstanceId) -> Option<InstanceId> {
    let character = model.parent(part).ok()??;
    model
        .find_first_child_of_class(character, crate::humanoid::CLASS)
        .ok()?
}
